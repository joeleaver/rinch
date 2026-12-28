//! A frame callback that comes while the presenter thread is about to wait
//! (#3894), over a Wayland connection the test answers.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::Duration;

use wayland_client::protocol::{wl_compositor, wl_registry, wl_surface};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop};

use super::mailbox::Mailbox;
use super::thread::Target;
use super::wayland::SurfaceQueue;
use super::window_target::WindowTarget;
use super::{WindowPresenter, detached_configuration};
use crate::render_surface::free_answers_3894_tests::noop_gpu;
use crate::shell::event_host::platform::WaylandSurface;

struct Client;

impl Dispatch<wl_registry::WlRegistry, ()> for Client {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(Client: wl_compositor::WlCompositor);
delegate_noop!(Client: ignore wl_surface::WlSurface);

/// The presenter looks whether the callback has come, finds that it has not,
/// and leaves the newest interface frame in the mailbox. The callback comes.
/// The wait that follows must not sleep until some other message, or the
/// window keeps its old picture: the interface paints no frame after one that
/// was not taken.
#[test]
fn a_callback_that_comes_before_the_wait_ends_it() {
    let (ours, mut compositor) = UnixStream::pair().unwrap();
    let connection = Connection::from_socket(ours).unwrap();
    let mut events = connection.new_event_queue::<Client>();
    let queue = events.handle();
    let registry = connection.display().get_registry(&queue, ());
    let globals: wl_compositor::WlCompositor = registry.bind(1, 4, &queue, ());
    let surface = globals.create_surface(&queue, ());

    let gpu = noop_gpu();
    let config = detached_configuration(wgpu::TextureFormat::Rgba8Unorm, 8, 8);
    let mut presenter =
        WindowPresenter::detached(gpu.device, gpu.queue, gpu.life, config, Vec::new());
    presenter.pacing.gate.awaiting = true;
    let mailbox = Arc::new(Mailbox::default());
    let raw = WaylandSurface {
        display: NonNull::new(connection.backend().display_ptr().cast()).unwrap(),
        surface: NonNull::new(surface.id().as_ptr().cast()).unwrap(),
    };
    // SAFETY: `surface` and its connection live until the test's end.
    let mut wayland = unsafe { SurfaceQueue::new(raw, &mailbox) }.unwrap();
    wayland.ask_callback();
    let mut target = WindowTarget {
        presenter,
        failing: false,
        wayland: Some(wayland),
    };
    assert!(!target.ready());

    // The last request is `wl_surface.frame`, whose one argument is the
    // callback's id. The answer is that object's `done`, event 0, 12 bytes.
    connection.flush().unwrap();
    let mut requests = [0; 1024];
    let len = compositor.read(&mut requests).unwrap();
    let callback = &requests[len - 4..len];
    let done = [callback, &(12_u32 << 16).to_ne_bytes(), &[0; 4]].concat();
    compositor.write_all(&done).unwrap();
    // The event loop's read of the connection, which queues the event for the
    // presenter.
    events.prepare_read().unwrap().read().unwrap();

    let (tell, waited) = channel();
    let waiting = std::thread::spawn({
        let mailbox = mailbox.clone();
        move || {
            target.wait(&mailbox, false, None);
            let _ = tell.send(target.ready());
        }
    });
    let ready = waited.recv_timeout(Duration::from_secs(5));
    mailbox.stop();
    waiting.join().unwrap();
    assert_eq!(ready, Ok(true), "it slept past the callback");
    // Nothing of the callback is left to dispatch on this side.
    events.dispatch_pending(&mut Client).unwrap();
}
