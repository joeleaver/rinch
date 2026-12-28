//! The [`RenderSurface`] component.

use super::*;

// ── RenderSurface component ──────────────────────────────────────────────────

/// Component that renders an external pixel source into the layout.
///
/// Place inside a sized container. The surface fills its parent and
/// composites the pixel data submitted via [`SurfaceWriter`].
///
/// # Example
///
/// ```ignore
/// let surface = create_render_surface();
/// rsx! {
///     div { style: "width: 640px; height: 480px;",
///         RenderSurface { surface: surface }
///     }
/// }
/// ```
#[derive(Debug, Default)]
pub struct RenderSurface {
    /// The surface handle to render.
    pub surface: Option<RenderSurfaceHandle>,
    /// `true` has the surface set the pace of its window from the mount on:
    /// [`RenderSurfaceHandle::set_pace`]. `false` leaves the handle's own
    /// setting alone. A literal outside `rsx!` that does not name it ends in
    /// `..Default::default()`.
    pub pace: bool,
}

impl Component for RenderSurface {
    fn render(&self, scope: &mut RenderScope, _children: &[NodeHandle]) -> NodeHandle {
        if let Some(ref surface) = self.surface {
            // Mount: register the surface so the compositor, render callbacks,
            // and event dispatch can find it.
            mount_render_surface(surface);
            if self.pace {
                surface.set_pace(true);
            }

            // Unmount: unregister when this scope is disposed (tab switch,
            // conditional hide, etc.) so stale surfaces aren't composited. On web
            // also disconnect the ResizeObserver and remove the canvas event
            // listeners so nothing leaks.
            let surface = surface.clone();
            scope.on_cleanup(move || {
                surface.element.mounted.borrow_mut().take();
                unregister_render_surface(surface.id);
                #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                {
                    teardown_web_surface(&surface);
                    crate::raw_input::web::sync();
                }
            });
        }

        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            let div = scope.create_element("div");

            if let Some(ref surface) = self.surface {
                div.set_attribute("data-render-surface", &surface.id.to_string());
            }

            div.set_attribute("style", "width: 100%; height: 100%;");

            if let Some(ref surface) = self.surface {
                *surface.element.mounted.borrow_mut() = Some(div.clone());
            }
            div
        }

        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            let canvas = scope.create_element("canvas");
            // `touch-action: none` so a touch/pen drag on the surface drives its
            // input (via the pointer events below) instead of scrolling the page.
            canvas.set_attribute(
                "style",
                "width: 100%; height: 100%; display: block; touch-action: none;",
            );

            if let Some(ref surface) = self.surface {
                let canvas_id = format!("rinch-surface-{}", surface.id);
                canvas.set_attribute("id", &canvas_id);
                canvas.set_attribute("data-render-surface", &surface.id.to_string());
                // Defer canvas context acquisition to after DOM mount
                schedule_canvas_init(surface.clone());
                *surface.element.mounted.borrow_mut() = Some(canvas.clone());
            }

            canvas
        }
    }
}
