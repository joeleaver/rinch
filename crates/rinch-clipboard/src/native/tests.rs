use super::backend::Backend;
use super::worker::{worker_gone, Worker, ON_WORKER};
use super::*;
use crate::ClipboardError;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Barrier};

/// A clipboard that answers from memory, counts the calls it received, and can
/// be told to stall — standing in for a hung X11 selection owner without
/// needing a display.
#[derive(Default)]
struct FakeClipboard {
    text: Option<String>,
    html: Option<String>,
    image: Option<ImageData<'static>>,
    /// How long every *read* takes.
    read_delay: Duration,
    /// One counter per read kind: `[text, html, image]`.
    reads: Arc<[AtomicUsize; 3]>,
}

impl FakeClipboard {
    fn stall(&self) {
        if !self.read_delay.is_zero() {
            std::thread::sleep(self.read_delay);
        }
    }
}

impl Backend for FakeClipboard {
    fn get_text(&mut self) -> ClipboardResult<String> {
        self.reads[0].fetch_add(1, Ordering::SeqCst);
        self.stall();
        self.text.clone().ok_or(ClipboardError::ContentTypeMismatch)
    }
    fn set_text(&mut self, text: &str) -> ClipboardResult<()> {
        self.text = Some(text.to_string());
        Ok(())
    }
    fn get_html(&mut self) -> ClipboardResult<String> {
        self.reads[1].fetch_add(1, Ordering::SeqCst);
        self.stall();
        self.html.clone().ok_or(ClipboardError::ContentTypeMismatch)
    }
    fn set_html(&mut self, html: &str, alt_text: Option<&str>) -> ClipboardResult<()> {
        self.html = Some(html.to_string());
        if let Some(alt) = alt_text {
            self.text = Some(alt.to_string());
        }
        Ok(())
    }
    fn get_image(&mut self) -> ClipboardResult<ImageData<'static>> {
        self.reads[2].fetch_add(1, Ordering::SeqCst);
        self.stall();
        self.image
            .clone()
            .ok_or(ClipboardError::ContentTypeMismatch)
    }
    fn set_image(&mut self, image: ImageData<'_>) -> ClipboardResult<()> {
        self.image = Some(image.into_owned());
        Ok(())
    }
    fn clear(&mut self) -> ClipboardResult<()> {
        self.text = None;
        self.html = None;
        self.image = None;
        Ok(())
    }
}

/// A worker over a `FakeClipboard`, plus the counters to inspect it. The
/// production `submit()` singleton is deliberately not used: these tests are
/// about the queue, not about arboard.
struct Harness {
    worker: Worker,
    reads: Arc<[AtomicUsize; 3]>,
    jobs: Arc<AtomicUsize>,
}

impl Harness {
    fn new(fill: impl FnOnce(&mut FakeClipboard) + Send + 'static, delay: Duration) -> Harness {
        let reads: Arc<[AtomicUsize; 3]> = Arc::new(Default::default());
        let jobs = Arc::new(AtomicUsize::new(0));
        let r = reads.clone();
        let mut fill = Some(fill);
        let worker = Worker::spawn(move || {
            let mut fake = FakeClipboard {
                read_delay: delay,
                reads: r.clone(),
                ..Default::default()
            };
            (fill.take().expect("backend built once"))(&mut fake);
            Ok(Box::new(fake) as Box<dyn Backend>)
        });
        Harness {
            worker,
            reads,
            jobs,
        }
    }

    /// Post `op` and wait at most `timeout`, mirroring `run_blocking` but
    /// against this harness's worker instead of the process-wide one.
    fn blocking<T: Send + 'static>(
        &self,
        op: impl FnOnce(&mut dyn Backend) -> ClipboardResult<T> + Send + 'static,
        timeout: Option<Duration>,
    ) -> ClipboardResult<T> {
        let (tx, rx) = mpsc::channel();
        let jobs = self.jobs.clone();
        assert!(self
            .worker
            .submit(Box::new(move |b| {
                jobs.fetch_add(1, Ordering::SeqCst);
                let _ = tx.send(op(b));
            }))
            .is_ok());
        match timeout {
            None => rx.recv().unwrap_or_else(|_| worker_gone()),
            Some(d) => match rx.recv_timeout(d) {
                Ok(r) => r,
                Err(RecvTimeoutError::Timeout) => Err(ClipboardError::TimedOut),
                Err(RecvTimeoutError::Disconnected) => worker_gone(),
            },
        }
    }

    fn read_counts(&self) -> (usize, usize, usize) {
        (
            self.reads[0].load(Ordering::SeqCst),
            self.reads[1].load(Ordering::SeqCst),
            self.reads[2].load(Ordering::SeqCst),
        )
    }
}

/// The headline property of the worker design (#149): a caller that gives up
/// waiting does not take the clipboard down with it. The abandoned read
/// finishes on the worker and the *next* caller is served normally.
#[test]
fn the_worker_survives_a_caller_that_timed_out() {
    let h = Harness::new(
        |c| c.text = Some("hello".into()),
        Duration::from_millis(250),
    );

    // Give up long before the (stalled) read can answer.
    let abandoned = h.blocking(|b| b.get_text(), Some(Duration::from_millis(10)));
    assert!(
        matches!(abandoned, Err(ClipboardError::TimedOut)),
        "a bounded read must report TimedOut, got {abandoned:?}"
    );

    // The worker is still alive and still answering.
    let after = h.blocking(|b| b.get_text(), None);
    assert_eq!(after.unwrap(), "hello");
    assert_eq!(
        h.read_counts().0,
        2,
        "the abandoned read still ran to completion on the worker"
    );
}

/// A slow request must not make a later fast one wait for a *lock* — only for
/// its turn. The old design held a global mutex across the whole 4s stall, so
/// a second caller was blocked even if it only wanted a timeout of 10ms.
#[test]
fn a_slow_request_does_not_wedge_a_later_fast_one() {
    let h = Arc::new(Harness::new(
        |c| c.text = Some("hello".into()),
        Duration::from_millis(200),
    ));

    // Caller A: a full-length blocking read, on another thread.
    let started = Arc::new(Barrier::new(2));
    let a = {
        let (h, started) = (h.clone(), started.clone());
        std::thread::spawn(move || {
            started.wait();
            h.blocking(|b| b.get_text(), None)
        })
    };
    started.wait();

    // Caller B bounds its own wait and is back promptly, even though A's read
    // is still in flight. Under a held global mutex B could not even *post*.
    let t0 = std::time::Instant::now();
    let b = h.blocking(|b| b.get_text(), Some(Duration::from_millis(20)));
    assert!(matches!(b, Err(ClipboardError::TimedOut)));
    assert!(
        t0.elapsed() < Duration::from_millis(150),
        "the bounded caller waited {:?}, i.e. it was blocked on the stall \
         rather than on its own timeout",
        t0.elapsed()
    );

    assert_eq!(a.join().unwrap().unwrap(), "hello");
}

/// The combined probe is **one** worker pass. The point of `paste_rich` is
/// that a rich paste cannot stack three independent worst-case stalls, so
/// this pins the job count, not just the answer.
#[test]
fn the_rich_probe_is_one_worker_pass() {
    let h = Harness::new(|c| c.text = Some("plain".into()), Duration::ZERO);

    let got = h.blocking(rich_probe, None).unwrap();
    assert!(matches!(got, RichPaste::Text(ref t) if t == "plain"));

    assert_eq!(
        h.jobs.load(Ordering::SeqCst),
        1,
        "the html/image/text probe must be a single job on the worker"
    );
    assert_eq!(
        h.read_counts(),
        (1, 1, 1),
        "the probe reads each flavour exactly once, inside that one job"
    );
}

/// Priority order: html wins over an image, an image over text.
#[test]
fn the_rich_probe_prefers_html_then_image_then_text() {
    let h = Harness::new(
        |c| {
            c.html = Some("<p>rich</p>".into());
            c.image = Some(ImageData::new(1, 1, vec![0u8; 4]));
            c.text = Some("plain".into());
        },
        Duration::ZERO,
    );
    assert!(
        matches!(h.blocking(rich_probe, None).unwrap(), RichPaste::Html(h) if h == "<p>rich</p>")
    );

    let h = Harness::new(
        |c| {
            c.image = Some(ImageData::new(1, 1, vec![0u8; 4]));
            c.text = Some("plain".into());
        },
        Duration::ZERO,
    );
    assert!(matches!(
        h.blocking(rich_probe, None).unwrap(),
        RichPaste::Image(_)
    ));

    // Whitespace-only html is not rich content — fall through to the text.
    let h = Harness::new(
        |c| {
            c.html = Some("   \n ".into());
            c.text = Some("plain".into());
        },
        Duration::ZERO,
    );
    assert!(matches!(h.blocking(rich_probe, None).unwrap(), RichPaste::Text(t) if t == "plain"));
}

/// The text beside the html comes from the same single job, and only
/// beside html: a text answer is its own text, an image has none.
#[test]
fn the_rich_probe_with_text_reads_the_text_beside_html_in_the_same_pass() {
    let h = Harness::new(
        |c| {
            c.html = Some("<a href=\"https://x.test/\">x</a>".into());
            c.text = Some("https://x.test/".into());
        },
        Duration::ZERO,
    );
    let (rich, text) = h.blocking(rich_with_text_probe, None).unwrap();
    assert!(matches!(rich, RichPaste::Html(ref h) if h.contains("href")));
    assert_eq!(text.as_deref(), Some("https://x.test/"));
    assert_eq!(h.jobs.load(Ordering::SeqCst), 1, "one worker job");
    assert_eq!(
        h.read_counts(),
        (1, 1, 0),
        "(text, html, image): the html, then the text beside it, no image read"
    );

    let h = Harness::new(|c| c.text = Some("plain".into()), Duration::ZERO);
    let (rich, text) = h.blocking(rich_with_text_probe, None).unwrap();
    assert!(matches!(rich, RichPaste::Text(ref t) if t == "plain"));
    assert_eq!(text, None, "a text answer carries its text itself");

    let h = Harness::new(
        |c| {
            c.image = Some(ImageData::new(1, 1, vec![0u8; 4]));
            c.text = Some("plain".into());
        },
        Duration::ZERO,
    );
    let (rich, text) = h.blocking(rich_with_text_probe, None).unwrap();
    assert!(matches!(rich, RichPaste::Image(_)));
    assert_eq!(text, None);

    let h = Harness::new(|c| c.html = Some("<p>only</p>".into()), Duration::ZERO);
    let (_, text) = h.blocking(rich_with_text_probe, None).unwrap();
    assert_eq!(text, None, "html with no text beside it");
}

/// An empty clipboard reports a content-type mismatch rather than an empty
/// success, so a caller can tell "nothing to paste" from "pasted nothing".
#[test]
fn the_rich_probe_reports_an_empty_clipboard() {
    let h = Harness::new(|_| {}, Duration::ZERO);
    assert!(matches!(
        h.blocking(rich_probe, None),
        Err(ClipboardError::ContentTypeMismatch)
    ));
}

/// The async shape delivers on the worker thread — the reason the public
/// callbacks are `Send` and the reason rinch marshals before touching UI state.
#[test]
fn an_async_job_delivers_on_the_worker_thread() {
    let h = Harness::new(|c| c.text = Some("hello".into()), Duration::ZERO);
    let (tx, rx) = mpsc::channel();
    assert!(h
        .worker
        .submit(Box::new(move |b| {
            let on_worker = ON_WORKER.with(|f| f.get());
            let _ = tx.send((b.get_text(), on_worker, std::thread::current().id()));
        }))
        .is_ok());
    let (text, on_worker, tid) = rx.recv().unwrap();
    assert_eq!(text.unwrap(), "hello");
    assert!(
        on_worker,
        "the callback runs with the worker-thread marker set"
    );
    assert_ne!(tid, std::thread::current().id());
}

/// A blocking call made from inside a callback would wait on the worker that
/// is running it. It reports instead of hanging — a hang is the one failure
/// mode a clipboard must never have.
#[test]
fn a_blocking_call_from_a_callback_is_reported_not_deadlocked() {
    let h = Harness::new(|c| c.text = Some("hello".into()), Duration::ZERO);
    let (tx, rx) = mpsc::channel();
    assert!(h
        .worker
        .submit(Box::new(move |_| {
            let _ = tx.send(paste_text());
        }))
        .is_ok());
    let result = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("a re-entrant blocking call must return, not hang the worker");
    assert!(matches!(result, Err(ClipboardError::AccessFailed(_))));
}

/// A backend that cannot be created answers every job with its creation
/// error, and is retried on the next job rather than killing the worker.
#[test]
fn a_backend_that_fails_to_build_is_retried_not_fatal() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let a = attempts.clone();
    let worker = Worker::spawn(move || {
        let n = a.fetch_add(1, Ordering::SeqCst);
        if n < 2 {
            Err(ClipboardError::AccessFailed("no display".into()))
        } else {
            Ok(Box::new(FakeClipboard {
                text: Some("late".into()),
                ..Default::default()
            }) as Box<dyn Backend>)
        }
    });

    let ask = |worker: &Worker| {
        let (tx, rx) = mpsc::channel();
        assert!(worker
            .submit(Box::new(move |b| {
                let _ = tx.send(b.get_text());
            }))
            .is_ok());
        rx.recv().unwrap()
    };

    assert!(matches!(ask(&worker), Err(ClipboardError::AccessFailed(_))));
    assert!(matches!(ask(&worker), Err(ClipboardError::AccessFailed(_))));
    assert_eq!(
        ask(&worker).unwrap(),
        "late",
        "a clipboard that becomes available later starts working with no restart"
    );
}

/// Copies and reads round-trip through the worker, so the blocking API keeps
/// behaving exactly as it did before the worker existed.
#[test]
fn writes_and_reads_round_trip_through_the_worker() {
    let h = Harness::new(|_| {}, Duration::ZERO);
    assert!(h.blocking(|b| b.set_text("written"), None).is_ok());
    assert_eq!(h.blocking(|b| b.get_text(), None).unwrap(), "written");
    assert!(h
        .blocking(|b| b.set_html("<b>x</b>", Some("x")), None)
        .is_ok());
    assert_eq!(h.blocking(|b| b.get_html(), None).unwrap(), "<b>x</b>");
    assert_eq!(
        h.blocking(|b| b.get_text(), None).unwrap(),
        "x",
        "set_html's alt text is the text/plain alternative"
    );
    assert!(h.blocking(|b| b.clear(), None).is_ok());
    assert!(matches!(
        h.blocking(|b| b.get_text(), None),
        Err(ClipboardError::ContentTypeMismatch)
    ));
}
