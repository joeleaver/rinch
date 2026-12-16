//! The probe's driver: arguments, the window, and the sampling ticks.

use crate::heap;
use crate::sample::Sample;
use crate::scenes::Scene;
use rinch::prelude::*;
use std::cell::Cell;

/// Frames before the first sample: the first layout, image decodes, fonts.
const SETTLE_TICKS: usize = 8;

pub fn main() {
    heap::start();
    let mut scene = Scene::Text;
    let mut period: Option<u32> = None;
    let mut nodes = None;
    let mut high_water = None;
    let mut residency = None;
    let mut theme_sheets = None;
    let mut install = None;
    let mut scrolls = 0usize;
    let mut overflow = None;
    let mut rows = 300usize;
    let mut transform: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .unwrap_or_else(|| usage(&format!("{arg} needs a value")));
        match arg.as_str() {
            "--scene" => {
                scene = Scene::named(&value).unwrap_or_else(|| usage(&format!("no scene {value}")))
            }
            "--period" => {
                period = Some(value.parse().unwrap_or_else(|_| usage("--period takes ms")))
            }
            "--nodes" => {
                nodes = Some(
                    value
                        .parse()
                        .unwrap_or_else(|_| usage("--nodes takes a row count")),
                )
            }
            "--high-water" => {
                high_water = Some(
                    value
                        .parse()
                        .unwrap_or_else(|_| usage("--high-water takes a row count")),
                )
            }
            "--text-residency" => residency = Some(value),
            "--overflow" => overflow = Some(value),
            "--rows" => {
                rows = value
                    .parse()
                    .unwrap_or_else(|_| usage("--rows takes a row count"))
            }
            "--transform" => transform = Some(value),
            "--theme-sheets" => theme_sheets = Some(value),
            "--install" => install = Some(value),
            "--scrolls" => {
                scrolls = value
                    .parse()
                    .unwrap_or_else(|_| usage("--scrolls takes a count"))
            }
            other => usage(&format!("unknown argument {other}")),
        }
    }
    if [
        nodes.is_some(),
        high_water.is_some(),
        residency.is_some(),
        theme_sheets.is_some(),
        overflow.is_some(),
    ]
    .iter()
    .filter(|&&on| on)
    .count()
        > 1
    {
        usage(
            "--nodes, --high-water, --text-residency, --theme-sheets and --overflow are separate runs",
        );
    }
    if transform.is_some() && overflow.is_none() {
        usage("--transform is for --overflow");
    }
    if scrolls > 0 && residency.is_none() {
        usage("--scrolls is for --text-residency");
    }
    if let Some(rows) = nodes {
        crate::nodes::run(rows);
        heap::finish();
        return;
    }
    if let Some(mode) = overflow {
        crate::overflow::run(&mode, rows, transform.as_deref()).unwrap_or_else(|e| usage(&e));
        heap::finish();
        return;
    }
    if let Some(rows) = high_water {
        crate::high_water::run(rows);
        heap::finish();
        return;
    }
    if install.is_some() != theme_sheets.is_some() {
        usage("--theme-sheets and --install go together");
    }
    if let (Some(scene), Some(install)) = (theme_sheets, install) {
        crate::theme_sheets::run(&scene, &install).unwrap_or_else(|e| usage(&e));
        heap::finish();
        return;
    }
    if let Some(residency) = residency {
        crate::residency::run(&residency, scrolls).unwrap_or_else(|e| usage(&e));
        heap::finish();
        return;
    }
    // The monitor takes a step a second, as the app it stands for does;
    // `--period 20` is its fast mode. The other scenes step every 250 ms.
    let period = period.unwrap_or(if scene == Scene::Monitor { 1000 } else { 250 });
    let renderer = std::env::var("RINCH_RENDERER").unwrap_or_else(|_| "default".into());
    let theme = ThemeProviderProps {
        primary_color: Some("blue".into()),
        ..Default::default()
    };
    if scene == Scene::Zoo {
        rinch::setup_theme_css(&theme);
    }
    let app = App::new(move |scope| {
        let root = crate::scenes::build(scene, scope);
        if scene == Scene::Monitor {
            crate::monitor_probe::drive(renderer.clone(), period);
        } else {
            drive(scene, renderer.clone(), period);
        }
        root
    })
    .title("mem-probe")
    .size(1280, 800);
    let app = if scene == Scene::Zoo {
        app.theme(theme)
    } else {
        app
    };
    app.run();
}

/// Ticks every `period` ms: settles, then samples and steps.
fn drive(scene: Scene, renderer: String, period: u32) {
    let tick = Cell::new(0usize);
    let print = move |step: &str, s: &Sample| {
        println!(
            "{{\"scene\":\"{}\",\"renderer\":\"{renderer}\",\"step\":\"{step}\",{}}}",
            scene.name(),
            s.json()
        );
    };
    // The interval runs until the probe exits.
    let _ = set_interval(period, move || {
        let t = tick.get();
        tick.set(t + 1);
        if t < SETTLE_TICKS {
            return;
        }
        let i = t - SETTLE_TICKS;
        let sample = Sample::now();
        Sample::reset_peaks();
        // The sample a tick after a step shows that step; one more tick
        // after the last ("after") catches work a step finishes late, such
        // as a resize whose configure and present land a frame later.
        if i == 0 {
            print("settled", &sample);
        } else if i <= scene.steps() {
            print(&format!("{}", i - 1), &sample);
        } else {
            print("after", &sample);
        }
        if i < scene.steps() {
            crate::scenes::step(scene, i);
        } else if i > scene.steps() {
            let trimmed = crate::sample::trim();
            println!(
                "{{\"scene\":\"{}\",\"step\":\"trim\",\"rss_freed_by_trim_kb\":{trimmed},{}}}",
                scene.name(),
                Sample::now().json()
            );
            heap::finish();
            rinch::exit();
        }
    });
}

fn usage(msg: &str) -> ! {
    eprintln!("mem-probe: {msg}");
    eprintln!(
        "usage: mem-probe [--scene text|markup|images|editor|zoo|resize|gallery|notes|photos|monitor|keyframes] [--period MS]\n       mem-probe --nodes ROWS\n       mem-probe --high-water ROWS\n       mem-probe --text-residency text|markup|zoo [--scrolls N]\n       mem-probe --theme-sheets small|zoo --install whole|on-demand\n       mem-probe --overflow none|auto|hidden|clip [--rows N] [--transform CSS]"
    );
    std::process::exit(2);
}
