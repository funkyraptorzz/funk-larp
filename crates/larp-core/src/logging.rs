//! One tracing setup for every binary.
//!
//! Filter with `LARP_LOG` (falls back to `RUST_LOG`), e.g.
//! `LARP_LOG=larp_loader=trace,info`. A plain release build logs info
//! and above whatever the filter asks for; a build with the `diagnostics`
//! feature can log every level and by default logs the layer's own debug
//! lines too.
//!
//! Events are formatted on the calling thread and written to stderr by one
//! `larp-log` worker through a bounded queue, so a slow or stalled stderr
//! pipe never blocks a frame thread. When the queue is full, non-error
//! events are dropped and counted (the worker reports the count); errors
//! wait briefly for the worker and are written directly if it stalls. Set
//! `LARP_SYNC_LOG=1` to write each event synchronously for debugging.
//! Exits call [`flush`] or [`shutdown`]; native crash handlers call
//! [`wait_drained_lockfree`].
//!
//! # Levels
//!
//! - `error`: something failed and has consequences the layer cannot
//!   cover (the device is removed, a call with no fallback fails).
//! - `warn`: something went wrong or is not supported and the layer fell
//!   back in a way that may show (a feature refused, a file missing, a view
//!   left null). Once per kind, with a count if it repeats; never for an
//!   expected event.
//! - `info`, what a release build shows: what is running (build, console,
//!   title, device, the settings and switches in effect, the upscaler),
//!   milestones (the world is running, the title exited), and the periodic
//!   frame line with the presents' timing. A few dozen lines at the start,
//!   then a few lines each report.
//! - `debug`, what a diagnostics build shows: the periodic reports of
//!   counters, once-per-kind notes, the debugging switches' states, and
//!   events that come at most a few hundred times a run.
//! - `trace`: one line per object, call or frame beyond that; shown only
//!   when `LARP_LOG` asks for it.
//!
//! # Form
//!
//! - A message starts with its subject and a colon (`copy queue: ...`,
//!   `pipelines: ...`): the thing it is about, in plain words, not the
//!   module, which the target already names.
//! - Then what happened, in plain words. A report says what it counts and
//!   over what (`per frame`, `since the last line`).
//! - Every number has a label and a unit (`sent 12.3 MB/frame`,
//!   `waited 0.4 ms`); identifiers are fields (`hash=...`).
//! - No history and no commentary: no "as before", run names, or why the
//!   code is as it is. That is for comments.
//! - A count that shows a wrong premise when it is not 0 says `expected 0`.
//! - A long report continues on lines indented two spaces; no line much
//!   past 200 characters.

use std::io::{self, BufWriter, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// The most verbose level this build can log.
const CAP: LevelFilter = if cfg!(feature = "diagnostics") {
    LevelFilter::TRACE
} else {
    LevelFilter::INFO
};

/// The filter without `LARP_LOG`: info, and in a diagnostics build the
/// debug lines of the layer's own crates (every target starting `larp`).
const DEFAULT: &str = if cfg!(feature = "diagnostics") {
    "info,larp=debug"
} else {
    "info"
};

pub fn init() {
    let filter = std::env::var("LARP_LOG")
        .or_else(|_| std::env::var("RUST_LOG"))
        .ok()
        .and_then(|v| EnvFilter::try_new(v).ok())
        .unwrap_or_else(|| EnvFilter::new(DEFAULT));
    let writer = AsyncMakeWriter::new();
    let queue = writer.queue.clone();
    if with_writer(filter, writer).try_init().is_ok()
        && let Some(queue) = queue
    {
        let _ = ACTIVE_TX.set(queue);
    }
}

const QUEUE_CAP: usize = 1024;
const BATCH_SIZE: usize = 64;
const FLUSH_TIMEOUT: Duration = Duration::from_millis(500);
const ERROR_TIMEOUT: Duration = Duration::from_millis(250);

static ACTIVE_TX: OnceLock<Arc<Queue>> = OnceLock::new();

/// Drains events submitted before this call, bounded by a deadline: a
/// stalled pipe must not trap a panic hook or prevent process exit. Never
/// call this in an SEH handler (use [`wait_drained_lockfree`]).
pub fn flush() {
    if let Some(queue) = ACTIVE_TX.get()
        && queue.submitted.load(Ordering::Relaxed) & DIRECT_MODE == 0
    {
        queue.flush(FLUSH_TIMEOUT);
    }
}

/// Stops queueing and gives the worker one flush deadline to finish. This
/// may also run on the exit watchdog after a thread holding a lock was
/// killed; a repeated call does not wait again.
pub fn shutdown() {
    if let Some(queue) = ACTIVE_TX.get() {
        queue.shutdown(FLUSH_TIMEOUT);
    }
}

/// Best effort for native crash handlers: waits up to `max_ms` (at most
/// 150) for queued events to be written. Never allocates, locks, or sends
/// on the channel: the faulting thread could have interrupted any of those.
pub fn wait_drained_lockfree(max_ms: u64) {
    if let Some(queue) = ACTIVE_TX.get() {
        queue.wait_drained(Duration::from_millis(max_ms.min(150)));
    }
}

/// The `larp-log` worker's thread id, for exit code that ends other
/// threads: the global queue lives until process exit, and its worker
/// should finish any in-flight write rather than be terminated holding the
/// stderr lock.
#[cfg(windows)]
pub fn worker_thread_id() -> Option<u32> {
    use std::os::windows::io::{AsRawHandle, RawHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetThreadId(thread: RawHandle) -> u32;
    }
    let worker = ACTIVE_TX.get()?.worker.0.as_ref()?;
    // SAFETY: the global queue owns the live handle for the process lifetime.
    Some(unsafe { GetThreadId(worker.as_raw_handle()) })
}

enum LogMsg {
    Line(Vec<u8>),
    // The caller can reclaim an error still waiting in the queue on timeout.
    Error(Arc<Mutex<Option<Vec<u8>>>>),
    Flush(SyncSender<()>),
}

// Close admission in the same atomic operation that snapshots the count.
// No producer can slip a new event in between those two steps.
const DIRECT_MODE: u64 = 1 << 63;

thread_local! {
    // Only the exiting thread may resume stderr after a successful drain.
    // Other producers could be terminated while holding the stdio lock.
    static DIRECT_STDERR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

struct Queue {
    // Fields drop in order: close the channel before joining its reader.
    tx: SyncSender<LogMsg>,
    dropped: Arc<AtomicU64>,
    submitted: AtomicU64,
    written: Arc<AtomicU64>,
    worker: ShutdownGuard,
}

struct ShutdownGuard(Option<JoinHandle<()>>);

impl Drop for ShutdownGuard {
    fn drop(&mut self) {
        if let Some(worker) = self.0.take() {
            let _ = worker.join();
        }
    }
}

impl Queue {
    fn start(out: impl Write + Send + 'static) -> io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel(QUEUE_CAP);
        let dropped = Arc::new(AtomicU64::new(0));
        let count = dropped.clone();
        let written = Arc::new(AtomicU64::new(0));
        let completed = written.clone();
        let worker = thread::Builder::new()
            .name("larp-log".into())
            .spawn(move || drain(rx, &count, &completed, out))?;
        Ok(Self {
            tx,
            dropped,
            submitted: AtomicU64::new(0),
            written,
            worker: ShutdownGuard(Some(worker)),
        })
    }

    fn reserve(&self) -> bool {
        // Count before publishing to the channel, even if the producer is
        // preempted just as the worker starts writing to a blocked pipe.
        self.submitted
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n & DIRECT_MODE == 0).then_some(n + 1)
            })
            .is_ok()
    }

    fn enqueue_line(&self, buf: Vec<u8>) {
        if self.tx.try_send(LogMsg::Line(buf)).is_err() {
            self.submitted.fetch_sub(1, Ordering::Relaxed);
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn wait_drained(&self, timeout: Duration) -> bool {
        let mut target = self.submitted.load(Ordering::Relaxed) & !DIRECT_MODE;
        let start = Instant::now();
        while self.written.load(Ordering::Relaxed) < target {
            if start.elapsed() >= timeout {
                return false;
            }
            thread::yield_now();
            // A drop or fallback can cancel a reservation during the wait. Never
            // extend the deadline or chase new producers during a crash.
            target = target.min(self.submitted.load(Ordering::Relaxed) & !DIRECT_MODE);
        }
        true
    }

    fn shutdown(&self, timeout: Duration) {
        // Bypass the queue immediately. A repeated call (e.g. the watchdog)
        // must not wait again or touch stderr while the reader is stalled.
        if self.submitted.fetch_or(DIRECT_MODE, Ordering::Relaxed) & DIRECT_MODE == 0 {
            DIRECT_STDERR.set(self.wait_drained(timeout));
        }
    }

    fn flush(&self, timeout: Duration) -> bool {
        // Include waiting for a queue slot in the same deadline as the ack.
        let deadline = Instant::now() + timeout;
        let (ack, done) = mpsc::sync_channel(1);
        let mut msg = LogMsg::Flush(ack);
        loop {
            match self.tx.try_send(msg) {
                Ok(()) => {
                    return done
                        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                        .is_ok();
                }
                Err(TrySendError::Full(retry)) if Instant::now() < deadline => {
                    msg = retry;
                    thread::sleep(Duration::from_millis(1));
                }
                Err(_) => return false,
            }
        }
    }
}

type Direct = Box<dyn Fn(&[u8]) + Send + Sync>;

struct AsyncMakeWriter {
    queue: Option<Arc<Queue>>,
    // A synchronous write: without a worker, after shutdown on the exiting
    // thread, and for an error the stalled worker did not take in time.
    direct: Direct,
}

fn write_stderr(buf: &[u8]) {
    let _ = io::stderr().write_all(buf);
}

impl AsyncMakeWriter {
    fn new() -> Self {
        let queue = if crate::switch::on("LARP_SYNC_LOG") {
            None
        } else {
            match Queue::start(io::stderr()) {
                Ok(queue) => Some(Arc::new(queue)),
                Err(error) => {
                    eprintln!("logging: cannot start worker: {error}, continuing synchronously");
                    None
                }
            }
        };
        Self {
            queue,
            direct: Box::new(write_stderr),
        }
    }

    fn submit(&self, buf: Vec<u8>, urgent: bool) {
        let Some(queue) = &self.queue else {
            return (self.direct)(&buf);
        };
        if !queue.reserve() {
            if DIRECT_STDERR.get() {
                (self.direct)(&buf);
            }
            return;
        }
        if !urgent {
            queue.enqueue_line(buf);
            return;
        }

        let pending = Arc::new(Mutex::new(Some(buf)));
        let queued = queue.tx.try_send(LogMsg::Error(pending.clone())).is_ok();
        if !queued || !queue.flush(ERROR_TIMEOUT) {
            let buf = pending.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(buf) = buf {
                // The worker skips reclaimed errors. An error is never
                // dropped: write it as the synchronous logger did. Keep the
                // reservation until that write finishes.
                (self.direct)(&buf);
                queue.submitted.fetch_sub(1, Ordering::Relaxed);
            }
        }
    }
}

impl<'a> MakeWriter<'a> for AsyncMakeWriter {
    type Writer = LineWriter<'a>;

    fn make_writer(&'a self) -> Self::Writer {
        LineWriter {
            output: self,
            buf: Vec::with_capacity(256),
            urgent: false,
        }
    }

    fn make_writer_for(&'a self, meta: &tracing::Metadata<'_>) -> Self::Writer {
        let mut writer = self.make_writer();
        writer.urgent = *meta.level() == tracing::Level::ERROR;
        writer
    }
}

struct LineWriter<'a> {
    output: &'a AsyncMakeWriter,
    buf: Vec<u8>,
    urgent: bool,
}

impl Write for LineWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.buf.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for LineWriter<'_> {
    fn drop(&mut self) {
        if !self.buf.is_empty() {
            self.output.submit(std::mem::take(&mut self.buf), self.urgent);
        }
    }
}

fn drain(rx: Receiver<LogMsg>, dropped: &AtomicU64, written: &AtomicU64, out: impl Write) {
    let mut out = BufWriter::new(out);
    loop {
        let first = rx.recv().ok();
        let closed = first.is_none();
        let mut ack = None;
        let mut events = 0;
        for msg in first.into_iter().chain(rx.try_iter()).take(BATCH_SIZE) {
            match msg {
                LogMsg::Line(buf) => {
                    events += 1;
                    let _ = out.write_all(&buf);
                }
                LogMsg::Error(pending) => {
                    let Some(buf) = pending.lock().unwrap_or_else(|e| e.into_inner()).take() else {
                        continue;
                    };
                    events += 1;
                    let _ = out.write_all(&buf);
                    break;
                }
                LogMsg::Flush(done) => {
                    ack = Some(done);
                    break;
                }
            }
        }
        let count = dropped.swap(0, Ordering::Relaxed);
        if count != 0 {
            let notice = format!("[logging: dropped {count} events while output was slow]\n");
            let _ = out.write_all(notice.as_bytes());
        }
        let _ = out.flush();
        written.fetch_add(events, Ordering::Relaxed);
        if let Some(done) = ack {
            let _ = done.send(());
        }
        if closed {
            return;
        }
    }
}

fn with_writer(filter: EnvFilter, writer: AsyncMakeWriter) -> impl tracing::Subscriber + Send + Sync {
    tracing_subscriber::registry().with(CAP).with(filter).with(
        tracing_subscriber::fmt::layer()
            .with_target(true)
            .with_writer(writer),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;

    /// Everything written, shared with the test.
    #[derive(Clone, Default)]
    struct Capture(Arc<Mutex<Vec<u8>>>);

    impl Capture {
        fn text(&self) -> String {
            String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
        }
    }

    impl Write for Capture {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Blocks its first write until the test passes the gate twice.
    struct BlockOnce(Option<Arc<Barrier>>, Capture);

    impl Write for BlockOnce {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if let Some(gate) = self.0.take() {
                gate.wait();
                gate.wait();
            }
            self.1.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A writer whose worker is stuck in its first write, as on a full pipe,
    /// and its queued and direct output.
    fn stalled() -> (AsyncMakeWriter, Arc<Barrier>, Capture, Capture) {
        let gate = Arc::new(Barrier::new(2));
        let (queued, direct) = (Capture::default(), Capture::default());
        let queue = Queue::start(BlockOnce(Some(gate.clone()), queued.clone())).unwrap();
        let sink = direct.clone();
        let writer = AsyncMakeWriter {
            queue: Some(Arc::new(queue)),
            direct: Box::new(move |buf| {
                let _ = sink.clone().write_all(buf);
            }),
        };
        writer.submit(b"stall\n".to_vec(), false);
        gate.wait();
        (writer, gate, queued, direct)
    }

    #[test]
    fn bounded_queue_drops_non_error_without_blocking_and_reports_count() {
        let (writer, gate, queued, _) = stalled();
        let queue = writer.queue.clone().unwrap();
        let (done, elapsed) = mpsc::channel();
        let producer = thread::spawn(move || {
            // Time just the producer, independent of the formatter and thread startup.
            let start = Instant::now();
            for _ in 0..QUEUE_CAP + 50 {
                writer.make_writer().write_all(b"info\n").unwrap();
            }
            let _ = done.send(start.elapsed());
        });
        let duration = elapsed.recv_timeout(Duration::from_secs(2));
        let count = queue.dropped.load(Ordering::Relaxed);
        gate.wait();
        producer.join().unwrap();
        assert!(duration.unwrap() < Duration::from_millis(100));
        assert_eq!(count, 50);
        assert!(queue.flush(FLUSH_TIMEOUT));
        let log = queued.text();
        assert_eq!(log.matches("info\n").count(), QUEUE_CAP);
        assert_eq!(log.matches("[logging: dropped 50 events while output was slow]\n").count(), 1);
    }

    #[test]
    fn error_events_are_never_dropped_when_the_worker_stalls() {
        let (writer, gate, queued, direct) = stalled();
        let queue = writer.queue.clone().unwrap();
        let sub = with_writer(EnvFilter::new("info"), writer);
        let (done, ready) = mpsc::channel();
        let producer = thread::spawn(move || {
            tracing::subscriber::with_default(sub, || {
                for _ in 0..QUEUE_CAP {
                    tracing::info!("queued");
                }
                for _ in 0..4 {
                    tracing::error!("urgent failure");
                }
                let _ = done.send(());
            });
        });
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        // Written directly while the worker was stuck, not lost.
        assert_eq!(direct.text().matches("urgent failure").count(), 4);
        gate.wait();
        producer.join().unwrap();
        assert!(queue.flush(FLUSH_TIMEOUT));
        assert!(queue.wait_drained(Duration::ZERO));
        let log = queued.text();
        assert_eq!(log.matches("urgent failure").count(), 0);
        assert_eq!(log.matches("queued").count(), QUEUE_CAP);
    }

    #[test]
    fn timed_out_error_is_delivered_once() {
        let (writer, gate, queued, direct) = stalled();
        let queue = writer.queue.clone().unwrap();
        let (done, ready) = mpsc::channel();
        let producer = thread::spawn(move || {
            writer.submit(b"pending error\n".to_vec(), true);
            let _ = done.send(());
        });
        ready.recv_timeout(Duration::from_secs(2)).unwrap();
        gate.wait();
        producer.join().unwrap();
        assert!(queue.flush(FLUSH_TIMEOUT));
        assert!(queue.wait_drained(Duration::ZERO));
        let total = queued.text().matches("pending error").count() + direct.text().matches("pending error").count();
        assert_eq!(total, 1);
    }

    #[test]
    fn queued_error_waits_for_the_worker_and_keeps_order() {
        let out = Capture::default();
        let writer = AsyncMakeWriter {
            queue: Some(Arc::new(Queue::start(out.clone()).unwrap())),
            direct: Box::new(|_| panic!("a live worker takes every event")),
        };
        writer.make_writer().write_all(b"first\n").unwrap();
        let mut error = writer.make_writer();
        error.urgent = true;
        error.write_all(b"second\n").unwrap();
        drop(error);
        // An error returns only once written, after what was queued before it.
        assert_eq!(out.text(), "first\nsecond\n");
    }

    #[test]
    fn shutdown_counts_in_flight_reservations_and_rejects_new_ones() {
        let queue = Queue::start(io::sink()).unwrap();
        assert!(queue.reserve());
        queue.shutdown(Duration::ZERO);
        assert!(!DIRECT_STDERR.get());
        assert!(!queue.reserve());
        queue.enqueue_line(b"reserved\n".to_vec());
        assert!(queue.wait_drained(FLUSH_TIMEOUT));
        queue.shutdown(FLUSH_TIMEOUT);
        assert!(!DIRECT_STDERR.get());
    }

    #[test]
    fn stalled_shutdown_is_bounded_and_bypasses_the_queue() {
        let (writer, gate, queued, direct) = stalled();
        let queue = writer.queue.clone().unwrap();
        let (done, ready) = mpsc::channel();
        let producer = thread::spawn(move || {
            let queue = writer.queue.as_ref().unwrap();
            let drained = queue.wait_drained(Duration::from_millis(10));
            queue.shutdown(FLUSH_TIMEOUT);
            queue.shutdown(FLUSH_TIMEOUT);
            // Not drained: this thread may not write stderr directly.
            writer.submit(b"after shutdown\n".to_vec(), false);
            writer.submit(b"urgent after shutdown\n".to_vec(), true);
            let _ = done.send(drained);
        });
        let result = ready.recv_timeout(Duration::from_secs(2));
        gate.wait();
        producer.join().unwrap();
        assert!(!result.unwrap());
        assert_eq!(queue.submitted.load(Ordering::Relaxed), DIRECT_MODE | 1);
        assert!(queue.wait_drained(FLUSH_TIMEOUT));
        assert_eq!(queued.text(), "stall\n");
        assert_eq!(direct.text(), "");
    }

    #[test]
    fn drained_shutdown_resumes_direct_writes_on_the_exiting_thread() {
        let out = Capture::default();
        let direct = Capture::default();
        let sink = direct.clone();
        let writer = AsyncMakeWriter {
            queue: Some(Arc::new(Queue::start(out.clone()).unwrap())),
            direct: Box::new(move |buf| {
                let _ = sink.clone().write_all(buf);
            }),
        };
        let exiting = thread::spawn(move || {
            writer.submit(b"before\n".to_vec(), false);
            writer.queue.as_ref().unwrap().shutdown(FLUSH_TIMEOUT);
            assert!(DIRECT_STDERR.get());
            writer.submit(b"after\n".to_vec(), false);
        });
        exiting.join().unwrap();
        assert_eq!(out.text(), "before\n");
        assert_eq!(direct.text(), "after\n");
    }

    #[test]
    fn sync_switch_and_global_flush_are_safe_without_a_subscriber() {
        // No global subscriber in this test binary: every exit hook is a no-op.
        flush();
        wait_drained_lockfree(150);
        shutdown();
    }
}
