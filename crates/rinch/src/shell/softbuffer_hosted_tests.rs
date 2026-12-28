use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::ThreadId;

use super::*;
use crate::shell::event_host::ask_event_thread;
use crate::shell::event_host::test_host::{TestHost, os_window};
use crate::shell::event_host::test_window::{Calls, TestWindow};

/// What the surface on the event thread was asked, and where.
#[derive(Debug, PartialEq)]
enum Did {
    Made,
    Presented(Vec<u8>, u32, u32),
    Dropped { window_alive: bool },
}

struct Fake {
    tell: Sender<(Did, ThreadId)>,
    window: Calls,
}

impl Fake {
    fn tell(&self, did: Did) {
        let _ = self.tell.send((did, std::thread::current().id()));
    }
}

impl PresentTarget for Fake {
    fn present(&mut self, pixels: &[u8], width: u32, height: u32, changes: Changes<'_>) {
        assert_eq!(changes.generation(), None, "a skipped frame may be missing");
        self.tell(Did::Presented(pixels.to_vec(), width, height));
    }

    fn resize(&mut self, _width: u32, _height: u32) {}
}

impl Drop for Fake {
    fn drop(&mut self) {
        let calls = self.window.lock().unwrap();
        let window_alive = !calls.iter().any(|(name, _)| *name == "drop");
        self.tell(Did::Dropped { window_alive });
    }
}

fn surface() -> (HostedSurface, Receiver<(Did, ThreadId)>) {
    let window = TestWindow::default();
    let calls = window.calls.clone();
    let (tell, told) = channel();
    let surface = HostedSurface::new(Arc::from(os_window(Box::new(window))), move |_| {
        let made = Fake {
            tell,
            window: calls,
        };
        made.tell(Did::Made);
        made
    });
    (surface, told)
}

fn event_thread() -> ThreadId {
    ask_event_thread(|_| std::thread::current().id()).unwrap()
}

fn told(told: &Receiver<(Did, ThreadId)>, there: ThreadId) -> Vec<Did> {
    let check = |(did, thread)| {
        assert_eq!(thread, there, "{did:?}");
        did
    };
    told.try_iter().map(check).collect()
}

/// The surface is made, drawn on and dropped on the event thread only, and
/// goes before its window.
#[test]
fn the_event_thread_alone_touches_the_surface() {
    let _host = TestHost::start();
    let there = event_thread();
    let (mut surface, did) = surface();
    surface.present(&[1; 8], 2, 1, Changes::Unknown);
    assert_eq!(event_thread(), there);
    let presented = Did::Presented(vec![1; 8], 2, 1);
    assert_eq!(told(&did, there), [Did::Made, presented]);
    surface.present(&[2; 4], 1, 1, Changes::Unknown);
    drop(surface);
    event_thread();
    let presented = Did::Presented(vec![2; 4], 1, 1);
    let dropped = Did::Dropped { window_alive: true };
    assert_eq!(told(&did, there), [presented, dropped]);
}

/// While the event thread is busy the interface goes on, and only its newest
/// frame is shown.
#[test]
fn a_busy_event_thread_skips_to_the_newest_frame() {
    let _host = TestHost::start();
    let there = event_thread();
    let (mut surface, did) = surface();
    let (go_on, wait) = channel::<()>();
    on_event_thread(move |_| wait.recv().unwrap());
    for n in 1..=5 {
        surface.present(&[n; 4], 1, 1, Changes::Unknown);
    }
    go_on.send(()).unwrap();
    event_thread();
    let newest = Did::Presented(vec![5; 4], 1, 1);
    assert_eq!(told(&did, there), [Did::Made, newest]);
    // And the next frame after that is asked for again.
    surface.present(&[6; 4], 1, 1, Changes::Unknown);
    event_thread();
    assert_eq!(told(&did, there), [Did::Presented(vec![6; 4], 1, 1)]);
}

/// A surface whose event loop ended first went with its window, and what the
/// interface still draws goes nowhere.
#[test]
fn a_surface_goes_before_its_window_when_the_loop_ends() {
    let mut host = TestHost::start();
    let there = event_thread();
    let (mut surface, did) = surface();
    host.end();
    let dropped = Did::Dropped { window_alive: true };
    assert_eq!(told(&did, there), [Did::Made, dropped]);
    surface.present(&[1; 4], 1, 1, Changes::Unknown);
    drop(surface);
    assert_eq!(told(&did, there), []);
}
