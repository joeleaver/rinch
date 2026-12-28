//! The point of a presenter thread (#3894): the app's surfaces go on while
//! the interface thread is stuck. Two of them, each fed by a producer of its
//! own. Here with a target that only counts; with the picture, on an adapter,
//! in `shell/rinch_runtime/paint/stuck_3894_tests.rs`.

use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, SyncSender, channel, sync_channel};
use std::time::Instant;

use super::handle::PresenterThread;
use super::mailbox::{Mailbox, Reports};
use super::picture::Picture;
use super::test_target::{LONG, frame};
use super::thread::{Presented, Target};
use super::{SurfacePlace, UiFrame};
use crate::render_surface::compositor_routing_tests::presenting_lock;
use crate::render_surface::free_answers_3894_tests::{noop_gpu, texture};
use crate::render_surface::{
    GpuTextureRegistrar, create_render_surface, forget_window_surfaces, mount_render_surface,
    note_window_surfaces, set_presenter, set_redraw_callback, texture_slot_of,
    unregister_render_surface,
};

/// No other test's window.
const WINDOW: Option<u64> = Some(38_943);

/// Tells which textures each present showed, and waits to be heard, as a
/// swapchain waits for the screen.
struct Watched(SyncSender<Vec<wgpu::Texture>>);

impl Target for Watched {
    fn resize(&mut self, _: u32, _: u32) {}
    fn set_vsync(&mut self, _: bool) {}
    fn ready(&mut self) -> bool {
        true
    }
    fn present(&mut self, frame: &UiFrame) -> Presented {
        let held = frame.hold_textures();
        // The test may be over.
        let _ = self.0.send(held.textures());
        Presented::Yes
    }
    fn commit(&mut self) {}
    fn capture(&mut self, _: &UiFrame) -> Picture {
        unreachable!("nobody asks")
    }
    fn lost(&self) -> bool {
        false
    }
    fn wait(&mut self, mailbox: &Mailbox, with_frame: bool, until: Option<Instant>) {
        mailbox.wait(with_frame, until);
    }
}

/// Publish the textures of a pool of three as they come free, until `stop`
/// is dropped.
fn produce(
    registrar: GpuTextureRegistrar,
    pool: Vec<crate::render_surface::SurfaceTexture>,
    stop: std::sync::mpsc::Receiver<()>,
) {
    let (freed, free) = channel();
    let taker = registrar.clone();
    registrar.on_free({
        let freed = freed.clone();
        move || {
            for texture in taker.take_free() {
                let _ = freed.send(texture);
            }
        }
    });
    for texture in pool {
        freed.send(texture).unwrap();
    }
    loop {
        if stop.try_recv() == Err(std::sync::mpsc::TryRecvError::Disconnected) {
            break;
        }
        let texture = free.recv_timeout(LONG).expect("one comes free");
        assert!(registrar.publish(texture).is_ok());
    }
    registrar.on_free(|| {});
}

#[test]
fn two_surfaces_go_on_while_the_interface_is_stuck() {
    let _p = presenting_lock();
    let gpu = noop_gpu();
    let (shown_to, shown) = sync_channel(0);
    let (ready_to, ready) = channel();
    // The interface, which hangs in an update for good.
    let (hang, hung) = channel::<()>();
    let interface = {
        let gpu = gpu.clone();
        std::thread::spawn(move || {
            let surfaces = [create_render_surface(), create_render_surface()];
            let ids = surfaces.each_ref().map(|s| s.id());
            for surface in &surfaces {
                mount_render_surface(surface);
            }
            set_redraw_callback(WINDOW, Arc::new(|| {}));
            note_window_surfaces(WINDOW, &ids);
            let reports = Arc::new(Reports::new(Box::new(|| {})));
            let mut thread =
                PresenterThread::start_with(Watched(shown_to), Arc::default(), reports)
                    .unwrap_or_else(|(_, e)| panic!("{e}"));
            set_presenter(WINDOW, Some(thread.mailbox().clone()));
            let slots = ids.map(|id| texture_slot_of(id).unwrap());
            let mut first = frame(&gpu, (16, 16), &slots);
            first.surfaces = first
                .surfaces
                .into_iter()
                .zip(ids)
                .map(|(place, id)| SurfacePlace { id, ..place })
                .collect();
            thread.put_frame(first);
            ready_to
                .send(surfaces.each_ref().map(|s| s.gpu_registrar()))
                .unwrap();
            let _ = hung.recv();
            set_presenter(WINDOW, None);
            drop(thread);
            for id in ids {
                unregister_render_surface(id);
            }
            forget_window_surfaces(WINDOW);
        })
    };
    let registrars = ready.recv_timeout(LONG).unwrap();
    let mut stops = Vec::new();
    let mut producers = Vec::new();
    let mut pools = Vec::new();
    for registrar in registrars {
        let pool: Vec<_> = (0..3).map(|n| texture(&gpu, n)).collect();
        pools.push(pool.iter().map(|t| t.texture.clone()).collect::<Vec<_>>());
        let (stop, stopped) = channel::<()>();
        stops.push(stop);
        producers.push(std::thread::spawn(move || {
            produce(registrar, pool, stopped)
        }));
    }
    // A producer whose surface stood still would starve: with its three
    // textures it gets no further than what the presents free.
    let mut last: [Option<wgpu::Texture>; 2] = [None, None];
    let mut frames = [0; 2];
    let until = Instant::now() + LONG;
    while frames.iter().any(|&n| n < 100) {
        let left = until.saturating_duration_since(Instant::now());
        match shown.recv_timeout(left) {
            Ok(textures) => {
                for texture in textures {
                    let at = usize::from(!pools[0].contains(&texture));
                    if last[at].as_ref() != Some(&texture) {
                        frames[at] += 1;
                        last[at] = Some(texture);
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => panic!("only {frames:?} frames"),
            Err(RecvTimeoutError::Disconnected) => panic!("the presenter is gone"),
        }
    }
    drop(stops);
    for producer in producers {
        producer.join().unwrap();
    }
    assert!(!interface.is_finished(), "it hangs all the while");
    drop(shown);
    drop(hang);
    interface.join().unwrap();
}
