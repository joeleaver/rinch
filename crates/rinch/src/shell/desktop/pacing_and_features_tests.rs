use super::present_mode::{VsyncTarget, presentation_of};
use super::*;
use crate::window::Presentation;
use PresentMode::{Fifo, FifoRelaxed, Immediate, Mailbox};

/// Present-mode lists as drivers report them (Vulkan on X11 and Wayland
/// under Mesa, NVIDIA, Metal, DX12, and a FIFO-only compositor).
const SURFACES: [(&str, &[PresentMode]); 6] = [
    ("mesa x11", &[Immediate, Mailbox, Fifo, FifoRelaxed]),
    ("mesa wayland", &[Mailbox, Fifo, Immediate]),
    ("mailbox, no immediate", &[Fifo, Mailbox]),
    ("metal", &[Fifo, Immediate]),
    ("fifo only", &[Fifo]),
    ("nothing listed", &[]),
];

#[test]
fn vsync_on_is_what_auto_vsync_picked() {
    // `FifoRelaxed` where offered, else `Fifo`: today's `AutoVsync`, so
    // turning nothing off changes nothing.
    let want = [FifoRelaxed, Fifo, Fifo, Fifo, Fifo, Fifo];
    for ((name, offered), want) in SURFACES.iter().zip(want) {
        assert_eq!(choose_present_mode(true, offered), want, "{name}");
        assert_eq!(presentation_of(want), Presentation::Vsync, "{name}");
    }
}

#[test]
fn vsync_off_prefers_immediate_then_mailbox_and_falls_back_to_vsync() {
    let want = [Immediate, Immediate, Mailbox, Immediate, Fifo, Fifo];
    let says = [
        Presentation::Immediate,
        Presentation::Immediate,
        Presentation::Mailbox,
        Presentation::Immediate,
        Presentation::Vsync,
        Presentation::Vsync,
    ];
    for (((name, offered), want), says) in SURFACES.iter().zip(want).zip(says) {
        assert_eq!(choose_present_mode(false, offered), want, "{name}");
        assert_eq!(pacing_outcomes(offered).off, says, "{name}");
        assert_eq!(pacing_outcomes(offered).on, Presentation::Vsync, "{name}");
    }
}

/// A surface offering only `FifoRelaxed` beside `Fifo` keeps vsync off
/// paced, on plain `Fifo` as wgpu's `AutoNoVsync` falls back: relaxed
/// FIFO still waits for a refresh when the frame is on time, so it is not
/// an uncapped mode.
#[test]
fn fifo_relaxed_is_not_uncapped() {
    assert_eq!(choose_present_mode(false, &[Fifo, FifoRelaxed]), Fifo);
    assert_eq!(choose_present_mode(true, &[Fifo, FifoRelaxed]), FifoRelaxed);
    assert!(!presentation_of(FifoRelaxed).is_uncapped());
    assert!(Presentation::Mailbox.is_uncapped() && Presentation::Immediate.is_uncapped());
}

#[test]
fn a_request_reconfigures_only_when_the_mode_changes() {
    let offered = [Fifo, Mailbox, Immediate];
    let mut mode = choose_present_mode(true, &offered);
    assert_eq!(
        retarget_present_mode(&mut mode, true, &offered),
        (Presentation::Vsync, false),
        "asking for what it does is no reconfigure"
    );
    assert_eq!(
        retarget_present_mode(&mut mode, false, &offered),
        (Presentation::Immediate, true)
    );
    assert_eq!(mode, Immediate);
    assert_eq!(
        retarget_present_mode(&mut mode, false, &offered),
        (Presentation::Immediate, false)
    );
    assert_eq!(
        retarget_present_mode(&mut mode, true, &offered),
        (Presentation::Vsync, true)
    );
    assert_eq!(mode, Fifo);
    // A FIFO-only surface: off changes nothing, and says so.
    let mut fifo = Fifo;
    assert_eq!(
        retarget_present_mode(&mut fifo, false, &[Fifo]),
        (Presentation::Vsync, false)
    );
}

/// A surface that records what it was asked.
#[derive(Default)]
struct FakeSurface {
    asked: Vec<bool>,
}

impl VsyncTarget for FakeSurface {
    fn set_vsync(&mut self, on: bool) -> Presentation {
        self.asked.push(on);
        if on {
            Presentation::Vsync
        } else {
            Presentation::Immediate
        }
    }
}

/// The runtime's `apply_vsync` hands the request to the main window's
/// surface and the DevTools window's, whichever exist.
#[test]
fn a_vsync_request_reaches_every_surface_that_exists() {
    let (mut main, mut devtools) = (FakeSurface::default(), FakeSurface::default());
    apply_vsync_to(false, [Some(&mut main), Some(&mut devtools)]);
    apply_vsync_to(true, [Some(&mut main), None]);
    assert_eq!(main.asked, [false, true]);
    assert_eq!(devtools.asked, [false]);
}

/// An adapter with some features and not others, off the empty set.
fn adapter() -> Features {
    Features::TIMESTAMP_QUERY
        | Features::FLOAT32_FILTERABLE
        | Features::DEPTH_CLIP_CONTROL
        | Features::BGRA8UNORM_STORAGE
}

#[test]
fn optional_limits_follow_the_adapter_2121() {
    let adapter = Limits {
        max_storage_buffer_binding_size: 1 << 30,
        max_bind_groups: 4,
        ..Limits::default()
    };
    let wanted = Limits {
        max_storage_buffer_binding_size: 1 << 31,
        max_bind_groups: 6,
        ..Limits::default()
    };
    let required = Limits {
        max_bind_groups: 5,
        ..Limits::default()
    };
    let got = device_limits(&required, Some(&wanted), &adapter);
    // As far as the adapter goes, and no further.
    assert_eq!(got.max_storage_buffer_binding_size, 1 << 30);
    // Never below what is required, even past the adapter (creation fails on it, named).
    assert_eq!(got.max_bind_groups, 5);
    // Nothing asked for: the required limits as they are.
    assert_eq!(device_limits(&required, None, &adapter), required);
    // An alignment (lower is better) is not loosened past the adapter's.
    let strict = Limits {
        min_uniform_buffer_offset_alignment: 64,
        ..Limits::default()
    };
    let asked = Limits {
        min_uniform_buffer_offset_alignment: 32,
        ..Limits::default()
    };
    assert_eq!(
        device_limits(&Limits::default(), Some(&asked), &strict)
            .min_uniform_buffer_offset_alignment,
        64
    );
}

#[test]
fn optional_features_are_requested_where_the_adapter_has_them() {
    let optional =
        Features::TIMESTAMP_QUERY | Features::SHADER_F16 | Features::TEXTURE_BINDING_ARRAY;
    let got = device_features(Features::DEPTH_CLIP_CONTROL, optional, adapter(), false)
        .expect("required features the adapter has");
    assert_eq!(
        got,
        Features::DEPTH_CLIP_CONTROL | Features::TIMESTAMP_QUERY,
        "the required ones, and of the optional only those the adapter has"
    );
    // None of the optional ones on this adapter: still a device.
    assert_eq!(
        device_features(Features::empty(), Features::SHADER_F16, adapter(), false),
        Ok(Features::empty())
    );
}

#[test]
fn a_missing_required_feature_fails_and_is_named() {
    let required = Features::FLOAT32_FILTERABLE | Features::SHADER_F16 | Features::MULTIVIEW;
    assert_eq!(
        device_features(required, Features::TIMESTAMP_QUERY, adapter(), false),
        Err(Features::SHADER_F16 | Features::MULTIVIEW),
        "exactly the ones the adapter lacks"
    );
}

/// An adapter that has an experimental feature: asked for as optional
/// (`Features::all()` included) it is still not requested, since wgpu
/// refuses one without an opt-in and the device would fail (review of
/// #2104).
#[test]
fn an_experimental_optional_feature_is_never_requested() {
    let experimental = Features::EXPERIMENTAL_RAY_QUERY;
    assert!(Features::all_experimental_mask().contains(experimental));
    let adapter = adapter() | experimental;
    assert_eq!(
        device_features(Features::empty(), experimental, adapter, false),
        Ok(Features::empty())
    );
    assert_eq!(
        device_features(Features::empty(), Features::all(), adapter, false),
        Ok(adapter - experimental),
        "everything the adapter has but the experimental one"
    );
}

#[test]
fn bgra_storage_comes_with_a_bgra_surface_on_an_adapter_that_has_it() {
    let none = Features::empty();
    assert_eq!(
        device_features(none, none, adapter(), true),
        Ok(Features::BGRA8UNORM_STORAGE)
    );
    assert_eq!(device_features(none, none, adapter(), false), Ok(none));
    assert_eq!(
        device_features(none, none, adapter() - Features::BGRA8UNORM_STORAGE, true),
        Ok(none)
    );
}

/// #2085 on a real adapter (lavapipe in CI): optional features the
/// adapter has are granted, one it lacks is left out rather than failing
/// the device, and the same feature as a required one fails, naming it.
#[test]
#[ignore = "needs a GPU adapter (lavapipe in CI)"]
fn gpu_optional_features_follow_the_adapter_2085() {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("a GPU adapter");
    let has = adapter.features();
    // A feature this adapter lacks (and that needs no experimental
    // opt-in), and one it has, whichever adapter this is.
    let lacks = Features::all()
        .iter()
        .find(|f| !has.contains(*f) && !Features::all_experimental_mask().contains(*f))
        .expect("an adapter without every feature");
    let present = [
        Features::TIMESTAMP_QUERY,
        Features::DEPTH_CLIP_CONTROL,
        Features::FLOAT32_FILTERABLE,
        Features::INDIRECT_FIRST_INSTANCE,
    ]
    .into_iter()
    .find(|f| has.contains(*f))
    .expect("an adapter with one of the common features");
    let config = RinchGpuConfig {
        optional_features: lacks | present,
        ..Default::default()
    };
    let (device, _queue) = request_rinch_device(&adapter, TextureFormat::Rgba8Unorm, Some(&config))
        .expect("optional features never fail the device");
    assert!(device.features().contains(present), "{present:?} granted");
    assert!(!device.features().contains(lacks), "{lacks:?} left out");

    // Everything as optional, experimental features included (an adapter
    // that has one, RADV and llvmpipe among them, refused the device when
    // one was requested without an opt-in): the device starts, with every
    // feature the adapter has but the experimental ones.
    let everything = RinchGpuConfig {
        optional_features: Features::all(),
        ..Default::default()
    };
    let (device, _queue) =
        request_rinch_device(&adapter, TextureFormat::Rgba8Unorm, Some(&everything))
            .expect("Features::all() as optional never fails the device");
    assert_eq!(
        device.features() & !Features::all_experimental_mask(),
        has & !Features::all_experimental_mask()
    );
    assert!(
        (device.features() & Features::all_experimental_mask()).is_empty(),
        "no experimental feature requested"
    );

    let required = RinchGpuConfig {
        required_features: lacks,
        ..Default::default()
    };
    let err = request_rinch_device(&adapter, TextureFormat::Rgba8Unorm, Some(&required))
        .expect_err("a required feature the adapter lacks fails");
    assert!(
        err.contains(&format!("{lacks:?}")),
        "the error names the missing feature: {err}"
    );
}

/// #2473 on a real adapter (lavapipe in CI): rinch's device opens no
/// memory block larger than [`DEVICE_MEMORY_BLOCK`] (4 MiB), however much
/// is allocated. Ten 3 MiB buffers fill several blocks; with
/// `MemoryHints::MemoryUsage` the blocks doubled as they opened (8, 16,
/// 32 MiB; host-visible 4, 8, 16), and at #2473's 8 MiB two shared one.
#[test]
#[ignore = "needs a GPU adapter (lavapipe in CI)"]
fn gpu_memory_blocks_stay_at_4_mib_2473() {
    const MIB: u64 = 1 << 20;
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("a GPU adapter");
    let (device, _queue) =
        request_rinch_device(&adapter, TextureFormat::Rgba8Unorm, None).expect("rinch's device");
    let buffers: Vec<wgpu::Buffer> = (0..10)
        .map(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("gpu_memory_blocks_stay_at_4_mib_2473"),
                size: 3 * MIB,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        })
        .collect();
    let report = device
        .generate_allocator_report()
        .expect("the backend's allocator reports its blocks");
    let sizes: Vec<u64> = report.blocks.iter().map(|block| block.size).collect();
    assert!(
        report.total_allocated_bytes >= 30 * MIB,
        "the ten buffers are in the report: {} bytes allocated",
        report.total_allocated_bytes
    );
    assert!(
        sizes.len() > 1,
        "the buffers fill more than one block: {sizes:?}"
    );
    assert!(
        sizes.iter().all(|&size| size <= 4 * MIB),
        "no block is larger than 4 MiB: {sizes:?}"
    );
    drop(buffers);
}
