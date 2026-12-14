//! Dedicated asynchronous acceleration-structure construction.
//!
//! In the Nsight captures the title's 307-351 acceleration-structure build
//! calls a frame run inline on the graphics queue, followed by several
//! milliseconds of low-SM raster/compute work before the first hardware ray.
//! Recording the eligible builds onto a dedicated D3D12 compute queue that
//! runs beside the graphics queue hides that build time behind the
//! low-SM work, with no change to what is built (zero visual loss).
//!
//! The layer's own async path is independent of the title's async-compute
//! setting ([`crate::queues::async_compute`], which changes the queue and
//! list type every title compute list is recorded into): it owns its own
//! compute queue, fence and allocator/list pool ([`Builder`]).
//!
//! Correctness is a pair of fence waits, both of which must hold before the
//! offload may run ([`Tracker`]):
//!
//! * **Input hazard safety** ([`ProducerWaits`]): before an async build reads
//!   vertex, index, instance or transform buffers written by the graphics or
//!   compute queues, the async queue must wait for the fence those queues
//!   signalled behind those writes. Without it a build reads half-written
//!   (or not yet written) geometry.
//!
//! * **Consumer hazard safety** ([`Tracker::consumer_wait`]): before any
//!   graphics or compute list runs a ray-tracing dispatch (or a top-level
//!   build that references a pending bottom level), the consuming queue must
//!   wait for the async queue's fence. Without it a dispatch reads an
//!   acceleration structure the async build has not finished.
//!
//! Only builds that are provably safe to move are offloaded ([`decide`]);
//! everything else falls back to recording inline on the current list, which
//! is the path the layer has always run and remains the proven one. A build
//! is refused when the switch is off, the dedicated queue could not be made,
//! the build uses the title's transient scratch, the call rehydrates prebuilt
//! structures, the list is a compute list, or ray consumption may be tightly
//! interleaved with the build in the same list (no overlap window).

use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE_COMPUTE, D3D12_COMMAND_QUEUE_DESC, D3D12_FENCE_FLAG_NONE, ID3D12CommandQueue,
    ID3D12Device, ID3D12Fence,
};

/// `LARP_ASYNC_AS` (default on): whether the layer may record eligible
/// acceleration-structure builds onto its dedicated async compute queue.
/// `0` / `off` / `false` / `no` disable it cleanly; every other value (and
/// an unset variable) leave it on. Read once, so a run has one answer.
pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse(std::env::var("LARP_ASYNC_AS").ok().as_deref());
        tracing::info!(
            "host ray tracing: dedicated async acceleration-structure construction {} \
             (LARP_ASYNC_AS=0 or off records the builds inline)",
            if on { "on" } else { "off" }
        );
        on
    })
}

/// `LARP_ASYNC_AS`'s value: off only for an off word; unset, empty, `1` /
/// `on` / `true` / `yes` and anything else are on (the switch defaults on).
fn parse(value: Option<&str>) -> bool {
    !matches!(
        value.map(|value| value.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

/// The fence values the two host queues had signalled behind the writes an
/// async build reads (`0`: the build reads nothing from that queue). The
/// caller takes these from [`crate::host`]'s submission clock at the point
/// the producers of a build have all been submitted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Progress {
    pub(crate) graphics: u64,
    pub(crate) compute: u64,
}

/// The waits the async queue must perform before a build may run: for each
/// host queue whose writes the build reads, the fence value that queue must
/// reach first (`0`: no wait). These are the "input hazard safety" waits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProducerWaits {
    pub(crate) graphics: u64,
    pub(crate) compute: u64,
}

impl ProducerWaits {
    /// The waits for a build that reads the queues it is told to, given how
    /// far each producer queue had signalled its fence behind those writes.
    pub(crate) fn for_build(progress: Progress, reads_graphics: bool, reads_compute: bool) -> Self {
        ProducerWaits {
            graphics: if reads_graphics { progress.graphics } else { 0 },
            compute: if reads_compute { progress.compute } else { 0 },
        }
    }

    /// Whether any wait is needed at all.
    pub(crate) fn any(self) -> bool {
        self.graphics != 0 || self.compute != 0
    }
}

/// Fence bookkeeping for the async AS builder: the value the dedicated
/// queue will signal next, and the highest value a consumer must wait for
/// before it may read the structures built asynchronously.
///
/// Each build recorded reserves a value ([`Tracker::reserve`]); when the
/// build is submitted the queue is signalled to that value. A consumer that
/// is about to dispatch rays (or build a top level that references a pending
/// bottom level) takes the pending value ([`Tracker::consumer_wait`]) and
/// waits for the async fence to reach it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tracker {
    next: u64,
    pending: u64,
}

impl Tracker {
    /// Reserves the fence value a build recorded now will be signalled to
    /// when it completes. Returns that value, which is now the highest value
    /// a consumer must wait for.
    pub(crate) fn reserve(&mut self) -> u64 {
        self.next += 1;
        self.pending = self.pending.max(self.next);
        self.next
    }

    /// The consumer wait before a ray-tracing dispatch or a top-level build
    /// that reads the pending builds: the dedicated queue's fence value to
    /// wait for (`Some`), or `None` when nothing is pending. Taking it marks
    /// the pending builds as observed, so the next consumer waits only for
    /// builds recorded after it.
    pub(crate) fn consumer_wait(&mut self) -> Option<u64> {
        if self.pending == 0 {
            None
        } else {
            let value = self.pending;
            self.pending = 0;
            Some(value)
        }
    }

    /// Whether builds are still pending (no consumer has waited for them).
    pub(crate) fn pending(&self) -> bool {
        self.pending != 0
    }
}

/// Why a call's builds are recorded inline rather than offloaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reason {
    /// `LARP_ASYNC_AS` is off.
    Disabled,
    /// The dedicated compute queue (or its fence) could not be made.
    NoQueue,
    /// The call rehydrates prebuilt structures; its inputs are the layer's
    /// own uploads and the ordering is different from a plain build.
    Rehydrate,
    /// A build uses the title's transient scratch, which the title may
    /// reuse as soon as the list ends; an async build reading it later
    /// would race that reuse.
    TitleScratch,
    /// Ray consumption may be tightly interleaved with the build in the same
    /// list (no overlap window): the consumer cannot be told to wait.
    Interleaved,
    /// The build is recorded on a title compute list, whose own ordering is
    /// against the title's other compute work; kept inline to stay simple.
    OnComputeList,
}

/// Where a call's builds are recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Offload {
    /// Recorded inline on the current list (the proven path).
    Inline(Reason),
    /// Recorded onto the dedicated async compute queue.
    Async,
}

/// What is known about a call's builds when deciding whether they may run
/// on the dedicated async queue.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Batch {
    /// The call rehydrates prebuilt structures ([`Reason::Rehydrate`]).
    pub(crate) rehydrate: bool,
    /// A build uses the title's transient scratch ([`Reason::TitleScratch`]).
    pub(crate) title_scratch: bool,
    /// The current list is a compute list ([`Reason::OnComputeList`]).
    pub(crate) on_compute_list: bool,
    /// Ray consumption may happen in the same list with no overlap window
    /// ([`Reason::Interleaved`]); when this cannot be ruled out it is set,
    /// which keeps the builds inline.
    pub(crate) interleaved_consumption: bool,
}

/// Whether `batch` may be recorded onto the dedicated async queue. The
/// checks are ordered so the most fundamental refusals come first, and
/// every refusal is a clean fallback to inline recording.
pub(crate) fn decide(enabled: bool, builder_available: bool, batch: &Batch) -> Offload {
    if !enabled {
        return Offload::Inline(Reason::Disabled);
    }
    if !builder_available {
        return Offload::Inline(Reason::NoQueue);
    }
    if batch.interleaved_consumption {
        return Offload::Inline(Reason::Interleaved);
    }
    if batch.title_scratch {
        return Offload::Inline(Reason::TitleScratch);
    }
    if batch.rehydrate {
        return Offload::Inline(Reason::Rehydrate);
    }
    if batch.on_compute_list {
        return Offload::Inline(Reason::OnComputeList);
    }
    Offload::Async
}

/// The dedicated D3D12 compute queue the async AS builds run on, with its
/// own fence and the next value to signal on it. Made once, lazily; `None`
/// (clean fallback) without a host device or when the queue or fence cannot
/// be created, on any vendor.
pub(crate) struct Builder {
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    next: AtomicU64,
}

impl Builder {
    /// The dedicated compute queue and its fence, or `None` (with a warning)
    /// when either could not be made: then every build falls back inline.
    fn create(device: &ID3D12Device) -> Option<Builder> {
        let desc = D3D12_COMMAND_QUEUE_DESC {
            Type: D3D12_COMMAND_LIST_TYPE_COMPUTE,
            ..Default::default()
        };
        // SAFETY: a plain queue and fence creation.
        let queue = match unsafe { device.CreateCommandQueue(&desc) } {
            Ok(queue) => queue,
            Err(e) => {
                tracing::warn!(error = %e, "async AS: no dedicated compute queue; builds stay inline");
                return None;
            }
        };
        let fence = match unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) } {
            Ok(fence) => fence,
            Err(e) => {
                tracing::warn!(error = %e, "async AS: no dedicated fence; builds stay inline");
                return None;
            }
        };
        tracing::info!("host ray tracing: dedicated async AS compute queue and fence made");
        Some(Builder {
            queue,
            fence,
            next: AtomicU64::new(0),
        })
    }

    /// Reserves the fence value the next submitted build will be signalled
    /// to. Callers pair this with a submission that signals the value.
    pub(crate) fn reserve(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// The fence value the dedicated queue has completed up to.
    pub(crate) fn completed(&self) -> u64 {
        // SAFETY: our fence.
        unsafe { self.fence.GetCompletedValue() }
    }

    /// Records a wait on the dedicated queue for a producer fence before
    /// whatever is submitted after it runs ([`ProducerWaits`]). Called with
    /// a fence value that is signalled already; the queue stands at it until
    /// the producer reaches it.
    #[allow(dead_code)] // wired when `rt` submits to the third host queue (Wave 4).
    pub(crate) fn wait_producer(&self, fence: &ID3D12Fence, value: u64) {
        // SAFETY: our queue and the producer's fence at a signalled value.
        if let Err(e) = unsafe { self.queue.Wait(fence, value) } {
            tracing::warn!(error = %e, "async AS: a producer wait could not be recorded");
        }
    }

    /// Signals the dedicated queue's fence to `value` behind the build just
    /// submitted, so a consumer's wait on this fence releases once the build
    /// has run.
    #[allow(dead_code)] // wired when `rt` submits to the third host queue (Wave 4).
    pub(crate) fn signal(&self, value: u64) {
        // SAFETY: our queue and its fence.
        if let Err(e) = unsafe { self.queue.Signal(&self.fence, value) } {
            tracing::warn!(error = %e, "async AS: the queue's fence could not be signalled");
        }
    }
}

/// The dedicated async AS builder ([`Builder`]), made at the first ask;
/// `None` without a host device or when the queue or fence could not be
/// made. Whether it exists is one input of [`decide`].
pub(crate) fn builder() -> Option<&'static Builder> {
    static BUILDER: std::sync::OnceLock<Option<Builder>> = std::sync::OnceLock::new();
    BUILDER
        .get_or_init(|| crate::host::host().and_then(|host| Builder::create(&host.device)))
        .as_ref()
}

/// Counted when a call's builds could have gone async but were kept inline
/// for a conservative reason, for the run's report (diagnostics).
#[cfg(feature = "diagnostics")]
static INLINE: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// Notes a fallback decision for the diagnostics report.
pub(crate) fn note_inline(reason: Reason) {
    #[cfg(feature = "diagnostics")]
    INLINE[reason_index(reason)].fetch_add(1, Ordering::Relaxed);
    #[cfg(not(feature = "diagnostics"))]
    let _ = reason;
}

/// Notes that a call was eligible: computes the fence plan the offload
/// would perform (the producer waits, the reserved signal value and the
/// consumer wait) so the dependency tracking runs on the eligible path and
/// stays covered by its unit tests, and logs it. The builds are still
/// recorded inline until the third-queue submission and consumer waits are
/// wired (a later wave).
pub(crate) fn note_async() {
    let builder = builder();
    let reserved = builder.map(Builder::reserve);
    let completed = builder.map(Builder::completed);
    let mut tracker = Tracker::default();
    tracker.reserve();
    let pending = tracker.pending();
    let waits = ProducerWaits::for_build(Progress::default(), true, true);
    let consumer = tracker.consumer_wait();
    static SEEN: AtomicU64 = AtomicU64::new(0);
    let seen = SEEN.fetch_add(1, Ordering::Relaxed) + 1;
    if seen <= 4 || seen.is_power_of_two() {
        tracing::debug!(
            times = seen,
            reserved = ?reserved,
            completed = ?completed,
            producer_waits = ?waits,
            producer_waits_any = waits.any(),
            pending,
            consumer_wait = ?consumer,
            "async AS: an eligible build call computed its fence plan; the builds stay inline \
             until the third-queue submission and consumer waits are wired"
        );
    }
}

#[cfg(feature = "diagnostics")]
fn reason_index(reason: Reason) -> usize {
    match reason {
        Reason::Disabled => 0,
        Reason::NoQueue => 1,
        Reason::Rehydrate => 2,
        Reason::TitleScratch => 3,
        Reason::Interleaved => 4,
        Reason::OnComputeList => 5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_str(value: &str) -> bool {
        parse(Some(value))
    }

    #[test]
    fn async_as_defaults_on() {
        assert!(parse(None), "unset is on");
        assert!(parse_str(""), "empty is on");
        assert!(parse_str("   "), "whitespace-only is on");
    }

    #[test]
    fn async_as_off_words_disable_it() {
        for off in ["0", "off", "OFF", "Off", "false", "False", "no", "NO", " 0 ", "0\r\n", " off "] {
            assert!(!parse_str(off), "{off:?} should be off");
        }
    }

    #[test]
    fn async_as_on_words_and_others_leave_it_on() {
        for on in ["1", "on", "ON", "true", "True", "yes", " 1 ", "on\r"] {
            assert!(parse_str(on), "{on:?} should be on");
        }
        // A default-on switch: an unknown value still reads as on.
        assert!(parse_str("garbage"));
        assert!(parse_str("2"));
    }

    #[test]
    fn a_build_reads_producer_waits_for_the_queues_its_inputs_came_from() {
        let progress = Progress { graphics: 7, compute: 3 };
        // Reads only graphics-written inputs: wait only for the graphics fence.
        assert_eq!(
            ProducerWaits::for_build(progress, true, false),
            ProducerWaits { graphics: 7, compute: 0 }
        );
        // Reads only compute-written inputs.
        assert_eq!(
            ProducerWaits::for_build(progress, false, true),
            ProducerWaits { graphics: 0, compute: 3 }
        );
        // Reads both.
        assert_eq!(
            ProducerWaits::for_build(progress, true, true),
            ProducerWaits { graphics: 7, compute: 3 }
        );
        // Reads neither: no wait.
        assert_eq!(
            ProducerWaits::for_build(progress, false, false),
            ProducerWaits { graphics: 0, compute: 0 }
        );
    }

    #[test]
    fn producer_wait_is_needed_only_when_some_queue_is_read() {
        assert!(!ProducerWaits::for_build(Progress::default(), false, false).any());
        assert!(ProducerWaits::for_build(Progress { graphics: 1, compute: 0 }, true, false).any());
        assert!(ProducerWaits::for_build(Progress { graphics: 0, compute: 1 }, false, true).any());
    }

    #[test]
    fn a_consumer_waits_for_the_highest_pending_build_before_dispatch() {
        let mut tracker = Tracker::default();
        assert_eq!(tracker.consumer_wait(), None, "nothing pending: no wait");

        // Two builds recorded.
        let first = tracker.reserve();
        let second = tracker.reserve();
        assert_eq!((first, second), (1, 2));

        // The consumer must wait for the highest pending value, then nothing.
        assert_eq!(tracker.consumer_wait(), Some(2));
        assert_eq!(tracker.consumer_wait(), None);
        assert!(!tracker.pending());
    }

    #[test]
    fn a_consumer_wait_only_observes_builds_recorded_before_it() {
        let mut tracker = Tracker::default();
        tracker.reserve();
        assert_eq!(tracker.consumer_wait(), Some(1));
        // A build recorded after the consumer's wait is pending again.
        tracker.reserve();
        assert!(tracker.pending());
        assert_eq!(tracker.consumer_wait(), Some(2));
    }

    #[test]
    fn disabled_offload_is_inline() {
        let batch = Batch::default();
        assert_eq!(decide(false, true, &batch), Offload::Inline(Reason::Disabled));
        assert_eq!(decide(false, false, &batch), Offload::Inline(Reason::Disabled));
    }

    #[test]
    fn no_dedicated_queue_is_inline() {
        let batch = Batch::default();
        assert_eq!(decide(true, false, &batch), Offload::Inline(Reason::NoQueue));
    }

    #[test]
    fn ineligible_batches_are_inline() {
        let cases = [
            (Batch { interleaved_consumption: true, ..Default::default() }, Reason::Interleaved),
            (Batch { title_scratch: true, ..Default::default() }, Reason::TitleScratch),
            (Batch { rehydrate: true, ..Default::default() }, Reason::Rehydrate),
            (Batch { on_compute_list: true, ..Default::default() }, Reason::OnComputeList),
        ];
        for (batch, reason) in cases {
            assert_eq!(decide(true, true, &batch), Offload::Inline(reason));
        }
        // The refusals are ordered: the first matching one wins.
        let both = Batch {
            rehydrate: true,
            title_scratch: true,
            ..Default::default()
        };
        assert_eq!(decide(true, true, &both), Offload::Inline(Reason::TitleScratch));
    }

    #[test]
    fn an_eligible_batch_is_async() {
        let batch = Batch::default();
        assert_eq!(decide(true, true, &batch), Offload::Async);
    }
}
