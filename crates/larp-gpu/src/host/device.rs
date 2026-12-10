//! Making the host device: the adapter asked for, its identity for the pipeline cache, the device and its traits (moved from host.rs, no change of behaviour).

use super::*;

/// Native driver blob compatibility for the adapter selected by D3D12.
pub(crate) fn windows_pipeline_identity(adapter: &IDXGIAdapter3, pix: bool) -> Option<WindowsIdentity> {
    // SAFETY: the live adapter fills a descriptor with value fields.
    let desc = unsafe { adapter.GetDesc1() }.ok()?;
    // The LUID addresses this adapter in the current boot. Windows returns a
    // device interface path, which identifies the instance across boots.
    let mut name = DISPLAYCONFIG_ADAPTER_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADAPTER_NAME,
            size: size_of::<DISPLAYCONFIG_ADAPTER_NAME>() as u32,
            adapterId: desc.AdapterLuid,
            id: 0,
        },
        ..Default::default()
    };
    // SAFETY: the header starts a writable packet of its declared size.
    let status = unsafe { DisplayConfigGetDeviceInfo((&raw mut name).cast()) };
    if status != 0 {
        tracing::debug!(status, "host adapter: no display device interface path");
        return None;
    }
    // SAFETY: DXGI accepts this IID to report the selected adapter's driver
    // package version, shared by its D3D9, D3D11 and D3D12 UMDs since WDDM 2.3.
    let driver = unsafe { adapter.CheckInterfaceSupport(&IDXGIDevice::IID) }
        .inspect_err(|error| tracing::debug!(%error, "host adapter: no driver package version"))
        .ok()? as u64;
    adapter_identity(&desc, &name.adapterDevicePath, driver, pix)
}

pub(super) fn adapter_identity(desc: &DXGI_ADAPTER_DESC1, name: &[u16], driver: u64, pix: bool) -> Option<WindowsIdentity> {
    if desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 | DXGI_ADAPTER_FLAG_REMOTE.0) as u32 != 0
        || desc.VendorId == 0
        || desc.DeviceId == 0
        || driver == 0
    {
        return None;
    }
    let end = name.iter().position(|&unit| unit == 0).filter(|&end| end != 0)?;
    let mut hash = blake3::Hasher::new();
    for id in [desc.VendorId, desc.DeviceId, desc.SubSysId, desc.Revision] {
        hash.update(&id.to_le_bytes());
    }
    for &unit in &name[..end] {
        let unit = u8::try_from(unit).map_or(unit, |ascii| u16::from(ascii.to_ascii_lowercase()));
        hash.update(&unit.to_le_bytes());
    }
    Some(WindowsIdentity { adapter: *hash.finalize().as_bytes(), driver, pix, sdk: 0 })
}

#[cfg(test)]
#[test]
pub(super) fn windows_pipeline_identity_uses_device_instance_across_luid_changes() {
    let mut desc = DXGI_ADAPTER_DESC1 { VendorId: 1, DeviceId: 2, ..Default::default() };
    let a = adapter_identity(&desc, &[65, 0], 1, false).unwrap();
    desc.AdapterLuid.LowPart = 3;
    desc.AdapterLuid.HighPart = 4;
    let restarted = adapter_identity(&desc, &[65, 0], 1, false).unwrap();
    let recased = adapter_identity(&desc, &[97, 0], 1, false).unwrap();
    let other_adapter = adapter_identity(&desc, &[66, 0], 1, false).unwrap();
    assert_eq!(a.adapter, restarted.adapter);
    assert_eq!(a.adapter, recased.adapter);
    assert_ne!(a.adapter, other_adapter.adapter);
    assert!(adapter_identity(&desc, &[0], 1, false).is_none());
    assert!(adapter_identity(&desc, &[65], 1, false).is_none());
    assert!(adapter_identity(&desc, &[65, 0], 0, false).is_none());
}

pub(super) fn create() -> windows::core::Result<Host> {
    // Before any D3D12 call: the preview runtime for position fetch (`LARP_RT_POSITION_FETCH`).
    crate::posfetch::before_device();
    // Before the device: vkd3d-proton reads its options when it is made.
    crate::pipeline::prepare_host();
    // And PIX's capture libraries hook its making.
    crate::pix::load();
    // And NVIDIA's Aftermath takes no device made before it was enabled.
    #[cfg(feature = "aftermath")]
    crate::aftermath::enable();
    // And NVIDIA's driver applies this program's profile to the process,
    // which has the shader heap setting from here on.
    crate::nvprofile::apply();
    // And Skodar (Streamline), where its frame generation was chosen, takes
    // the device and makes the graphics queue's proxy from it.
    crate::skodar::init();
    // SAFETY: plain D3D12 object creation with valid descriptions.
    unsafe {
        // The debug layer under its switch, in every build: a fault that
        // shows only at a release build's frame times is looked for there.
        let debug = d3d12_debug_on();
        if debug {
            let mut layer: Option<ID3D12Debug> = None;
            match D3D12GetDebugInterface(&mut layer) {
                Ok(()) => match &layer {
                    Some(l) => {
                        l.EnableDebugLayer();
                        tracing::info!("D3D12 debug layer: on (LARP_D3D12_DEBUG)");
                    }
                    None => tracing::warn!(
                        "D3D12 debug layer: not available, no interface (LARP_D3D12_DEBUG)"
                    ),
                },
                Err(e) => tracing::warn!(error = %e, "D3D12 debug layer: not available (LARP_D3D12_DEBUG)"),
            }
            // GPU-based validation (`LARP_D3D12_GBV`): out-of-range
            // descriptor heap indices and the like become messages naming
            // the command instead of page faults. Without state tracking
            // (directly indexed textures are not transitioned).
            if d3d12_gbv_on()
                && let Some(l) = &layer
            {
                if let Ok(d1) = l.cast::<ID3D12Debug1>() {
                    d1.SetEnableGPUBasedValidation(true);
                    tracing::info!("D3D12 debug layer: GPU-based validation on (LARP_D3D12_GBV)");
                } else {
                    tracing::warn!(
                        "D3D12 debug layer: GPU-based validation not available (LARP_D3D12_GBV)"
                    );
                }
                if let Ok(d2) = l.cast::<ID3D12Debug2>() {
                    d2.SetGPUBasedValidationFlags(
                        D3D12_GPU_BASED_VALIDATION_FLAGS_DISABLE_STATE_TRACKING,
                    );
                }
            }
        }
        // Device-removed data (the command that faulted, the faulting
        // address), read when the device is removed.
        if dred_on() {
            let mut dred: Option<ID3D12DeviceRemovedExtendedDataSettings> = None;
            if D3D12GetDebugInterface(&mut dred).is_ok()
                && let Some(dred) = dred
            {
                dred.SetAutoBreadcrumbsEnablement(D3D12_DRED_ENABLEMENT_FORCED_ON);
                dred.SetPageFaultEnablement(D3D12_DRED_ENABLEMENT_FORCED_ON);
                tracing::info!("device-removed data on (LARP_D3D12_DRED): breadcrumbs and page faults");
            } else {
                tracing::warn!("device-removed data asked (LARP_D3D12_DRED) but this D3D12 gave no settings for it");
            }
        }
        let native = !on_wine();
        // PIX can also launch this process with the GPU capturer already loaded.
        let pix = native
            && (crate::pix::capturing() || GetModuleHandleW(w!("WinPixGpuCapturer.dll")).is_ok());
        // The default card, or a discrete one where the default cannot run
        // the host or is integrated (`LARP_D3D12_ADAPTER` names another).
        let device = host_device()?;
        // Before anything else has a static sampler (`crate::pipeline::samplers`).
        crate::pipeline::samplers::prime(&device);
        // The card's maker and wave size, before Streamline and any translation.
        crate::vendor::at_device(&device);
        crate::posfetch::after_device(&device);
        // Before any swap chain is made.
        crate::streamline::init(&device);
        crate::tdr::log();
        #[cfg(feature = "aftermath")]
        crate::aftermath::initialize(&device);
        enhanced_barriers(&device)?;
        // The runtime's background work (the driver compiling shaders again
        // on the "D3D Background Thread"s, for minutes after pipelines were
        // made or loaded) is left as it is: while those threads ran, the
        // same shot took 1,000-1,200 ms a frame, and 830-950 ms from the
        // moment they stopped (one run), but whether
        // the card is slower with the shaders it then keeps is not known.
        let messages = debug
            .then(|| device.cast::<ID3D12InfoQueue>().ok())
            .flatten();
        // Through Skodar's (Streamline's) proxy of the device where its
        // frame generation runs (the native queue behind it, for all of ours).
        let queue: ID3D12CommandQueue = match crate::skodar::device_made(&device) {
            Some(native) => native,
            None => device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                ..Default::default()
            })?,
        };
        let compute: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: crate::queues::COMPUTE_TYPE,
            ..Default::default()
        })?;
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let compute_fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let copy_queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: crate::allocators::copy_type(),
            // `LARP_COPY_SCATTER=1`: the dispatches ahead of the title's for the SMs.
            Priority: if crate::host::scatter::compute_copy_queue() { D3D12_COMMAND_QUEUE_PRIORITY_HIGH.0 } else { 0 },
            ..Default::default()
        })?;
        let copy_fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let tiles_fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let event = CreateEventW(None, false, false, None)?;
        let rtv_size = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV);
        let adapter = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))
            .and_then(|factory| factory.EnumAdapterByLuid::<IDXGIAdapter3>(device.GetAdapterLuid()))
            .ok();
        if native {
            let sdk = device.cast::<ID3D12DeviceConfiguration>().map_or(0, |c| c.GetDesc().SDKVersion);
            set_windows_identity(
                adapter
                    .as_ref()
                    .and_then(|adapter| windows_pipeline_identity(adapter, pix))
                    .map(|identity| WindowsIdentity { sdk, ..identity }),
            );
        }
        let neutral = OnceLock::new();
        match make_neutral_texture(&device, &queue) {
            Ok(texture) => {
                let _ = neutral.set(texture);
            }
            Err(e) => tracing::warn!(error = %e, "grey stand-in texture not made; null views until a retry"),
        }
        tracing::info!("host device: D3D12 device made");
        Ok(Host {
            device,
            queues: [queue, compute],
            fences: [fence, compute_fence],
            submitted: Mutex::new([0; 2]),
            signalled: [const { std::sync::atomic::AtomicU64::new(0) }; 2],
            waited: Mutex::new([0; 2]),
            ordered: [const { std::sync::atomic::AtomicU64::new(0) }; 2],
            sends_made: std::sync::atomic::AtomicBool::new(false),
            sends_at: std::sync::atomic::AtomicU64::new(0),
            copy_queue,
            copy_fence,
            copy_sent: std::sync::atomic::AtomicU64::new(0),
            copy_waited: Mutex::new([0; 2]),
            tiles_fence,
            tiles_sent: std::sync::atomic::AtomicU64::new(0),
            tiles_waited: std::sync::atomic::AtomicU64::new(0),
            event,
            rtv_size,
            messages,
            presenter: Mutex::new(None),
            adapter,
            neutral,
            neutral_init: Mutex::new(()),
        })
    }
}

/// Whether the adapter named `name`, at index `index` of DXGI's list, is the
/// one `asked` names (`LARP_D3D12_ADAPTER`): its index as a number, else a
/// part of its name in any case.
pub(super) fn adapter_named(asked: &str, index: u32, name: &str) -> bool {
    match asked.parse::<u32>() {
        Ok(wanted) => wanted == index,
        Err(_) => !asked.is_empty() && name.to_lowercase().contains(&asked.to_lowercase()),
    }
}

/// Of a card: whether it has shader model 6.6 (the translations' floor),
/// and whether it shares the PC's memory (an integrated GPU). `None` if the
/// device cannot be asked.
pub(super) fn device_traits(device: &ID3D12Device) -> Option<(bool, bool)> {
    let mut model = D3D12_FEATURE_DATA_SHADER_MODEL {
        HighestShaderModel: D3D_SHADER_MODEL_6_6,
    };
    let mut arch = D3D12_FEATURE_DATA_ARCHITECTURE::default();
    // SAFETY: feature structures of the asked kinds and sizes.
    unsafe {
        device
            .CheckFeatureSupport(D3D12_FEATURE_SHADER_MODEL, (&raw mut model).cast(), size_of_val(&model) as u32)
            .ok()?;
        device
            .CheckFeatureSupport(D3D12_FEATURE_ARCHITECTURE, (&raw mut arch).cast(), size_of_val(&arch) as u32)
            .ok()?;
    }
    Some((model.HighestShaderModel.0 >= D3D_SHADER_MODEL_6_6.0, arch.UMA.as_bool()))
}

/// The card the host runs on (ported from DILIH).
///
/// `LARP_D3D12_ADAPTER` names one: its index in DXGI's list or a part of its
/// name ("1", "Radeon", "RTX"); one that names no card is said and the
/// default used. Unset: the system's default card unless it lacks shader
/// model 6.6 or is integrated (a laptop whose default is the processor's own
/// Intel or AMD GPU beside a discrete card); then the first discrete card
/// with shader model 6.6 in the system's high-performance order, if any. A
/// PC whose default is a capable discrete card is unchanged.
pub(super) fn host_device() -> windows::core::Result<ID3D12Device> {
    let make = |adapter: Option<&IDXGIAdapter1>| -> windows::core::Result<ID3D12Device> {
        let mut device: Option<ID3D12Device> = None;
        // SAFETY: plain device creation.
        unsafe {
            match adapter {
                Some(adapter) => D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_12_0, &mut device)?,
                None => D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device)?,
            }
        }
        device.ok_or_else(windows::core::Error::empty)
    };
    let software = |d: &DXGI_ADAPTER_DESC1| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0;
    let name_of = |d: &DXGI_ADAPTER_DESC1| String::from_utf16_lossy(&d.Description).trim_end_matches('\0').to_owned();
    // SAFETY: plain factory creation.
    let factory = unsafe { CreateDXGIFactory2::<IDXGIFactory6>(DXGI_CREATE_FACTORY_FLAGS(0)) }.ok();
    let asked = std::env::var("LARP_D3D12_ADAPTER").unwrap_or_default();
    let asked = asked.trim();
    if !asked.is_empty()
        && let Some(factory) = &factory
    {
        for index in 0.. {
            // SAFETY: plain adapter queries.
            let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else { break };
            // SAFETY: as above.
            let Ok(desc) = (unsafe { adapter.GetDesc1() }) else { continue };
            if !software(&desc) && adapter_named(asked, index, &name_of(&desc)) {
                tracing::info!(index, adapter = %name_of(&desc), "host card: chosen by LARP_D3D12_ADAPTER");
                return make(Some(&adapter));
            }
        }
        tracing::warn!(asked, "host card: LARP_D3D12_ADAPTER names no card; the default one is used");
    }
    let default = make(None)?;
    // SAFETY: a plain query of a live device.
    let taken = unsafe { default.GetAdapterLuid() };
    let named = |luid: windows::Win32::Foundation::LUID| -> String {
        let Some(factory) = &factory else { return String::new() };
        // SAFETY: plain adapter queries.
        unsafe { factory.EnumAdapterByLuid::<IDXGIAdapter1>(luid).and_then(|a| a.GetDesc1()) }
            .map(|d| name_of(&d))
            .unwrap_or_default()
    };
    let Some((capable, integrated)) = device_traits(&default) else { return Ok(default) };
    if capable && !integrated {
        tracing::info!(adapter = %named(taken), "host card: the default one");
        return Ok(default);
    }
    if let Some(factory) = &factory {
        for index in 0.. {
            // SAFETY: plain adapter queries.
            let listed = unsafe { factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(index, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE) };
            let Ok(adapter) = listed else { break };
            // SAFETY: as above.
            let Ok(desc) = (unsafe { adapter.GetDesc1() }) else { continue };
            let same = desc.AdapterLuid.LowPart == taken.LowPart && desc.AdapterLuid.HighPart == taken.HighPart;
            if software(&desc) || same {
                continue;
            }
            let Ok(device) = make(Some(&adapter)) else { continue };
            if device_traits(&device).is_some_and(|(capable, integrated)| capable && !integrated) {
                tracing::info!(
                    adapter = %name_of(&desc),
                    default = %named(taken),
                    default_capable = capable,
                    default_integrated = integrated,
                    "host card: a discrete card with shader model 6.6 in place of the default one (LARP_D3D12_ADAPTER names another)"
                );
                return Ok(device);
            }
        }
    }
    tracing::info!(
        adapter = %named(taken),
        capable,
        integrated,
        "host card: the default one; no discrete card with shader model 6.6 found"
    );
    Ok(default)
}

#[cfg(test)]
mod adapter_tests {
    #[test]
    fn an_asked_adapter_is_found_by_index_or_name() {
        use super::adapter_named;
        let discrete = "NVIDIA GeForce RTX 4060 Laptop GPU";
        let igpu = "Intel(R) UHD Graphics";
        assert!(adapter_named("1", 1, discrete));
        assert!(!adapter_named("1", 0, igpu));
        assert!(adapter_named("rtx", 1, discrete));
        assert!(!adapter_named("rtx", 0, igpu));
        assert!(adapter_named("intel", 0, igpu));
        assert!(!adapter_named("", 0, igpu));
    }
}

/// What the host device must have for the layer's barriers: D3D12 enhanced
/// barriers (`D3D12_OPTIONS12.EnhancedBarriersSupported`), and its lists as
/// `ID3D12GraphicsCommandList7`, whose `Barrier` records them. The title's
/// barrier groups and the layer's own waits go to the host as enhanced
/// barriers (`crate::barriers`), and a title texture's host texture is
/// made in the layout the title names, which `ID3D12Device10` takes. The
/// error names the missing one; a device without it is no host device.
pub(super) fn enhanced_barriers(device: &ID3D12Device) -> windows::core::Result<()> {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS12::default();
    // SAFETY: writes `options` of the given size.
    let ok = unsafe {
        device
            .CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS12, (&raw mut options).cast(), size_of_val(&options) as u32)
            .is_ok()
    };
    if !ok || !options.EnhancedBarriersSupported.as_bool() {
        return Err(windows::core::Error::new(
            DXGI_ERROR_UNSUPPORTED,
            "the host device has no D3D12 enhanced barriers (D3D12_OPTIONS12.EnhancedBarriersSupported), which \
             the layer requires: update the graphics driver (GeForce GTX 10 cards report them on NVIDIA's 555 \
             drivers and later)",
        ));
    }
    device.cast::<ID3D12Device10>().map_err(|e| {
        windows::core::Error::new(
            e.code(),
            "the host device is no ID3D12Device10 (D3D12 enhanced barriers: a texture made in a layout), which the \
             layer requires",
        )
    })?;
    crate::allocators::closed_list(crate::allocators::DIRECT, device)?
        .cast::<ID3D12GraphicsCommandList7>()
        .map(drop)
        .map_err(|e| {
            windows::core::Error::new(
                e.code(),
                "the host device's command lists are no ID3D12GraphicsCommandList7 (D3D12 enhanced barriers), \
                 which the layer requires",
            )
        })
}
