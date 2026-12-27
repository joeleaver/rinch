//! The native half: a thread that sends the request and reads the body, and a
//! short queue between it and the reader.

use std::collections::VecDeque;
use std::io::Read;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};

use crate::native::{collect_headers, start};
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

    /// Queue `piece` once there is room. `false` when the reader is gone.
    fn push(&self, piece: Vec<u8>) -> bool {
        let state = self
            .room
            .wait_while(self.lock(), |s| !s.cancelled && s.pieces.len() >= AHEAD)
            .unwrap_or_else(PoisonError::into_inner);
        if state.cancelled {
            return false;
        }
        drop(state);
        self.tell(|s| s.pieces.push_back(piece));
        true
    }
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
    let response = start(request)?;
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
        if !shared.push(buffer[..read].to_vec()) {
            // Dropping the unread body closes the connection.
            return Ok(());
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
