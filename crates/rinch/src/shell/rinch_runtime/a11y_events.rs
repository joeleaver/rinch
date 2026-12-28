//! An assistive technology's action, carried out on the window it names
//! (#2737, design 4.2). The adapter's thread queues `A11yAction` for the
//! window; the bridge (`crate::a11y`) maps it to an [`A11yStep`] on a node it
//! sent, and this runs the step through the same paths the keyboard takes.

use super::*;
use crate::a11y::A11yStep;

impl RinchRuntime {
    pub(super) fn apply_a11y_action(
        &mut self,
        role: WindowRole,
        request: accesskit::ActionRequest,
        event_loop: &dyn ActiveEventLoop,
    ) {
        let step = {
            let w = self.w(role);
            match w.a11y.as_mut() {
                Some(a11y) => a11y.action(&w.app, &request),
                None => None,
            }
        };
        let Some(step) = step else { return };
        let size = self.w(role).window_size();
        let scale = self.w(role).scale_factor();
        let viewport = RinchApp::layout_viewport(size, scale);
        let app = &mut self.w(role).app;
        let live = match &step {
            A11yStep::Done => true,
            A11yStep::Click(n) => app.a11y_click_live(*n),
            // Scrolling does not depend on the disabled state (#3773):
            // Chrome scrolls a disabled control into view.
            A11yStep::ScrollIntoView(n) => app.a11y_node_present(*n),
            A11yStep::Focus(n) | A11yStep::Step { node: n, .. } | A11yStep::SetValue(n, _) => {
                app.a11y_target_live(*n)
            }
        };
        if !live {
            return;
        }
        match step {
            A11yStep::Done => {}
            A11yStep::Focus(node) => app.a11y_focus(node),
            A11yStep::Click(node) => app.a11y_click(node, viewport),
            A11yStep::SetValue(node, value) => {
                app.a11y_set_value(node, &value);
            }
            A11yStep::ScrollIntoView(node) => app.a11y_scroll_into_view(node),
            A11yStep::Step { node, up } => {
                // As a keyboard user steps it: focus, then an arrow key
                // through the ordinary key path, so the control's own key
                // handler (a slider's, a spin button's) takes it: a node
                // focus, or a number input's text focus.
                app.a11y_focus(node);
                if !matches!(
                    app.focus_target,
                    crate::app::FocusTarget::Node(n) | crate::app::FocusTarget::Input(n) if n == node
                ) {
                    return;
                }
                let (key, name) = if up {
                    (KeyCode::ArrowUp, "ArrowUp")
                } else {
                    (KeyCode::ArrowDown, "ArrowDown")
                };
                self.dispatch_to_app(
                    role,
                    PlatformEvent::KeyDown {
                        key,
                        logical_key: Some(name.to_string()),
                        text: None,
                        modifiers: Modifiers::default(),
                        repeat: KeyRepeat::Fresh,
                    },
                    event_loop,
                );
                self.dispatch_to_app(
                    role,
                    PlatformEvent::KeyUp {
                        key,
                        logical_key: Some(name.to_string()),
                        modifiers: Modifiers::default(),
                    },
                    event_loop,
                );
            }
        }
        // Render what it changed, in the window it was for (an app's own
        // `ReRender` goes to the main window).
        self.dispatch_to_app(
            role,
            PlatformEvent::UserEvent(UserEvent::ReRender),
            event_loop,
        );
    }
}
