//! Which GPU rinch draws with on a machine that has more than one (#3364).
//!
//! By default rinch uses **the system's GPU**: the adapter the platform lists
//! first, which is the one the desktop itself is drawn with. Browsers do the
//! same, for their compositor and for a page that states no preference. It
//! matters on a hybrid laptop. There the compositor runs on the integrated
//! GPU and the discrete one suspends while nothing holds it. Until #3364
//! rinch asked wgpu for `PowerPreference::HighPerformance`, so every window
//! woke the discrete GPU, kept it awake while the window was open, and
//! copied each frame across to the integrated GPU to present it.
//!
//! "First" is the platform's order, which already encodes that choice:
//!
//! - **Linux (Mesa).** Mesa's `VK_LAYER_MESA_device_select` layer lists the
//!   GPU the compositor (Wayland) or X server uses first, and honours
//!   `DRI_PRIME` (`DRI_PRIME=1` puts the other GPU first). An explicit power
//!   preference re-sorts by device type and so overrides both.
//! - **Windows.** DXGI, and recent Vulkan loaders, usually list adapters in
//!   the order of Windows' per-app GPU preference (Settings › Display ›
//!   Graphics); older loaders may not.
//! - **macOS.** Metal's device list has no such meaning, so `System` prefers
//!   the integrated GPU there, as browsers on a dual-GPU Mac do.
//!
//! A software adapter (lavapipe, llvmpipe, WARP) or another non-hardware one
//! never wins over a hardware GPU, whatever the order: without the Mesa
//! layer, Vulkan lists drivers alphabetically, and `lvp` sorts before `radeon`.
//!
//! An app picks the other policies with
//! [`App::gpu_preference`](crate::App::gpu_preference) (desktop) or
//! `rinch::web_gpu::set_gpu_preference` (browser), and anyone can override
//! the desktop choice with `RINCH_GPU_PREFERENCE`. Neither counts as
//! configuring the GPU device, so the software fallback and `RINCH_RENDERER`
//! keep working.

#[cfg(feature = "gpu-renderer")]
use std::sync::OnceLock;

#[cfg(any(feature = "gpu-renderer", test))]
use wgpu::DeviceType;

/// Which GPU rinch draws with when the machine has more than one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GpuPreference {
    /// The system's GPU: the one the platform lists first, which is the GPU
    /// the desktop is drawn with (on Linux, the compositor's; `DRI_PRIME`
    /// chooses another). On macOS, the integrated GPU. A software adapter is
    /// used only when there is no hardware GPU. In the browser, no preference
    /// is stated, so the browser chooses.
    #[default]
    System,
    /// The integrated (low-power) GPU, when there is one.
    LowPower,
    /// The discrete (high-performance) GPU, when there is one. On a hybrid
    /// laptop this keeps the discrete GPU awake while a window is open.
    HighPerformance,
}

impl GpuPreference {
    /// Parse a `RINCH_GPU_PREFERENCE` value: `system` (or `default`),
    /// `low-power` (or `low`, `integrated`), `high-performance` (or `high`,
    /// `discrete`). Case and `-`/`_` are not significant.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "system" | "default" => Some(Self::System),
            "low-power" | "low" | "integrated" => Some(Self::LowPower),
            "high-performance" | "high" | "discrete" => Some(Self::HighPerformance),
            _ => None,
        }
    }

    /// The wgpu power preference that states this policy to an
    /// implementation that chooses for itself (the browser's WebGPU).
    pub fn power_preference(self) -> wgpu::PowerPreference {
        match self {
            Self::System => wgpu::PowerPreference::None,
            Self::LowPower => wgpu::PowerPreference::LowPower,
            Self::HighPerformance => wgpu::PowerPreference::HighPerformance,
        }
    }

    #[cfg(any(feature = "gpu-renderer", test))]
    /// The policy as applied on this platform: `System` is `LowPower` on
    /// macOS, where the adapter order means nothing.
    fn effective(self, macos: bool) -> Self {
        match self {
            Self::System if macos => Self::LowPower,
            other => other,
        }
    }
}

#[cfg(any(feature = "gpu-renderer", test))]
/// How strongly an adapter of `device_type` is wanted under `preference`:
/// lower is better. Ties keep the platform's order.
fn rank(device_type: DeviceType, preference: GpuPreference) -> u8 {
    match (preference, device_type) {
        (GpuPreference::System, DeviceType::IntegratedGpu | DeviceType::DiscreteGpu) => 0,
        (GpuPreference::LowPower, DeviceType::IntegratedGpu) => 0,
        (GpuPreference::LowPower, DeviceType::DiscreteGpu) => 1,
        (GpuPreference::HighPerformance, DeviceType::DiscreteGpu) => 0,
        (GpuPreference::HighPerformance, DeviceType::IntegratedGpu) => 1,
        // As wgpu's own sort: `Other` may be a real GPU behind an API that
        // does not say (GL), so it comes before virtual and CPU adapters.
        (_, DeviceType::Other) => 2,
        (_, DeviceType::VirtualGpu) => 3,
        (_, DeviceType::Cpu) => 4,
    }
}

#[cfg(any(feature = "gpu-renderer", test))]
/// The index, in the platform's order, of the adapter to use among
/// `candidates` (the device types of the adapters that can present), or
/// `None` when there are none.
pub(crate) fn choose(
    candidates: &[DeviceType],
    preference: GpuPreference,
    macos: bool,
) -> Option<usize> {
    let preference = preference.effective(macos);
    // `min_by_key` returns the first of equal minimums: the platform's order
    // breaks ties.
    candidates
        .iter()
        .enumerate()
        .min_by_key(|(_, ty)| rank(**ty, preference))
        .map(|(index, _)| index)
}

#[cfg(feature = "gpu-renderer")]
static REQUESTED: OnceLock<GpuPreference> = OnceLock::new();

/// Install the app's choice. Called once by [`App::run`](crate::App::run)
/// before the window exists; a second call is ignored, like the renderer.
#[cfg(feature = "gpu-renderer")]
pub(crate) fn set_requested(preference: GpuPreference) {
    let _ = REQUESTED.set(preference);
}

/// The desktop's preference: `RINCH_GPU_PREFERENCE` when it names one, else
/// the app's choice, else [`GpuPreference::System`].
#[cfg(feature = "gpu-renderer")]
pub(crate) fn resolved() -> GpuPreference {
    let env = std::env::var("RINCH_GPU_PREFERENCE").ok();
    resolve(REQUESTED.get().copied(), env.as_deref())
}

#[cfg(any(feature = "gpu-renderer", test))]
/// [`resolved`] without the globals, for tests. An unrecognised variable is
/// reported and ignored rather than guessed at.
pub(crate) fn resolve(app: Option<GpuPreference>, env: Option<&str>) -> GpuPreference {
    if let Some(value) = env.filter(|v| !v.trim().is_empty()) {
        match GpuPreference::parse(value) {
            Some(preference) => return preference,
            None => tracing::warn!(
                "RINCH_GPU_PREFERENCE={value:?} is not one of system, low-power, \
                 high-performance; ignoring it"
            ),
        }
    }
    app.unwrap_or_default()
}

/// The adapter rinch's own desktop device goes on: of the adapters
/// `instance` has that can present to `surface` (any adapter, with no
/// surface yet), the one [`choose`] picks under [`resolved`].
#[cfg(feature = "gpu-renderer")]
pub(crate) fn request_adapter(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'_>>,
) -> Result<wgpu::Adapter, String> {
    let preference = resolved();
    let mut adapters: Vec<wgpu::Adapter> =
        pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()))
            .into_iter()
            .filter(|adapter| surface.is_none_or(|s| adapter.is_surface_supported(s)))
            .collect();
    let types: Vec<DeviceType> = adapters
        .iter()
        .map(|adapter| adapter.get_info().device_type)
        .collect();
    let index = choose(&types, preference, cfg!(target_os = "macos")).ok_or_else(|| {
        if surface.is_some() {
            "no GPU adapter can present to the window".to_owned()
        } else {
            "no GPU adapter".to_owned()
        }
    })?;
    let adapter = adapters.swap_remove(index);
    tracing::debug!(
        "GPU preference {preference:?}: {:?} of {} candidate adapter(s)",
        adapter.get_info().name,
        types.len()
    );
    Ok(adapter)
}

#[cfg(test)]
#[path = "gpu_preference_tests.rs"]
mod tests;
