//! winit's `ApplicationHandler` for [`App`]: window events become rinch
//! platform events, and the game's own camera input.

use std::sync::Arc;
use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::PhysicalKey;
use winit::window::{Window, WindowAttributes, WindowId};

use rinch_platform::{
    KeyCode as PlatformKeyCode, KeyRepeat, MouseButton as PlatformMouseButton, PlatformEvent,
};

use super::App;
use crate::input::{code_name, translate_key, translate_modifiers};
use crate::ui::GAME_STATE;

// ── ApplicationHandler ──────────────────────────────────────────────────────

impl ApplicationHandler for App {
    fn can_create_surfaces(&mut self, event_loop: &dyn ActiveEventLoop) {
        if self.window.is_some() {
            return; // already initialized
        }
        let attrs = WindowAttributes::default()
            .with_title("Game Embed Demo")
            .with_surface_size(winit::dpi::LogicalSize::new(1024u32, 720));
        let window: Arc<dyn Window> = Arc::from(event_loop.create_window(attrs).unwrap());
        self.window = Some(window);

        self.init_gpu();
        self.last_frame = Instant::now();
    }

    fn window_event(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        _id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),

            WindowEvent::SurfaceResized(size) => {
                self.handle_resize(size.width, size.height);
            }

            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(ctx) = &mut self.rinch_ctx {
                    ctx.set_scale_factor(scale_factor);
                }
            }

            WindowEvent::ModifiersChanged(mods) => {
                self.modifiers = mods.state();
                self.pending_events
                    .push(PlatformEvent::ModifiersChanged(translate_modifiers(
                        self.modifiers,
                    )));
            }

            WindowEvent::PointerMoved { position, .. } => {
                let px = position.x as f32;
                let py = position.y as f32;

                // If dragging the cube, update rotation from mouse delta
                if self.dragging {
                    let dx = px - self.prev_mouse.0;
                    let dy = py - self.prev_mouse.1;
                    self.rot_y += dx * 0.005;
                    self.rot_x += dy * 0.005;
                }

                self.prev_mouse = self.mouse_phys;
                self.mouse_phys = (px, py);

                // Always send mouse move to rinch (for hover effects).
                // `PlatformEvent` pointer coordinates are logical on every host
                // (#299) — winit reports physical, so divide before handing them
                // over, exactly as the desktop shell does.
                let (lx, ly) = self.logical_mouse();
                self.pending_events
                    .push(PlatformEvent::MouseMove { x: lx, y: ly });
            }

            WindowEvent::PointerButton { state, button, .. } => {
                let platform_btn = match button {
                    winit::event::ButtonSource::Mouse(winit::event::MouseButton::Left) => {
                        PlatformMouseButton::Left
                    }
                    winit::event::ButtonSource::Mouse(winit::event::MouseButton::Right) => {
                        PlatformMouseButton::Right
                    }
                    winit::event::ButtonSource::Mouse(winit::event::MouseButton::Middle) => {
                        PlatformMouseButton::Middle
                    }
                    _ => return,
                };
                // Logical, like every other `PlatformEvent` coordinate (#299) —
                // and the same pair `wants_mouse` is already asked with, so the
                // question and the event can no longer disagree at HiDPI.
                let (lx, ly) = self.logical_mouse();

                match state {
                    ElementState::Pressed => {
                        let wants_ui = self
                            .rinch_ctx
                            .as_ref()
                            .is_some_and(|ctx| ctx.wants_mouse(lx, ly));

                        if wants_ui {
                            self.pending_events.push(PlatformEvent::MouseDown {
                                x: lx,
                                y: ly,
                                button: platform_btn,
                            });
                        } else if platform_btn == PlatformMouseButton::Left {
                            self.dragging = true;
                        }
                    }
                    ElementState::Released => {
                        if self.dragging && platform_btn == PlatformMouseButton::Left {
                            self.dragging = false;
                        } else {
                            self.pending_events.push(PlatformEvent::MouseUp {
                                x: lx,
                                y: ly,
                                button: platform_btn,
                            });
                        }
                    }
                }
            }

            WindowEvent::MouseWheel { delta, .. } => {
                // A `LineDelta`'s `* 40.0` is already a logical-pixel convention;
                // a `PixelDelta` is a *physical* distance and divides like a
                // position does, or a HiDPI trackpad scrolls `scale` times too
                // far (#299).
                let scroll_y = match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => y as f64 * 40.0,
                    winit::event::MouseScrollDelta::PixelDelta(pos) => pos.y / self.scale_factor(),
                    // Non-exhaustive since winit 0.31.0-beta.3.
                    _ => return,
                };
                let (lx, ly) = self.logical_mouse();
                let wants_ui = self
                    .rinch_ctx
                    .as_ref()
                    .is_some_and(|ctx| ctx.wants_mouse(lx, ly));

                if wants_ui {
                    self.pending_events.push(PlatformEvent::MouseWheel {
                        x: lx,
                        y: ly,
                        delta_x: 0.0,
                        delta_y: scroll_y,
                    });
                } else {
                    // Zoom the camera
                    self.zoom = (self.zoom - scroll_y as f32 * 0.01).clamp(1.5, 10.0);
                }
            }

            WindowEvent::KeyboardInput { event, .. } => {
                let (key_code, code) = match event.physical_key {
                    PhysicalKey::Code(k) => (translate_key(k), code_name(k)),
                    _ => (PlatformKeyCode::Other, String::new()),
                };
                let text = event.text.as_ref().map(|s| s.to_string());
                let mods = translate_modifiers(self.modifiers);

                // A key's release, and its repeats, go to whoever got its
                // press, wherever the focus has moved since.
                if event.state != ElementState::Pressed {
                    if self.ui_keys.remove(&event.physical_key).is_some() {
                        let release = PlatformEvent::KeyUp {
                            key: key_code,
                            logical_key: None,
                            modifiers: mods,
                        };
                        self.pending_events.push(release.with_code(code));
                    }
                    // The game holds no key down, so its releases end here.
                    return;
                }
                let to_ui = if event.repeat {
                    self.ui_keys.contains_key(&event.physical_key)
                } else {
                    self.rinch_ctx
                        .as_ref()
                        .is_some_and(|ctx| ctx.wants_keyboard())
                };

                if to_ui {
                    self.ui_keys
                        .insert(event.physical_key, (key_code, code.clone()));
                    let press = PlatformEvent::KeyDown {
                        key: key_code,
                        logical_key: None,
                        text,
                        modifiers: mods,
                        // An embed host owns the window, so forward what winit
                        // knows, and the runtime need not infer it (#463).
                        repeat: if event.repeat {
                            KeyRepeat::Repeat
                        } else {
                            KeyRepeat::Fresh
                        },
                    };
                    // `translate_key` knows the keys rinch acts on; the name
                    // tells every other one apart (#3876).
                    self.pending_events.push(press.with_code(code));
                } else {
                    // Game keyboard shortcuts
                    match key_code {
                        PlatformKeyCode::Space => {
                            if let Some(gs) = GAME_STATE.get() {
                                gs.auto_rotate.update(|v| *v = !*v);
                            }
                        }
                        PlatformKeyCode::KeyR => {
                            self.rot_x = 0.3;
                            self.rot_y = 0.4;
                            self.zoom = 3.0;
                        }
                        _ => {}
                    }
                }
            }

            // The window has lost the keyboard, and a key let go elsewhere
            // sends no release here: the interface's keys come up now.
            WindowEvent::Focused(false) => {
                for (_, (key, code)) in self.ui_keys.drain() {
                    let release = PlatformEvent::KeyUp {
                        key,
                        logical_key: None,
                        modifiers: translate_modifiers(self.modifiers),
                    };
                    self.pending_events.push(release.with_code(code));
                }
            }

            WindowEvent::RedrawRequested => {
                self.render();
            }

            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &dyn ActiveEventLoop) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}
