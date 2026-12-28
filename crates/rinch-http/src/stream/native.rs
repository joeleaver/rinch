//! The native half: a thread that sends the request and reads the body, and a
//! short queue between it and the reader.

use std::collections::VecDeque;
use std::io::Read;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};
use std::time::Instant;

use crate::native::{Interrupt, collect_headers, open as open_limited, start};
use crate::{HttpError, Request};

/// Pieces read ahead of the reader. A full queue stops the thread, which stops
/// the server: a slow reader does not gather the whole body in memory.
const AHEAD: usize = 4;
/// The most one piece holds.
const PIECE: usize = 64 * 1024;

type Head = (u16, Vec<(String, String)>);

#[derive(Default)]
struct State {
    head: Option<Head>,
    pieces: VecDeque<Vec<u8>>,
    /// Set last: how the request ended.
    end: Option<Result<(), HttpError>>,
    /// The task waiting for any of the above.
    waker: Option<Waker>,
    /// The reader is gone; the thread stops at its next step.
    cancelled: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    /// A piece was taken, or the reader is gone.
    room: Condvar,
    /// Ends the wait of a request with limits. (Any other ends at its next
    /// step, within the built-in time limit.)
    interrupt: Interrupt,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Change the state from the thread and wake the reader, with the lock
    /// released first.
    fn tell(&self, change: impl FnOnce(&mut State)) {
        let waker = {
            let mut state = self.lock();
            change(&mut state);
            state.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Queue `piece` once there is room, which is waited for until `deadline`
    /// at the latest.
    fn push(&self, piece: Vec<u8>, deadline: Option<Instant>) -> Pushed {
        let full = |s: &mut State| !s.cancelled && s.pieces.len() >= AHEAD;
        let state = match deadline {
            None => self.room.wait_while(self.lock(), full),
            Some(deadline) => {
                let left = deadline.saturating_duration_since(Instant::now());
                self.room
                    .wait_timeout_while(self.lock(), left, full)
                    .map(|(state, _)| state)
                    .map_err(|e| PoisonError::new(e.into_inner().0))
            }
        }
        .unwrap_or_else(PoisonError::into_inner);
        if state.cancelled {
            return Pushed::ReaderGone;
        }
        let late = state.pieces.len() >= AHEAD;
        drop(state);
        // One more than there is room for, if late: it did arrive in time.
        self.tell(|s| s.pieces.push_back(piece));
        if late {
            Pushed::TooLate
        } else {
            Pushed::Queued
        }
    }
}

enum Pushed {
    Queued,
    ReaderGone,
    /// Queued, but the deadline came with the queue still full.
    TooLate,
}

pub(super) struct Body(Arc<Shared>);

impl Drop for Body {
    fn drop(&mut self) {
        let left = {
            let mut state = self.0.lock();
            state.cancelled = true;
            (std::mem::take(&mut state.pieces), state.waker.take())
        };
        self.0.room.notify_all();
        self.0.interrupt.give_up();
        drop(left);
    }
}

pub(super) async fn open(
    request: Request,
) -> Result<(u16, Vec<(String, String)>, Body), HttpError> {
    let shared = Arc::new(Shared::default());
    // Made before the thread, so a drop of this future cancels it.
    let body = Body(shared.clone());
    std::thread::Builder::new()
        .name("rinch-http-stream".into())
        .spawn(move || {
            let mut ending = Ending {
                shared,
                how: Err(HttpError::Network("the request's thread panicked".into())),
            };
            ending.how = run(&ending.shared, request);
        })
        .map_err(|e| HttpError::Network(format!("no thread for the request: {e}")))?;
    let (status, headers) = std::future::poll_fn(|cx| {
        let mut state = body.0.lock();
        if let Some(head) = state.head.take() {
            return Poll::Ready(Ok(head));
        }
        if let Some(Err(e)) = &state.end {
            return Poll::Ready(Err(e.clone()));
        }
        state.waker = Some(cx.waker().clone());
        Poll::Pending
    })
    .await?;
    Ok((status, headers, body))
}

/// Tells the reader how the request ended, whatever ends the thread.
struct Ending {
    shared: Arc<Shared>,
    how: Result<(), HttpError>,
}

impl Drop for Ending {
    fn drop(&mut self) {
        let how = std::mem::replace(&mut self.how, Ok(()));
        self.shared.tell(|s| s.end = Some(how));
    }
}

fn run(shared: &Shared, request: Request) -> Result<(), HttpError> {
    if shared.lock().cancelled {
        return Ok(());
    }
    if request.has_limits() {
        return run_limited(shared, request);
    }
    let response = start(&request)?;
    let head = (response.status().as_u16(), collect_headers(&response));
    shared.tell(|s| s.head = Some(head));
    let mut body = response.into_body().into_reader();
    let mut buffer = vec![0; PIECE];
    loop {
        let read = match body.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(read) => read,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(HttpError::Body(e.to_string())),
        };
        if !matches!(shared.push(buffer[..read].to_vec(), None), Pushed::Queued) {
            // Dropping the unread body closes the connection.
            return Ok(());
        }
    }
}

/// [`run`] for a request with limits, whose body keeps them itself. Only the
/// wait for the reader is left to bound here.
fn run_limited(shared: &Shared, request: Request) -> Result<(), HttpError> {
    let mut answer = open_limited(request, shared.interrupt.clone())?;
    let head = (answer.status, std::mem::take(&mut answer.headers));
    shared.tell(|s| s.head = Some(head));
    let mut body = answer.body;
    let mut buffer = vec![0; PIECE];
    loop {
        let read = body.read(&mut buffer)?;
        if read == 0 {
            return Ok(());
        }
        match shared.push(buffer[..read].to_vec(), Some(body.deadline())) {
            Pushed::Queued => {}
            Pushed::ReaderGone => return Ok(()),
            Pushed::TooLate => return Err(body.too_late()),
        }
    }
}

impl Body {
    pub(super) async fn next(&mut self) -> Result<Option<Vec<u8>>, HttpError> {
        std::future::poll_fn(|cx| {
            let mut state = self.0.lock();
            if let Some(piece) = state.pieces.pop_front() {
                drop(state);
                self.0.room.notify_one();
                return Poll::Ready(Ok(Some(piece)));
            }
            match &state.end {
                Some(Ok(())) => Poll::Ready(Ok(None)),
                Some(Err(e)) => Poll::Ready(Err(e.clone())),
                None => {
                    state.waker = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        })
        .await
    }
}
