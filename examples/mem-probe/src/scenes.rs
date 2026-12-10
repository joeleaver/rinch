//! The scenes the probe draws, each a document plus the steps that drive it:
//! scrolling a long page, switching ui-zoo's sections, resizing the window.

use rinch::prelude::*;
use std::cell::{Cell, RefCell};

/// A scene on the command line (`--scene`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    /// 3000 paragraphs of mixed text in a scroller, scrolled a screen a step.
    Text,
    /// The text page with markup: each paragraph holds a link, bold and
    /// emphasis, as an article or a mail does. Scrolled the same way.
    Markup,
    /// 120 decoded pictures (480x320, half of them translucent), scrolled.
    Images,
    /// The rich-text editor holding a 4000-block document, scrolled.
    Editor,
    /// ui-zoo's sections, one a step (none that uses media or the network).
    Zoo,
    /// The text page while the window is resized from 800x600 up to 4K and back.
    Resize,
    /// A gallery that shows 12 new PNG files (640x480) a step, as an image
    /// viewer or a mail client going from page to page: the pictures of the
    /// pages left behind are no longer in the document.
    Gallery,
    /// A notes app going from note to note: each step shows a new `Editor`
    /// with a different 200-block document in place of the last one.
    Notes,
    /// An open mail's pictures, as an HTML mail shows them (#3234): photos
    /// drawn 776px wide (1600x1200 and 4032x3024 JPEG files, the same again
    /// as `data:` URLs, as a mail's inline parts arrive) and 512x512 avatars
    /// drawn at 40px. Scrolled.
    Photos,
    /// A system monitor (`monitor.rs`): 20 inline-SVG graphs each taking a
    /// point a step into a 300-point history that fills, then scrolls, and
    /// labels that change every step. One step is one second of the app.
    Monitor,
    /// rinchmon's scrolling graphs as a CSS animation (#3317): eight small
    /// layers sliding by an infinite `@keyframes translateX` (window-wide
    /// with `MEM_PROBE_KEYFRAMES_FULL=1`). The steps do nothing:
    /// it is for counting frames and CPU (`RINCH_PERF=1`, `/proc`) while it
    /// runs, against the display's refresh rate.
    Keyframes,
}

impl Scene {
    pub const ALL: [Scene; 11] = [
        Scene::Text,
        Scene::Markup,
        Scene::Images,
        Scene::Editor,
        Scene::Zoo,
        Scene::Resize,
        Scene::Gallery,
        Scene::Notes,
        Scene::Photos,
        Scene::Monitor,
        Scene::Keyframes,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Scene::Text => "text",
            Scene::Markup => "markup",
            Scene::Images => "images",
            Scene::Editor => "editor",
            Scene::Zoo => "zoo",
            Scene::Resize => "resize",
            Scene::Gallery => "gallery",
            Scene::Notes => "notes",
            Scene::Photos => "photos",
            Scene::Monitor => "monitor",
            Scene::Keyframes => "keyframes",
        }
    }

    pub fn named(name: &str) -> Option<Scene> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    /// How many steps a run takes.
    pub fn steps(self) -> usize {
        match self {
            Scene::Zoo => zoo_sections().len() * zoo_rounds(),
            Scene::Resize => RESIZES.len(),
            Scene::Monitor => crate::monitor::STEPS,
            // 30 s at the default period.
            Scene::Keyframes => 120,
            Scene::Text
            | Scene::Markup
            | Scene::Images
            | Scene::Editor
            | Scene::Gallery
            | Scene::Notes
            | Scene::Photos => 24,
        }
    }
}

/// The window sizes the resize scene goes through, in order.
pub const RESIZES: [(f64, f64); 8] = [
    (1280.0, 800.0),
    (1600.0, 1000.0),
    (1920.0, 1080.0),
    (2560.0, 1440.0),
    (3840.0, 2160.0),
    (1920.0, 1080.0),
    (1280.0, 800.0),
    (800.0, 600.0),
];

/// How many times the zoo scene goes through every section:
/// `MEM_PROBE_ROUNDS`, 1 by default. Several rounds tell a leak (the heap
/// climbs every round) from a working set (it levels off after the first).
fn zoo_rounds() -> usize {
    std::env::var("MEM_PROBE_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1)
        .max(1)
}

/// ui-zoo's sections but the media and network ones.
pub fn zoo_sections() -> Vec<ui_zoo::Section> {
    ui_zoo::Section::ALL
        .iter()
        .copied()
        .filter(|s| !s.uses_media_or_network())
        .collect()
}

thread_local! {
    /// The scroller a scrolling scene moves.
    static SCROLLER: RefCell<Option<NodeHandle>> = const { RefCell::new(None) };
    /// ui-zoo's section signal.
    static SECTION: Cell<Option<Signal<usize>>> = const { Cell::new(None) };
    /// The gallery's page.
    static PAGE: Cell<Option<Signal<usize>>> = const { Cell::new(None) };
}

/// Builds the scene's document.
pub fn build(scene: Scene, scope: &mut RenderScope) -> NodeHandle {
    match scene {
        Scene::Text | Scene::Resize => scroller(scope, text_page),
        Scene::Markup => scroller(scope, markup_page),
        Scene::Images => scroller(scope, image_page),
        Scene::Photos => scroller(scope, photo_page),
        Scene::Editor => scroller(scope, |__scope, root| {
            let editor = create_editor();
            let html = editor_document();
            let content = rsx! { Editor { editor: editor.clone(), content: html } };
            root.append_child(&content);
        }),
        Scene::Zoo => {
            ui_zoo::init_all_sections();
            let section = Signal::new(zoo_sections()[0].index());
            SECTION.with(|s| s.set(Some(section)));
            let root = scope.create_element("div");
            root.set_attribute("style", "height: 100vh; overflow-y: auto;");
            root.append_child(&ui_zoo::section_content(scope, section));
            root
        }
        Scene::Gallery => {
            let page = Signal::new(0usize);
            PAGE.with(|p| p.set(Some(page)));
            gallery(scope, page)
        }
        Scene::Notes => {
            let page = Signal::new(0usize);
            PAGE.with(|p| p.set(Some(page)));
            notes(scope, page)
        }
        Scene::Monitor => crate::monitor::build(scope),
        Scene::Keyframes => keyframes(scope),
    }
}

/// Takes step `i` (from 0) of the scene.
pub fn step(scene: Scene, i: usize) {
    match scene {
        Scene::Text | Scene::Markup | Scene::Images | Scene::Editor | Scene::Photos => SCROLLER
            .with(|s| {
                if let Some(s) = s.borrow().as_ref() {
                    s.set_scroll_top(s.scroll_top() + 700.0);
                }
            }),
        Scene::Zoo => {
            if let Some(section) = SECTION.with(Cell::get) {
                let sections = zoo_sections();
                section.set(sections[i % sections.len()].index());
            }
        }
        Scene::Gallery | Scene::Notes => {
            if let Some(page) = PAGE.with(Cell::get) {
                page.set(i + 1);
            }
        }
        Scene::Monitor => crate::monitor::step(i),
        Scene::Keyframes => {}
        Scene::Resize => {
            let (w, h) = RESIZES[i];
            if let Some(window) = WindowHandle::main() {
                window.set_size(w, h);
            }
        }
    }
}

/// The keyframes scene: eight small graphs, each a striped layer sliding
/// left by an infinite `@keyframes` animation, as rinchmon's graphs scroll.
/// `MEM_PROBE_KEYFRAMES_FULL=1` makes them as wide as the window, so every
/// frame repaints it whole.
#[component]
fn keyframes() -> NodeHandle {
    let full = std::env::var_os("MEM_PROBE_KEYFRAMES_FULL").is_some();
    let (graph, layer) = if full {
        ("height: 80px; margin: 8px", "width: 1600px; height: 80px")
    } else {
        (
            "width: 320px; height: 40px; margin: 8px",
            "width: 640px; height: 40px",
        )
    };
    let css = format!(
        "@keyframes probe-slide {{ from {{ transform: translateX(0); }} \
         to {{ transform: translateX(-200px); }} }} \
         .probe-graph {{ {graph}; overflow: hidden; }} \
         .probe-layer {{ {layer}; \
         background: repeating-linear-gradient(90deg, #4a90d9 0 10px, #fff 10px 20px); \
         animation: probe-slide 4s linear infinite; }}"
    );
    rsx! {
        div {
            style { {css} }
            for i in 0..8usize {
                div { key: i, class: "probe-graph", div { class: "probe-layer" } }
            }
        }
    }
}

fn scroller(
    scope: &mut RenderScope,
    fill: impl FnOnce(&mut RenderScope, &NodeHandle),
) -> NodeHandle {
    let root = scope.create_element("div");
    root.set_attribute(
        "style",
        "height: 100vh; overflow-y: auto; padding: 16px; box-sizing: border-box; \
         font-family: sans-serif; background: #fafafa; color: #222;",
    );
    fill(scope, &root);
    SCROLLER.with(|s| *s.borrow_mut() = Some(root.clone()));
    root
}

const WORDS: &[&str] = &[
    "memory", "layout", "glyph", "paint", "window", "scroll", "atlas", "stylo", "taffy", "parley",
    "vello", "pixmap", "surface", "frame", "damage", "cache", "font", "shape", "line", "box",
];

/// Deterministic pseudo-random text: `n` words starting at `seed`.
fn words(seed: usize, n: usize) -> String {
    let mut out = String::new();
    let mut x = seed.wrapping_mul(2654435761) | 1;
    for k in 0..n {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        if k > 0 {
            out.push(' ');
        }
        out.push_str(WORDS[x % WORDS.len()]);
    }
    out
}

/// The text pages' paragraph styles, one a paragraph in turn.
const PAGE_STYLES: [&str; 5] = [
    "font-size: 14px;",
    "font-size: 16px; font-weight: bold;",
    "font-size: 13px; font-style: italic; color: #445;",
    "font-size: 18px; font-family: serif;",
    "font-size: 15px; font-family: monospace;",
];

fn text_page(scope: &mut RenderScope, root: &NodeHandle) {
    for i in 0..3000 {
        let p = scope.create_element(if i % 40 == 0 { "h2" } else { "p" });
        p.set_attribute("style", PAGE_STYLES[i % PAGE_STYLES.len()]);
        let t = scope.create_text(&words(i, 40 + i % 60));
        p.append_child(&t);
        root.append_child(&p);
    }
}

/// The text page's paragraphs, in the same five styles and of the same
/// lengths, each with a link, a bold run and an emphasised run inside it.
fn markup_page(scope: &mut RenderScope, root: &NodeHandle) {
    for i in 0..3000 {
        let p = scope.create_element(if i % 40 == 0 { "h2" } else { "p" });
        p.set_attribute("style", PAGE_STYLES[i % PAGE_STYLES.len()]);
        let text = words(i, 40 + i % 60);
        let w: Vec<&str> = text.split(' ').collect();
        // Five runs of a fifth each: plain, a link, plain, bold, emphasis.
        let f = w.len() / 5;
        let runs = [
            ("", &w[..f]),
            ("a", &w[f..2 * f]),
            ("", &w[2 * f..3 * f]),
            ("b", &w[3 * f..4 * f]),
            ("em", &w[4 * f..]),
        ];
        for (k, (tag, run)) in runs.into_iter().enumerate() {
            let space = if k + 1 < 5 { " " } else { "" };
            let t = scope.create_text(&format!("{}{space}", run.join(" ")));
            if tag.is_empty() {
                p.append_child(&t);
            } else {
                let e = scope.create_element(tag);
                if tag == "a" {
                    e.set_attribute("href", "#");
                }
                e.append_child(&t);
                p.append_child(&e);
            }
        }
        root.append_child(&p);
    }
}

fn image_page(scope: &mut RenderScope, root: &NodeHandle) {
    const W: u32 = 480;
    const H: u32 = 320;
    let grid = scope.create_element("div");
    grid.set_attribute("style", "display: flex; flex-wrap: wrap; gap: 8px;");
    for i in 0..120u32 {
        let name = format!("probe-{i}");
        let translucent = i % 2 == 1;
        let mut rgba = Vec::with_capacity((W * H * 4) as usize);
        for y in 0..H {
            for x in 0..W {
                rgba.extend_from_slice(&[
                    ((x + i * 7) % 256) as u8,
                    ((y + i * 13) % 256) as u8,
                    ((x ^ y) % 256) as u8,
                    if translucent {
                        ((x + y) % 256) as u8
                    } else {
                        255
                    },
                ]);
            }
        }
        rinch::image::register_rgba(&name, W, H, std::sync::Arc::<[u8]>::from(rgba))
            .expect("register picture");
        let img = scope.create_element("img");
        img.set_attribute("src", &rinch::image::rgba_src(&name));
        img.set_attribute("style", "width: 480px; height: 320px;");
        grid.append_child(&img);
    }
    root.append_child(&grid);
}

fn editor_document() -> String {
    let mut html = String::new();
    for i in 0..4000 {
        match i % 25 {
            0 => html.push_str(&format!("<h2>{}</h2>", words(i, 5))),
            7 => html.push_str(&format!(
                "<ul><li><p>{}</p></li><li><p>{}</p></li></ul>",
                words(i, 12),
                words(i + 1, 9)
            )),
            13 => html.push_str(&format!(
                "<p>{} <strong>{}</strong> <em>{}</em> {}</p>",
                words(i, 20),
                words(i + 2, 4),
                words(i + 3, 4),
                words(i + 4, 20)
            )),
            _ => html.push_str(&format!("<p>{}</p>", words(i, 30 + i % 50))),
        }
    }
    html
}

/// Pictures a gallery page shows.
const PER_PAGE: usize = 12;

fn gallery(__scope: &mut RenderScope, page: Signal<usize>) -> NodeHandle {
    rsx! {
        div {
            style: "height: 100vh; overflow-y: auto; display: flex; flex-wrap: wrap; gap: 4px;",
            Fragment {
                match Some(page.get()) {
                    Some(p) => { gallery_page(__scope, p) },
                    None => div { },
                }
            }
        }
    }
}

fn gallery_page(scope: &mut RenderScope, page: usize) -> NodeHandle {
    let grid = scope.create_element("div");
    grid.set_attribute("style", "display: flex; flex-wrap: wrap; gap: 4px;");
    for k in 0..PER_PAGE {
        let img = scope.create_element("img");
        img.set_attribute("src", &png_file(page * PER_PAGE + k));
        img.set_attribute("style", "width: 300px; height: 225px;");
        grid.append_child(&img);
    }
    grid
}

/// The path of picture `n`, a 640x480 PNG written on first use to a
/// directory of the probe's own.
fn png_file(n: usize) -> String {
    let dir = std::env::temp_dir().join(format!("mem-probe-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("{n}.png"));
    if !path.exists() {
        let img = ::image::RgbaImage::from_fn(640, 480, |x, y| {
            ::image::Rgba([
                (x as usize + n * 17) as u8,
                (y as usize + n * 29) as u8,
                ((x ^ y) as usize + n) as u8,
                255,
            ])
        });
        img.save(&path).expect("write a PNG");
    }
    path.display().to_string()
}

/// The photos scene's page: a mail's text with its photos and, above it,
/// the avatars of a thread's people.
fn photo_page(scope: &mut RenderScope, root: &NodeHandle) {
    let avatars = scope.create_element("div");
    avatars.set_attribute("style", "display: flex; flex-wrap: wrap; gap: 4px;");
    for n in 0..20 {
        let img = scope.create_element("img");
        img.set_attribute("src", &photo_file(n, 512, 512, "png"));
        img.set_attribute("style", "width: 40px; height: 40px; border-radius: 20px;");
        avatars.append_child(&img);
    }
    root.append_child(&avatars);
    // (width, height, as a `data:` URL)
    let photos = [
        (1600, 1200, false),
        (4032, 3024, false),
        (1600, 1200, true),
        (4032, 3024, true),
        (1600, 1200, false),
        (1600, 1200, true),
    ];
    for (k, (w, h, data_url)) in photos.into_iter().enumerate() {
        let p = scope.create_element("p");
        p.append_child(&scope.create_text(&words(k, 80)));
        root.append_child(&p);
        let path = photo_file(100 + k, w, h, "jpg");
        let src = if data_url {
            use base64::Engine;
            let bytes = std::fs::read(&path).expect("read a JPEG");
            format!(
                "data:image/jpeg;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(bytes)
            )
        } else {
            path
        };
        let img = scope.create_element("img");
        img.set_attribute("src", &src);
        img.set_attribute("style", "display: block; width: 776px; height: auto;");
        root.append_child(&img);
    }
}

/// The path of a `w` x `h` photo-like picture `n` (smooth gradients and some
/// grain, so it encodes as a photo does), written on first use.
fn photo_file(n: usize, w: u32, h: u32, ext: &str) -> String {
    let dir = std::env::temp_dir().join(format!("mem-probe-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("photo-{n}.{ext}"));
    if !path.exists() {
        let img = ::image::RgbImage::from_fn(w, h, |x, y| {
            let grain = (x.wrapping_mul(7919) ^ y.wrapping_mul(104729)) % 13;
            ::image::Rgb([
                ((x * 255 / w + n as u32 * 37 + grain) % 256) as u8,
                ((y * 255 / h + grain) % 256) as u8,
                (((x + y) * 255 / (w + h) + n as u32 * 11) % 256) as u8,
            ])
        });
        img.save(&path).expect("write a photo");
    }
    path.display().to_string()
}

fn notes(__scope: &mut RenderScope, page: Signal<usize>) -> NodeHandle {
    rsx! {
        div {
            style: "height: 100vh; overflow-y: auto; padding: 16px; box-sizing: border-box;",
            Fragment {
                match Some(page.get()) {
                    Some(p) => { note(__scope, p) },
                    None => div { },
                }
            }
        }
    }
}

/// Note `n`: a new editor on a 200-block document of its own.
fn note(__scope: &mut RenderScope, n: usize) -> NodeHandle {
    let editor = create_editor();
    let mut html = String::new();
    for i in 0..200 {
        let k = n * 1000 + i;
        match i % 20 {
            0 => html.push_str(&format!("<h2>{}</h2>", words(k, 5))),
            5 => html.push_str(&format!(
                "<ul><li><p>{}</p></li><li><p>{}</p></li></ul>",
                words(k, 10),
                words(k + 1, 8)
            )),
            _ => html.push_str(&format!(
                "<p>{} <strong>{}</strong> {}</p>",
                words(k, 25),
                words(k + 2, 3),
                words(k + 3, 20)
            )),
        }
    }
    rsx! { Editor { editor: editor.clone(), content: html } }
}
