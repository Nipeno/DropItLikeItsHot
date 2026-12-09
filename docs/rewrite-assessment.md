# larp-dilih rewrite assessment

Assessment only: no subsystem was changed. Every number is from the captures named in section 1 or from a
command over the repository; "not measurable" says why.

## 1. Setup

| | |
|---|---|
| Commit | `6b9db2a` (Tracy build, unmodified). Diagnostics build: `6b9db2a` + the one-line build fix in `crates/larp-gpu/src/dlssfg.rs:2787` (5 generators unpacked; it did not compile with `diagnostics`) |
| Builds | `cargo build --release -p larp --features tracy`; card clock: `--features tracy,diagnostics --target-dir target/diag` |
| GPU, driver | NVIDIA GeForce RTX 4070 Ti SUPER 16 GB, driver 621.47, GPU upload heaps (ReBAR) yes (log "host GPU" line) |
| CPU | 8 cores / 16 threads (log "threads:" line) |
| Output, upscaler | 2560x1440, DLSS Quality + Ray Reconstruction (internal 1712x960, from the card zones' target sizes), Reflex on, frame generation **off** (`LARP_FRAME_GENERATION=off`), cap 60, Series X |
| Scene | a fixed save, restored before every run, standing still, aim held against the idle camera |
| Caches | shader and pipeline caches warm: 0 pipelines being made and 0 draws dropped in every window |
| Runs | interleaved T1 C1 D1 C2 D2 T2 (`runs\20261209-*`), window 120-180 s of each run |
| Tools | Tracy 0.14.1 (`tracy-capture`, `tracy-csvexport`, protocol 82 = tracy-client 0.19.0 / sys 0.30.1); `cargo xtask cpu-report`; scripts `attrib.py`, `nest.py`, `frames.py` (session scratchpad) |

T = Tracy capture 60 s; C = `LARP_CPU_SAMPLE=250` 60 s, no profiler; D = diagnostics build (card clock line).
The D build's own overhead is large (56-69 ms frames, 27-31 ms "preparing" against 5.5 ms), so D runs give the
card clock's shares and the queue report's counts only, never milliseconds of the release build. Tracy
connected costs about 1.5-2 ms a frame (T 36.2-36.8 ms vs C 34.1-34.9 ms).

## 2. Frame budget (ms per frame, T1 / T2; mean, p95)

Frame: **36.78 / 36.19** mean, p95 43.43 / 43.48, p99 47.0 / 46.2; frames over 50 ms 7.0 / 3.0 a minute.
C runs (no profiler): 34.1 / 34.9 ms (29.3 / 28.6 fps).

| Where | Thread | T1 mean | T1 p95 | T2 mean | T2 p95 | Candidate |
|---|---|---|---|---|---|---|
| GPU busy (union of all card zones, any queue) | card | 30.18 | 35.96 | 29.87 | 35.54 | GPU-bound check |
| GPU idle (frame - busy; copy queue untimed) | card | 6.60 | - | 6.32 | - | B/A/D bound |
| Reflex sleep before the game tick | game | 18.40 | 21.33 | 17.97 | 20.11 | context |
| **Submitting thread: the title's ExecuteCommandLists (all)** | submit | 7.90 | 9.94 | 8.01 | 9.79 | B (contains A) |
| - copy sends (`copy_send`, `object_send`) | submit | 4.88 | 6.28 | 4.84 | 6.25 | **A** |
| -- of which driver calls in `copy_send` (Close + ExecuteCommandLists on the copy queue) | submit | 3.95 | - | - | - | A |
| - card_before + pieces | submit | 0.46 | 0.67 | 0.49 | 0.73 | A |
| - host-copy refresh (steps, mirrors, snapshots) | submit | 0.35 | 0.45 | 0.37 | 0.45 | A |
| - write-watch + guards + fault handler | submit/any | 0.03 | 0.04 | 0.03 | 0.03 | A |
| - submission stages excl. sends | submit | 2.06 | 3.12 | 2.10 | 2.97 | B |
| Blocking card waits for copies / read-backs | any | **0.00** | 0.00 | **0.00** | 0.00 | A |
| Fault handler ("guard fault") | any | 0.00 | 0.00 | 0.00 | 0.00 | A |
| Copy-back, relay hand-back | relay | 0.31 | 0.49 | 0.26 | 0.35 | A |
| Relay: land flights + lists reset | relay, land | 4.59 | 9.37 | 3.96 | 5.53 | B |
| List pool: reset/close | recording | 4.47 | 5.12 | 4.26 | 4.59 | B |
| CardWait (the relay waiting for flights, host.rs:5977) | relay | 33.51 | 38.87 | 33.25 | 38.63 | C (background) |
| Submission lock, guards/journal locks, LineWait, PipelineWait | any | <=0.01 | 0.00 | <=0.01 | 0.00 | C |
| release_held (path into a held submission, not extra) | submit | 4.65 | 6.09 | 4.65 | 6.22 | D (inside B) |
| Card's own work: uploads into texture objects / copies back | card | 0.84 / 0.06 | - | 0.86 / 0.06 | - | A |

Zone times are merged per thread (nested zones counted once) and clipped to frames between the title's presents.
CPU samples (C1 / C2, ms a frame summed over threads, `cargo xtask cpu-report`): `larp_gpu::draw` 35.9 / 37.2,
`host` 15.2 / 15.2, `heapfeed` 13.7 / 14.4, `descriptor` 10.3 / 10.8, `larp_read_in_place_at` 4.4 / 4.7 (58 %
from `heapfeed::Feed::queue`), `shadow` 3.3 / 3.5, `list` 2.3 / 2.3; spinning in contended locks 7.5 / 7.9, of it
`heapfeed::written` 7.5 / 7.8 (`--who lock_contended`). The title's own code: 152.7 / 161.4.

GPU top 10 (T1, ms a frame; draws are grouped by their targets, which is how card zones are named; draw
pipeline hashes are not in the capture, `LARP_CARD_TIMES` names them): draws 1712x960 6 targets+depth 5.60;
draws 1712x960 1 target 3.00; compute `6d7fe7745ab9c6d8` 1.06; layer: ray-tracing structure builds 0.91; layer:
uploads into texture objects 0.84; draws 2560x1440 1 target 0.80; draws 1712x960 1 target+depth 0.76; 2
targets+depth 0.75; 3 targets+depth 0.63; compute `f8425d3c03df62a0` 0.63. T2 has the same set within 0.1 ms.

**Reading.** The card is busy 82 % of the frame, and the game thread sleeps 18 ms in Reflex, so the frame is
mostly GPU-bound. The ceiling for every CPU-side fix together is the GPU's idle time, **6.6 / 6.3 ms a frame**
(frame >= 30.2 ms), unless GPU work itself shrinks. In the D runs 55-100 % of the card's idle time fell "while
the submitting thread was working" (D1 idle = behind 22-32 ms; D2 behind 11-16 of 18-27 ms), which points at the
submitting thread as what starves the card. That is a share from the diagnostics build, not a release number.

## 3. Candidates

### A. Memory coherence: REDESIGN of the fed heap and copy sends only; the rest KEEP

- **Evidence.** The paths the prior review suspected cost almost nothing here: no blocking card wait fired (0
  events of "wait: the card (card copies fetched)", "(a level read back)", "a submission waited for at once"),
  fault handler 0.00, write-watch 0.03, host-copy refresh 0.35 ms a frame. The cost is in the **fed graphics
  heap** (`heapfeed.rs`, not on the original A list), which works like this:
  - Every announced range is copied into upload memory on the title's thread, under one global lock
    (`heapfeed.rs:491`, `feed()`). That is 7.5-7.9 ms a frame of spinning (C runs) and 13.7-14.4 ms of heapfeed
    CPU.
  - Ahead of every submission, the queued copies go to the copy queue from the submitting thread: `copy_send`
    4.46 ms a frame, 3.95 of it in `Close` + `ExecuteCommandLists` (`host.rs:6843-6852`, `6879-6883`).
  - Every submission then waits on the card for all copy work so far (`behind_copies`, `host.rs:9630`). The queue
    report (D runs, workload counts) shows about 6,500 fed-heap copies (~30 MB), 64 buffer-object copies
    (~17.7 MB) and 10 taken-buffer copies (~9 MB) a frame, on 7.5 copy lists. About 7.4 submissions a frame are
    put behind the copy queue, nearly all of them before it caught up.
- **Not measurable from these captures:** the copy queue's card time. Its lists take no timestamps
  (`cardzones.rs` header, NVIDIA stopped at the third frame with them).
- **Upper bound.** Submitting-thread A work is 5.72 ms (sends 4.88 + card_before 0.46 + refresh 0.35 + detect
  0.03). At zero it bounds the frame at **>= 31.1 ms (T1)**, and never below 30.2 ms (GPU busy). The heapfeed lock
  spin runs on the title's job threads and is bounded by the same 6.6 ms of GPU idle. CHANGELOG:553 is a warning
  here: halving the CPU of these copies (`LARP_COPY_SCATTER=2`, 3 -> 1.5 ms) gave no faster frames, because the
  card waited about 1 ms longer. The card-side wait behind the copy queue has to go too.
- **Effort / risk.** L. What breaks if ordering is wrong: stale descriptors or constants (flicker, wrong
  materials, device removal). Behaviour that must carry over:
  - the card's own ranges (frame heaps 4 and 5, `heapfeed::cards_own`, `heapfeed.rs:586`)
  - the `LARP_HEAP_CHECK` comparison
  - the readback sequence-lock fix (CHANGELOG:252)
  - the byte-precise merge at title+0x4e9b54a (`shadow.rs:2246`)
  - the null-page window at 0x10000 (`shadow.rs:4737`)
  - `LARP_WATER_CLEAR` (CHANGELOG:133)
  - cards without GPU upload heaps (Pascal, README:1018-1023): they keep the copy path
- **Dependencies.** None hard. It is easier after B's extraction of the send path from `host.rs`.

### B. Submission engine (host.rs): REFACTOR

- **Evidence.**
  - Performance: excluding A's sends, the submission stages cost 2.06 / 2.10 ms a frame (p95 3.1), present
    0.46 ms, the submission lock <= 0.01 ms, and LineWait 0.008 ms. The relay's landing (4.0-4.6 ms) and the list
    pool (4.3-4.5 ms) run off the submitting thread.
  - Maintainability (Phase 1):
    - 14,044 lines and 412 functions in one file
    - flight state kept in global statics (`LINE` L4702, `QUEUE_ORDER` L4055, `CARD_WORK` L3265)
    - 160 `cfg(diagnostics)` blocks inside the sync code
    - three different card-wait paths (L9723, L12302, and INFINITE waits at L8032/L8188 that skip the
      removed-device check)
    - a `queue.rs` <-> `host.rs` cycle
    - 623 `crate::host::` references from 88 files
- **Upper bound.** 2.1 ms of submitting-thread stages -> frame >= 34.7 ms (T1).
- **Effort / risk.** M, in steps; each seam moves unchanged:
  1. card clock (L1296-1599)
  2. COM lifetime / reaper (L760-1295)
  3. device creation (L1863-2212)
  4. scratch allocator (L2916-3207)
  5. presenter / window (L12625-13995)
  6. last and riskiest: flights + relay (L4035-6141) as a module that owns `Line`

  Risk: hangs and ordering bugs. Behaviour to carry over:
  - `LARP_CARD_WAIT` and `LARP_FEED_ON_STALL` (CHANGELOG:439-440)
  - the RTX 3090 removal diagnostics (ISSUES.md:27-31)
  - `LARP_COPY_SCATTER` (CHANGELOG:553)
- **Dependencies.** None. Step 6 should come after A's flag exists, so A/B runs can check it.

### C. Global state and locking: KEEP the model; targeted REFACTOR only

- **Evidence.**
  - The named locks the review suspected show <= 0.01 ms a frame of waiting: the submission lock, guards,
    journal, LineWait, PipelineWait.
  - The 33.5 ms a frame of CardWait is the relay thread waiting for flights (`host.rs:5977`), a background
    waiter by design. "A submission waited for at once" (`host.rs:8619`) never ran.
  - The only measured contention is `heapfeed::written` (7.5-7.9 ms spinning), which belongs to A.
  - Counts (Phase 1): 935 module-level statics (572 atomics, 240 Mutex, 15 RwLock), 1,345 `unsafe` blocks (about
    47 without a SAFETY comment), and 913 sites that ignore lock poisoning. Only 2 of the 255 lock statics have a
    stall state.
- **Not measurable:** blocked waits on `CARD_WORK` (`host.rs:8568`) and `descriptor::VIEWS` (`descriptor.rs:514`).
  They have no zone, and the sampler only counts running threads (`cpusample.rs:22-25`). In the samples they spin
  0.00-0.01 ms.
- **Upper bound.** Outside A, <= 0.01 ms a frame measured.
- **Effort / risk.** Replacing the globals with owned context structs is XL with no measured gain: not now.
  Cheap and useful (S): a stall state or zone for `Host.submitted`, `CARD_WORK` and `VIEWS`, so a hang like the
  4.5-minute one can be told apart from CardWait.
- **Dependencies.** None.

### D. Queue mapping: KEEP

- **Evidence.**
  - The title submits **nothing** on its compute queues in this scene: "compute 0.0 prepared, 0.0 sent" in every
    queue report of D1 and D2, with graphics at 4-10 submissions a frame.
  - The card clock's "both queues busy" and "held on the other queue" are 0.0 ms in every sample.
  - `release_held` (4.65 ms) is only the path through which held graphics work is submitted. It is not extra time
    (`nest.py`: its only child is `execute_late: join the line`).
  - The mapping flaws found in Phase 1 are real but unused here:
    - 4 compute queues serialized on one DIRECT host queue (`queues.rs:82,87`)
    - title compute and larp's graphics-queue sends wait on each other both ways (`host.rs:8826,8987`)
- **Upper bound.** 0 ms in this scene.
- **Effort / risk.** No change. Revisit only if another scene shows compute submissions (`larp_gpu::queues` line).
- **Dependencies.** None.

### E. Configuration: REFACTOR (S-M)

- **Evidence.** 379 `LARP_*` tokens, read through about 340 direct `env::var` calls with four parsing styles that
  disagree.
  - 7 dead, 6 dev-only, 20 duplicate.
  - 151 of the 360 variables read are documented nowhere.
  - Real bugs: `LARP_D3D12_DEBUG=0` turns the shader crate's debug on (`shader/emit/host.rs:72`);
    `LARP_CAPTURE_FRAMES` is a count at `capture.rs:33` and a list at `:79`; `LARP_UPSCALER=0` still hooks the
    upscaler (`dlss.rs:62`); MOUSE_SENS and HDR_* ranges differ between readers.
- **Upper bound.** 0 ms.
- **Effort / risk.** S for the four bug fixes and removing the dead names. M for one registry: name, default,
  parser, doc line.
- **Dependencies.** None.

### "Probably fine" group

- **larp-shader, larp-formats, larp-hle: KEEP.**
  - None of them depends on the coherence code.
  - Their bugs are in the cache and warm-up (CHANGELOG:221, 223).
  - larp-hle carries 611 statics and 745 unsafe blocks (maintainability only).
- **draw / list / descriptor recording: REFACTOR of the hot functions; not fine as claimed.**
  - It is the largest share of larp's own CPU: draw 36-37 and descriptor 10-11 ms a frame, summed over 9 recording
    threads.
  - The hottest functions: `draw::State::stage_lists` 6.9-7.1 ms, `bind` 5.4-5.7 ms, `list_entry` 2.0-2.1 ms.
  - Each draw refreshes its vertex and index buffer copies (`draw.rs:2939,2964`).
  - 13 tests for 19k lines.
  - Its time is spread over parallel threads while the card is 82 % busy, so its effect on the frame is not
    measurable from these captures. It is bounded by the 6.6 ms of GPU idle.

## 4. Whole-project verdict: no full rewrite

A rewrite is not justified.
- The frame is GPU-bound: the card is busy 30.2 of 36.8 ms, and the game thread sleeps 18 ms a frame in Reflex.
  Everything a rewrite of the layer's CPU side could win is bounded by 6.6 ms a frame (to >= 30.2 ms, about 33
  fps). A further gain would need cheaper GPU work, which is translation quality, not architecture.
- Of the five candidates, D measures 0 ms, C <= 0.01 ms outside A, and E 0 ms. B's own stages are 2.1 ms.
- The measured cost sits in one subsystem: the fed heap's copy path, 5.7 ms on the submitting thread plus 7.5-7.9
  ms of lock spinning on title threads. It can be redesigned behind a flag while the rest stays.
- A rewrite would also have to carry over every game-specific fix listed above, and the 8-commit squashed
  history leaves nothing to regression-bisect with.

## 5. Design sketch: direct-fed heap (candidate A)

**The allocation-class hypothesis against what the title does.** The classes exist already:
- Mirrored / Taken / Uploaded (`shadow.rs:3417`, `wcheap.rs:33-46`, `bufobj.rs:1-40`), classified from the bind
  and memory flags the hooks capture (`wcheap::creating` `wcheap.rs:173`, `apps/larp/src/hooks.rs:1345-1511`).
- Pieces give streamed buffers card memory directly (`pieces.rs:14-20`, hooks in `apps/larp/src/pieces.rs`).
- Readbacks are read a frame late (`readbacks.rs:12-18`).

The measurement shows where the hypothesis bites:
- The truly shared (Mirrored) path costs 0.35 ms.
- The **CPU-write/GPU-read traffic still goes through copies**: the fed heap ~30 MB, buffer objects ~17.7 MB and
  taken buffers ~9 MB a frame, on the copy queue.

So the hypothesis holds for that class, and the fed heap is the biggest member. The title states each range final
(`apps/larp/src/heap_events.rs:184` `written_back`, `:1215` `drawpacket_built`), which gives the exact moment a
direct write is allowed.

**New model.**
- The fed heap's card buffer lives in a `D3D12_HEAP_TYPE_GPU_UPLOAD` heap: CPU-visible card memory, already used
  by `host.rs:13504` and `copyslab.rs:420`.
- `written` copies the announced bytes straight into the mapped card buffer instead of into upload memory plus a
  queued copy.
- What makes that safe is ordering, and **which stripes a flight reads cannot be known**: the heap is bindless,
  so any list may read any part of it. (An earlier draft of this sketch tracked "stripes a flight reads"; that
  does not work.) So safety has to come from the title's own protocol, as on the console, where the CPU writes
  this memory directly. The title rewrites a record only after its fence says the GPU work that read the old
  record is done. Today's queued copies hide any break in that protocol: bytes land just before the submission
  that needs them, not earlier.
- The protocol therefore has to be measured before it is relied on (step 2). Per 64 KiB stripe (the stripes of
  `LARP_HEAPFEED_SHARDS`), keep the newest submission whose queued copy wrote it. Count the announcements that
  arrive while that submission is still in the air. A direct write there could change bytes the GPU is still
  reading for that submission.

```rust
// heapfeed (measurement first, then the switch): per stripe, the newest submission number whose copies wrote it.
static STRIPE_SENT: [AtomicU64; STRIPES];
// written(): count (and with LARP_HEAP_DIRECT, fall back to Feed::queue) when STRIPE_SENT[s] > landed().
fn write_direct(dst: &MappedFedHeap, range: Range<usize>, src: *const u8);
// host: copy_send() and behind_copies() skip the fed heap's class when its queue for this submission is empty.
```

**Migration steps** (the game runs after each one):
1. No code change: run interleaved A/B pairs of `LARP_HEAPFEED_SHARDS=8` and `LARP_COPY_SCATTER=2` against the
   default. That measures how much of the lock spin and send CPU the existing options already remove.
2. Count only (diagnostics): per frame, the announced ranges whose stripe was last written by a submission still
   in the air. If that is near 0, the title's fence protocol holds and direct writes are as safe as on the
   console. If it is high, direct writes can only go to stripes that have landed; the payoff is then that share,
   and the sketch is re-weighed.
3. Behind `LARP_HEAP_DIRECT=1`, off by default: GPU-upload-heap fed buffer, direct writes for idle stripes, the
   queued copy for the rest. `LARP_HEAP_CHECK=1` compares the card buffer against title memory.
4. When a submission has no fed-heap copies, it no longer waits for the copy queue (`behind_copies` per class).
5. The same treatment for buffer objects (staging copy -> GPU upload heap), behind its own flag.
6. Default on after A/B runs; cards without GPU upload heaps keep the copy path.

**What proves it worked** (the CHANGELOG method: interleaved pairs, fps and long frames a minute, the same save
and window):
- `copy_send` ms a frame on the submitting thread, from 4.5 toward 0
- `heapfeed::written` lock spin, from 7.5 toward 0
- the copy-queue line: fed-heap copies a frame, from ~6,500 toward 0; "submissions put behind it" toward 0
- GPU idle (frame - GPU busy), from 6.6 down
- frame mean and p95, and frames over 50 ms a minute
- `LARP_HEAP_CHECK=1` reporting no difference over a full run
- If GPU idle does not fall while the CPU numbers do, the copy queue was not the starver (as with
  `LARP_COPY_SCATTER`), and the remaining bound is B's 2.1 ms.

## 6. Order of work

Status (branch `assessment-followup`, not committed):
- **1 done:**
  - `LARP_D3D12_DEBUG=0` in the shader crate: fix written, then **taken back out**. `emit/host.rs` is one of the
    sources hashed into the shader cache key (`larp-shader/src/lib.rs:64`, `shader_cache.rs:61`), so the edit
    made every player's cache translate again. Redo it together with the next change that has to move the key
    anyway.
  - `LARP_UPSCALER=0` unhooks like `off` (`dlss.rs`, with a test).
  - The on-demand capture run length has its own name, `LARP_CAPTURE_RUN`. `LARP_CAPTURE_FRAMES` is only the
    list now (`capture.rs`).
  - Stale comments about three upstream switches are marked as not read in this port.
  - MOUSE_SENS and HDR_* are left as they are. The readers clamp, and tightening them would change players' set
    sensitivities.
  - The other "dead" names are already described as not ported.
- **2 measured** (`run-ab.ps1`; 2026-12-09; same scene, window 120–180 s; order base, shards, scatter,
  scatter, shards, base):

  | arm | frame mean (2 runs) | p95 | over 50 ms a minute | GPU busy | GPU idle | title's ExecuteCommandLists | copy sends |
  |---|---|---|---|---|---|---|---|
  | base | 35.39 / 35.77 | 42.23 / 42.21 | 1 / 2 | 29.04 / 29.47 | 6.35 / 6.30 | 7.78 / 7.63 | 4.78 / 4.73 |
  | `LARP_HEAPFEED_SHARDS=8` | 35.67 / 36.07 | 41.46 / 41.88 | 5 / 2 | 28.61 / 29.44 | 7.06 / 6.63 | 7.92 / 7.55 | 4.92 / 4.64 |
  | `LARP_COPY_SCATTER=2` | 36.98 / 37.60 | 44.12 / 45.18 | 4 / 12 | 31.57 / 32.11 | 5.42 / 5.49 | 5.01 / 4.95 | 0.74 / 0.71 |

  - Shards: no change beyond run-to-run spread (0.4 ms between the two base runs).
  - Scatter: the submitting thread is 2.7 ms faster, but the GPU is 2.6 ms busier and the frame is 1.7 ms
    slower, as CHANGELOG.md:553 found.
  - **The frame is bound by the GPU, not by the submitting thread.** Reflex sleeps 17.5–20.2 ms a frame, and
    CPU time taken off the submit path does not show in the frame time. The cap was 60 throughout (`run.txt`,
    and the menus read a flat 60.0 fps).
- **4, step 2 measured** (`heapfeed/air.rs`, diagnostics only; D run, 58 meter lines in 120–180 s):
  - 8,270 announcements a frame (30.2 MB).
  - 99.3 % are made while some submission is in the air, so "is anything in flight" cannot gate a direct write.
  - Only **0.36 %** (0.10 % of bytes; 30 a frame, peaks of 172) touch a stripe whose newest copy belongs to a
    submission not yet finished.
  - So the title's own fence protocol holds for nearly everything: direct writes with a queued-copy fallback
    for that 0.4 % are feasible.
  - The heap path's CPU costs (copy sends 4.7 ms, the feed lock) are not on the critical path: the frame is
    GPU-bound. Its GPU cost is the copy-queue wait, measured below.
- **GPU by pipeline** (`run-gpu.ps1`, `LARP_CARD_TIMES=1`; two runs, 120–180 s, frame-weighted; full table
  from `cardtimes.py` in the session's scratchpad):

  | ms a frame (run 1 / run 2) | what |
  |---|---|
  | 6.22 / 6.18 | **graphics queue idle between lists** (matches Tracy's 6.3 ms idle), of which: |
  | 3.76 / 3.66 | a submission sent and not begun, **behind a wait for the copy queue** |
  | 0.75 / 0.74 | a submission not yet sent (the layer preparing it) |
  | 0.23 / 0.24 | sent and not begun, no wait put on the queue |
  | 1.47 / 1.50 | the timestamps' own read-backs (cost of this measurement; not there without `LARP_CARD_TIMES`) |
  | 2.97 / 2.96 | **one full-screen draw**: vertex `e732a8b4bea4c0dd` + pixel `456f02b52910aabc` (the "1712×960, 1 target" zone) |
  | 1.03 / 1.04 | compute `6d7fe7745ab9c6d8` (already has a replacement in `shader-replace`) |
  | 0.86 / 0.84 | layer: ray-tracing structure builds |
  | 0.88 / 0.86 | layer: uploads into texture objects |
  | 0.72 / 0.72 | vertex `7affbd5bbaa830f3` + pixel `6318f669e4f17d65` |
  | 0.54 / 0.54 | mesh `fd08d25a8c755b78` + pixel `11f05e25425baf60` |
  | 0.52, 0.48, 0.45, 0.36, 0.34 | compute `31d703207b51549a`, `2dc364df5d3278b8`, `f8425d3c03df62a0`, `34fb51b8a0312e82`, `65de113e23fa4fdd` |

  - The "6 targets and depth" zone (5.1 ms) is the G-buffer: many mesh pipelines, none over 0.3 ms.
  - **Correction to the line above:** the copy-queue wait is 3.7 ms of GPU idle a frame, not ~1 ms. Scatter
    removed that wait but put the copies on the graphics queue (+2.6 ms busy). Direct writes remove both the
    copies and the wait. So candidate A is back as the largest single lever on this machine, bounded by
    3.7 ms (~10 % of the frame). The 0.36 % of announcements in busy stripes keep a small copy, and a wait
    only for the submissions that need it.
  - That bound needs the whole copy queue gone, not only the heap. Per frame the queue carries about 30 MB of
    fed-heap ranges (~6,500 copies), 17.7 MB of buffer objects (64) and 9 MB of taken buffers (10; section 2's D
    runs). Taking the heap off alone leaves a shorter wait whose size is not measured; step 5 of section 5
    (buffer objects) is what closes the rest.
  - **Follow-up on the 3.0 ms item** (`LARP_CARD_SPLIT`, `LARP_SKIP_PIPELINES`; 2026-12-09):
    - The draw is one indirect call a frame (one record, a rectangle through the geometry stage), the last
      thing in its list.
    - Split marks put ~0 ms before and inside the call and all ~3.0 ms after it, up to the close.
    - With the draw skipped, the graphics queue's total is unchanged (29.97 vs 29.36 ms), and the 2.96 ms move to
      compute `03c01507703d7449`, which runs earlier in the same list.
    - So the cost is that dispatch's: the card's timestamps did not wait for it, and its time showed in the next
      stretch that did.
    - **Caveat for every card-times table:** a stretch can carry an earlier program's time when the timestamp
      after that program does not wait for it.
  - Second lever, as first read (superseded above): the 3.0 ms full-screen pixel program, a single draw. Its translation is compared with the
    console original next (`run-save.ps1`, `LARP_SHADER_SAVE`, disassembled with the Windows SDK's `dxc.exe`).
- **3 done:** `stall::lock` (`stall.rs`). `CARD_WORK` (9 sites) and `descriptor::VIEWS` (7 sites) take their lock
  with one `try_lock`. Only when it is taken do they note `CardWorkLock` / `ViewsLock`: a stall-report state and a
  Tracy zone. `Host.submitted` already had its zone ("submit: the submission lock").
- **4, step 2 counter built (diagnostics only):** `heapfeed/air.rs`. Each second, a meter line in stderr reports:
  the announcements per frame; the share made while any submission was in the air; and the share (and bytes)
  touching a stripe whose newest copy belongs to a submission not yet finished. Read it from one D run.

1. E bug fixes (S): the four conflicting readers, then remove the 7 dead names.
2. A step 1: A/B the existing `LARP_HEAPFEED_SHARDS` and `LARP_COPY_SCATTER=2` (runs only).
3. C small: stall states or zones for `Host.submitted`, `CARD_WORK` and `VIEWS`; this also makes later B/C runs
   measurable.
4. A steps 2-6 behind `LARP_HEAP_DIRECT`.
5. B refactor, seam by seam: card clock, COM lifetime, device creation, scratch allocator, presenter; flights +
   relay last.
6. draw / descriptor hot functions (`stage_lists`, `bind`), measured with `cpu-report --lines`.
7. D only if a scene shows compute submissions.

### Direct-fed heap: first session (2026-12-09, unattended)

Runs were unattended: `run-final.ps1` → `run-audit.ps1 -Auto`. A scripted A press (`LARP_INPUT_SCRIPT`, new step
time `warm+5s`) loads the save 5 s after the pipelines' hold. The scene settles 75 s, the window is 60 s, and the
game is closed. Order: base, direct, direct, base; then card times; then `LARP_HEAP_CHECK`.

| ms a frame (run 1 / run 2) | frame mean | p95 | over 50 ms a min | GPU idle | submit thread | Reflex sleep |
|---|---|---|---|---|---|---|
| base | 34.99 / 36.41 | 41.98 / 43.64 | 1 / 6 | 6.21 / 6.19 | 7.49 / 7.66 | 18.5 / 19.1 |
| `LARP_HEAP_DIRECT=1` | 36.50 / 36.82 | 38.92 / 39.35 | 2 / 1 | 7.66 / 7.87 | 4.95 / 4.74 | 5.2 / 8.3 |

- **In place:** 94 % of in-game announcements (≈7,700 a frame, 30 MB). The rest are queued because their stripe
  still had a copy pending; 7 a frame because a submission in flight saw the stripe.
- **Card times (direct):** the copy-queue wait fell from 3.6 to 2.0 ms. "A submission not yet sent" rose from 0.85
  to 4.2 ms: the card now waits for the CPU.
- **The cause:** the title's recording phases got 1–4 ms slower each. The first version wrote the bytes into card
  memory (over the bus) inside the feed's one lock, so the recording threads queued behind each other.
- **Fix (built, second session running):** decide and mark under the lock, write after letting it go
  (`Feed::put_direct`, `written`).
- **The unmarked 3 ms:** with the title-work marks (`list.rs`, `LARP_CARD_TIMES`) it is "title: barriers
  (enhanced)", 3.1 ms. That is the time after the title's own barriers, the one that ends that list among them.
  It is the title's synchronisation, not the layer's.
- **`LARP_HEAP_CHECK` with direct:** it compares title memory against what was announced, and both paths fill its
  model the same way. So its ~28.7 KB a flip measures unannounced title writes, not the correctness of direct
  writes. Checking the card buffer itself is not done yet. Nobody watched the screen in these runs.

### Direct-fed heap: second session, bytes written outside the lock (2026-12-09, unattended)

| ms a frame (run 1 / run 2) | frame mean | p95 | over 50 ms a min | GPU idle | submit thread | Reflex sleep |
|---|---|---|---|---|---|---|
| base | 36.14 / 36.03 | 42.70 / 42.77 | 5 / 1 | 7.26 / 6.08 | 8.36 / 7.67 | 16.2 / 19.1 |
| `LARP_HEAP_DIRECT=1` | **34.73 / 35.34** | **40.00 / 40.89** | **0 / 1** | 5.88 / 6.34 | 4.89 / 4.99 | 12.5 / 12.7 |

- **Result:** direct is 1.05 ms faster on average (36.09 → 35.04, about 3 %), and both direct runs beat both
  base runs. p95 is 2.3 ms better, with fewer frames over 50 ms. The submitting thread is 3 ms lighter. Reflex
  sleeps again, so the CPU is no longer the limit.
- **Card times (direct):** the copy-queue wait is 1.39 ms (3.6 ms with today's feed). It is what still goes over
  the copy queue: buffer objects, taken buffers, and the ~6 % of heap ranges queued behind a pending copy.
  "Not yet sent, before the title's call" is 2.37 ms.
- **Not verified yet, before this becomes the default:**
  1. The card buffer's bytes against the model. `LARP_HEAP_CHECK` does not test this path; see the first
     session.
  2. One look at the picture with direct on. Nobody watched these runs.
- **Next levers:**
  - Ranges queued because a copy into their stripe is pending (~450 a frame) could be written in place once that
    copy has been sent, instead of waiting for its submission to finish.
  - Then buffer objects off the copy queue (section 5, step 5): the remaining 1.4 ms.

### Direct-fed heap: correctness (2026-12-09, unattended)

- **The check:** `LARP_HEAP_CHECK=1` with `LARP_HEAP_DIRECT=1` now also compares the card buffer itself, read
  through the CPU's mapping, against the model of what the feed put there. It samples 32 stripes (2 MiB) per flip,
  rotating through the heap, under the feed's lock (`heapfeed::card_check`).
- **One run:** 1,472 stripes compared (92 MiB of the 174 MiB heap). **0 bytes differ**; none were passed over for a
  pending copy, and none differ in the card's own ranges.
- **What remains before direct becomes the default:** one look at the picture.

### Buffer objects written in place, `LARP_OBJECT_DIRECT` (2026-12-09, unattended)

An object's copy goes in GPU_UPLOAD memory (`Shadow::uploaded_copy`). At a write lock's close its bytes are written
in place (`shadow::object_direct`), by the same marks rule as the heap. The decision is made under `OWNED_SENDS`;
the copy happens under the object's own lock. 99–100 % of closes are written in place, ~60 objects (~14 MB) a frame.

| ms a frame (run 1 / run 2) | frame mean | p95 | submit thread | Reflex sleep |
|---|---|---|---|---|
| heap direct | 34.80 / 34.70 | 41.10 / 40.85 | 4.69 / 4.65 | 16.2 / 15.4 |
| heap + object direct | 34.91 / 35.20 | 39.04 / 37.96 | 5.63 / 6.20 | 6.9 / 0.0 |

- The copy-queue wait falls again, 1.4 → 1.0 ms, and p95 is ~2.5 ms lower.
- But the writes land on the submitting thread (+1–1.5 ms), the CPU becomes the limit (Reflex stops sleeping),
  and the mean is unchanged.
- **Verdict:** opt-in, off by default. Worth revisiting with the writes moved off the submitting thread.

**`LARP_HEAP_DIRECT` is now on by default** (`LARP_HEAP_DIRECT=0` for the copy queue):
- two A/Bs (36.09 → 35.04 ms, p95 42.7 → 40.4 ms);
- the card check clean;
- the picture checked by eye by the owner.

Note for later A/Bs: today's feed is now `LARP_HEAP_DIRECT=0`, not "no switches".

### Recording-thread CPU and lows (2026-12-09, unattended, old build vs new build)

The old build is the branch head plus `LARP_CPU_SAMPLE_START` (worktree build). The new build adds the
recording-thread changes of commit 720ba58. Order: C old, C new, T new, T old, C new, C old, T old, T new.
The sampler is started by a file at the window's start. The scene is the save's spawn spot (nobody walks), which is
CPU-heavier than the audit's.

| | recording threads (9) | of it layer / driver | game job threads | frames in 60 s |
|---|---|---|---|---|
| old C1 / C2 | 144.9 / 140.6 | 68.8 / 25.4, 67.5 / 23.1 | 213.7 / 206.4 | 1,679 / 1,703 |
| new C1 / C2 | 131.1 / 128.9 | 63.2 / 20.8, 61.7 / 21.0 | 187.2 / 183.3 | 1,745 / 1,760 |

| ms a frame | mean | slowest 1 % (avg) | 0.1 % | over 50 ms | Reflex sleep |
|---|---|---|---|---|---|
| old T1 / T2 | 37.02 / 36.74 | 48.5 / 47.1 | 72.2 / 57.8 | 2 / 3 | 0.0 / 0.0 |
| new T1 / T2 | 34.99 / 34.87 | 46.4 / 46.8 | 48.6 / 61.0 | 0 / 3 | 15.8 / 14.5 |

- **CPU:** recording threads −9 % (layer −5.7 ms, driver −3.4 ms, game −4 ms), and the game's job threads −12 %
  (Windows calls 35 → 23 ms). Frames −1.95 ms (−5 %). The old build was CPU-bound here (no Reflex sleep); the
  new one is not.
- **The slow resets were mostly not the frees:** the reset zones show "an allocator, the list opened" at 2.21 ms a
  frame, against 0.66 ms for the deferred containers, of which handing them to the reaper is 0.50. The game resets
  ~200 lists a frame, each a driver `Reset` plus the allocator pool; the 2–24 ms tail is the pool's allocator
  resets or creations.
  - **Next:** zones inside `allocators::open_with`. Then allocators reset off the frame (the pool's `let_go`),
    and fewer host-list resets per title list.

### Correction: the driver's shader compiling spoiled the old-vs-new build comparisons (2026-12-09)

- **What happened:** the recording-thread session above, and the allocator session after it, each ran the "old"
  build from `bin-old\`, where a freshly built exe had just been put. In every slow run, the sampler shows 55–119 ms
  a frame of CPU on NVIDIA driver / D3D background threads (`nvwgf2umx.dll`, "D3D Background Thread"): the driver
  compiling shaders for an exe whose cache is cold. Every fast run shows ~0.4 ms.
- **The control:** the same exe in both folders, alternated. `bin-old` read 144.1 then 133.2 (driver threads
  113.7 then 2.3), and `bin` read 129.1 / 132.2.
- **What does not hold:** the "−9 % recording threads, −2 ms a frame" result of commit 720ba58, and the allocator
  session's old-vs-new frame times.
- **What still holds:**
  - The heap-direct and object-direct A/Bs: one exe, switches only.
  - The allocator zone findings, measured within the new runs.
- **Method from here:**
  - Every build runs from its own folder and gets one unmeasured warm-up run first.
  - A measured run counts only if its driver/D3D background threads stay under 5 ms a frame.
  - Re-measured with three builds: A (before the recording-thread work), B (the work), C (B + the allocator worker).

### Recording-thread work and the allocator worker, measured clean (2026-12-09/10)

The three builds were all run from `bin\`, each build's exe copied in before its run. Every run's driver/D3D
background threads stayed under 1 ms a frame. Builds: A (a42423a + sampler trigger), B (720ba58 + trigger),
C (B + 47520e4). Order: sampler runs A B C C B A, then Tracy runs B C A A C B.

| build | recording threads (C runs) | frames in 60 s | frame mean (T runs) | slowest 1 % | 0.1 % | over 50 ms | Reflex |
|---|---|---|---|---|---|---|---|
| A | 138.5 / 128.1 | 1,720 / 1,789 | 34.35 / 34.33 | 46.1 / 46.4 | 52.5 / 57.9 | 1 / 2 | 16 |
| B | 130.9 / 135.1 | 1,759 / 1,749 | 34.46 / 34.75 | 45.6 / 44.6 | 55.7 / 47.5 | 2 / 0 | 16 |
| C | 131.2 / 134.0 | 1,749 / 1,751 | 33.88 / 34.45 | 46.3 / 47.9 | 62.7 / 72.8 | 2 / 2 | 16 |

- **No measurable effect.** The build-to-build differences are inside the run-to-run spread (recording threads
  128–138 ms within one build).
- **The scene is GPU-bound once the driver's cache is warm.** Reflex sleeps ~16 ms a frame in every build. The
  "CPU-bound, Reflex 0" reading of the spoiled sessions was the driver compiling.
- **What is left of the list-reset cost** is the driver's list `Reset`, 2.2 ms a frame over ~200 lists. The worst
  "allocator opened" stall is ≤ 2.5 ms in B and C; A has no such zone to compare against.

**Decision (2026-12-10):** the changes with no measured benefit and some risk are taken out:
- the refresh tag cache;
- the lone null memo;
- `LARP_RESET_REAP`;
- `LARP_ALLOCATOR_WORKER` (reverted, 90ad18b);
- bind-fast on by default.

Kept: the `halves` / `tonemap` per-draw counters out of release builds, the list-reset zones, and
`LARP_CPU_SAMPLE_START`.

## Appendix: LARP_* variable inventory

Generated by the Phase 1 audit (static, read-only). Columns: status, first read site, number of read sites,
test-only sites, other mentions, default from code, type, documented in README / CHANGELOG / ISSUES, also
referenced by the launcher, package or scripts. Defaults were taken by heuristic; the conflicting rows were
checked by hand.

### Totals per status

- LIVE: 334
- DUPLICATE: 20
- TEST-ONLY: 8
- DEAD: 7
- DEV-ONLY: 6
- NOT-ENV: 2
- PREFIX: 1
- PLACEHOLDER: 1
- total tokens: 379

Status legend: LIVE read in non-test code; DEV-ONLY read but stripped from env by `sense::scrub_env` unless `LARP_DEV=1` (crates/larp-core/src/sense.rs:55-98,120); DUPLICATE alias of another name, or same name read in several places with different defaults/semantics; TEST-ONLY read only under cfg(test)/tests; DEAD only in comments/log strings; NOT-ENV HLSL/compiler macro, not an env var; PREFIX/PLACEHOLDER doc fragments.

### Read mechanisms

- `std::env::var` / `var_os` called directly at ~340 sites (213 + 128 lines) - no central registry.
- `larp_core::switch::on` (crates/larp-core/src/switch.rs:14): 1/on/true/yes on; 0/off/false/no/empty off; other = on + warning.
- `perf_flags::env_bool` (crates/larp-gpu/src/perf_flags.rs:8): default ON, only `0`/`off` disable (so `false`/`no` = ON - differs from switch::on).
- Settings table `Setting { env: Some("LARP_..") }` (crates/larp-game/src/settings.rs:488-968, 42 vars) read by `env()` crates/larp-hle/src/settings.rs:181; values also from settings.ini + F10 menu.
- Local helpers: env_u64 crates/larp-gpu/src/bufahead.rs:106; env_num crates/larp-gpu/src/memwatch.rs:426; env_f32 crates/larp-gpu/src/tonemap.rs:82; env_path crates/larp-core/src/config.rs; parse_env_bool crates/larp-gpu/src/nvapi.rs:91; gain_from_env crates/larp-hle/src/modules/gameinput/haptics.rs:199; env_disabled apps/larp/src/weather.rs:1083; once! macros (crates/larp-shader/src/emit/levers.rs:56 and 6 others in larp-gpu); passrec/cpusample local var()/mb()/seconds()/number().
- Legacy `DARNER_*` fallbacks for some names (e.g. crates/larp-hle/src/modules/gameinput/mouse.rs:270 rewrites LARP_ -> DARNER_).

### Conflicting defaults / semantics (hand-verified)

- LARP_D3D12_DEBUG: crates/larp-gpu/src/host.rs:708 `switch::on` (`=0` -> off) vs crates/larp-shader/src/emit/host.rs:72 `var_os().is_some()` (`=0` -> ON).
- LARP_CAPTURE_FRAMES: crates/larp-gpu/src/capture.rs:33 parsed as a frame COUNT (default 1) vs capture.rs:79 parsed as a comma LIST of frame numbers (default empty).
- LARP_UPSCALER: settings env parser crates/larp-hle/src/settings.rs:199 treats `0` as off; crates/larp-gpu/src/dlss.rs:62 only treats `off` as off (default true) -> `LARP_UPSCALER=0` still hooks the upscaler.
- LARP_MOUSE_SENS: settings range 0.1-5.0 (crates/larp-hle/src/settings.rs:250) vs mouse.rs:276 accepts >0.05 unbounded, default 1.0, plus DARNER_ fallback.
- LARP_HDR_{HIGHLIGHTS,SHADOWS,CONTRAST,SATURATION,FLARE,VIGNETTE}: settings accepts 0-4 (crates/larp-hle/src/settings.rs:283) vs tonemap.rs:119-131 clamps 0-2 / 0-1 with its own defaults; GAME_NITS 80-500 both, default 203 only in tonemap.rs:117.
- LARP_FRAME_CAP / LARP_KEPT_MAX_MB: read by the settings table AND directly (crates/larp-gpu/src/framecap.rs:85, crates/larp-gpu/src/mips.rs:1752) with settings.ini fallback in each.

### Aliases (two+ names, one value)

- LARP_NATIVE_OUTPUT / LARP_NATIVE_SIZE / LARP_RESOLUTION: crates/larp-hle/src/settings.rs:184
- LARP_KEPT_MAX_MB / LARP_KEPT_MIPS_MB: crates/larp-gpu/src/mips.rs:1752
- LARP_SKODAR_PATH / LARP_STREAMLINE_PATH / LARP_STREAMLINE_DIR: crates/larp-gpu/src/skodar.rs:67 (cpusample/modules.rs:109 knows only LARP_STREAMLINE_DIR)
- DARNER_* legacy names: hdr.rs:28,49,171, dstorage.rs:239,518, mouse.rs:42,270, gameinput.rs:1927, theme.rs:63, playstation.rs (DARNER-only reads at :543, :2201)

### Gated variables

- LARP_DEV gates the 6 BREAKING switches (sense.rs:55): LARP_NVIDIA_SHADOW_REPLACE, LARP_AMD_GLASS_PREPASS, LARP_CVV, LARP_NO_SCREEN_GRADIENT, LARP_SHIFT_CLAMP, LARP_CLAMP_RANGE.
- LARP_D3D12_GBV only with LARP_D3D12_DEBUG (crates/larp-gpu/src/host.rs:715); LARP_HDR_TONEMAP only with LARP_HDR (tonemap.rs:155 `hdr_enabled() && asked`); LARP_CPU_SAMPLE refused beside LARP_STACKS (cpusample.rs:173); LARP_HEAPFEED_SHARDS ignored with LARP_HEAP_CHECK=1 (heapfeed/lanes.rs:44); LARP_COPY_SLABS_MEM / LARP_ONE_MAKER under LARP_COPY_SLABS (copyslab.rs).

### Largest prefix clusters

LARP_RECORD_*: 18, LARP_HDR_*: 17, LARP_NATIVE_*: 10, LARP_DSTORAGE_*: 9, LARP_RT_*: 9, LARP_XMA_*: 9, LARP_DLSS_*: 7, LARP_NO_*: 7, LARP_COPY_*: 6, LARP_MOUSE_*: 6, LARP_SHADER_*: 6, LARP_AUDIO_*: 5, LARP_BUFFER_*: 5, LARP_CARD_*: 5, LARP_FRAME_*: 5

### Full table (sorted by name)

| name | status | read at (first) | read sites | test sites | other mentions | default (from code) | type | README | CHANGELOG | ISSUES | ext | notes |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| LARP_AFTERMATH | LIVE | crates/larp-gpu/src/aftermath.rs:118 | 1 | 0 | 2 | unset (None) | string | no | no | no | no |  |
| LARP_AFTERMATH_PATH | LIVE | crates/larp-gpu/src/aftermath.rs:166 | 1 | 0 | 2 | unset (None) | path | no | no | no | no |  |
| LARP_AGILITY | LIVE | apps/larp/src/agility.rs:43 | 1 | 0 | 2 | unset (None) | bool | no | no | no | no |  |
| LARP_ALIAS_POOL_DUMP | LIVE | crates/larp-gpu/src/regions.rs:548 | 1 | 0 | 1 | off | bool | no | no | no | no |  |
| LARP_ALIAS_RESIDENCY | LIVE | crates/larp-gpu/src/poolheap.rs:491 | 1 | 0 | 1 | unset (None) | string | no | yes | no | no |  |
| LARP_ALIAS_SHARE | LIVE | crates/larp-gpu/src/cardmem.rs:450 | 1 | 0 | 1 | unset (None) | bool | no | no | no | no |  |
| LARP_AMD_GLASS_PREPASS | DEV-ONLY | crates/larp-core/src/sense.rs:64 | 2 | 2 | 2 | off / unset (None) | bool/float | yes | yes | no | no | gate: LARP_DEV=1 (else removed from env by sense::scrub_env, crates/larp-core/src/sense.rs:120) |
| LARP_ASK_WHY | LIVE | crates/larp-gpu/src/askwhy.rs:163 | 1 | 0 | 5 | off | bool | no | no | no | no |  |
| LARP_AUDIO_BUFFER_MS | LIVE | crates/larp-hle/src/modules/audio.rs:572 | 1 | 0 | 5 | off | bool | yes | no | no | no |  |
| LARP_AUDIO_DEVICE_MS | LIVE | crates/larp-hle/src/modules/audio/device.rs:51 | 1 | 0 | 8 | 0 | int | yes | yes | no | no |  |
| LARP_AUDIO_GAIN | LIVE | crates/larp-hle/src/modules/audio.rs:579 | 1 | 0 | 6 | off | bool | yes | yes | no | no |  |
| LARP_AUDIO_PRIORITY | LIVE | crates/larp-hle/src/modules/audio.rs:571 | 1 | 0 | 5 | unset (None) | string | yes | no | no | no |  |
| LARP_AUDIO_REVERB | LIVE | crates/larp-hle/src/modules/audio.rs:581 | 1 | 0 | 5 | unset (None) | string | yes | yes | no | no |  |
| LARP_BARRIER_DEDUP | LIVE | crates/larp-gpu/src/barriers.rs:1112 | 1 | 0 | 2 | off | bool | yes | yes | no | no |  |
| LARP_BARRIER_UAV | LIVE | crates/larp-shader/src/lib.rs:99 | 2 | 0 | 3 | unset (None) | float/string | no | no | no | no |  |
| LARP_BATCH_TRANSITIONS | LIVE | crates/larp-gpu/src/barriers.rs:1255 | 1 | 0 | 1 | off | bool | no | yes | no | no |  |
| LARP_BCPACK_OLD_BC7 | LIVE | crates/larp-formats/src/bcpack.rs:296 | 1 | 0 | 2 | off | bool | no | no | no | no |  |
| LARP_BCPACK_SCALAR | LIVE | crates/larp-formats/src/bcpack/avx2.rs:111 | 1 | 0 | 4 | off | bool | yes | yes | no | no |  |
| LARP_BFE_NATIVE | LIVE | crates/larp-shader/src/lib.rs:100 | 2 | 0 | 1 | unset (None) | float/string | no | no | no | no |  |
| LARP_BIND_FAST | LIVE | crates/larp-gpu/src/bindfast.rs:27 | 1 | 0 | 4 | off | bool | yes | yes | no | no |  |
| LARP_BOOK | TEST-ONLY | crates/larp-shader/src/emit/levers.rs:542 | 0 | 2 | 2 | - | - | no | no | no | no |  |
| LARP_BOOK_DIGESTS | TEST-ONLY | crates/larp-shader/src/emit/levers.rs:577 | 0 | 1 | 1 | - | - | no | no | no | no |  |
| LARP_BUFFER_AHEAD | LIVE | crates/larp-gpu/src/bufahead.rs:56 | 1 | 0 | 12 | on (=0 off) | string | no | yes | no | no |  |
| LARP_BUFFER_AHEAD_FRAME_MB | LIVE | crates/larp-gpu/src/bufahead.rs:115 | 1 | 0 | 1 | 32 | string | no | no | no | no |  |
| LARP_BUFFER_AHEAD_FRAME_N | LIVE | crates/larp-gpu/src/bufahead.rs:119 | 1 | 0 | 1 | 32 | string | no | no | no | no |  |
| LARP_BUFFER_AHEAD_IDLE_MB | LIVE | crates/larp-gpu/src/bufahead.rs:123 | 1 | 0 | 1 | 128 | string | no | no | no | no |  |
| LARP_BUFFER_AHEAD_LEAD_MS | LIVE | crates/larp-gpu/src/bufahead.rs:111 | 1 | 0 | 1 | 5 | string | no | no | no | no |  |
| LARP_BULK_CORES | LIVE | crates/larp-gpu/src/cpus.rs:306 | 1 | 0 | 10 | unset (None) | bool | yes | yes | no | no |  |
| LARP_BVH_FENCES | LIVE | crates/larp-shader/src/lib.rs:101 | 2 | 0 | 2 | unset (None) | string | no | no | no | no |  |
| LARP_BYPASS_GAME_TAA | LIVE | crates/larp-hle/src/settings.rs:918 | 1 | 0 | 2 | off | bool | yes | yes | no | no |  |
| LARP_BYTE_VIEWS | LIVE | crates/larp-gpu/src/byteviews.rs:73 | 1 | 0 | 2 | unset (None) | bool | no | no | no | no |  |
| LARP_CACHE_DIR | LIVE | crates/larp-core/src/config.rs:27 | 2 | 0 | 5 | none / default dir / unset (None) | path | yes | no | no | yes |  |
| LARP_CAMERA_PROBE | DEAD | crates/larp-hle/src/native_input.rs:135 | 0 | 0 | 2 | - | - | no | no | no | no |  |
| LARP_CAPTURE | LIVE | crates/larp-gpu/src/capture.rs:18 | 1 | 0 | 2 | unset (None) | path | no | no | no | no |  |
| LARP_CAPTURE_FRAMES | DUPLICATE | crates/larp-gpu/src/capture.rs:33 | 2 | 0 | 3 | 1 / type default | string | no | no | no | no | DIFFERENT DEFAULTS: crates/larp-gpu/src/capture.rs:33=1; crates/larp-gpu/src/capture.rs:79=type default |
| LARP_CAPTURE_WORLD | LIVE | crates/larp-gpu/src/capture.rs:214 | 1 | 0 | 4 | off (set=on) | bool | no | no | no | no |  |
| LARP_CAPTURE_WORLD_EVERY | LIVE | crates/larp-gpu/src/capture.rs:343 | 1 | 0 | 1 | unset (None) | string | no | no | no | no |  |
| LARP_CARD_BUDGET_PERCENT | LIVE | crates/larp-game/src/settings.rs:858 | 1 | 0 | 1 | settings table (file/menu/title value) | setting | yes | yes | no | no |  |
| LARP_CARD_RESERVE_MB | LIVE | crates/larp-gpu/src/cardmem.rs:250 | 1 | 0 | 4 | type default | string | yes | yes | no | no |  |
| LARP_CARD_TIMES | LIVE | crates/larp-gpu/src/cardzones.rs:109 | 1 | 0 | 17 | off | bool | no | yes | no | no |  |
| LARP_CARD_WAIT | LIVE | crates/larp-gpu/src/host/cardwait.rs:26 | 1 | 0 | 7 | type default | string | yes | yes | no | no |  |
| LARP_CARD_WAIT_BOUND_S | LIVE | crates/larp-gpu/src/host/cardwait.rs:52 | 1 | 0 | 4 | 30 | string | yes | no | no | no |  |
| LARP_CLAMP_RANGE | DEV-ONLY | crates/larp-core/src/sense.rs:90 | 1 | 3 | 1 | unset (None) | string | yes | no | no | no | gate: LARP_DEV=1 (else removed from env by sense::scrub_env, crates/larp-core/src/sense.rs:120) |
| LARP_COLOUR_GUARD | LIVE | crates/larp-shader/src/lib.rs:102 | 2 | 0 | 3 | unset (None) | float/string | no | no | no | no |  |
| LARP_COMPILE_ASYNC | LIVE | crates/larp-gpu/src/pipeline/make.rs:429 | 1 | 0 | 3 | on (=0 off) | bool | no | no | no | no |  |
| LARP_CONTROLS | LIVE | crates/larp-hle/src/modules/gameinput/mouse.rs:41 | 1 | 0 | 5 | type default | string | yes | yes | no | no | legacy alias DARNER_CONTROLS also read |
| LARP_CONTROLS_INI | LIVE | crates/larp-hle/src/modules/gameinput/mouse.rs:246 | 1 | 0 | 3 | unset (None) | path | yes | no | no | no |  |
| LARP_COPY_SCATTER | LIVE | crates/larp-gpu/src/host/scatter.rs:27 | 1 | 0 | 17 | unset (None) | bool | yes | yes | no | no |  |
| LARP_COPY_SCATTER_MAX | LIVE | crates/larp-gpu/src/host/scatter.rs:48 | 1 | 0 | 1 | u64::MAX | bool | yes | no | no | no |  |
| LARP_COPY_SLABS | LIVE | crates/larp-gpu/src/copyslab.rs:121 | 1 | 0 | 32 | on (=0 off) | bool | no | yes | no | no |  |
| LARP_COPY_SLABS_CARD_MB | LIVE | crates/larp-gpu/src/copyslab.rs:667 | 1 | 0 | 2 | 1024 | int | no | no | no | no |  |
| LARP_COPY_SLABS_MB | LIVE | crates/larp-gpu/src/copyslab.rs:154 | 1 | 0 | 2 | 256 | float | no | no | no | no |  |
| LARP_COPY_SLABS_MEM | LIVE | crates/larp-gpu/src/copyslab.rs:148 | 1 | 0 | 6 | unset (None) | string | no | no | no | no |  |
| LARP_CORES | LIVE | crates/larp-hle/src/modules/placement.rs:222 | 1 | 0 | 7 | unset (None) | string | yes | no | no | no |  |
| LARP_CPU_SAMPLE | LIVE | crates/larp-gpu/src/cpusample.rs:132 | 1 | 5 | 15 | unset (None) | float | yes | no | no | no |  |
| LARP_CPU_SAMPLE_FROM | LIVE | crates/larp-gpu/src/cpusample.rs:141 | 1 | 1 | 1 | 120.0 | float | yes | no | no | no |  |
| LARP_CPU_SAMPLE_OUT | LIVE | crates/larp-gpu/src/cpusample.rs:230 | 1 | 0 | 1 | unset (None) | path | yes | no | no | no |  |
| LARP_CPU_SAMPLE_SECONDS | LIVE | crates/larp-gpu/src/cpusample.rs:142 | 1 | 1 | 1 | 60.0 | float | yes | no | no | no |  |
| LARP_CULL_FIRST | LIVE | crates/larp-gpu/src/cullfirst.rs:69 | 1 | 0 | 6 | off | bool | yes | no | no | no |  |
| LARP_CVV | DEV-ONLY | crates/larp-core/src/sense.rs:70 | 2 | 0 | 3 | unset (None) | bool/float | yes | yes | no | no | gate: LARP_DEV=1 (else removed from env by sense::scrub_env, crates/larp-core/src/sense.rs:120) |
| LARP_D3D12_ADAPTER | LIVE | crates/larp-gpu/src/host.rs:2089 | 1 | 0 | 6 | type default | string | no | no | no | no |  |
| LARP_D3D12_DEBUG | DUPLICATE | crates/larp-gpu/src/host.rs:708 | 2 | 0 | 9 | off / off (set=on) | bool | no | yes | no | no | DIFFERENT DEFAULTS: crates/larp-gpu/src/host.rs:708=off; crates/larp-shader/src/emit/host.rs:72=off (set=on) |
| LARP_D3D12_DRED | LIVE | crates/larp-gpu/src/host.rs:2864 | 3 | 0 | 14 | off / unset (None) | bool/string | yes | no | no | no |  |
| LARP_D3D12_GBV | LIVE | crates/larp-gpu/src/host.rs:715 | 1 | 0 | 5 | off | bool | no | yes | no | no |  |
| LARP_DARK_TITLE | LIVE | crates/larp-hle/src/modules/theme.rs:62 | 1 | 0 | 1 | unset (None) | string | yes | yes | no | no | legacy alias DARNER_DARK_TITLE also read |
| LARP_DATA_DIR | LIVE | crates/larp-core/src/config.rs:28 | 3 | 0 | 5 | none / default dir / unset (None) | path | yes | no | no | yes |  |
| LARP_DENORMALS | LIVE | crates/larp-hle/src/modules/placement.rs:368 | 1 | 0 | 5 | on | bool | yes | yes | no | no |  |
| LARP_DEV | LIVE | crates/larp-core/src/sense.rs:43 | 1 | 0 | 8 | off | bool | yes | yes | no | no |  |
| LARP_DISPLAY_MODE | LIVE | crates/larp-gpu/src/host/window_mode.rs:66 | 1 | 0 | 4 | type default | string | yes | yes | no | no |  |
| LARP_DITTOSR_PATH | LIVE | crates/larp-gpu/src/ffx.rs:378 | 1 | 0 | 3 | unset (None) | path | yes | no | no | no |  |
| LARP_DLSSG_UNLOCK | LIVE | crates/larp-game/src/settings.rs:624 | 2 | 0 | 2 | settings table (file/menu/title value) / unset (None) | bool/setting | yes | yes | no | no |  |
| LARP_DLSS_CROP_PADDING | LIVE | crates/larp-gpu/src/dlss.rs:324 | 1 | 0 | 2 | off | bool | no | yes | no | no |  |
| LARP_DLSS_JITTER | LIVE | crates/larp-gpu/src/dlss.rs:889 | 1 | 0 | 1 | off | bool | no | no | no | no |  |
| LARP_DLSS_LOG | LIVE | crates/larp-gpu/src/dlss.rs:813 | 1 | 0 | 1 | off | bool | no | no | no | no |  |
| LARP_DLSS_PATH | LIVE | crates/larp-gpu/src/dlss.rs:808 | 3 | 0 | 5 | unset (None) | path | yes | no | no | yes |  |
| LARP_DLSS_PRESET | LIVE | crates/larp-gpu/src/dlss.rs:733 | 2 | 0 | 3 | off (set=on) / unset (None) | bool/string | yes | no | no | no |  |
| LARP_DLSS_REUSE | LIVE | crates/larp-gpu/src/dlss.rs:1013 | 1 | 0 | 2 | off | bool | yes | yes | no | no |  |
| LARP_DLSS_RR_PRESET | LIVE | crates/larp-gpu/src/dlss.rs:903 | 1 | 0 | 3 | unset (None) | string | yes | yes | no | yes |  |
| LARP_DRIVER_CACHE_PRESSURE_MB | LIVE | crates/larp-gpu/src/drivercache.rs:69 | 1 | 0 | 3 | DEFAULT_LOW_MB | int | yes | yes | no | yes |  |
| LARP_DRIVER_CACHE_TRIM | LIVE | crates/larp-gpu/src/drivercache.rs:60 | 1 | 0 | 2 | DEFAULT_EVERY | string | yes | no | no | no |  |
| LARP_DSTORAGE_CACHE_CHECK | LIVE | crates/larp-hle/src/modules/dstorage/store.rs:55 | 1 | 0 | 1 | off | bool | no | no | no | no |  |
| LARP_DSTORAGE_CACHE_GB | LIVE | crates/larp-hle/src/modules/dstorage/store.rs:196 | 1 | 0 | 1 | DEFAULT_CAP_GB | int | no | no | no | no |  |
| LARP_DSTORAGE_HIT_DIRECT | LIVE | crates/larp-hle/src/modules/dstorage/store.rs:64 | 1 | 0 | 2 | on | bool | no | no | no | no |  |
| LARP_DSTORAGE_ORDER | LIVE | crates/larp-hle/src/modules/dstorage.rs:603 | 1 | 0 | 2 | off | bool | yes | yes | no | no |  |
| LARP_DSTORAGE_SAME | LIVE | crates/larp-hle/src/modules/dstorage/same.rs:33 | 1 | 0 | 5 | off | bool | no | no | no | no |  |
| LARP_DSTORAGE_STAGES | LIVE | crates/larp-hle/src/modules/dstorage/stats.rs:131 | 1 | 0 | 3 | off | bool | no | no | no | no |  |
| LARP_DSTORAGE_STAGING_MB | LIVE | crates/larp-hle/src/modules/dstorage.rs:238 | 1 | 0 | 0 | unset (None) | int | no | no | no | no | legacy alias DARNER_DSTORAGE_STAGING_MB also read |
| LARP_DSTORAGE_WAKE | LIVE | crates/larp-hle/src/modules/dstorage.rs:613 | 1 | 0 | 2 | off | bool | yes | yes | no | no |  |
| LARP_DSTORAGE_WORKERS | LIVE | crates/larp-hle/src/modules/dstorage.rs:517 | 1 | 0 | 3 | unset (None) | int | no | no | no | no | legacy alias DARNER_DSTORAGE_WORKERS also read |
| LARP_DS_HAPTICS | LIVE | crates/larp-game/src/settings.rs:948 | 2 | 0 | 7 | settings table (file/menu/title value) / unset (None) | setting/string | yes | no | no | no |  |
| LARP_DS_LIGHTBAR | LIVE | crates/larp-game/src/settings.rs:958 | 2 | 0 | 6 | settings table (file/menu/title value) / unset (None) | setting/string | yes | yes | no | no |  |
| LARP_DS_TRIGGERS | LIVE | crates/larp-game/src/settings.rs:918 | 3 | 0 | 8 | settings table (file/menu/title value) / unset (None) | bool/setting/string | yes | yes | no | no |  |
| LARP_DS_TRIGGER_STRENGTH | LIVE | crates/larp-game/src/settings.rs:938 | 2 | 0 | 2 | settings table (file/menu/title value) / unset (None) | setting/string | yes | no | no | no |  |
| LARP_DUALSENSE | LIVE | crates/larp-hle/src/modules/gameinput/playstation.rs:1030 | 1 | 0 | 5 | unset (None) | bool | no | no | no | no |  |
| LARP_DUMP_DRAW_BYTES | LIVE | crates/larp-gpu/src/capture.rs:782 | 1 | 0 | 13 | type default | string | no | no | no | no |  |
| LARP_DUMP_TARGETS | LIVE | crates/larp-gpu/src/capture.rs:678 | 1 | 0 | 3 | off (set=on) | bool | no | no | no | no |  |
| LARP_DXIL | LIVE | crates/larp-shader/src/emit/validator.rs:122 | 1 | 0 | 2 | unset (None) | string | no | no | no | no |  |
| LARP_EMIT_DUMP | LIVE | apps/larp/src/translate.rs:589 | 2 | 0 | 1 | 0 / unset (None) | string | no | no | no | no |  |
| LARP_EVEN_PACING | LIVE | crates/larp-gpu/src/frame.rs:46 | 1 | 0 | 4 | off | bool | yes | yes | no | no |  |
| LARP_EXIT_GAME | LIVE | crates/larp-game/src/settings.rs:727 | 2 | 0 | 2 | settings table (file/menu/title value) / unset (None) | setting/string | yes | yes | no | no |  |
| LARP_EXPERIMENTAL_VIRTUAL_HUD | DEAD | crates/larp-gpu/src/hud_layout.rs:19 | 0 | 0 | 1 | - | - | yes | no | no | no |  |
| LARP_EXPOSURE | LIVE | crates/larp-game/src/settings.rs:594 | 1 | 1 | 1 | settings table (file/menu/title value) | setting | yes | no | no | no |  |
| LARP_F16_NATIVE | LIVE | crates/larp-shader/src/lib.rs:103 | 2 | 0 | 3 | unset (None) | bool/string | yes | yes | no | no |  |
| LARP_FAST_HEAP_TABLES | LIVE | crates/larp-gpu/src/perf_flags.rs:20 | 1 | 0 | 1 | on (unset=on; 0/off disables) | bool | no | no | no | no |  |
| LARP_FEED_ON_STALL | LIVE | crates/larp-hle/src/stallfeed.rs:79 | 1 | 0 | 6 | unset (None) | string | no | yes | no | no |  |
| LARP_FG_BACKEND | LIVE | crates/larp-gpu/src/streamline.rs:346 | 1 | 0 | 9 | unset (None) | bool | yes | yes | yes | yes |  |
| LARP_FG_HUDLESS | LIVE | crates/larp-gpu/src/hudless.rs:50 | 1 | 0 | 2 | unset (None) | bool | yes | no | no | no |  |
| LARP_FG_PACE_MADE | LIVE | crates/larp-gpu/src/dlssfg.rs:2718 | 1 | 0 | 1 | true | bool | no | no | no | no |  |
| LARP_FILLED_LEVELS | LIVE | crates/larp-gpu/src/texevents.rs:1236 | 1 | 0 | 10 | off | bool | yes | no | no | no |  |
| LARP_FIRST_DRAW | LIVE | crates/larp-gpu/src/pipeline/make.rs:950 | 1 | 0 | 2 | unset (None) | bool | yes | yes | no | no |  |
| LARP_FIRST_PERSON | LIVE | crates/larp-game/src/settings.rs:654 | 1 | 0 | 0 | settings table (file/menu/title value) | setting | yes | no | no | no |  |
| LARP_FIRST_PERSON_FOV | LIVE | crates/larp-game/src/settings.rs:677 | 1 | 0 | 0 | settings table (file/menu/title value) | setting | yes | yes | no | no |  |
| LARP_FIRST_PERSON_KEY | LIVE | crates/larp-hle/src/modules/gameinput.rs:497 | 1 | 0 | 5 | unset (None) | string | yes | yes | no | no |  |
| LARP_FONTS_DIR | LIVE | crates/larp-gpu/src/overlay/text.rs:41 | 1 | 0 | 3 | unset (None) | path | yes | no | no | no |  |
| LARP_FRAME_CAP | DUPLICATE | crates/larp-game/src/settings.rs:748 | 2 | 0 | 3 | settings table (file/menu/title value) / type default | setting/string | yes | yes | no | no | DIFFERENT DEFAULTS: crates/larp-game/src/settings.rs:748=settings table (file/menu/title value); crates/larp-gpu/src/framecap.rs:85=type default |
| LARP_FRAME_GENERATION | LIVE | crates/larp-game/src/settings.rs:604 | 1 | 0 | 0 | settings table (file/menu/title value) | setting | yes | no | no | no |  |
| LARP_FRAME_GENERATOR | LIVE | crates/larp-game/src/settings.rs:614 | 1 | 0 | 1 | settings table (file/menu/title value) | setting | yes | yes | no | no |  |
| LARP_FRAME_PACING | LIVE | crates/larp-game/src/settings.rs:758 | 2 | 0 | 2 | settings table (file/menu/title value) / unset (None) | setting/string | yes | yes | no | no |  |
| LARP_FRAME_RATE | LIVE | crates/larp-game/src/settings.rs:501 | 1 | 2 | 3 | settings table (file/menu/title value) | setting | yes | no | no | yes |  |
| LARP_FSR_AUTO_EXPOSURE | LIVE | crates/larp-gpu/src/fsr.rs:112 | 1 | 0 | 2 | unset (None) | float | no | no | no | no |  |
| LARP_FSR_PATH | LIVE | crates/larp-gpu/src/ffx.rs:374 | 1 | 0 | 3 | unset (None) | path | yes | no | no | yes |  |
| LARP_FSR_PRE_EXPOSURE | LIVE | crates/larp-gpu/src/fsr.rs:121 | 1 | 0 | 2 | unset (None) | string | no | no | no | no |  |
| LARP_FSR_VERSION | LIVE | crates/larp-gpu/src/fsr.rs:134 | 1 | 0 | 3 | unset (None) | string | no | no | no | no |  |
| LARP_GAME_DIR | LIVE | crates/larp-core/src/config.rs:29 | 1 | 0 | 5 | none / default dir | path | no | no | no | no |  |
| LARP_GPU_TIMING | LIVE | crates/larp-gpu/src/host.rs:2934 | 2 | 0 | 6 | off (set=on) / unset (None) | bool/string | no | no | no | no |  |
| LARP_GUARD_HOT | LIVE | crates/larp-gpu/src/watch.rs:582 | 1 | 0 | 1 | unset (None) | float | no | no | no | no |  |
| LARP_HAPTICS_GAIN_DB | LIVE | crates/larp-hle/src/modules/gameinput/haptics.rs:200 | 1 | 0 | 2 | DEFAULT_GAIN_DB | float | yes | no | no | no |  |
| LARP_HAPTICS_LOG | LIVE | crates/larp-hle/src/modules/gameinput/haptics.rs:340 | 1 | 0 | 2 | off | bool | yes | no | no | no |  |
| LARP_HDR | LIVE | crates/larp-gpu/src/hdr.rs:27 | 1 | 0 | 13 | off | bool | yes | yes | no | yes | legacy alias DARNER_HDR also read |
| LARP_HDR_BLOWOUT | LIVE | crates/larp-gpu/src/tonemap.rs:126 | 1 | 0 | 0 | 0.0, 0.0, 1.0 | float | no | no | no | no |  |
| LARP_HDR_CONTRAST | DUPLICATE | crates/larp-game/src/settings.rs:828 | 2 | 0 | 0 | 1.0, 0.0, 2.0 / settings table (file/menu/title value) | float/setting | no | no | no | no | DIFFERENT DEFAULTS: crates/larp-game/src/settings.rs:828=settings table (file/menu/title value); crates/larp-gpu/src/tonemap.rs:123=1.0, 0.0, 2.0 |
| LARP_HDR_EXPOSURE | LIVE | crates/larp-gpu/src/tonemap.rs:120 | 1 | 0 | 1 | 1.0, 0.1, 4.0 | float | yes | no | no | no |  |
| LARP_HDR_FLARE | DUPLICATE | crates/larp-game/src/settings.rs:798 | 2 | 0 | 0 | 0.0, 0.0, 1.0 / settings table (file/menu/title value) | float/setting | no | no | no | no | DIFFERENT DEFAULTS: crates/larp-game/src/settings.rs:798=settings table (file/menu/title value); crates/larp-gpu/src/tonemap.rs:127=0.0, 0.0, 1.0 |
| LARP_HDR_GAME_NITS | DUPLICATE | crates/larp-game/src/settings.rs:788 | 2 | 0 | 1 | 203.0 / settings table (file/menu/title value) | float/setting | no | no | no | no | DIFFERENT DEFAULTS: crates/larp-game/src/settings.rs:788=settings table (file/menu/title value); crates/larp-gpu/src/tonemap.rs:117=203.0 |
| LARP_HDR_GRADE_STRENGTH | LIVE | crates/larp-gpu/src/tonemap.rs:129 | 1 | 0 | 0 | 1.0, 0.0, 1.0 | float | no | no | no | no |  |
| LARP_HDR_HIGHLIGHTS | DUPLICATE | crates/larp-game/src/settings.rs:808 | 2 | 0 | 0 | 1.0, 0.0, 2.0 / settings table (file/menu/title value) | float/setting | no | no | no | no | DIFFERENT DEFAULTS: crates/larp-game/src/settings.rs:808=settings table (file/menu/title value); crates/larp-gpu/src/tonemap.rs:121=1.0, 0.0, 2.0 |
| LARP_HDR_HIGHLIGHT_SATURATION | LIVE | crates/larp-gpu/src/tonemap.rs:125 | 1 | 0 | 0 | 1.0, 0.0, 2.0 | float | no | no | no | no |  |
| LARP_HDR_HUE_CORRECTION | LIVE | crates/larp-gpu/src/tonemap.rs:128 | 1 | 0 | 0 | 0.5, 0.0, 1.0 | float | no | no | no | no |  |
| LARP_HDR_MAX_NITS | LIVE | crates/larp-gpu/src/hdr.rs:170 | 1 | 0 | 3 | unset (None) | float | yes | no | no | no | legacy alias DARNER_HDR_MAX_NITS also read |
| LARP_HDR_PAPER_WHITE | LIVE | crates/larp-gpu/src/hdr.rs:48 | 1 | 0 | 4 | 150.0 | float | yes | no | no | no | legacy alias DARNER_HDR_PAPER_WHITE also read |
| LARP_HDR_PEAK_NITS | LIVE | crates/larp-game/src/settings.rs:778 | 2 | 0 | 1 | settings table (file/menu/title value) / unset (None) | float/setting | no | no | no | no |  |
| LARP_HDR_SATURATION | DUPLICATE | crates/larp-game/src/settings.rs:838 | 2 | 0 | 0 | 1.0, 0.0, 2.0 / settings table (file/menu/title value) | float/setting | no | no | no | no | DIFFERENT DEFAULTS: crates/larp-game/src/settings.rs:838=settings table (file/menu/title value); crates/larp-gpu/src/tonemap.rs:124=1.0, 0.0, 2.0 |
| LARP_HDR_SHADOWS | DUPLICATE | crates/larp-game/src/settings.rs:818 | 2 | 0 | 0 | 1.0, 0.0, 2.0 / settings table (file/menu/title value) | float/setting | no | no | no | no | DIFFERENT DEFAULTS: crates/larp-game/src/settings.rs:818=settings table (file/menu/title value); crates/larp-gpu/src/tonemap.rs:122=1.0, 0.0, 2.0 |
| LARP_HDR_TONEMAP | DUPLICATE | crates/larp-game/src/settings.rs:768 | 3 | 0 | 3 | off (set=on) / settings table (file/menu/title value) / type default | bool/setting/string | yes | yes | no | no | DIFFERENT DEFAULTS: crates/larp-game/src/settings.rs:768=settings table (file/menu/title value); crates/larp-gpu/src/tonemap.rs:111=type default; crates/larp-gpu/src/tonemap.rs:155=off (set=on) |
| LARP_HDR_VIGNETTE | DUPLICATE | crates/larp-game/src/settings.rs:848 | 2 | 0 | 0 | 0.0, 0.0, 1.0 / settings table (file/menu/title value) | float/setting | no | no | no | no | DIFFERENT DEFAULTS: crates/larp-game/src/settings.rs:848=settings table (file/menu/title value); crates/larp-gpu/src/tonemap.rs:130=0.0, 0.0, 1.0 |
| LARP_HEAPFEED_SHARDS | LIVE | crates/larp-gpu/src/heapfeed/lanes.rs:41 | 1 | 0 | 4 | 0 | int | yes | yes | no | no |  |
| LARP_HEAPL_KEEP | LIVE | crates/larp-hle/src/modules/heapkeep.rs:87 | 1 | 0 | 5 | default | int | yes | yes | no | no |  |
| LARP_HEAPL_KEEP_MB | LIVE | crates/larp-hle/src/modules/heapkeep.rs:96 | 1 | 0 | 1 | 64 | int | yes | no | no | no |  |
| LARP_HEAPL_KEEP_REGIONS | LIVE | crates/larp-hle/src/modules/heapkeep.rs:101 | 1 | 0 | 1 | 256 | string | yes | no | no | no |  |
| LARP_HEAP_AHEAD | LIVE | crates/larp-gpu/src/heaps.rs:703 | 1 | 0 | 11 | on (=0 off) | float | no | yes | no | no |  |
| LARP_HEAP_AHEAD_UPLOAD_HEAPS | LIVE | crates/larp-gpu/src/heaps.rs:567 | 1 | 0 | 1 | 4 | int | no | no | no | no |  |
| LARP_HEAP_AHEAD_UPLOAD_MB | LIVE | crates/larp-gpu/src/heaps.rs:553 | 1 | 0 | 1 | 1024 | int | no | no | no | no |  |
| LARP_HEAP_CHECK | LIVE | crates/larp-gpu/src/heapfeed.rs:266 | 1 | 0 | 5 | off | bool | yes | no | no | no |  |
| LARP_HOOK_CATCH | LIVE | crates/larp-hle/src/hookguard.rs:62 | 1 | 0 | 6 | unset (None) | string | no | no | no | no |  |
| LARP_HOST_MAX_WAVE | LIVE | crates/larp-gpu/src/vendor.rs:171 | 2 | 0 | 5 | unset (None) | string | yes | no | no | no |  |
| LARP_HOST_MIN_WAVE | LIVE | apps/larp/src/translate.rs:188 | 1 | 0 | 2 | unset (None) | string | yes | no | no | no |  |
| LARP_HOST_NAME | LIVE | apps/larp/src/host_name.rs:17 | 1 | 0 | 9 | unset (None) | string | yes | no | no | no |  |
| LARP_HOST_STALL | DEAD | crates/larp-gpu/src/hoststall.rs:3 | 0 | 0 | 1 | - | - | no | no | no | no |  |
| LARP_HUD_PLACEMENT | LIVE | crates/larp-game/src/settings.rs:560 | 1 | 0 | 0 | settings table (file/menu/title value) | setting | yes | no | no | no |  |
| LARP_HUD_SCALE | LIVE | crates/larp-game/src/settings.rs:570 | 1 | 0 | 0 | settings table (file/menu/title value) | setting | yes | no | no | no |  |
| LARP_I64_COMPARE_DWORDS | LIVE | crates/larp-shader/src/lib.rs:104 | 2 | 0 | 3 | unset (None) | string | no | no | no | no |  |
| LARP_IME_DETACH | LIVE | crates/larp-hle/src/modules/lifecycle.rs:250 | 1 | 0 | 1 | unset (None) | bool | no | no | no | no |  |
| LARP_INFLATE | LIVE | crates/larp-hle/src/modules/dstorage/inflate.rs:19 | 1 | 0 | 4 | unset (None) | string | yes | yes | no | yes |  |
| LARP_INPUT_SCRIPT | LIVE | crates/larp-hle/src/modules/gameinput/script.rs:306 | 1 | 0 | 3 | unset (None) | string | no | no | no | no |  |
| LARP_INTERP_HIGH_HALF | LIVE | crates/larp-shader/src/lib.rs:105 | 2 | 0 | 8 | unset (None) | string | yes | yes | no | no |  |
| LARP_ISA_EXACT | LIVE | crates/larp-shader/src/lib.rs:106 | 2 | 0 | 3 | unset (None) | bool/string | no | yes | no | no |  |
| LARP_JOIN_EDGES | LIVE | crates/larp-shader/src/lib.rs:107 | 2 | 0 | 4 | unset (None) | string | no | no | no | no |  |
| LARP_KEPT_AUTO_CAP | LIVE | crates/larp-game/src/settings.rs:878 | 2 | 0 | 1 | settings table (file/menu/title value) / unset (None) | float/setting | yes | yes | no | no |  |
| LARP_KEPT_CHECK | LIVE | crates/larp-gpu/src/mips.rs:1874 | 1 | 0 | 4 | off | bool | no | no | no | no |  |
| LARP_KEPT_MAX_MB | DUPLICATE | crates/larp-game/src/settings.rs:868 | 2 | 0 | 2 | settings table (file/menu/title value) / unset (None) | bool/setting | yes | yes | no | no | alias group: crates/larp-gpu/src/mips.rs:1752 [LARP_KEPT_MAX_MB, LARP_KEPT_MIPS_MB] |
| LARP_KEPT_MIPS_MB | DUPLICATE | crates/larp-gpu/src/mips.rs:1752 | 1 | 0 | 1 | unset (None) | bool | yes | no | no | no | alias group: crates/larp-gpu/src/mips.rs:1752 [LARP_KEPT_MAX_MB, LARP_KEPT_MIPS_MB] |
| LARP_KEPT_SWEEP | LIVE | crates/larp-gpu/src/descriptor/keptsweep.rs:28 | 1 | 0 | 8 | off | bool | yes | yes | no | no |  |
| LARP_KEY_TAPS | LIVE | crates/larp-hle/src/modules/gameinput/taps.rs:25 | 1 | 0 | 2 | true | float | yes | yes | no | no |  |
| LARP_LAUNCHER_DIR | LIVE | apps/larp/src/ziplogs.rs:178 | 1 | 0 | 0 | unset (None) | path | no | no | no | yes |  |
| LARP_LEAVE_OUT | LIVE | crates/larp-gpu/src/pipeline/make.rs:1534 | 1 | 0 | 2 | type default | path | no | no | no | no |  |
| LARP_LEGACY_FINITE | LIVE | crates/larp-shader/src/lib.rs:108 | 2 | 0 | 3 | unset (None) | string | no | no | no | no |  |
| LARP_LEGACY_NEUTRAL | LIVE | crates/larp-shader/src/lib.rs:109 | 2 | 0 | 2 | unset (None) | string | no | no | no | no |  |
| LARP_LIST_BENCH_DIR | TEST-ONLY | crates/larp-gpu/src/pipeline/created.rs:670 | 0 | 1 | 1 | - | - | no | no | no | no |  |
| LARP_LIST_KEEP_KB | LIVE | crates/larp-gpu/src/host.rs:3871 | 1 | 0 | 1 | KEEP_KB | string | yes | no | no | no |  |
| LARP_LOG | LIVE | crates/larp-core/src/logging.rs:64 | 1 | 0 | 4 | unset (None) | string | yes | no | no | yes |  |
| LARP_LOG_DIR | LIVE | crates/larp-hle/src/settings/menu.rs:111 | 2 | 0 | 2 | 0 / unset (None) | path | yes | no | no | yes |  |
| LARP_LOOP_EXIT | LIVE | crates/larp-shader/src/lib.rs:110 | 2 | 2 | 9 | unset (None) | string | no | no | no | no |  |
| LARP_LOOP_REPORT | LIVE | crates/larp-shader/src/lib.rs:111 | 2 | 0 | 3 | off / unset (None) | bool/string | no | no | no | no |  |
| LARP_LUMASHARPEN | LIVE | crates/larp-gpu/src/postfx.rs:148 | 1 | 5 | 2 | 0.0..=3.0, DEFAULT.sharpen | float | yes | no | no | yes |  |
| LARP_LUMASHARPEN_CLAMP | LIVE | crates/larp-gpu/src/postfx.rs:150 | 1 | 2 | 1 | 0.001..=1.0, DEFAULT.clamp | float | yes | no | no | no |  |
| LARP_MAD64_CARRY_DWORDS | LIVE | crates/larp-shader/src/lib.rs:112 | 2 | 0 | 2 | unset (None) | string | no | no | no | no |  |
| LARP_MELEE_ON_MOUSE1 | LIVE | crates/larp-hle/src/modules/gameinput/mouse.rs:299 | 1 | 0 | 1 | unset (None) | string | yes | no | no | yes | legacy alias DARNER_MELEE_ON_MOUSE1 also read |
| LARP_MEMORY_LINE | LIVE | crates/larp-gpu/src/memline.rs:47 | 1 | 0 | 1 | off | bool | yes | yes | no | yes |  |
| LARP_MEMORY_SAVER | LIVE | crates/larp-gpu/src/host.rs:636 | 1 | 0 | 3 | off | bool | yes | yes | no | no |  |
| LARP_MEM_TRIM_PCT | LIVE | crates/larp-gpu/src/memwatch.rs:439 | 1 | 0 | 5 | TRIM_PCT | string | yes | yes | no | no |  |
| LARP_MEM_WATCH | LIVE | crates/larp-gpu/src/memwatch.rs:434 | 1 | 0 | 2 | unset (None) | bool | yes | yes | no | no |  |
| LARP_MEM_WATCH_WARN_MB_MIN | LIVE | crates/larp-gpu/src/memwatch.rs:438 | 1 | 0 | 3 | WARN_MB_MIN | string | yes | yes | no | no |  |
| LARP_MENU_POINTER | LIVE | crates/larp-hle/src/native_input.rs:3404 | 5 | 0 | 4 | off / unset (None) | bool/int/string | no | no | no | no |  |
| LARP_MESH_EDGE_FLAGS | LIVE | crates/larp-shader/src/lib.rs:113 | 2 | 0 | 1 | off / unset (None) | bool/string | no | no | no | no |  |
| LARP_MFG_UNLOCKER | LIVE | apps/larp/src/mods.rs:47 | 3 | 0 | 6 | off / unset (None) | bool | yes | no | no | yes |  |
| LARP_MFG_UNLOCKER_DLL | LIVE | apps/larp/src/mods.rs:41 | 1 | 0 | 1 | unset (None) | path | yes | no | no | no |  |
| LARP_MINMAX_NONZERO | LIVE | crates/larp-shader/src/lib.rs:114 | 2 | 0 | 2 | unset (None) | float/string | no | no | no | no |  |
| LARP_MNK_BINDINGS | LIVE | crates/larp-hle/src/modules/gameinput/mnk.rs:298 | 2 | 0 | 4 | off (set=on) / unset (None) | bool/string | yes | no | no | yes |  |
| LARP_MONITOR | LIVE | crates/larp-game/src/settings.rs:888 | 2 | 0 | 4 | settings table (file/menu/title value) / unset (None) | setting/string | yes | yes | no | no |  |
| LARP_MOUSE_INVERT_Y | LIVE | crates/larp-hle/src/modules/gameinput/mouse.rs:282 | 1 | 0 | 0 | off | bool | yes | no | no | yes | legacy alias DARNER_MOUSE_INVERT_Y also read |
| LARP_MOUSE_MODE | LIVE | crates/larp-hle/src/modules/gameinput/mouse.rs:227 | 1 | 0 | 1 | unset (None) | string | yes | yes | no | yes |  |
| LARP_MOUSE_SENS | DUPLICATE | crates/larp-game/src/settings.rs:687 | 2 | 0 | 1 | 1.0 / settings table (file/menu/title value) | float/setting | yes | no | no | no | legacy alias DARNER_MOUSE_SENS also read ; DIFFERENT DEFAULTS: crates/larp-game/src/settings.rs:687=settings table (file/menu/title value); crates/larp-hle/src/modules/gameinput/mouse.rs:276=1.0 |
| LARP_MOUSE_SENS_AIM | LIVE | crates/larp-game/src/settings.rs:697 | 1 | 0 | 0 | settings table (file/menu/title value) | setting | yes | no | no | no |  |
| LARP_MOUSE_SENS_AIRCRAFT | LIVE | crates/larp-game/src/settings.rs:717 | 1 | 0 | 0 | settings table (file/menu/title value) | setting | yes | no | no | no |  |
| LARP_MOUSE_SENS_VEHICLE | LIVE | crates/larp-game/src/settings.rs:707 | 1 | 0 | 0 | settings table (file/menu/title value) | setting | yes | no | no | no |  |
| LARP_MOVREL_WATERFALL | LIVE | crates/larp-shader/src/lib.rs:115 | 2 | 0 | 3 | off / unset (None) | bool/string | no | no | no | no |  |
| LARP_MVFG_OFF | LIVE | crates/larp-gpu/src/mvfg.rs:101 | 1 | 0 | 2 | unset (None) | string | no | no | no | no |  |
| LARP_NAME_OBJECTS | LIVE | crates/larp-gpu/src/host.rs:2994 | 1 | 0 | 1 | off (set=on) | bool | no | no | no | no |  |
| LARP_NATIVE_AIM_SCALE | LIVE | crates/larp-hle/src/native_input.rs:5485 | 1 | 0 | 0 | 0.45 | float | no | no | no | no |  |
| LARP_NATIVE_BINDINGS | LIVE | crates/larp-hle/src/native.rs:99 | 2 | 0 | 4 | unset (None) | string | yes | no | no | no |  |
| LARP_NATIVE_CAMERA | LIVE | crates/larp-hle/src/native.rs:45 | 1 | 0 | 3 | off | bool | no | no | no | no |  |
| LARP_NATIVE_INPUT | LIVE | crates/larp-hle/src/native.rs:37 | 1 | 0 | 8 | off | bool | yes | yes | no | yes |  |
| LARP_NATIVE_LOOK_INVERT_Y | LIVE | crates/larp-hle/src/native_input.rs:5500 | 1 | 0 | 0 | off | bool | no | no | no | no |  |
| LARP_NATIVE_LOOK_SCALE | LIVE | crates/larp-hle/src/native_input.rs:5478 | 1 | 0 | 1 | 0.0015 | float | no | no | no | no |  |
| LARP_NATIVE_LOOK_Y_FACTOR | LIVE | crates/larp-hle/src/native_input.rs:5494 | 1 | 0 | 0 | 1.0 | float | no | no | no | no |  |
| LARP_NATIVE_MOVEMENT | LIVE | crates/larp-hle/src/native_input.rs:1002 | 1 | 0 | 1 | on | bool | no | no | no | no |  |
| LARP_NATIVE_OUTPUT | DUPLICATE | crates/larp-hle/src/settings.rs:184 | 1 | 0 | 0 | unset (None) | string | no | no | no | no | alias group: crates/larp-hle/src/settings.rs:184 [LARP_NATIVE_OUTPUT, LARP_NATIVE_SIZE] |
| LARP_NATIVE_SIZE | DUPLICATE | crates/larp-hle/src/settings.rs:184 | 1 | 0 | 0 | unset (None) | string | no | no | no | no | alias group: crates/larp-hle/src/settings.rs:184 [LARP_NATIVE_OUTPUT, LARP_NATIVE_SIZE] |
| LARP_NOTE_BUFFERS | LIVE | crates/larp-gpu/src/host.rs:722 | 1 | 0 | 3 | off | bool | no | no | no | no |  |
| LARP_NO_ | PREFIX | crates/larp-shader/src/native.rs:166 | 0 | 0 | 1 | - | - | no | no | no | yes |  |
| LARP_NO_ADVISOR | LIVE | apps/larp/src/advisor.rs:11 | 1 | 0 | 2 | off | bool | yes | yes | no | no |  |
| LARP_NO_DOF | LIVE | crates/larp-shader/src/emit/postfx.rs:48 | 1 | 0 | 2 | unset (None) | string | yes | no | no | yes |  |
| LARP_NO_LENS_FLARE | LIVE | crates/larp-shader/src/emit/by_hash.rs:79 | 1 | 0 | 2 | off | bool | yes | no | no | yes |  |
| LARP_NO_MODS | LIVE | apps/larp/src/mods.rs:97 | 1 | 0 | 1 | off | bool | yes | no | no | no |  |
| LARP_NO_SCREEN_GRADIENT | DEV-ONLY | crates/larp-core/src/sense.rs:77 | 2 | 3 | 5 | unset (None) | float/string | yes | yes | no | yes | gate: LARP_DEV=1 (else removed from env by sense::scrub_env, crates/larp-core/src/sense.rs:120) |
| LARP_NO_SCREEN_OVERLAY | LIVE | crates/larp-shader/src/emit/postfx.rs:46 | 1 | 0 | 2 | unset (None) | string | yes | no | no | yes |  |
| LARP_NO_VIGNETTE | LIVE | crates/larp-shader/src/emit/postfx.rs:45 | 2 | 0 | 7 | unset (None) | string | yes | yes | no | yes |  |
| LARP_NVIDIA_SHADOW_REPLACE | DEV-ONLY | crates/larp-core/src/sense.rs:58 | 2 | 5 | 2 | unset (None) | bool/string | yes | yes | yes | no | gate: LARP_DEV=1 (else removed from env by sense::scrub_env, crates/larp-core/src/sense.rs:120) |
| LARP_NVPROFILE | LIVE | crates/larp-gpu/src/nvprofile.rs:232 | 1 | 0 | 9 | unset (None) | bool | yes | yes | no | no |  |
| LARP_NV_USER_ZERO | LIVE | crates/larp-shader/src/lib.rs:116 | 2 | 0 | 2 | unset (None) | bool/string | no | yes | no | no |  |
| LARP_OBJECTS_LINE | LIVE | crates/larp-gpu/src/host.rs:1146 | 1 | 0 | 1 | 60 | string | no | no | no | no |  |
| LARP_ONE_MAKER | LIVE | crates/larp-gpu/src/copyslab.rs:167 | 1 | 0 | 13 | on (=0 off) | bool | no | yes | no | no |  |
| LARP_ONE_QUEUE | LIVE | crates/larp-gpu/src/queues.rs:96 | 1 | 0 | 2 | off | bool | no | no | no | no |  |
| LARP_OPT_COPY_BATCH | LIVE | crates/larp-gpu/src/perf_flags.rs:26 | 1 | 0 | 1 | on (unset=on; 0/off disables) | bool | no | no | no | no |  |
| LARP_OPT_LIST_REUSE | LIVE | crates/larp-gpu/src/perf_flags.rs:38 | 1 | 0 | 0 | on (unset=on; 0/off disables) | bool | no | no | no | no |  |
| LARP_OPT_RELEASE_HELD | LIVE | crates/larp-gpu/src/perf_flags.rs:46 | 1 | 0 | 1 | on (unset=on; 0/off disables) | bool | no | no | no | no |  |
| LARP_OPT_VIEW_MIRROR | LIVE | crates/larp-gpu/src/perf_flags.rs:32 | 1 | 0 | 0 | on (unset=on; 0/off disables) | bool | no | no | no | no |  |
| LARP_OVERLAY | LIVE | crates/larp-gpu/src/overlay.rs:139 | 1 | 0 | 3 | unset (None) | bool | yes | yes | no | no |  |
| LARP_OVERLAY_PREVIEW | TEST-ONLY | crates/larp-gpu/src/overlay/menu.rs:444 | 0 | 1 | 1 | - | - | no | no | no | no |  |
| LARP_OWNED | LIVE | crates/larp-hle/src/modules/xstore.rs:189 | 2 | 3 | 4 | owned.as_deref() / unset (None) | string | yes | yes | no | yes |  |
| LARP_OWNED_DURABLES | LIVE | crates/larp-hle/src/modules/xstore.rs:189 | 2 | 2 | 3 | durables.as_deref() / unset (None) | string | yes | yes | no | no |  |
| LARP_PAD_EFFECTS_LOG | LIVE | crates/larp-hle/src/modules/gameinput/playstation.rs:660 | 1 | 0 | 0 | off | bool | yes | no | no | no |  |
| LARP_PAD_HIDES_CURSOR | LIVE | crates/larp-game/src/settings.rs:968 | 2 | 0 | 2 | settings table (file/menu/title value) / unset (None) | setting/string | yes | yes | no | no |  |
| LARP_PATCH_CLZERO | LIVE | crates/larp-loader/src/console_insn.rs:831 | 1 | 0 | 2 | on | bool | no | no | no | no |  |
| LARP_PATCH_WAITS | LIVE | crates/larp-loader/src/console_insn.rs:822 | 1 | 0 | 2 | on | bool | no | no | no | no |  |
| LARP_PERF_OVERLAY | LIVE | crates/larp-gpu/src/overlay/perf.rs:38 | 1 | 0 | 1 | unset (None) | bool | no | no | no | no |  |
| LARP_PHOTO_DIR | LIVE | crates/larp-gpu/src/capture.rs:265 | 1 | 0 | 1 | unset (None) | path | yes | yes | no | no |  |
| LARP_PIPELINE_WAIT_MS | LIVE | crates/larp-gpu/src/pipeline/make.rs:405 | 1 | 0 | 2 | unset (None) | string | no | no | no | no |  |
| LARP_PIX | LIVE | crates/larp-gpu/src/pix.rs:42 | 1 | 0 | 4 | unset (None) | string | no | no | no | no |  |
| LARP_PLACED_PADDING | LIVE | crates/larp-gpu/src/descriptor.rs:753 | 1 | 0 | 1 | on | bool | yes | yes | no | no |  |
| LARP_PRELOAD | LIVE | crates/larp-gpu/src/pipeline/make.rs:1172 | 1 | 0 | 1 | off | bool | no | no | no | no |  |
| LARP_PRELOAD_CPU | LIVE | crates/larp-gpu/src/pipeline/make.rs:1408 | 1 | 0 | 0 | unset (None) | string | no | no | no | no |  |
| LARP_PRELOAD_FLUSH_S | LIVE | crates/larp-gpu/src/pipeline/make.rs:1572 | 1 | 0 | 1 | 10 | string | no | no | no | no |  |
| LARP_PRELOAD_THREADS | LIVE | crates/larp-gpu/src/pipeline/make.rs:1407 | 1 | 0 | 1 | unset (None) | string | no | no | no | no |  |
| LARP_PRETEND_GPU | LIVE | crates/larp-gpu/src/hostcaps.rs:37 | 1 | 0 | 13 | unset (None) | string | yes | no | no | no |  |
| LARP_PRIORITY_BOOST | LIVE | crates/larp-hle/src/modules/placement.rs:690 | 1 | 0 | 9 | unset (None) | float | yes | yes | no | no |  |
| LARP_PROMPTS | LIVE | crates/larp-game/src/settings.rs:908 | 2 | 0 | 9 | settings table (file/menu/title value) / unset (None) | setting/string | yes | yes | no | yes |  |
| LARP_RECORD | LIVE | crates/larp-gpu/src/passrec.rs:109 | 1 | 0 | 5 | unset (None) | string | no | no | no | no |  |
| LARP_RECORD_BACKLOG_MB | LIVE | crates/larp-gpu/src/passrec.rs:150 | 1 | 0 | 0 | 1536 | int | no | no | no | no |  |
| LARP_RECORD_CHUNK_MB | LIVE | crates/larp-gpu/src/passrec.rs:149 | 1 | 0 | 0 | 128 | int | no | no | no | no |  |
| LARP_RECORD_CONSTANTS | LIVE | crates/larp-gpu/src/passrec.rs:143 | 1 | 0 | 0 | 512u32 | int | no | no | no | no |  |
| LARP_RECORD_COPIES | LIVE | crates/larp-gpu/src/passrec.rs:142 | 1 | 0 | 0 | 64u32 | int | no | no | no | no |  |
| LARP_RECORD_CROP | LIVE | crates/larp-gpu/src/passrec.rs:125 | 1 | 0 | 1 | unset (None) | float | no | no | no | no |  |
| LARP_RECORD_DEPTH | LIVE | crates/larp-gpu/src/passrec.rs:147 | 1 | 0 | 1 | 1u32 | int | no | no | no | no |  |
| LARP_RECORD_FIRST | LIVE | crates/larp-gpu/src/passrec.rs:141 | 1 | 0 | 0 | 4u32 | int | no | no | no | no |  |
| LARP_RECORD_FLASH | LIVE | crates/larp-gpu/src/passrec.rs:145 | 1 | 0 | 1 | off | bool | no | no | no | no |  |
| LARP_RECORD_POOL_MB | LIVE | crates/larp-gpu/src/passrec.rs:148 | 1 | 0 | 0 | 1024 | int | no | no | no | no |  |
| LARP_RECORD_RING_MB | LIVE | crates/larp-gpu/src/passrec.rs:144 | 1 | 0 | 0 | 2048 | int | no | no | no | no |  |
| LARP_RECORD_SIDE | LIVE | crates/larp-hle/src/modules/recordside.rs:66 | 1 | 0 | 16 | unset (None) | float | yes | yes | no | no |  |
| LARP_RECORD_SIDE_BOOST | LIVE | crates/larp-hle/src/modules/recordside.rs:206 | 1 | 0 | 6 | unset (None) | bool | yes | no | no | no |  |
| LARP_RECORD_SIDE_CYCLE | LIVE | crates/larp-hle/src/modules/recordside.rs:153 | 1 | 0 | 5 | unset (None) | string | yes | no | no | no |  |
| LARP_RECORD_SIDE_PARTS | LIVE | crates/larp-hle/src/modules/recordside.rs:103 | 1 | 0 | 6 | unset (None) | string | yes | yes | no | no |  |
| LARP_RECORD_SIDE_POOLS | LIVE | crates/larp-hle/src/modules/recordside.rs:240 | 1 | 0 | 5 | unset (None) | string | yes | no | no | no |  |
| LARP_RECORD_SIDE_RESERVE | LIVE | crates/larp-hle/src/modules/recordside.rs:417 | 1 | 0 | 3 | unset (None) | int | yes | no | no | no |  |
| LARP_RECORD_TOGGLE_GB | LIVE | crates/larp-gpu/src/passrec.rs:151 | 1 | 0 | 1 | 40u64 | int | no | no | no | no |  |
| LARP_RECSET_CHECK | DEAD | crates/larp-hle/src/recguard.rs:32 | 0 | 0 | 1 | - | - | no | no | no | no |  |
| LARP_RECSET_GUARD | LIVE | crates/larp-hle/src/recguard.rs:506 | 1 | 0 | 9 | unset (None) | string | no | yes | no | no |  |
| LARP_REFLEX | LIVE | crates/larp-game/src/settings.rs:634 | 1 | 0 | 0 | settings table (file/menu/title value) | setting | no | no | no | yes |  |
| LARP_REFUSE_PIPELINES | LIVE | crates/larp-gpu/src/pipeline/host.rs:565 | 1 | 0 | 4 | type default | bool | yes | no | no | no |  |
| LARP_RELAUNCHED_FROM | LIVE | crates/larp-hle/src/modules/lifecycle.rs:367 | 1 | 0 | 0 | unset (None) | string | no | no | no | no |  |
| LARP_RESOLUTION | LIVE | crates/larp-game/src/settings.rs:488 | 1 | 0 | 1 | settings table (file/menu/title value) | setting | yes | no | no | yes |  |
| LARP_RR_ROOT | NOT-ENV | crates/larp-gpu/src/rrdecode.rs:66 | 0 | 0 | 3 | - | - | no | no | no | no |  |
| LARP_RT_FAST_TRACE | LIVE | crates/larp-gpu/src/rt.rs:2695 | 1 | 1 | 4 | 0 | string | yes | no | no | no |  |
| LARP_RT_NARROW_BARRIERS | LIVE | crates/larp-gpu/src/rt.rs:3750 | 1 | 0 | 3 | unset (None) | bool | yes | yes | no | no |  |
| LARP_RT_POSITIONS_MB | LIVE | crates/larp-gpu/src/rt.rs:124 | 1 | 0 | 2 | POOL_MB | int | no | no | no | no |  |
| LARP_RT_POSITION_FETCH | LIVE | crates/larp-gpu/src/posfetch.rs:54 | 1 | 0 | 14 | off | bool | yes | no | no | yes |  |
| LARP_RT_SANITIZE | LIVE | crates/larp-gpu/src/rt.rs:3913 | 1 | 0 | 2 | off | bool | no | yes | no | no |  |
| LARP_RT_STRUCT_CACHE | LIVE | crates/larp-gpu/src/rt/cache.rs:62 | 1 | 0 | 11 | type default | string | yes | yes | no | no |  |
| LARP_RT_STRUCT_CACHE_MB | LIVE | crates/larp-gpu/src/rt/cache.rs:88 | 1 | 0 | 1 | 64 | int | yes | no | no | no |  |
| LARP_RT_STRUCT_CACHE_SECS | LIVE | crates/larp-gpu/src/rt/cache.rs:95 | 1 | 0 | 1 | 30 | int | yes | no | no | no |  |
| LARP_RT_WHOLE | LIVE | crates/larp-gpu/src/sparse.rs:236 | 1 | 0 | 2 | off (set=on) | bool | no | no | no | no |  |
| LARP_RUMBLE | LIVE | crates/larp-game/src/settings.rs:928 | 2 | 0 | 2 | settings table (file/menu/title value) / unset (None) | setting/string | yes | no | no | no |  |
| LARP_SCOPED_COPY_BARRIER | LIVE | crates/larp-gpu/src/barriers.rs:1106 | 1 | 0 | 2 | off | bool | yes | yes | no | no |  |
| LARP_SCROLL_SCOPE_ZOOM | DEAD | crates/larp-hle/src/modules/gameinput/binds.rs:233 | 0 | 0 | 1 | - | - | no | no | no | no |  |
| LARP_SDL_PATH | LIVE | crates/larp-hle/src/modules/gameinput/sdl.rs:204 | 1 | 0 | 3 | type default | path | yes | no | no | no |  |
| LARP_SEND_AS_PREPARED | LIVE | crates/larp-gpu/src/host/sendprep.rs:80 | 1 | 0 | 6 | type default | string | yes | yes | no | no |  |
| LARP_SEND_AS_PREPARED_PARTS | LIVE | crates/larp-gpu/src/host/sendprep.rs:121 | 1 | 0 | 2 | 3usize | int | yes | yes | no | no |  |
| LARP_SHADERS_610_DIR | LIVE | apps/larp/build.rs:73 | 1 | 0 | 7 | unset (None) | path | no | no | no | no |  |
| LARP_SHADERS_DIR | LIVE | apps/larp/build.rs:64 | 1 | 0 | 5 | unset (None) | path | yes | no | no | yes |  |
| LARP_SHADER_LOOP_LIMIT | LIVE | crates/larp-shader/src/lib.rs:117 | 2 | 0 | 3 | unset (None) | string | no | no | no | no |  |
| LARP_SHADER_NAMES | LIVE | crates/larp-gpu/src/cardzones.rs:1012 | 1 | 0 | 1 | unset (None) | string | no | no | no | no |  |
| LARP_SHADER_OPT | LIVE | crates/larp-shader/src/lib.rs:118 | 2 | 0 | 4 | unset (None) | string | no | no | no | no |  |
| LARP_SHADER_REPLACE | LIVE | crates/larp-gpu/src/shader_replace.rs:259 | 2 | 0 | 5 | unset (None) | float/path | no | no | no | yes |  |
| LARP_SHADER_SAVE | LIVE | crates/larp-gpu/src/pipeline.rs:178 | 1 | 0 | 1 | unset (None) | path | no | yes | no | no |  |
| LARP_SHADER_SAVE_ONLY | LIVE | crates/larp-gpu/src/pipeline.rs:175 | 1 | 0 | 1 | true | string | no | yes | no | no |  |
| LARP_SHARPENING | LIVE | crates/larp-game/src/settings.rs:550 | 1 | 2 | 0 | settings table (file/menu/title value) | setting | yes | no | no | no |  |
| LARP_SHARPEN_MODE | LIVE | crates/larp-gpu/src/sharpen.rs:131 | 1 | 0 | 6 | unset (None) | string | yes | no | no | yes |  |
| LARP_SHIFT_CLAMP | DEV-ONLY | crates/larp-core/src/sense.rs:84 | 1 | 3 | 1 | unset (None) | string | yes | no | no | no | gate: LARP_DEV=1 (else removed from env by sense::scrub_env, crates/larp-core/src/sense.rs:120) |
| LARP_SKIP_BINK | LIVE | crates/larp-hle/src/modules/bink.rs:133 | 1 | 0 | 4 | unset (None) | string | yes | yes | no | yes |  |
| LARP_SKIP_INTRO | LIVE | crates/larp-hle/src/modules/bink.rs:134 | 1 | 0 | 2 | off | bool | yes | no | no | no |  |
| LARP_SKIP_PIPELINES | LIVE | crates/larp-gpu/src/pipeline.rs:650 | 1 | 0 | 3 | type default | string | yes | no | no | no |  |
| LARP_SKODAR_AUTO | LIVE | crates/larp-gpu/src/skodar.rs:175 | 1 | 0 | 2 | unset (None) | bool | no | yes | no | no |  |
| LARP_SKODAR_PATH | DUPLICATE | crates/larp-gpu/src/skodar.rs:67 | 1 | 0 | 2 | unset (None) | path | no | no | no | no | alias group: crates/larp-gpu/src/skodar.rs:67 [LARP_SKODAR_PATH, LARP_STREAMLINE_PATH, LARP_STREAMLINE_DIR] |
| LARP_SLFG_CAMERA | LIVE | crates/larp-gpu/src/dlssfg.rs:916 | 1 | 0 | 1 | unset (None) | int | yes | yes | no | no |  |
| LARP_SLFG_DILATED | LIVE | crates/larp-gpu/src/dlssfg.rs:916 | 1 | 0 | 1 | unset (None) | int | yes | no | no | no |  |
| LARP_SLFG_JITTERED | LIVE | crates/larp-gpu/src/dlssfg.rs:916 | 1 | 0 | 1 | unset (None) | int | yes | no | no | no |  |
| LARP_SM610_SDK | LIVE | crates/larp-gpu/src/posfetch.rs:61 | 1 | 0 | 3 | unset (None) | path | no | no | no | yes |  |
| LARP_STACKS | LIVE | crates/larp-gpu/src/cpusample.rs:171 | 2 | 0 | 5 | unset (None) | string | no | no | no | no |  |
| LARP_STACKS_AT_KILL | LIVE | crates/larp-loader/src/crash.rs:392 | 1 | 0 | 1 | off | bool | no | no | no | no |  |
| LARP_STALL_S | LIVE | crates/larp-gpu/src/stall.rs:244 | 1 | 0 | 4 | 20 | bool | no | no | no | no |  |
| LARP_STREAMED_FINAL_CHECK | LIVE | crates/larp-gpu/src/finals.rs:651 | 1 | 0 | 5 | unset (None) | string | no | no | no | no |  |
| LARP_STREAMLINE_DIR | DUPLICATE | crates/larp-gpu/src/skodar.rs:67 | 3 | 0 | 2 | unset (None) | path | yes | no | no | yes | alias group: crates/larp-gpu/src/skodar.rs:67 [LARP_SKODAR_PATH, LARP_STREAMLINE_PATH, LARP_STREAMLINE_DIR] |
| LARP_STREAMLINE_LOG | LIVE | crates/larp-gpu/src/skodar.rs:223 | 1 | 0 | 0 | off | bool | no | no | no | no |  |
| LARP_STREAMLINE_PATH | DUPLICATE | crates/larp-gpu/src/skodar.rs:67 | 1 | 0 | 1 | unset (None) | path | no | no | no | no | alias group: crates/larp-gpu/src/skodar.rs:67 [LARP_SKODAR_PATH, LARP_STREAMLINE_PATH, LARP_STREAMLINE_DIR] |
| LARP_STREAM_AUTO | LIVE | crates/larp-gpu/src/pager.rs:192 | 1 | 0 | 4 | off | bool | no | yes | no | no |  |
| LARP_STRETCH | LIVE | crates/larp-gpu/src/planes.rs:336 | 1 | 0 | 1 | off | bool | yes | no | no | no |  |
| LARP_SUBMIT_SPLIT | LIVE | crates/larp-gpu/src/queue.rs:325 | 1 | 0 | 3 | 0 | string | yes | yes | no | no |  |
| LARP_SUBMIT_TIMES | LIVE | crates/larp-gpu/src/submitzones.rs:127 | 1 | 0 | 8 | off | bool | yes | yes | no | no |  |
| LARP_SUBRENDER_WORKERS | LIVE | apps/larp/src/subrender.rs:628 | 1 | 0 | 4 | unset (None) | string | no | no | no | no |  |
| LARP_TEST | TEST-ONLY | crates/larp-core/src/switch.rs:99 | 0 | 1 | 0 | - | - | no | no | no | no |  |
| LARP_TEST_CPU_SAMPLE_FILE | TEST-ONLY | crates/larp-gpu/src/cpusample/tests.rs:523 | 0 | 1 | 0 | - | - | no | no | no | no |  |
| LARP_TEXTURE_DETAIL | LIVE | crates/larp-game/src/settings.rs:644 | 1 | 0 | 0 | settings table (file/menu/title value) | setting | no | no | no | no |  |
| LARP_TEX_BLOCK_MB | LIVE | crates/larp-gpu/src/texheap.rs:105 | 1 | 0 | 2 | BLOCK | string | no | yes | no | no |  |
| LARP_THREADS_AUTO | LIVE | crates/larp-gpu/src/cpus.rs:229 | 1 | 0 | 9 | true | int | no | no | no | no |  |
| LARP_TILE_ALLOC_PATCH | LIVE | crates/larp-shader/src/lib.rs:119 | 2 | 0 | 1 | unset (None) | string | yes | yes | no | no |  |
| LARP_TILE_BALANCE_CAP | LIVE | crates/larp-shader/src/lib.rs:120 | 2 | 0 | 3 | unset (None) | string | yes | no | no | no |  |
| LARP_TINT_FIX | LIVE | apps/larp/src/tintfix.rs:82 | 1 | 0 | 5 | off | bool | no | yes | no | no |  |
| LARP_TITLE_WATCHDOG | LIVE | apps/larp/src/run.rs:550 | 1 | 0 | 4 | unset (None) | bool | no | no | no | no |  |
| LARP_TRACY_FINE | LIVE | crates/larp-tracy/src/lib.rs:82 | 1 | 0 | 4 | off | bool | no | no | no | no |  |
| LARP_TRACY_WAIT | LIVE | crates/larp-tracy/src/lib.rs:55 | 1 | 0 | 2 | unset (None) | float | no | no | no | no |  |
| LARP_TRAINER | LIVE | crates/larp-hle/src/modules/gameinput.rs:1927 | 1 | 0 | 3 | off | bool | yes | yes | no | no | legacy alias DARNER_TRAINER also read |
| LARP_UPSCALER | DUPLICATE | crates/larp-game/src/settings.rs:511 | 2 | 0 | 10 | settings table (file/menu/title value) / true | bool/setting | yes | no | no | no | DIFFERENT DEFAULTS: crates/larp-game/src/settings.rs:511=settings table (file/menu/title value); crates/larp-gpu/src/dlss.rs:62=true |
| LARP_UPSCALER_SCALE | LIVE | crates/larp-game/src/settings.rs:528 | 1 | 4 | 0 | settings table (file/menu/title value) | setting | yes | yes | no | no |  |
| LARP_URGENT_THREADS | DEAD | crates/larp-hle/src/modules/recordside.rs:701 | 0 | 0 | 1 | - | - | no | no | no | no |  |
| LARP_VEHICLE_AUTO_CENTER | LIVE | crates/larp-hle/src/vehicle.rs:118 | 1 | 0 | 1 | unset (None) | string | yes | no | no | yes |  |
| LARP_VERSION | LIVE | crates/larp-hle/src/settings/menu.rs:105 | 1 | 0 | 1 | unset (None) | path | yes | no | no | yes |  |
| LARP_VIBRANCE | LIVE | crates/larp-gpu/src/postfx.rs:151 | 1 | 5 | 2 | -1.0..=1.0, DEFAULT.vibrance | float | yes | no | no | yes |  |
| LARP_VIBRANCE_BALANCE | LIVE | crates/larp-gpu/src/postfx.rs:137 | 2 | 2 | 2 | unset (None) | float/string | yes | no | no | no |  |
| LARP_VIEW_FINISH_GUARD | LIVE | apps/larp/src/heap_events/view_guard.rs:375 | 1 | 0 | 9 | unset (None) | bool | no | yes | no | no |  |
| LARP_VIEW_HEAP | LIVE | crates/larp-gpu/src/descriptor/host.rs:307 | 1 | 0 | 1 | unset (None) | string | no | no | no | no |  |
| LARP_VIEW_HEAP_SIZE | NOT-ENV | apps/larp/build.rs:213 | 0 | 0 | 1 | - | - | no | no | no | no |  |
| LARP_VIEW_LIMIT | LIVE | apps/larp/src/main.rs:234 | 1 | 0 | 1 | unset (None) | string | no | no | no | no |  |
| LARP_VOICE_LOG | LIVE | crates/larp-hle/src/modules/audio.rs:1638 | 1 | 0 | 3 | unset (None) | string | no | no | no | no |  |
| LARP_VRS | LIVE | crates/larp-gpu/src/vrs.rs:35 | 1 | 0 | 7 | unset (None) | string | yes | yes | no | no |  |
| LARP_W32_DST_READS | LIVE | crates/larp-shader/src/lib.rs:121 | 2 | 0 | 4 | unset (None) | bool/string | no | yes | no | no |  |
| LARP_WAIT_SPIN_US | LIVE | crates/larp-hle/src/modules/waits.rs:60 | 1 | 0 | 3 | unset (None) | string | no | no | no | no |  |
| LARP_WARM | LIVE | crates/larp-gpu/src/pipeline/make.rs:1048 | 1 | 0 | 3 | type default | bool | no | no | no | no |  |
| LARP_WARM_ROOT_SKIP | LIVE | crates/larp-gpu/src/pipeline/blobs.rs:417 | 1 | 0 | 1 | off | bool | no | yes | no | no |  |
| LARP_WARP | LIVE | crates/larp-shader/src/emit/host.rs:67 | 1 | 0 | 1 | off | bool | no | no | no | no |  |
| LARP_WATCH_PICKS | LIVE | crates/larp-gpu/src/pickwatch.rs:75 | 1 | 0 | 5 | unset (None) | string | no | no | no | no |  |
| LARP_WATER_CLEAR | LIVE | apps/larp/src/copyback.rs:287 | 1 | 0 | 4 | on | bool | no | yes | no | no |  |
| LARP_WCHEAP_FINAL_CHECK | LIVE | crates/larp-gpu/src/finals.rs:656 | 1 | 0 | 5 | unset (None) | string | no | no | no | no |  |
| LARP_WC_KEEP | LIVE | crates/larp-gpu/src/wcdemand.rs:196 | 1 | 0 | 6 | unset (None) | bool | yes | yes | no | no |  |
| LARP_WC_KEEP_MB | LIVE | crates/larp-gpu/src/wcdemand.rs:224 | 1 | 0 | 2 | 64 | int | yes | no | no | no |  |
| LARP_WEATHER_FIX | LIVE | apps/larp/src/weather.rs:1085 | 1 | 0 | 2 | unset (None) | bool | no | yes | no | no |  |
| LARP_WHEEL_SCROLL_INVERT | LIVE | crates/larp-hle/src/modules/gameinput/mouse.rs:287 | 1 | 0 | 0 | off | bool | yes | no | no | no | legacy alias DARNER_WHEEL_SCROLL_INVERT also read |
| LARP_WINE_NO_SPARSE | LIVE | crates/larp-gpu/src/sparse.rs:222 | 1 | 0 | 3 | off | bool | no | no | no | no |  |
| LARP_WORKER_STACK_MB | LIVE | crates/larp-gpu/src/pipeline/make.rs:1431 | 1 | 0 | 1 | unset (None) | int | no | no | no | no |  |
| LARP_WRITERS | LIVE | crates/larp-gpu/src/writers.rs:120 | 1 | 0 | 4 | off | bool | no | no | no | no |  |
| LARP_X | PLACEHOLDER | crates/larp-core/src/switch.rs:5 | 0 | 0 | 1 | - | - | no | no | no | no |  |
| LARP_XMA_CARRY | LIVE | crates/larp-hle/src/modules/audio.rs:576 | 1 | 0 | 11 | off | bool | yes | yes | no | no |  |
| LARP_XMA_DUMP | LIVE | crates/larp-hle/src/modules/audio.rs:1615 | 1 | 0 | 1 | unset (None) | string | no | no | no | no |  |
| LARP_XMA_HOLD_MS | LIVE | crates/larp-hle/src/modules/audio.rs:573 | 1 | 0 | 15 | off | bool | yes | no | no | no |  |
| LARP_XMA_KEEP_DRY | LIVE | crates/larp-hle/src/modules/audio.rs:577 | 1 | 0 | 6 | off | bool | yes | no | no | no |  |
| LARP_XMA_PAD_END | LIVE | crates/larp-hle/src/modules/audio.rs:580 | 1 | 0 | 7 | off | bool | yes | no | no | no |  |
| LARP_XMA_PRIORITY | DEAD | crates/larp-hle/src/modules/audio.rs:1684 | 0 | 0 | 1 | - | - | no | no | no | no |  |
| LARP_XMA_REFERENCE | TEST-ONLY | crates/larp-formats/src/xma.rs:2330 | 0 | 1 | 1 | - | - | no | no | no | no |  |
| LARP_XMA_REFILL | LIVE | crates/larp-hle/src/modules/audio.rs:574 | 1 | 0 | 5 | off | bool | yes | no | no | no |  |
| LARP_XMA_STREAMS | TEST-ONLY | crates/larp-formats/src/xma.rs:2285 | 0 | 1 | 2 | - | - | no | no | no | no |  |

Git signal: 8 commits total (squashed release imports); crates/larp-gpu/src/perf_flags.rs touched by 1 (fb2de76); crates/larp-game/src/settings.rs by 4; `git log --oneline | grep -iE 'LARP_|flag|switch|default' | wc -l` = 0.
