//! A real window's surface configured while another thread submits (#3891).
//!
//! The window is on a private Xvfb each test starts for itself, never on the
//! session's display. They need Xvfb (on `PATH`, or `$RINCH_XVFB`) and a
//! Vulkan adapter that presents there, which lavapipe does:
//!
//! ```bash
//! VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json WGPU_BACKEND=vulkan \
//!   cargo test -p rinch --features gpu --lib -- --ignored gpu_configure_3891 --test-threads=1
//! ```

use std::ffi::CString;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rinch_platform::PlatformRenderer;
use wgpu::rwh;
use x11_dl::xlib;

use super::configuring::{configure, configured, device_is_gone};
use super::{GATE, gpu_submit_guard};
use crate::app::GpuFrame;
use crate::device_life::DeviceLife;
use crate::shell::desktop::WgpuRenderer;

/// An Xvfb with one window on it.
struct XWindow {
    xlib: xlib::Xlib,
    display: *mut xlib::Display,
    window: xlib::Window,
    server: Child,
}

impl XWindow {
    fn open() -> Self {
        let xvfb = std::env::var_os("RINCH_XVFB").unwrap_or_else(|| "Xvfb".into());
        // `-displayfd 1`: a free display, its number on stdout once it is up.
        let mut server = Command::new(xvfb)
            .args(["-displayfd", "1", "-nolisten", "tcp", "-screen", "0"])
            .arg("1024x768x24")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("Xvfb starts");
        let mut number = String::new();
        BufReader::new(server.stdout.take().expect("piped"))
            .read_line(&mut number)
            .expect("Xvfb's display number");
        let name = CString::new(format!(":{}", number.trim())).unwrap();
        let xlib = xlib::Xlib::open().expect("libX11");
        // SAFETY: plain Xlib calls on the display opened here, which is
        // closed after everything made from it is gone (`Drop`). The driver
        // presents from threads of its own: `XInitThreads` comes first.
        let (display, window) = unsafe {
            (xlib.XInitThreads)();
            let display = (xlib.XOpenDisplay)(name.as_ptr());
            assert!(!display.is_null(), "no display {name:?}");
            let root = (xlib.XDefaultRootWindow)(display);
            let window = (xlib.XCreateSimpleWindow)(display, root, 0, 0, 640, 480, 0, 0, 0);
            (xlib.XMapWindow)(display, window);
            (xlib.XSync)(display, 0);
            (display, window)
        };
        Self {
            xlib,
            display,
            window,
            server,
        }
    }

    /// Give the window a size: a surface can only be configured at it.
    fn resize(&self, (w, h): (u32, u32)) {
        // SAFETY: this window on its open display.
        unsafe {
            (self.xlib.XResizeWindow)(self.display, self.window, w, h);
            (self.xlib.XSync)(self.display, 0);
        }
    }
}

impl Drop for XWindow {
    fn drop(&mut self) {
        // SAFETY: opened in `open`, and the surface is dropped before this.
        unsafe { (self.xlib.XCloseDisplay)(self.display) };
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

/// A surface on the window, and the device that presents to it. The surface
/// is declared before the window, so it goes first.
struct Fixture {
    surface: Option<wgpu::Surface<'static>>,
    config: wgpu::SurfaceConfiguration,
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    life: DeviceLife,
    window: XWindow,
}

const SIZES: [(u32, u32); 2] = [(640, 480), (600, 500)];

impl Fixture {
    fn new() -> Self {
        let window = XWindow::open();
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let display = std::ptr::NonNull::new(window.display.cast());
        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(rwh::XlibDisplayHandle::new(display, 0).into()),
            raw_window_handle: rwh::XlibWindowHandle::new(window.window).into(),
        };
        // SAFETY: the window outlives the surface (see `Fixture`).
        let surface = unsafe { instance.create_surface_unsafe(target) }.expect("a surface");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .expect("an adapter that presents to Xvfb (lavapipe does)");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default())).expect("a device");
        let (w, h) = SIZES[0];
        let mut config = surface.get_default_config(&adapter, w, h).unwrap();
        config.usage |= wgpu::TextureUsages::COPY_DST;
        config.format = wgpu::TextureFormat::Bgra8Unorm;
        Self {
            surface: Some(surface),
            config,
            device: Arc::new(device),
            queue: Arc::new(queue),
            life: DeviceLife::default(),
            window,
        }
    }

    /// Size the window and the configuration for the `n`th configure.
    fn size(&mut self, n: usize) {
        let size = SIZES[n % SIZES.len()];
        self.window.resize(size);
        (self.config.width, self.config.height) = size;
    }

    fn configure(&self) -> bool {
        configure(
            &self.life,
            self.surface.as_ref().unwrap(),
            &self.device,
            &self.queue,
            &self.config,
        )
    }

    /// One bare `Surface::configure`; `false` on the error #3891 is about.
    fn configure_once(&self) -> bool {
        configured(self.surface.as_ref().unwrap(), &self.device, &self.config)
    }
}

/// A thread that always has some submissions in flight, as a game's render
/// loop has.
struct Submitter {
    stop: Arc<AtomicBool>,
    submitted: Arc<AtomicUsize>,
    thread: Option<JoinHandle<()>>,
}

impl Submitter {
    fn start(f: &Fixture, guarded: bool) -> Self {
        let (device, queue) = (f.device.clone(), f.queue.clone());
        let stop = Arc::new(AtomicBool::new(false));
        let submitted = Arc::new(AtomicUsize::new(0));
        let (stopped, count) = (stop.clone(), submitted.clone());
        let thread = std::thread::spawn(move || {
            let view = device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("the app's frame"),
                    size: wgpu::Extent3d {
                        width: 2048,
                        height: 2048,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&Default::default());
            let mut in_flight = std::collections::VecDeque::new();
            while !stopped.load(Ordering::Relaxed) {
                let mut encoder = device.create_command_encoder(&Default::default());
                drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::RED),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                }));
                let commands = encoder.finish();
                let guard = guarded.then(gpu_submit_guard);
                in_flight.push_back(queue.submit([commands]));
                drop(guard);
                count.fetch_add(1, Ordering::Relaxed);
                if in_flight.len() > 8 {
                    let _ = device.poll(wgpu::PollType::Wait {
                        submission_index: in_flight.pop_front(),
                        timeout: None,
                    });
                }
            }
        });
        let this = Self {
            stop,
            submitted,
            thread: Some(thread),
        };
        while this.submitted() < 8 {
            std::thread::yield_now();
        }
        this
    }

    fn submitted(&self) -> usize {
        self.submitted.load(Ordering::Relaxed)
    }
}

impl Drop for Submitter {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let joined = self.thread.take().unwrap().join();
        if !std::thread::panicking() {
            joined.expect("the submitting thread");
        }
    }
}

const ROUNDS: usize = 60;
/// Whether an unguarded submit meets a configure is a race: the controls try
/// until one does, this often at most.
const CONTROL_ROUNDS: usize = 3000;

/// The bug, and the guard: with the thread's submits unguarded, bare
/// configures fail; guarded, each one succeeds at its first try, and the
/// thread goes on submitting in between.
#[test]
#[ignore = "needs a GPU adapter and Xvfb"]
fn gpu_configure_3891_never_fails_with_guarded_submits() {
    let mut f = Fixture::new();
    let unguarded = Submitter::start(&f, false);
    let mut failed = 0;
    for n in 0..CONTROL_ROUNDS {
        f.size(n);
        failed += usize::from(!f.configure_once());
        if n >= ROUNDS && failed > 0 {
            println!("{failed} of {} bare configures failed", n + 1);
            break;
        }
    }
    drop(unguarded);
    assert!(
        failed > 0,
        "the control: nothing raced, so this shows nothing"
    );

    let guarded = Submitter::start(&f, true);
    let before = guarded.submitted();
    for n in 0..ROUNDS {
        f.size(n);
        let first_try = {
            let _alone = GATE.configure();
            f.configure_once()
        };
        assert!(first_try, "configure {n} failed under the gate");
        assert!(f.configure(), "configure {n}");
    }
    assert!(guarded.submitted() > before, "it was not kept out for good");
    drop(guarded);

    // `configure` itself waits for a guard.
    let (held, holding) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        let _guard = gpu_submit_guard();
        held.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(100));
    });
    holding.recv().unwrap();
    let start = Instant::now();
    assert!(f.configure());
    assert!(start.elapsed() > Duration::from_millis(60), "did not wait");
    holder.join().unwrap();
}

/// Unguarded submits do not end the program: a configure that cannot go
/// through says so and changes nothing, and one does once the thread stops.
#[test]
#[ignore = "needs a GPU adapter and Xvfb"]
fn gpu_configure_3891_survives_unguarded_submits() {
    let mut f = Fixture::new();
    let unguarded = Submitter::start(&f, false);
    let mut refused = 0;
    for n in 0..ROUNDS {
        f.size(n);
        let start = Instant::now();
        refused += usize::from(!f.configure());
        assert!(start.elapsed() < Duration::from_secs(2), "bounded");
    }
    println!("{refused} of {ROUNDS} configures refused");
    drop(unguarded);
    f.size(1);
    assert!(f.configure(), "nothing in the way");
    let surface = f.surface.as_ref().unwrap();
    use wgpu::CurrentSurfaceTexture as Current;
    match surface.get_current_texture() {
        Current::Success(t) | Current::Suboptimal(t) => {
            assert_eq!((t.texture.width(), t.texture.height()), SIZES[1]);
        }
        other => panic!("no frame at the new size: {other:?}"),
    }
}

/// A configure that fails drops the callbacks of the work that finishes in
/// its wait. Those of work given before it are called all the same, or Vello
/// would wait for a frame's counters for good.
#[test]
#[ignore = "needs a GPU adapter and Xvfb"]
fn gpu_configure_3891_calls_back_for_earlier_work() {
    let mut f = Fixture::new();
    let _unguarded = Submitter::start(&f, false);
    for n in 0..ROUNDS {
        f.size(n);
        let buffer = f.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 4,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        f.queue.write_buffer(&buffer, 0, &[1; 4]);
        super::submit(&f.queue, None);
        let mapped = Arc::new(AtomicBool::new(false));
        let seen = mapped.clone();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            seen.store(r.is_ok(), Ordering::SeqCst)
        });
        let _ = f.configure();
        // The submitting thread's own poll may be the one that calls it.
        let start = Instant::now();
        while !mapped.load(Ordering::SeqCst) {
            assert!(
                start.elapsed() < Duration::from_secs(2),
                "configure {n} lost it"
            );
            std::thread::yield_now();
        }
    }
}

/// An app's device destroyed before rinch hears of it: nothing is called back
/// on it any more, and a configure does not wait for that.
#[test]
#[ignore = "needs a GPU adapter and Xvfb"]
fn gpu_configure_3891_goes_on_with_a_destroyed_device() {
    let f = Fixture::new();
    assert!(f.configure());
    super::submit(&f.queue, None);
    assert!(!device_is_gone(&f.device), "it is there");
    f.device.destroy();
    assert!(device_is_gone(&f.device));
    let start = Instant::now();
    f.configure();
    let took = start.elapsed();
    assert!(took < Duration::from_millis(200), "waited {took:?}");
}

/// The desktop renderer, resized while a thread submits without a guard: it
/// presents no frame while its surface is not configured, asks for another
/// each time, and presents at the new size once it is.
#[test]
#[ignore = "needs a GPU adapter and Xvfb"]
fn gpu_configure_3891_owes_a_window_its_frame() {
    let mut f = Fixture::new();
    let (device, queue) = (f.device.clone(), f.queue.clone());
    let mut r = WgpuRenderer::offscreen(device, queue, 640, 480, f.config.format);
    r.presenter.surface = f.surface.take();
    let scene = vello::Scene::new();
    let paint = |r: &mut WgpuRenderer| {
        r.paint_frame(GpuFrame::Full(&scene), false)
            .expect("no error");
        r.presented
    };

    let unguarded = [(); 3].map(|()| Submitter::start(&f, false));
    let mut owed = 0;
    for n in 0..CONTROL_ROUNDS {
        if n >= ROUNDS && owed > 0 {
            break;
        }
        f.size(n);
        r.resize(f.config.width, f.config.height);
        if !paint(&mut r) {
            assert_eq!(
                r.check_frames(),
                vello::FrameCheck::Lost,
                "asks for another"
            );
            owed += 1;
        }
    }
    println!("{owed} frames owed");
    assert!(owed > 0, "the control: every configure went through");
    drop(unguarded);

    assert!(paint(&mut r), "the owed frame");
    f.size(1);
    r.resize(f.config.width, f.config.height);
    assert!(paint(&mut r), "a resize with nothing in the way");
    drop(r); // the surface, before its window
}
