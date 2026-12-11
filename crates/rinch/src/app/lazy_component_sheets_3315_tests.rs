//! #3315: component sheets installed on demand style everything exactly as
//! the whole sheet installed up front did.
//!
//! Two apps mount the same components with the same app CSS: one with the
//! theme as a single text (every component sheet parsed at once, what rinch
//! did before), one with the theme as a head and component sheets the
//! document installs as elements come to carry their classes. Every node's
//! computed style and box must agree: after mounting, after a class that
//! brings a new sheet is written at run time, and after a switch to dark
//! mode. The lazy document must not have parsed the sheets of components
//! nobody mounted.

use super::*;
use crate as rinch;
use rinch_components::{
    Alert, Badge, Button, Checkbox, Group, Paper, Progress, Stack, Switch, Text, TextInput, Title,
};
use rinch_core::{ComponentStyles, Signal, ThemeCss, ThemeProviderProps};
use rinch_macros::rsx;

const W: f32 = 800.0;
const H: f32 = 600.0;

/// App CSS at the components' own specificity: it must still win over
/// every component sheet, however late that sheet is installed.
const APP_CSS: &str = ".rinch-button { padding: 3px 7px; } \
                       .rinch-badge { letter-spacing: 1px; } \
                       .rinch-paper { border-radius: 9px; } \
                       .rinch-kbd { padding: 5px 11px; }";

fn props(dark: bool, mode: ComponentStyles) -> ThemeProviderProps {
    ThemeProviderProps {
        dark_mode: dark,
        component_styles: mode,
        ..Default::default()
    }
}

fn mount(theme: ThemeCss, late_class: Signal<String>) -> RinchApp {
    let mut app = RinchApp::new(move |__scope: &mut RenderScope| {
        rsx! {
            div {
                style { {APP_CSS} }
                Stack {
                    Title { order: 2, "Settings" }
                    Text { size: "sm", "Pick what to keep." }
                    Group {
                        Button { "Save" }
                        Button { variant: "outline", "Cancel" }
                        Badge { "new" }
                    }
                    Paper { shadow: "sm", p: "md",
                        TextInput { label: "Name", placeholder: "Your name" }
                        Checkbox { label: "Remember me" }
                        Switch { label: "Notifications" }
                    }
                    Alert { title: "Heads up", "Something happened." }
                    Progress { value: 40.0 }
                    div { class: {move || late_class.get()}, "late" }
                }
            }
        }
    });
    app.set_owned_theme(Some(theme));
    app.mount_component(W, H);
    app.resolve_and_repaint(W, H);
    app
}

/// A node's id, computed style and box (`x`, `y`, `width`, `height`).
type NodeStyle = (u64, rinch_dom::ComputedStyle, (f32, f32, f32, f32));

/// Every node's computed style and box, in node order.
fn styles(app: &RinchApp) -> Vec<NodeStyle> {
    let d = app.doc.as_ref().unwrap().borrow();
    d.tree
        .nodes
        .iter()
        .map(|(id, n)| {
            let l = n.layout;
            (
                id,
                (*n.computed_style).clone(),
                (l.x, l.y, l.width, l.height),
            )
        })
        .collect()
}

fn installed(app: &RinchApp) -> Vec<&'static str> {
    app.doc
        .as_ref()
        .unwrap()
        .borrow()
        .installed_component_sheets()
}

fn assert_same(eager: &RinchApp, lazy: &RinchApp, when: &str) {
    let (a, b) = (styles(eager), styles(lazy));
    assert_eq!(a.len(), b.len(), "{when}: node count");
    let differing: Vec<String> = a
        .iter()
        .zip(&b)
        .filter(|(x, y)| x != y)
        .map(|(x, _)| format!("node {}", x.0))
        .collect();
    assert!(
        differing.is_empty(),
        "{when}: lazy sheets style differently: {differing:?}"
    );
}

fn check_mode(mode: ComponentStyles) {
    let light = props(false, mode);
    let dark = props(true, mode);
    let eager_class = Signal::new(String::new());
    let lazy_class = Signal::new(String::new());
    let mut eager = mount(
        ThemeCss::from_text(crate::generate_theme_css_string(&light)),
        eager_class,
    );
    let mut lazy = mount(crate::generate_theme(&light), lazy_class);
    assert_same(&eager, &lazy, &format!("{mode:?} mounted"));

    let mounted = installed(&lazy);
    for used in [
        "button",
        "badge",
        "paper",
        "text_input",
        "checkbox",
        "switch",
    ] {
        assert!(
            mode == ComponentStyles::Off || mounted.contains(&used),
            "{mode:?}: {used} in use but not installed: {mounted:?}"
        );
    }
    for unused in ["modal", "tree", "color_picker", "notification", "tabs"] {
        assert!(
            !mounted.contains(&unused),
            "{mode:?}: {unused} is in no element but was installed"
        );
    }

    // A class written after mount brings its sheet in, in its catalog place
    // and before the app's CSS.
    for (class, app) in [(eager_class, &mut eager), (lazy_class, &mut lazy)] {
        class.set("rinch-badge rinch-badge--outline rinch-kbd".into());
        app.resolve_and_repaint(W, H);
    }
    assert_same(&eager, &lazy, &format!("{mode:?} after a late class"));
    assert!(mode == ComponentStyles::Off || installed(&lazy).contains(&"kbd"));

    // A theme switch replaces the head and keeps the installed sheets.
    let before = installed(&lazy);
    eager.set_owned_theme(Some(ThemeCss::from_text(crate::generate_theme_css_string(
        &dark,
    ))));
    lazy.set_owned_theme(Some(crate::generate_theme(&dark)));
    eager.resolve_and_repaint(W, H);
    lazy.resolve_and_repaint(W, H);
    assert_same(&eager, &lazy, &format!("{mode:?} dark"));
    assert_eq!(installed(&lazy), before, "the switch re-installed nothing");
    assert_ne!(
        styles(&lazy),
        {
            let fresh = mount(crate::generate_theme(&light), Signal::new(String::new()));
            styles(&fresh)
        },
        "precondition: dark mode changes some style"
    );
}

#[test]
fn unlayered_sheets_installed_on_demand_style_as_the_whole_sheet_did() {
    check_mode(ComponentStyles::Unlayered);
}

#[test]
fn layered_sheets_installed_on_demand_style_as_the_whole_sheet_did() {
    check_mode(ComponentStyles::Layered);
}

#[test]
fn off_installs_only_the_chrome_on_demand() {
    check_mode(ComponentStyles::Off);
}
