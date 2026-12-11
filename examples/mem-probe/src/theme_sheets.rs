//! `--theme-sheets SCENE --install whole|on-demand`: the heap a theme's
//! stylesheets take, headless (no window, no renderer), issue #3315.
//!
//! The theme is set on the thread's slot either as one text, every
//! component sheet in it (`whole`: what a document installed before #3315),
//! or as a head and component sheets the document installs as elements come
//! to use them (`on-demand`). Then the scene is mounted in
//! `rinch::testing::TestApp` (1280x800) and settled, and one JSON line says
//! how much the heap grew from before the theme was set (`heap_kb`), and how
//! many component sheets the document installed, of how many.
//!
//! Run each `--install` in a process of its own: the counts are the live
//! heap's, and one run's caches would count in the other's.
//!
//! Scenes: `small`, a window of a few components (a title, text, badges,
//! progress bars, cards), shaped like a system monitor's; `zoo`, every
//! ui-zoo section but the media ones in one document, where most sheets are
//! in use.

use crate::heap;
use rinch::prelude::*;
use rinch::testing::TestApp;

const WINDOW: (u32, u32) = (1280, 800);

fn live_kb() -> usize {
    heap::live_and_peak().0 / 1024
}

#[component]
fn Small() -> NodeHandle {
    rsx! {
        Stack {
            Title { order: 3, "System" }
            Group {
                for i in 0..4usize {
                    Paper { key: i, shadow: "xs", p: "sm",
                        Text { size: "sm", {format!("cpu{i}")} }
                        Progress { value: 10.0 * (i as f32 + 1.0) }
                        Badge { "ok" }
                    }
                }
            }
            Text { size: "xs", "Updated once a second." }
        }
    }
}

pub fn run(scene: &str, install: &str) -> Result<(), String> {
    let theme = ThemeProviderProps {
        primary_color: Some("blue".into()),
        ..Default::default()
    };
    let before = live_kb();
    match install {
        "whole" => {
            rinch_core::set_current_theme_css(Some(rinch::generate_theme_css_string(&theme)))
        }
        "on-demand" => rinch::update_theme(&theme),
        other => return Err(format!("no --install {other}: whole or on-demand")),
    }
    let mut app = match scene {
        "small" => TestApp::builder(|__scope: &mut RenderScope| rsx! { Small {} }),
        "zoo" => {
            ui_zoo::init_all_sections();
            TestApp::builder(|scope: &mut RenderScope| {
                let root = scope.create_element("div");
                for section in crate::scenes::zoo_sections() {
                    let index = section.index();
                    root.append_child(&ui_zoo::section_content(scope, Signal::new(index)));
                }
                root
            })
        }
        other => return Err(format!("no --theme-sheets scene {other}: small or zoo")),
    }
    .size(WINDOW.0, WINDOW.1)
    .mount();
    app.settle();
    let doc = app
        .app()
        .doc()
        .expect("a mounted app has a document")
        .clone();
    let installed = doc.borrow().installed_component_sheets().len();
    println!(
        "{{\"scene\":\"{scene}\",\"install\":\"{install}\",\"heap_kb\":{},\
         \"sheets_installed\":{installed},\"sheets\":{}}}",
        live_kb() - before,
        rinch::components::styles::CATALOG.len(),
    );
    Ok(())
}
