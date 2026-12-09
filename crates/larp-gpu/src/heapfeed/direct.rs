//! `LARP_HEAP_DIRECT=1`: the fed heap's card buffer in card memory the CPU
//! maps (GPU_UPLOAD, `Shadow::fed_copy`), and an announcement written into
//! it in place where that is as safe as the queued copy it replaces.
//!
//! The queued copy (`Feed::queue`) puts the bytes up on the copy queue just
//! ahead of the next submission, and every submission waits for the copy
//! queue (`Host::behind_copies`): 3.6 ms of the graphics queue's idle a
//! frame in the audit's scene (`docs/rewrite-assessment.md`, section 6).
//! Written in place, the bytes need no copy and no wait.
//!
//! Per [`SPAN`]-byte stripe of the heap, two marks, each a submission
//! number:
//! - `COPY`: the newest submission a queued copy into the stripe goes (or
//!   went) ahead of. Its copy has run once that submission has finished
//!   (`crate::host::finished`). Until then a write in place could be
//!   overwritten by that older copy, so the stripe is queued.
//! - `DIRECT`: the first submission that can see the stripe's newest write
//!   in place (the next one at the write). While that submission runs, a
//!   write in place could change bytes it reads, so the stripe is queued
//!   instead, as today: its copy lands ahead of the next submission.
//!
//! The title itself orders its writes after its fences, as on the console,
//! where the CPU writes this memory directly; the marks only keep what the
//! layer adds (its own queued copies, its submissions' numbering) from
//! breaking that. Measured before this was written (`air.rs`): 0.36 % of
//! announcements touch a stripe a submission in flight was fed.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::lanes::SPAN;

/// `LARP_HEAP_DIRECT`: whether the fed heap is asked for in card memory the
/// CPU maps. On by default (`LARP_HEAP_DIRECT=0` for the copy queue as
/// before); a host without such memory feeds through the copy queue
/// whatever it says. Read once.
///
/// Why on: two unattended A/B sessions (`docs/rewrite-assessment.md`,
/// section 6): 36.09 -> 35.04 ms a frame, p95 42.7 -> 40.4 ms; the card
/// buffer against the model, 92 MiB compared, 0 bytes differ; the picture
/// checked by eye.
pub(crate) fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch::on_by_default("LARP_HEAP_DIRECT"))
}

struct Marks {
    copy: Box<[AtomicU64]>,
    direct: Box<[AtomicU64]>,
}

static MARKS: OnceLock<Marks> = OnceLock::new();

/// Writes in place and bytes, and announcements queued instead because of
/// a mark (copy pending, submission in flight), since the last line.
static COUNTS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// The heap's `heap_len` bytes went up whole by a queued copy (the first
/// fill): every stripe waits for it.
pub(super) fn start(heap_len: usize) {
    let stripes = heap_len.div_ceil(SPAN);
    let next = crate::host::started() + 1;
    let _ = MARKS.set(Marks {
        copy: (0..stripes).map(|_| AtomicU64::new(next)).collect(),
        direct: (0..stripes).map(|_| AtomicU64::new(0)).collect(),
    });
}

fn stripes_of(from: usize, to: usize) -> std::ops::RangeInclusive<usize> {
    from / SPAN..=(to - 1) / SPAN
}

/// Whether a write in place is safe for a stripe whose marks are `copy` and
/// `direct`, with submissions up to `started` sent and up to `finished`
/// done.
pub(crate) fn may_write(copy: u64, direct: u64, finished: u64, started: u64) -> bool {
    let copy_landed = copy <= finished;
    let seen_in_flight = direct > finished && direct <= started;
    copy_landed && !seen_in_flight
}

/// Heap offsets `[from, to)` (`from < to`): whether they may be written in
/// place now. Counted.
pub(super) fn may(from: usize, to: usize) -> bool {
    let Some(m) = MARKS.get() else { return false };
    let (finished, started) = (crate::host::finished(), crate::host::started());
    let mut copy_pending = false;
    let mut in_flight = false;
    for s in stripes_of(from, to) {
        let (Some(c), Some(d)) = (m.copy.get(s), m.direct.get(s)) else { return false };
        let (c, d) = (c.load(Relaxed), d.load(Relaxed));
        if !may_write(c, d, finished, started) {
            if c > finished {
                copy_pending = true;
            } else {
                in_flight = true;
            }
        }
    }
    // (Counted once, under the first reason.)
    if copy_pending {
        COUNTS[2].fetch_add(1, Relaxed);
        COUNTS[3].fetch_add((to - from) as u64, Relaxed);
    } else if in_flight {
        COUNTS[4].fetch_add(1, Relaxed);
        COUNTS[5].fetch_add((to - from) as u64, Relaxed);
    }
    !copy_pending && !in_flight
}

/// Heap offsets `[from, to)` were written in place: the next submission is
/// the first to see them.
pub(super) fn wrote(from: usize, to: usize) {
    COUNTS[0].fetch_add(1, Relaxed);
    COUNTS[1].fetch_add((to - from) as u64, Relaxed);
    let Some(m) = MARKS.get() else { return };
    let next = crate::host::started() + 1;
    for s in stripes_of(from, to) {
        if let Some(d) = m.direct.get(s) {
            d.fetch_max(next, Relaxed);
        }
    }
}

/// Heap offsets `[from, to)` were queued for a copy: it goes ahead of the
/// next submission at the earliest ([`sent`] gives the one it went with).
pub(super) fn queued(from: usize, to: usize) {
    let Some(m) = MARKS.get() else { return };
    let next = crate::host::started() + 1;
    for s in stripes_of(from, to) {
        if let Some(c) = m.copy.get(s) {
            c.fetch_max(next, Relaxed);
        }
    }
}

/// Submission `number`'s queued copies, heap offsets `at..at + len`.
pub(super) fn sent(queued: &[super::Queued], number: u64) {
    let Some(m) = MARKS.get() else { return };
    for q in queued.iter().filter(|q| q.len > 0) {
        for s in stripes_of(q.at as usize, (q.at + q.len) as usize) {
            if let Some(c) = m.copy.get(s) {
                c.fetch_max(number, Relaxed);
            }
        }
    }
}

/// Diagnostics (the card check, `heapfeed::check`): whether stripe `s`'s
/// last queued copy has run, so the card buffer holds what the feed put
/// there.
#[cfg(feature = "diagnostics")]
pub(super) fn copy_landed(s: usize) -> bool {
    MARKS.get().and_then(|m| m.copy.get(s)).is_some_and(|c| c.load(Relaxed) <= crate::host::finished())
}

/// The meter's line (`heapfeed::line`), when in use.
pub(super) fn line(frames: f64) {
    let c: [u64; 6] = std::array::from_fn(|i| COUNTS[i].swap(0, Relaxed));
    if MARKS.get().is_none() {
        return;
    }
    let all = c[0] + c[2] + c[4];
    tracing::info!(
        "the fed graphics heap written in place (LARP_HEAP_DIRECT) per frame: {:.0} ranges ({:.2} MB); queued instead, \
         a copy into the stripe still pending {:.1} ({:.3} MB), the stripe seen by a submission in flight {:.1} ({:.3} MB); \
         {:.2} % in place",
        c[0] as f64 / frames,
        c[1] as f64 / 1e6 / frames,
        c[2] as f64 / frames,
        c[3] as f64 / 1e6 / frames,
        c[4] as f64 / frames,
        c[5] as f64 / 1e6 / frames,
        if all == 0 { 0.0 } else { 100.0 * c[0] as f64 / all as f64 },
    );
}

#[cfg(test)]
mod tests {
    use super::may_write;

    #[test]
    fn a_pending_copy_keeps_the_stripe_queued() {
        // Copy goes ahead of submission 10; 9 finished: not yet run.
        assert!(!may_write(10, 0, 9, 9));
        assert!(!may_write(10, 0, 9, 12));
        // 10 finished: the copy has run.
        assert!(may_write(10, 0, 10, 12));
    }

    #[test]
    fn a_submission_in_flight_that_sees_the_stripe_keeps_it_queued() {
        // Written in place for submission 7, which is sent (started 7) and not finished (6).
        assert!(!may_write(0, 7, 6, 7));
        // Not yet sent: more writes for it are fine.
        assert!(may_write(0, 7, 6, 6));
        // Finished: fine.
        assert!(may_write(0, 7, 7, 9));
    }

    #[test]
    fn untouched_stripes_are_written_in_place() {
        assert!(may_write(0, 0, 0, 0));
        assert!(may_write(3, 2, 5, 8));
    }
}
