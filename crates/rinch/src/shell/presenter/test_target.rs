//! A presenter thread's target that a test leads step by step: no window, no
//! adapter (wgpu's no-op backend makes the textures).

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::handle::PresenterThread;
use super::mailbox::{Mailbox, Reports};
use super::picture::{Lease, Picture};
use super::thread::{Presented, Target};
use super::{Painted, PlacedAt, SurfacePlace, UiFrame, UiRing};
use crate::composited_frame::FrameAlpha;
use crate::render_surface::{
    PlaceSource, PlacedPixels, Placement, TextureSlot, pixel_buffer_of, shared_of,
};
use crate::shell::desktop::{GpuHandle, gpu_generation};

/// Longer than anything here takes: a test that waits for more is stuck.
pub(super) const LONG: Duration = Duration::from_secs(60);

/// What the thread did, in order.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Did {
    Resize(u32, u32),
    Vsync(bool),
    /// Presented this frame, with the sizes of the surfaces' textures, and
    /// whether that went out.
    Present(u64, Vec<(u32, u32)>, bool),
    Commit,
    Capture(u64),
    /// It waits: for a frame too, and this much from now at most.
    Wait(bool, Option<Duration>),
    /// The target is gone, and the surface with it.
    Dropped,
}

/// What the target answers.
pub(super) struct Answers {
    pub(super) ready: bool,
    pub(super) lost: bool,
    pub(super) presented: Presented,
    pub(super) now: Instant,
}

/// The test's end.
///
/// `go` first: its drop lets the thread out of its wait, for `thread`'s.
pub(super) struct Led {
    go: Sender<()>,
    pub(super) thread: PresenterThread,
    answers: Arc<Mutex<Answers>>,
    did: Receiver<Did>,
}

struct LedTarget {
    answers: Arc<Mutex<Answers>>,
    did: Sender<Did>,
    go: Receiver<()>,
}

impl LedTarget {
    fn say(&self, did: Did) {
        // A test that failed listens no more.
        let _ = self.did.send(did);
    }
}

impl Drop for LedTarget {
    fn drop(&mut self) {
        self.say(Did::Dropped);
    }
}

impl Target for LedTarget {
    fn resize(&mut self, width: u32, height: u32) {
        self.say(Did::Resize(width, height));
    }
    fn set_vsync(&mut self, on: bool) {
        self.say(Did::Vsync(on));
    }
    fn ready(&mut self) -> bool {
        self.answers.lock().unwrap().ready
    }
    fn present(&mut self, frame: &UiFrame) -> Presented {
        let held = frame.hold_textures();
        let answer = self.answers.lock().unwrap().presented;
        let mut sizes = held.sizes();
        sizes.extend(frame.surfaces.iter().filter_map(|place| {
            let PlaceSource::Pixels(pixels) = &place.source else {
                return None;
            };
            Some(pixels.newest(None).1?.size)
        }));
        drop(held);
        self.say(Did::Present(frame.serial, sizes, answer == Presented::Yes));
        answer
    }
    fn commit(&mut self) {
        self.say(Did::Commit);
    }
    fn capture(&mut self, frame: &UiFrame) -> Picture {
        self.say(Did::Capture(frame.serial));
        Picture {
            texture: frame.ui.clone(),
            alpha: FrameAlpha::Straight,
            _lease: Lease::Ui(frame.slot.clone()),
        }
    }
    fn lost(&self) -> bool {
        self.answers.lock().unwrap().lost
    }
    fn now(&self) -> Instant {
        self.answers.lock().unwrap().now
    }
    fn wait(&mut self, _: &Mailbox, with_frame: bool, until: Option<Instant>) {
        let now = self.now();
        self.say(Did::Wait(
            with_frame,
            until.map(|at| at.saturating_duration_since(now)),
        ));
        // A test that is over has dropped its end: go on to the stop.
        let _ = self.go.recv();
    }
}

impl Led {
    /// A thread that has nothing to do yet, and waits.
    pub(super) fn start() -> Self {
        let answers = Arc::new(Mutex::new(Answers {
            ready: true,
            lost: false,
            presented: Presented::Yes,
            now: Instant::now(),
        }));
        let (say, did) = channel();
        let (go, wait) = channel();
        let target = LedTarget {
            answers: answers.clone(),
            did: say,
            go: wait,
        };
        let reports = Arc::new(Reports::new(Box::new(|| {})));
        let thread = PresenterThread::start_with(target, Arc::default(), reports)
            .unwrap_or_else(|(_, e)| panic!("{e}"));
        let led = Self {
            thread,
            answers,
            did,
            go,
        };
        assert_eq!(led.until_wait(), [Did::Wait(true, None)]);
        led
    }

    /// Everything done up to the next wait, that included.
    fn until_wait(&self) -> Vec<Did> {
        let mut all = Vec::new();
        loop {
            let did = self.did.recv_timeout(LONG).expect("the thread goes on");
            let last = matches!(did, Did::Wait(..) | Did::Dropped);
            all.push(did);
            if last {
                return all;
            }
        }
    }

    /// End the thread's wait; what it does until the next one.
    pub(super) fn step(&self) -> Vec<Did> {
        self.go.send(()).expect("the thread waits");
        self.until_wait()
    }

    pub(super) fn later(&self, by: Duration) {
        self.answers.lock().unwrap().now += by;
    }

    pub(super) fn set(&self, f: impl FnOnce(&mut Answers)) {
        f(&mut self.answers.lock().unwrap());
    }

    /// Stop it now, in the wait it is in. Answers what it did then.
    pub(super) fn stop(self) -> Vec<Did> {
        let stopping = self.thread.stop();
        self.go.send(()).expect("the thread waits");
        let did = {
            let mut all = Vec::new();
            while let Ok(did) = self.did.recv_timeout(LONG) {
                all.push(did);
            }
            all
        };
        assert!(stopping.wait_ended(LONG));
        did
    }
}

/// A frame of `size` that places `slots`, each painted for a 4×4 texture.
pub(super) fn frame(gpu: &GpuHandle, size: (u32, u32), slots: &[Arc<TextureSlot>]) -> UiFrame {
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    let mut ring = UiRing::default();
    ring.note_painted(&Painted::All);
    let picture = picture(gpu, size);
    let (slot, _) = ring.copy(&gpu.device, &mut encoder, &picture);
    UiFrame {
        ui: slot.texture().clone(),
        base_color: peniko::Color::WHITE,
        layers: Arc::default(),
        gpu_layers: Arc::default(),
        split: None,
        serial: 0,
        generation: gpu_generation(),
        slot: Some(slot),
        surfaces: slots
            .iter()
            .enumerate()
            .map(|(id, slot)| SurfacePlace {
                id,
                source: PlaceSource::Texture(Placement::new(slot.clone())),
                painted_for: (4, 4),
                at: PlacedAt::Split,
                seen: true,
                shared: Arc::default(),
            })
            .collect(),
        in_scene: Vec::new(),
    }
}

/// Surface `id`'s CPU frames as a frame painted for one of 4×4 places them.
pub(super) fn pixel_place(id: usize) -> SurfacePlace {
    let buffer = pixel_buffer_of(id).expect("shown by its pixels");
    SurfacePlace {
        id,
        source: PlaceSource::Pixels(PlacedPixels::new(buffer)),
        painted_for: (4, 4),
        at: PlacedAt::Split,
        seen: true,
        shared: shared_of(id).expect("mounted"),
    }
}

/// A texture the interface paints into.
pub(super) fn picture(gpu: &GpuHandle, (width, height): (u32, u32)) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    })
}
