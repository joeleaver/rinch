//! Empirical pinning tests for issue #207: a `GameViewport` hole must be
//! hittable, because hittability is what routes the mouse.
//!
//! `RinchContext::wants_mouse` hit-tests the DOM and walks up from the hit node
//! looking for `data-viewport`. A hole with `pointer-events: none` is skipped by
//! `hit_test`, the hit falls through to `body`, no `data-viewport` ancestor is
//! found, and `wants_mouse` answers `true` **everywhere** — the UI silently
//! claims the mouse over the whole window and the game gets nothing.
//!
//! Every test therefore asserts a *pair*: a point inside the hole is game
//! territory, and a point on the surrounding chrome is UI territory. The pair
//! matters because `wants_mouse` also returns `false` when nothing is hit at
//! all, so "false inside the hole" alone would be satisfiable by an empty
//! document.
//!
//! Requires the `embed` (or `gpu`) feature:
//!     cargo test -p rinch --features embed --test main_thread -- game_viewport_input::

use crate::ui_thread::on_ui_thread;

use rinch::embed::{GameViewport, RinchContext, RinchContextConfig};
use rinch::prelude::*;

const WIDTH: u32 = 800;
const HEIGHT: u32 = 600;
/// Height of the chrome strip above the viewport in every layout below.
const TOOLBAR_H: f32 = 40.0;

fn cfg() -> RinchContextConfig {
    RinchContextConfig {
        width: WIDTH,
        height: HEIGHT,
        scale_factor: 1.0,
        theme: None,
        fonts: Vec::new(),
    }
}

/// Centre of the named viewport's rect, after asserting the rect is a real
/// region (a zero-area hole would make the routing assertions vacuous).
fn viewport_center(ctx: &RinchContext, name: &str) -> (f32, f32) {
    let rect = ctx
        .viewport_rect(name)
        .unwrap_or_else(|| panic!("no viewport named {name:?} in the document"));
    assert!(
        rect.width > 1.0 && rect.height > 1.0,
        "viewport {name:?} must have a real area to route pointers into, got {rect:?}"
    );
    (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
}

// ── 1. the bare form ─────────────────────────────────────────────────────────

/// `GameViewport { name: "main" }` with **no** props but the name — the form
/// that #207 reported as silently starving the game of mouse input. The grid
/// wrapper stretches the hole without putting a `style:` on it, so nothing here
/// can accidentally clobber the component's own defaults.
#[test]
fn bare_game_viewport_gives_the_mouse_to_the_game() {
    on_ui_thread(|| {
        let mut ctx = RinchContext::new(cfg(), |__scope: &mut RenderScope| {
            rsx! {
                div { style: "display: flex; flex-direction: column; width: 800px; height: 600px;",
                    div { style: "height: 40px;", "toolbar" }
                    div { style: "display: grid; flex: 1;",
                        GameViewport { name: "main" }
                    }
                }
            }
        });
        ctx.update(&[]);

        let (cx, cy) = viewport_center(&ctx, "main");
        assert!(
            !ctx.wants_mouse(cx, cy),
            "a pointer inside the bare viewport hole belongs to the game, but the UI \
             claimed it — the hole is not hittable (#207)"
        );
        assert!(
            ctx.wants_mouse(400.0, TOOLBAR_H / 2.0),
            "a pointer on the toolbar above the hole belongs to the UI"
        );
    });
}

// ── 2. the documented styled form ────────────────────────────────────────────

/// The `style: "flex: 1;"` form from the guide. A component's universal
/// `style:` prop *replaces* the style attribute, so this form must route
/// identically to the bare one — before #207 it worked only because that
/// replacement happened to wipe the baked-in `pointer-events: none`.
#[test]
fn styled_game_viewport_gives_the_mouse_to_the_game() {
    on_ui_thread(|| {
        let mut ctx = RinchContext::new(cfg(), |__scope: &mut RenderScope| {
            rsx! {
                div { style: "display: flex; flex-direction: column; width: 800px; height: 600px;",
                    div { style: "height: 40px;", "toolbar" }
                    GameViewport { name: "main", style: "flex: 1;" }
                }
            }
        });
        ctx.update(&[]);

        let (cx, cy) = viewport_center(&ctx, "main");
        assert!(
            !ctx.wants_mouse(cx, cy),
            "a pointer inside a `style:`-sized viewport hole belongs to the game"
        );
        assert!(
            ctx.wants_mouse(400.0, TOOLBAR_H / 2.0),
            "a pointer on the toolbar above the hole belongs to the UI"
        );
    });
}

// ── 3. the author override still wins ────────────────────────────────────────

/// #207 changed the *default*, not the mechanism: the hole's hittability is a
/// UA-stylesheet declaration, so an app that really wants the UI to claim a
/// region can still say so on the viewport itself.
#[test]
fn author_pointer_events_none_hands_the_hole_back_to_the_ui() {
    on_ui_thread(|| {
        let mut ctx = RinchContext::new(cfg(), |__scope: &mut RenderScope| {
            rsx! {
                div { style: "display: flex; flex-direction: column; width: 800px; height: 600px;",
                    div { style: "height: 40px;", "toolbar" }
                    GameViewport { name: "main", style: "flex: 1; pointer-events: none;" }
                }
            }
        });
        ctx.update(&[]);

        let (cx, cy) = viewport_center(&ctx, "main");
        assert!(
            ctx.wants_mouse(cx, cy),
            "an author `pointer-events: none` on the viewport must still beat the UA \
             default and hand the region back to the UI"
        );
    });
}

// ── 4. the inherited-`none` HUD root (#195) ──────────────────────────────────

/// The sibling trap from #195: a click-through HUD root sets
/// `pointer-events: none` and every descendant inherits it. A UA declaration on
/// `[data-viewport]` beats inheritance, so the hole stays hittable and the game
/// keeps its input even under such a root.
#[test]
fn hole_survives_pointer_events_none_inherited_from_a_hud_root() {
    on_ui_thread(|| {
        let mut ctx = RinchContext::new(cfg(), |__scope: &mut RenderScope| {
            rsx! {
                div { style: "display: flex; flex-direction: column; width: 800px; \
                              height: 600px; pointer-events: none;",
                    div { style: "height: 40px;", "click-through chrome" }
                    GameViewport { name: "main", style: "flex: 1;" }
                }
            }
        });
        ctx.update(&[]);

        let (cx, cy) = viewport_center(&ctx, "main");
        assert!(
            !ctx.wants_mouse(cx, cy),
            "the viewport hole must not inherit `pointer-events: none` from a \
             click-through HUD root (#195)"
        );
    });
}
