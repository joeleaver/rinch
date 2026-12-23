//! [`super::DeviceLife`]: every poll goes through it, and none reaches a lost
//! device.

use std::path::{Path, PathBuf};

fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        // Test code owns its devices.
        let test = name == "tests"
            || ["_test.rs", "_tests.rs", "_tests", "_oracle.rs"]
                .iter()
                .any(|end| name.ends_with(end));
        if test || name == "tests.rs" {
            continue;
        }
        if path.is_dir() {
            sources(&path, found);
        } else if name.ends_with(".rs") {
            found.push(path);
        }
    }
}

/// A poll, or a Vello call that polls, outside this file would not ask
/// whether the device is lost.
#[test]
fn every_poll_goes_through_the_device_life() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    assert!(
        files
            .iter()
            .any(|f| f.ends_with("android_runtime/present.rs")),
        "the Android shell is not built for the host: only this scan sees it"
    );
    let mut strays = Vec::new();
    let mut through_life = 0;
    for file in files {
        if file.ends_with("device_life.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        let code: String = text
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .flat_map(str::split_whitespace)
            .collect();
        for call in [
            "device.poll(",
            "device().poll(",
            "poll_all(",
            ".render_to_texture(",
            "renderer.check_frames(",
            "vello.check_frames(",
        ] {
            if code.contains(call) {
                strays.push(format!("{}: {call}", file.display()));
            }
        }
        // Each `PollType` belongs to a poll through a life.
        let polls = code.matches("PollType::").count();
        let covered = code.matches("life.poll(").count() + code.matches("life().poll(").count();
        if polls > covered {
            strays.push(format!("{}: PollType without a life", file.display()));
        }
        through_life += covered;
    }
    assert!(strays.is_empty(), "polls past `DeviceLife`: {strays:#?}");
    assert!(through_life >= 5, "the scan found the known polls");
}

#[cfg(feature = "gpu-renderer")]
mod gpu {
    //! A loss is faked by marking the life; the device itself works, so what
    //! is drawn on it after that is seen (`probe`). They need an adapter
    //! (`cargo test -p rinch --features gpu --lib -- --ignored gpu_lost`).
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    use peniko::kurbo::{Affine, Rect};
    use rinch_dom::paint::slicing::{SliceCoverage, SurfaceSlice};
    use vello::{FrameCheck, Scene};

    use crate::app::GpuFrame;
    use crate::device_life::{DeviceLife, probe};
    use crate::shell::desktop::WgpuRenderer;
    use crate::shell::screenshot::capture_live_texture_rgba;
    use crate::split_frame::SplitChange;

    fn renderer() -> WgpuRenderer {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default())).unwrap();
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let mut r = WgpuRenderer::offscreen(Arc::new(device), Arc::new(queue), 64, 64, format);
        r.stand_in = Some(Vec::new());
        r.in_flight.limit = Some(1);
        r
    }

    fn scene() -> Scene {
        let mut scene = Scene::new();
        let red = peniko::Color::from_rgb8(255, 0, 0);
        let rect = Rect::new(0.0, 0.0, 32.0, 32.0);
        scene.fill(peniko::Fill::NonZero, Affine::IDENTITY, red, None, &rect);
        scene
    }

    fn split() -> SplitChange {
        let rect = || SliceCoverage::Rect([0, 0, 8, 8]);
        SplitChange {
            drop: Vec::new(),
            all: true,
            add: vec![SurfaceSlice {
                surface_id: 1,
                region: (0, 0, 8, 8),
                above_in: Some(scene()),
                above_out: Some(scene()),
                own: rect(),
                ancestors: rect(),
                device_from_image: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                extents: (8, 8),
                straight_alpha: false,
                tainted: false,
                ink: Rect::new(0.0, 0.0, 8.0, 8.0),
                base: None,
            }],
        }
    }

    /// Each thing a window's renderer does, with a frame's counters still out
    /// to Vello and a frame in flight, polls a live device and leaves a lost
    /// one alone, without an error.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn gpu_lost_device_is_not_polled_by_its_renderer() {
        type Step = (&'static str, fn(&mut WgpuRenderer) -> Result<(), String>);
        let steps: [Step; 5] = [
            ("check_frames", |r| {
                r.check_frames();
                Ok(())
            }),
            ("paint_frame", |r| {
                r.paint_frame(GpuFrame::Full(&scene()), false)
            }),
            ("an unchanged paint_frame", |r| {
                r.paint_frame(GpuFrame::Unchanged, false)
            }),
            ("paint", |r| r.paint(&scene(), false)),
            ("apply_split", |r| r.apply_split(split())),
        ];
        for lost in [false, true] {
            for (name, step) in steps {
                let mut r = renderer();
                r.paint_frame(GpuFrame::Full(&scene()), false).unwrap();
                assert_eq!(r.in_flight.pending(), 1);
                let polled = probe::polled(&r.device, &r.queue);
                if lost {
                    r.life.note_lost();
                }
                step(&mut r).unwrap_or_else(|e| panic!("{name}, lost {lost}: {e}"));
                assert_eq!(polled.load(Ordering::SeqCst), !lost, "{name}, lost {lost}");
            }
        }
    }

    /// A frame on its way back from a dead device never comes: nothing is
    /// pending, so the event loop does not wake for it again and again.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn gpu_lost_device_has_no_frames_pending() {
        let mut r = renderer();
        // Its counters are not collected, whether the GPU is done or not.
        r.paint_frame(GpuFrame::Full(&scene()), false).unwrap();
        r.life.note_lost();
        assert_eq!(r.check_frames(), FrameCheck::Settled);
    }

    /// The loss comes from the frame's own first poll, or from a submission
    /// in the middle of it: the rest is not drawn, and it is no error.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn gpu_lost_partway_a_frame_is_dropped() {
        for n in [1, 2] {
            let mut r = renderer();
            let life = r.life.clone();
            probe::lose_at(n, &r.device, &r.queue, &life);
            r.paint_frame(GpuFrame::Full(&scene()), false).unwrap();
            assert!(life.is_lost(), "lost at {n}");
            assert!(r.stand_in.as_ref().unwrap().is_empty(), "presented at {n}");
        }
        // Between two slices: the second would have Vello poll for the
        // first's counters.
        let mut r = renderer();
        let (device, queue, life) = (r.device.clone(), r.queue.clone(), r.life.clone());
        probe::lose_at(1, &device, &queue, &life);
        r.apply_split(split()).unwrap();
        assert!(life.is_lost());
        assert!(r.split_surface_ids().is_empty(), "the rest was rendered");
    }

    /// A screenshot's wait is not begun once its own copy lost the device.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn gpu_lost_device_gives_no_screenshot() {
        let mut r = renderer();
        r.paint_frame(GpuFrame::Full(&scene()), false).unwrap();
        let shot = |life: &DeviceLife| {
            let format = wgpu::TextureFormat::Rgba8Unorm;
            capture_live_texture_rgba(life, &r.device, &r.queue, &r.render_texture, 64, 64, format)
        };
        let life = DeviceLife::default();
        assert!(shot(&life).is_ok());
        let after = probe::lose_at(1, &r.device, &r.queue, &life);
        assert!(shot(&life).is_err(), "lost by the copy");
        assert!(!after.load(Ordering::SeqCst), "waited for the copy");
        let polled = probe::polled(&r.device, &r.queue);
        assert!(shot(&life).is_err(), "lost before the copy");
        assert!(!polled.load(Ordering::SeqCst), "copied on a lost device");
    }
}
