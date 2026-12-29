//! #3894 on a real adapter (CI's `test-gpu (lavapipe)`): what a window with a
//! presenter thread shows while its interface thread is stuck, or slow.

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel, sync_channel};
use std::time::{Duration, Instant};

use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::window::WindowId;

use super::super::fake_os_window::FakeOsWindow;
use super::*;
use crate::embed::GameViewport;
use crate::render_surface::compositor_routing_tests::{presenting_lock, test_gpu};
use crate::render_surface::{
    GpuTextureRegistrar, REDRAW_CALLBACK_TEST_LOCK, SurfaceStatus, SurfaceTexture, TEST_WINDOW,
    clear_redraw_callback, create_render_surface_with_name, forget_window_surfaces, set_presenter,
    set_redraw_callback, unregister_render_surface,
};
use crate::shell::desktop::gpu_generation;
use crate::shell::event_host::presenters::presenter_started;
use crate::shell::event_host::{Queue, test_host::TestHost};
use rinch_core::Component;

const SIZE: (u32, u32) = (200, 100);
/// A pass takes a second or two.
const LONG: Duration = Duration::from_secs(60);
const NAMES: [&str; 2] = ["stuck-left-3894", "stuck-right-3894"];
/// What tells the two surfaces apart: their blue.
const BLUES: [u8; 2] = [40, 200];
/// The number before each surface's first. Nothing paces a producer, and on
/// a loaded machine it draws tens of thousands of frames: the left one goes
/// past 16 bits early on, the right one is past them from the start.
const NUMBERED_FROM: [u64; 2] = [65_500, 100_000];

thread_local! {
    static BOX: RefCell<Option<NodeHandle>> = const { RefCell::new(None) };
    static PACED: Cell<bool> = const { Cell::new(false) };
}

/// Two viewports side by side, a translucent box over the middle of both.
/// [`PACED`]: the left one sets the pace.
fn component(scope: &mut RenderScope) -> NodeHandle {
    let root = scope.create_element("div");
    for (name, x) in NAMES.iter().zip([0, 100]) {
        let viewport = GameViewport {
            name: name.to_string(),
            pace: x == 0 && PACED.with(|p| p.get()),
        }
        .render(scope, &[]);
        viewport.set_attribute(
            "style",
            &format!("position: absolute; left: {x}px; top: 0; width: 100px; height: 100px"),
        );
        root.append_child(&viewport);
    }
    let over = scope.create_element("div");
    over.set_attribute("style", &box_style(0));
    root.append_child(&over);
    BOX.with(|b| *b.borrow_mut() = Some(over));
    root
}

/// Half `green`, over what is behind.
fn box_style(green: u8) -> String {
    format!(
        "position: absolute; left: 20px; top: 20px; width: 160px; height: 60px; \
         background: rgba(0, {green}, 0, 0.5)"
    )
}

/// What the interface thread is told to do.
enum Do {
    /// Open the window.
    Start,
    /// An update that turns the box this green and ends when the channel
    /// does.
    Update(u8, Receiver<()>),
    /// End.
    Quit,
}

/// The way to the window's event thread.
struct Os {
    queue: &'static Queue,
    window: WindowId,
}

impl Os {
    /// The user resizes the window.
    fn resize(&self, (width, height): (u32, u32)) {
        let id = self.window;
        let event = WindowEvent::SurfaceResized(PhysicalSize::new(width, height));
        self.queue
            .post_from_anywhere(move |side| side.tell_presenter(id, &event));
    }
}

/// The interface thread: two surfaces, and, once each has a frame, a window
/// with a presenter thread, painted once.
fn interface(
    paced: bool,
    shown_to: std::sync::mpsc::SyncSender<wgpu::Texture>,
    registrars: Sender<GpuTextureRegistrar>,
    os: Sender<Os>,
    told: Receiver<Do>,
) {
    PACED.with(|p| p.set(paced));
    let gpu = test_gpu();
    // The window is the event thread's.
    let host = TestHost::start();
    let window = FakeOsWindow::new(1.0, SIZE).into_window();
    let _ = os.send(Os {
        queue: host.queue,
        window: window.window.id(),
    });
    let surfaces = NAMES.map(create_render_surface_with_name);
    for surface in &surfaces {
        registrars.send(surface.gpu_registrar()).unwrap();
    }
    // Its one paint finds a texture in each: no other is asked for.
    let Ok(Do::Start) = told.recv() else {
        panic!("started first");
    };
    crate::shell::renderer::set_gpu_presenting(true);
    let mut rt = RinchRuntime::new("t", SIZE.0, SIZE.1, component, &[]);
    rt.main.facts_key = TEST_WINDOW;
    let (w, h) = (SIZE.0 as f32, SIZE.1 as f32);
    rt.main.app.mount_component(w, h);
    rt.main.app.resolve_and_repaint(w, h);
    let mut r = WgpuRenderer::offscreen(
        gpu.device.clone(),
        gpu.queue.clone(),
        SIZE.0,
        SIZE.1,
        wgpu::TextureFormat::Rgba8Unorm,
    );
    r.presenter.stand_in = Some(Vec::new());
    r.presenter.shown_to = Some(shown_to);
    r.start_presenter(None, None, Box::new(|| {}));
    let thread = r.thread.as_ref().expect("a thread");
    let mailbox = thread.mailbox().clone();
    presenter_started(&*window.window, thread);
    rt.main.renderer = Some(r);
    set_redraw_callback(TEST_WINDOW, Arc::new(|| {}));
    set_presenter(TEST_WINDOW, Some(mailbox.clone()));
    rt.main.paint_gpu_at(1.0, SIZE).unwrap();
    assert_eq!(mailbox.pacer(), paced.then(|| surfaces[0].id()));
    while let Ok(Do::Update(green, busy)) = told.recv() {
        BOX.with(|b| {
            let over = b.borrow();
            over.as_ref()
                .unwrap()
                .set_attribute("style", &box_style(green));
        });
        let _ = busy.recv();
        rt.main.app.resolve_and_repaint(w, h);
        rt.main.paint_gpu_at(1.0, SIZE).unwrap();
    }
    set_presenter(TEST_WINDOW, None);
    clear_redraw_callback(TEST_WINDOW);
    forget_window_surfaces(TEST_WINDOW);
    BOX.with(|b| b.borrow_mut().take());
    for surface in &surfaces {
        unregister_render_surface(surface.id());
    }
}

/// Draw numbered frames as textures come free, until `stop` is dropped; say
/// `first` when there is one. Answers the last number. The number's low 24
/// bits are in the picture: the third byte in a strip along the top, in place
/// of the surface's blue.
fn produce(
    registrar: GpuTextureRegistrar,
    side: usize,
    first: Sender<()>,
    stop: Receiver<()>,
) -> u64 {
    let gpu = test_gpu();
    let (freed, free) = channel();
    for _ in 0..3 {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("numbered"),
            size: wgpu::Extent3d {
                width: 100,
                height: 100,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let _ = freed.send(SurfaceTexture {
            view: texture.create_view(&Default::default()),
            texture,
            size: (100, 100),
            generation: gpu_generation(),
            token: 0,
        });
    }
    let taker = registrar.clone();
    registrar.on_free(move || {
        for texture in taker.take_free() {
            let _ = freed.send(texture);
        }
    });
    let mut number = NUMBERED_FROM[side];
    let blue = BLUES[side];
    while stop.try_recv() != Err(TryRecvError::Disconnected) {
        let mut texture = free.recv_timeout(LONG).expect("one comes free");
        number += 1;
        texture.token = number;
        let [low, high, upper, ..] = number.to_le_bytes();
        gpu.queue.write_texture(
            texture.texture.as_image_copy(),
            &[
                [low, high, upper, 255].repeat(100 * 10),
                [low, high, blue, 255].repeat(100 * 90),
            ]
            .concat(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(400),
                rows_per_image: None,
            },
            texture.texture.size(),
        );
        crate::gpu_submit::submit(&gpu.queue, None);
        assert!(registrar.publish(texture).is_ok());
        let _ = first.send(());
    }
    registrar.on_free(|| {});
    number
}

/// The presented pictures, read back.
struct Screen {
    shown: Receiver<wgpu::Texture>,
    until: Instant,
    /// The newest number seen of each surface, and how many different ones.
    newest: [u64; 2],
    frames: [u32; 2],
    /// Under the box, in each surface.
    covered: [[u8; 4]; 2],
    /// The last picture's size, and its bottom right pixel.
    size: (u32, u32),
    corner: [u8; 4],
}

impl Screen {
    fn next(&mut self) {
        let gpu = test_gpu();
        let left = self.until.saturating_duration_since(Instant::now());
        let picture = self.shown.recv_timeout(left).unwrap_or_else(|e| {
            panic!("no more pictures ({e}): {:?} of each", self.frames);
        });
        let (width, height) = (picture.width(), picture.height());
        let rgba = crate::shell::screenshot::capture_live_texture_rgba(
            &crate::device_life::DeviceLife::default(),
            &gpu.device,
            &gpu.queue,
            &picture,
            width,
            height,
            wgpu::TextureFormat::Rgba8Unorm,
        )
        .unwrap();
        let pixel = |x: usize, y: usize| -> [u8; 4] {
            let at = (y * width as usize + x) * 4;
            rgba[at..at + 4].try_into().unwrap()
        };
        self.size = (width, height);
        self.corner = pixel(width as usize - 1, height as usize - 1);
        for (side, x) in [50, 150].into_iter().enumerate() {
            let [low, high, upper, _] = pixel(x, 5);
            if pixel(x, 15)[2] != BLUES[side] {
                // Its first texture has not come.
                continue;
            }
            let number = u64::from_le_bytes([low, high, upper, 0, 0, 0, 0, 0]);
            assert!(number >= self.newest[side], "an older frame came back");
            self.frames[side] += u32::from(number > self.newest[side]);
            self.newest[side] = number;
            self.covered[side] = pixel(x, 50);
        }
    }

    /// Until `more` further frames of both surfaces have been shown.
    fn frames_of_both(&mut self, more: u32) {
        let goal = self.frames.map(|n| n + more);
        while self.frames[0] < goal[0] || self.frames[1] < goal[1] {
            self.next();
        }
    }

    /// Whether the box is this green, half over the newest numbers.
    fn has_box(&self, green: u8) -> bool {
        let half = |over: u8, under: u8| (i32::from(over) + i32::from(under)) / 2;
        BLUES.into_iter().enumerate().all(|(side, blue)| {
            let [low, high, ..] = self.newest[side].to_le_bytes();
            [half(0, low), half(green, high), half(0, blue)]
                .into_iter()
                .zip(self.covered[side])
                .all(|(want, got)| (want - i32::from(got)).abs() <= 2)
        })
    }

    fn assert_box(&self, green: u8) {
        assert!(
            self.has_box(green),
            "box {green} over {:?} is {:?}",
            self.newest,
            self.covered
        );
    }
}

/// Two viewports, each with its producer, over 100 frames of an interface
/// that hangs, the window resized meanwhile, and then through 40 updates that
/// each last until three more frames of both have been shown.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_two_viewports_go_on_while_the_interface_is_stuck_3894() {
    two_viewports(false);
}

/// The same with the left one setting the pace: neither producer waits for
/// good for a texture, and the interface's frames come through.
#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_two_viewports_one_pacing_go_on_while_the_interface_is_stuck_3894() {
    two_viewports(true);
}

fn two_viewports(paced: bool) {
    let _p = presenting_lock();
    let _redraw = REDRAW_CALLBACK_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    // One picture at a time: the presenter waits for it as for a screen.
    let (shown_to, shown) = sync_channel(0);
    let (tell, told) = channel::<Do>();
    let (registrars, given) = channel();
    let (to_os, os) = channel();
    let window = std::thread::spawn(move || interface(paced, shown_to, registrars, to_os, told));
    let os = os.recv_timeout(LONG).expect("a window");
    let mut stops: Vec<Sender<()>> = Vec::new();
    let mut asked = Vec::new();
    let producers: Vec<_> = (0..BLUES.len())
        .map(|side| {
            let registrar = given.recv_timeout(LONG).expect("a surface");
            asked.push(registrar.clone());
            let (stop, stopped) = channel();
            stops.push(stop);
            let (first, published) = channel();
            let producer = std::thread::spawn(move || produce(registrar, side, first, stopped));
            published.recv_timeout(LONG).expect("a first frame");
            producer
        })
        .collect();
    tell.send(Do::Start).unwrap();
    let mut screen = Screen {
        shown,
        until: Instant::now() + LONG,
        newest: [0; 2],
        frames: [0; 2],
        covered: [[0; 4]; 2],
        size: SIZE,
        corner: [0; 4],
    };
    screen.frames_of_both(10);

    // The interface hangs in an update.
    let (hang, hung) = channel::<()>();
    tell.send(Do::Update(100, hung)).unwrap();
    screen.frames_of_both(100);
    screen.assert_box(0);
    for registrar in &asked {
        assert_eq!(registrar.status(), SurfaceStatus::Presented);
    }

    // The window grows meanwhile: the old picture stays where it was, the
    // rest is the window's base colour, and the surfaces go on.
    let grown = (SIZE.0 + 60, SIZE.1 + 30);
    os.resize(grown);
    while screen.size != grown {
        screen.next();
    }
    // An opaque window's base colour is white.
    assert_eq!(screen.corner, [255; 4]);
    screen.frames_of_both(3);
    assert_eq!(screen.size, grown);
    screen.assert_box(0);
    os.resize(SIZE);
    while screen.size != SIZE {
        screen.next();
    }
    drop(hang);

    // It works again, slowly.
    for update in 0..40u8 {
        let (busy, done) = channel::<()>();
        tell.send(Do::Update(100 + update, done)).unwrap();
        screen.frames_of_both(3);
        drop(busy);
    }

    // The producers end; the last frame of each, under the last box, stays.
    drop(stops);
    let last: Vec<u64> = {
        // Their textures come free as pictures are taken.
        while producers.iter().any(|p| !p.is_finished()) {
            match screen.shown.recv_timeout(Duration::from_millis(1)) {
                Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(e) => panic!("{e}"),
            }
        }
        producers.into_iter().map(|p| p.join().unwrap()).collect()
    };
    let (busy, done) = channel::<()>();
    tell.send(Do::Update(250, done)).unwrap();
    drop(busy);
    while screen.newest.to_vec() != last || !screen.has_box(250) {
        screen.next();
    }

    tell.send(Do::Quit).unwrap();
    drop(screen);
    window.join().unwrap();
    crate::shell::renderer::set_gpu_presenting(false);
}
