//! Which adapter each [`GpuPreference`] picks (#3364).

use super::*;
use DeviceType::{Cpu, DiscreteGpu, IntegratedGpu, Other, VirtualGpu};

/// A hybrid laptop on Linux: Mesa's device-select layer lists the
/// compositor's integrated GPU first.
const LAPTOP: [DeviceType; 3] = [IntegratedGpu, DiscreteGpu, Cpu];
/// A desktop whose discrete GPU drives the display, with the CPU's iGPU
/// enabled (the RX 9070 XT + Ryzen 9950X3D box of #3364).
const DESKTOP: [DeviceType; 3] = [DiscreteGpu, IntegratedGpu, Cpu];

#[test]
fn system_takes_the_first_hardware_gpu_in_the_platforms_order() {
    assert_eq!(choose(&LAPTOP, GpuPreference::System, false), Some(0));
    assert_eq!(choose(&DESKTOP, GpuPreference::System, false), Some(0));
}

/// The pre-#3364 behaviour, `HighPerformance`, picked the discrete GPU on the
/// laptop: the default must not.
#[test]
fn the_default_does_not_wake_a_laptops_discrete_gpu() {
    let default = GpuPreference::default();
    assert_eq!(default, GpuPreference::System);
    assert_eq!(
        LAPTOP[choose(&LAPTOP, default, false).unwrap()],
        IntegratedGpu
    );
}

/// Without Mesa's layer, Vulkan lists drivers alphabetically: lavapipe
/// (`lvp`) before `radeon`.
#[test]
fn system_never_prefers_a_software_or_virtual_adapter_to_hardware() {
    assert_eq!(
        choose(&[Cpu, DiscreteGpu], GpuPreference::System, false),
        Some(1)
    );
    assert_eq!(
        choose(
            &[VirtualGpu, Other, IntegratedGpu],
            GpuPreference::System,
            false
        ),
        Some(2)
    );
    assert_eq!(
        choose(&[Cpu, VirtualGpu, Other], GpuPreference::System, false),
        Some(2)
    );
    assert_eq!(choose(&[Cpu], GpuPreference::System, false), Some(0));
    assert_eq!(choose(&[], GpuPreference::System, false), None);
}

#[test]
fn explicit_preferences_sort_by_device_type() {
    assert_eq!(choose(&DESKTOP, GpuPreference::LowPower, false), Some(1));
    assert_eq!(
        choose(&LAPTOP, GpuPreference::HighPerformance, false),
        Some(1)
    );
    // With only one kind, either preference takes it.
    assert_eq!(
        choose(&[Cpu, DiscreteGpu], GpuPreference::LowPower, false),
        Some(1)
    );
    assert_eq!(
        choose(&[Cpu, IntegratedGpu], GpuPreference::HighPerformance, false),
        Some(1)
    );
}

#[test]
fn system_on_macos_is_the_integrated_gpu() {
    assert_eq!(choose(&DESKTOP, GpuPreference::System, true), Some(1));
    assert_eq!(choose(&[DiscreteGpu], GpuPreference::System, true), Some(0));
    // An explicit choice is kept.
    assert_eq!(
        choose(&DESKTOP, GpuPreference::HighPerformance, true),
        Some(0)
    );
}

#[test]
fn parse_accepts_the_documented_spellings() {
    for (text, want) in [
        ("system", GpuPreference::System),
        ("Default", GpuPreference::System),
        ("low-power", GpuPreference::LowPower),
        ("LOW_POWER", GpuPreference::LowPower),
        ("integrated", GpuPreference::LowPower),
        (" high ", GpuPreference::HighPerformance),
        ("high-performance", GpuPreference::HighPerformance),
        ("discrete", GpuPreference::HighPerformance),
    ] {
        assert_eq!(GpuPreference::parse(text), Some(want), "{text:?}");
    }
    assert_eq!(GpuPreference::parse("fast"), None);
}

#[test]
fn the_environment_overrides_the_app_and_a_bad_value_is_ignored() {
    let app = Some(GpuPreference::HighPerformance);
    assert_eq!(resolve(app, Some("low-power")), GpuPreference::LowPower);
    assert_eq!(
        resolve(app, Some("nonsense")),
        GpuPreference::HighPerformance
    );
    assert_eq!(resolve(app, Some("  ")), GpuPreference::HighPerformance);
    assert_eq!(resolve(app, None), GpuPreference::HighPerformance);
    assert_eq!(resolve(None, None), GpuPreference::System);
}

#[test]
fn the_browser_is_told_no_preference_by_default() {
    assert_eq!(
        GpuPreference::System.power_preference(),
        wgpu::PowerPreference::None
    );
    assert_eq!(
        GpuPreference::HighPerformance.power_preference(),
        wgpu::PowerPreference::HighPerformance
    );
}

/// `App::run`'s call reaches the adapter choice: [`resolved`] reads what
/// [`set_requested`] stored (under whatever `RINCH_GPU_PREFERENCE` the test
/// process has). `HighPerformance`, so a GPU test later in this process at
/// worst gets the discrete GPU, which every preference allows.
#[cfg(feature = "gpu-renderer")]
#[test]
fn the_apps_choice_reaches_the_adapter_request() {
    set_requested(GpuPreference::HighPerformance);
    let env = std::env::var("RINCH_GPU_PREFERENCE").ok();
    assert_eq!(
        resolved(),
        resolve(Some(GpuPreference::HighPerformance), env.as_deref())
    );
    if env.is_none() {
        assert_eq!(resolved(), GpuPreference::HighPerformance);
    }
}
