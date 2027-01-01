//! Emits the `software_shell` cfg alias (issue #140).
//!
//! `software_shell` is set when a native shell can present via the TinySkia
//! software painter: every `windowing` build (`desktop` included), and an
//! `android` build that the GPU shell (`android-gpu`) did not replace. Painter
//! selection is **additive**: the Vello painter is gated on
//! `any(gpu-renderer, android-gpu, embed)` and the software painter on
//! `software_shell`, so `windowing` + `embed` carries BOTH painters (the winit
//! shell drives `build_pixels`/TinySkia while embed `RinchContext`s drive
//! `build_scene`/Vello), and so does `windowing` + `gpu-renderer` (or `gpu`),
//! whose winit shell picks one of the two when it creates the window
//! and falls back to the software one when the GPU cannot start
//! (`shell::renderer`). One alias here instead of repeating the compound
//! condition at every gate in `app/`.
//!
//! "Is a GPU compositor presenting?" is therefore a runtime question on a
//! `gpu-renderer` build: ask `shell::renderer::gpu_presenting()`, never
//! `cfg!(not(software_shell))`.

//!
//! Two more for the GPU render callback (#1768): `web_gpu` is the browser
//! with the `web-gpu` feature (`wasm32-unknown-unknown`; the feature does
//! nothing elsewhere), and `surface_gpu` is either half of the API, desktop
//! (`gpu-renderer`) or web (`web_gpu`), for the types and methods both share.
//!
//! `freedesktop` (#3716) is Linux and the four BSDs: the desktops whose tray
//! is the StatusNotifierItem service over D-Bus (ksni) and whose windows wear
//! the DOM menu bar, the native one (muda's GTK 3) being built only to fill
//! the shortcut registry. One alias, so a tray or menu cfg cannot name Linux
//! and forget a BSD. The dependency tables in `Cargo.toml` cannot read a cfg
//! set here, so they spell the same five out.
//!
//! `surface_worker` (#3894) is the feature of that name in a build with
//! `surface_gpu`, whose frames a surface worker draws.
//!
//! `damage_frames` is every build with a renderer that repaints only what
//! changed (`app/frame_damage.rs`): `software_shell`, or `embed`, whose
//! overlay does since #3933. `gpu_frames` is those that do so on the GPU
//! (`app/gpu_frame.rs`): `gpu-renderer` or `embed`.
//!
//! `desktop_dialogs` is the `file-dialogs` feature where rfd shows the dialogs:
//! everywhere but iOS, whose document picker (`file/ios.rs`) gives copies and
//! not paths, and has none of the desktop's modal windows.
//!
//! `raw_host` (#3893) is every build with something that routes a surface's
//! raw input: the app (`windowing`, `android`, `embed`) or the browser.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(software_shell)");
    println!("cargo::rustc-check-cfg=cfg(damage_frames)");
    println!("cargo::rustc-check-cfg=cfg(gpu_frames)");
    println!("cargo::rustc-check-cfg=cfg(web_gpu)");
    println!("cargo::rustc-check-cfg=cfg(surface_gpu)");
    println!("cargo::rustc-check-cfg=cfg(freedesktop)");
    println!("cargo::rustc-check-cfg=cfg(raw_host)");
    println!("cargo::rustc-check-cfg=cfg(desktop_dialogs)");
    println!("cargo::rustc-check-cfg=cfg(surface_worker)");

    let feature = |name: &str| std::env::var(format!("CARGO_FEATURE_{name}")).is_ok();
    let target = |key: &str| std::env::var(format!("CARGO_CFG_TARGET_{key}")).unwrap_or_default();
    if feature("WINDOWING") || (feature("ANDROID") && !feature("ANDROID_GPU")) {
        println!("cargo::rustc-cfg=software_shell");
    }
    if feature("GPU_RENDERER") || feature("EMBED") {
        println!("cargo::rustc-cfg=gpu_frames");
    }
    if feature("WINDOWING") || feature("EMBED") || (feature("ANDROID") && !feature("ANDROID_GPU")) {
        println!("cargo::rustc-cfg=damage_frames");
    }
    if matches!(
        target("OS").as_str(),
        "linux" | "freebsd" | "dragonfly" | "netbsd" | "openbsd"
    ) {
        println!("cargo::rustc-cfg=freedesktop");
    }
    if feature("FILE_DIALOGS") && target("OS") != "ios" {
        println!("cargo::rustc-cfg=desktop_dialogs");
    }
    let web = target("ARCH") == "wasm32" && target("OS") == "unknown";
    if web || feature("WINDOWING") || feature("ANDROID") || feature("EMBED") {
        println!("cargo::rustc-cfg=raw_host");
    }
    let web_gpu = feature("WEB_GPU") && web;
    if web_gpu {
        println!("cargo::rustc-cfg=web_gpu");
    }
    if web_gpu || feature("GPU_RENDERER") {
        println!("cargo::rustc-cfg=surface_gpu");
        if feature("SURFACE_WORKER") {
            println!("cargo::rustc-cfg=surface_worker");
        }
    }
}
