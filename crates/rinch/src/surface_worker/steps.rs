//! The steps of one worker, the same wherever they run: in order, and with
//! whether a frame is due after them.

use super::*;

/// Something for the worker, in the order it happened.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Step {
    /// A message, as bytes.
    Message(Vec<u8>),
    Input(RawInput),
}

/// A running [`SurfaceWorker`], its type forgotten.
pub(super) trait RunSteps {
    /// Give the worker `step`. A frame is due afterwards.
    fn take(&mut self, step: Step);
    /// Draw a frame. Answers whether another is due.
    fn draw(&mut self, frame: &GpuSurfaceFrame<'_>) -> bool;
}

struct Steps<W: SurfaceWorker> {
    worker: W,
    link: Arc<dyn Link>,
}

/// Start a `W` from `init`'s bytes. The error says why it cannot.
pub(super) fn start<W: SurfaceWorker>(
    init: Vec<u8>,
    link: Arc<dyn Link>,
) -> Result<Box<dyn RunSteps>, String> {
    let init = W::Init::from_bytes(init).ok_or("the surface worker's init could not be decoded")?;
    let cx = SurfaceWorkerContext::new(link.clone());
    Ok(Box::new(Steps {
        worker: W::start(init, &cx),
        link,
    }))
}

/// [`start`], for one `W`.
pub(super) type Start = fn(Vec<u8>, Arc<dyn Link>) -> Result<Box<dyn RunSteps>, String>;

impl<W: SurfaceWorker> RunSteps for Steps<W> {
    fn take(&mut self, step: Step) {
        match step {
            Step::Input(input) => self.worker.input(&input),
            Step::Message(bytes) => match W::Message::from_bytes(bytes) {
                Some(message) => self.worker.message(message),
                None => self
                    .link
                    .say(FromWorker::Error("a message could not be decoded".into())),
            },
        }
    }

    fn draw(&mut self, frame: &GpuSurfaceFrame<'_>) -> bool {
        self.worker.frame(frame) == Next::Frame
    }
}
