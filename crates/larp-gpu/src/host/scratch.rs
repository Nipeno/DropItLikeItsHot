//! The lists' scratch memory: chunks of upload memory, the spare ones kept, and the card's own when it maps (moved from host.rs, no change of behaviour).

use super::*;

/// One in [`ALIVE`]`[0]` while it lives (a host list), and one in
/// [`LISTS`]`[3]` until it is first reset.
pub(super) struct Counted {
    /// Not reset since it was made.
    pub(super) fresh: std::sync::atomic::AtomicBool,
}

impl Counted {
    pub(super) fn new() -> Counted {
        ALIVE[0].fetch_add(1, Ordering::Relaxed);
        LISTS[3].fetch_add(1, Ordering::Relaxed);
        Counted {
            fresh: std::sync::atomic::AtomicBool::new(true),
        }
    }

    /// The list is reset: it is in use.
    pub(super) fn used(&self) {
        if self.fresh.swap(false, Ordering::Relaxed) {
            LISTS[3].fetch_sub(1, Ordering::Relaxed);
        }
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        ALIVE[0].fetch_sub(1, Ordering::Relaxed);
        self.used();
    }
}

/// A chunk of upload memory for lists' scratch data: the buffer, its
/// mapping and its host GPU address.
pub(super) struct Chunk {
    pub(super) buffer: ID3D12Resource,
    pub(super) data: usize,
    pub(super) gpu: u64,
    /// In a GPU upload heap ([`SCRATCH_ON_CARD`]): the card may copy into it
    /// ([`fill_late`]); an upload heap's buffer may only be read.
    pub(super) card: bool,
}

// SAFETY: a D3D12 resource (free-threaded) and its persistent mapping,
// written only by the list that holds the chunk.
unsafe impl Send for Chunk {}

/// Upload chunks handed out front to back: the chunks (each with its
/// bytes), the one in use and the bytes used in it.
#[derive(Default)]
pub(super) struct Scratch {
    pub(super) chunks: Vec<(Chunk, u64)>,
    pub(super) current: usize,
    pub(super) used: u64,
}

// SAFETY: the chunk pointers are persistent mappings of upload buffers.
unsafe impl Send for Scratch {}

impl Drop for Scratch {
    fn drop(&mut self) {
        give_chunks(std::mem::take(&mut self.chunks));
    }
}

pub(super) const SCRATCH_CHUNK: u64 = 4 << 20;
/// A list's first chunk: most
/// lists put a few constants or a rectangle's corners there, and every
/// list that did took 4 MiB of the PC's memory for it.
pub(super) const SCRATCH_FIRST: u64 = 256 << 10;
/// The most bytes of chunks kept while no list holds them.
pub(super) const SPARE_MOST: u64 = 128 << 20;

// Lists share their scratch chunks: a list takes a chunk when it first
// needs one, a small one first, and gives all of them back when it is
// reset or dropped, for the next list ([`SPARE`]). A list that kept every
// chunk it ever took (4 MiB each) for as long as it lived, used or not,
// and the host lists of held submissions, which live for one submission,
// each making theirs anew: some 57 upload buffers of 4 MiB made, zeroed
// and freed per frame of gameplay.

/// The lists' scratch memory (what draws read of constant buffer views
/// filled at submission, root views not on a 256-byte line, made
/// rectangles, replay tables) is in the card's memory, mapped for the CPU
/// to write, where the host has such heaps.
///
/// Upload memory is where vkd3d-proton chooses: in the card's memory
/// through the large BAR, within a budget of a sixteenth of the card, as
/// long as nothing was ever made in a GPU upload heap; from the first such
/// buffer on (the walks' page directory, `crate::memory`, or windows with
/// [`crate::shadow`]'s mapped windows) every upload buffer made is in the
/// PC's memory ("UPLOAD_HEAP memory will not use ReBar memory because the
/// game has allocated memory from the GPU_UPLOAD_HEAP in the past",
/// `libs/vkd3d/memory.c`), and every draw's constants are read over the
/// bus. A buffer asked for in a GPU upload heap is in the card's memory
/// whatever was made before. The CPU only writes scratch memory (fills at
/// submission, tables when recording); nothing reads it back.
///
/// Scratch chunks made in the card's memory, and their bytes.
pub(crate) static SCRATCH_ON_CARD: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// A buffer of `size` bytes for scratch memory: in the card's memory
/// ([`SCRATCH_ON_CARD`]) if the host can, else upload memory.
#[track_caller]
pub(super) fn scratch_buffer(host: &Host, size: u64) -> Option<(ID3D12Resource, *mut u8, bool)> {
    if let Some((buffer, data)) = host.card_mapped_buffer(Pool::Bind, size) {
        crate::made::at("card-mapped buffer", size);
        SCRATCH_ON_CARD[0].fetch_add(1, Ordering::Relaxed);
        SCRATCH_ON_CARD[1].fetch_add(size, Ordering::Relaxed);
        return Some((buffer, data, true));
    }
    host.upload_buffer(Pool::Bind, size).map(|(buffer, data)| (buffer, data, false))
}

/// Things of some sizes that nothing holds now, kept for whoever next asks
/// for one of the same size.
pub(super) struct Spare<T> {
    pub(super) kept: Vec<(T, u64)>,
    pub(super) bytes: u64,
}

impl<T> Spare<T> {
    pub(super) const fn new() -> Self {
        Spare { kept: Vec::new(), bytes: 0 }
    }

    /// A kept thing of `size` bytes, the one given last.
    pub(super) fn take(&mut self, size: u64) -> Option<T> {
        let at = self.kept.iter().rposition(|(_, s)| *s == size)?;
        self.bytes -= size;
        Some(self.kept.remove(at).0)
    }

    /// Keeps `thing` (`size` bytes) unless that takes the kept bytes past
    /// `most`: then it comes back.
    pub(super) fn give(&mut self, thing: T, size: u64, most: u64) -> Option<T> {
        if self.bytes + size > most {
            return Some(thing);
        }
        self.bytes += size;
        self.kept.push((thing, size));
        None
    }
}

/// Scratch chunks no list holds.
pub(super) static SPARE: Mutex<Spare<Chunk>> = Mutex::new(Spare::new());

/// A scratch chunk of `size` bytes: one kept ([`SPARE`]) or a new one.
pub(super) fn take_chunk(host: &Host, size: u64) -> Option<Chunk> {
    if let Some(chunk) = SPARE.lock().unwrap_or_else(|e| e.into_inner()).take(size)
    {
        ALIVE[3].fetch_sub(1, Ordering::Relaxed);
        ALIVE[4].fetch_sub(size, Ordering::Relaxed);
        ALIVE[5].fetch_add(1, Ordering::Relaxed);
        return Some(chunk);
    }
    let (buffer, data, card) = scratch_buffer(host, size)?;
    name(&buffer, || "list scratch".into());
    // SAFETY: a live buffer.
    let gpu = unsafe { buffer.GetGPUVirtualAddress() };
    ALIVE[1].fetch_add(1, Ordering::Relaxed);
    ALIVE[2].fetch_add(size, Ordering::Relaxed);
    Some(Chunk {
        buffer,
        data: data as usize,
        gpu,
        card,
    })
}

/// A list is done with `chunks` (it was reset after its submissions ran,
/// or dropped): kept for the next list, or freed past [`SPARE_MOST`] and
/// without the pool.
pub(super) fn give_chunks(chunks: Vec<(Chunk, u64)>) {
    if chunks.is_empty() {
        return;
    }
    let mut freed = Vec::new();
    {
        let mut spare = SPARE.lock().unwrap_or_else(|e| e.into_inner());
        for (chunk, size) in chunks {
            match spare.give(chunk, size, SPARE_MOST) {
                None => {
                    ALIVE[3].fetch_add(1, Ordering::Relaxed);
                    ALIVE[4].fetch_add(size, Ordering::Relaxed);
                }
                Some(chunk) => {
                    ALIVE[1].fetch_sub(1, Ordering::Relaxed);
                    ALIVE[2].fetch_sub(size, Ordering::Relaxed);
                    freed.push(chunk);
                }
            }
        }
    }
    // Freed outside the lock.
    drop(freed);
}
