//! A render surface hears a release only for a press it heard, from the
//! pointer that made it, and every press it heard ends exactly once, with its
//! release or a cancel (#3951): several surfaces, buttons and fingers, a
//! surface that goes away, a blur, a menu that opens meanwhile.

use super::*;
use crate::render_surface::{
    RenderSurfaceHandle, SurfaceEvent, SurfacePointer, SurfacePointerKind, create_render_surface,
    set_current_pointer,
};
use MouseButton::{Left, Right};
use rinch_core::Component;

const VP: (u32, u32) = (800, 600);

type At = (f32, f32);
type Log = Rc<RefCell<Vec<String>>>;

/// In surface `a`, 200x100 at (50, 50).
const A: At = (60.0, 70.0);
/// In surface `b`, 200x100 at (400, 50).
const B: At = (410.0, 70.0);
/// In the text field at (50, 300).
const FIELD: At = (60.0, 310.0);
const EMPTY: At = (700.0, 500.0);

/// A finger; the mouse is `0`.
type Pointer = u64;
const MOUSE: Pointer = 0;

#[derive(Clone, Copy, Debug)]
enum Do {
    Down(Pointer, MouseButton, At),
    Up(Pointer, MouseButton, At),
    Cancel(Pointer),
    Blur,
}
use Do::{Blur, Cancel, Down, Up};

struct Page {
    app: RinchApp,
    /// What `a` is mounted in.
    frame: NodeHandle,
    surfaces: [RenderSurfaceHandle; 2],
    log: Log,
}

/// Two surfaces and a text field. Presses, releases and cancels are logged as
/// `<surface> <what> <button> <x>,<y>`; a cancel has no button or place.
fn page(pointer_events: bool) -> Page {
    set_current_pointer(None);
    let surfaces = [create_render_surface(), create_render_surface()];
    let log = Log::default();
    for (surface, name) in surfaces.iter().zip(["a", "b"]) {
        surface.set_pointer_events(pointer_events);
        let log = log.clone();
        surface.set_event_handler(move |e| {
            let (what, x, y, button) = match e {
                SurfaceEvent::MouseDown { x, y, button }
                | SurfaceEvent::PointerDown { x, y, button, .. } => ("down", x, y, button),
                SurfaceEvent::MouseUp { x, y, button }
                | SurfaceEvent::PointerUp { x, y, button, .. } => ("up", x, y, button),
                SurfaceEvent::PointerCancel { .. } => {
                    return log.borrow_mut().push(format!("{name} cancel"));
                }
                _ => return,
            };
            log.borrow_mut()
                .push(format!("{name} {what} {button:?} {x},{y}"));
        });
    }
    let (mounted, out) = (surfaces.clone(), Rc::new(RefCell::new(None)));
    let frame = out.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 800px; height: 600px; position: relative");
        for (surface, left) in mounted.iter().zip([50, 400]) {
            let frame = scope.create_element("div");
            let style = format!(
                "position: absolute; left: {left}px; top: 50px; width: 200px; height: 100px"
            );
            frame.set_attribute("style", &style);
            let child = crate::render_surface::RenderSurface {
                surface: Some(surface.clone()),
                ..Default::default()
            }
            .render(scope, &[]);
            frame.append_child(&child);
            root.append_child(&frame);
            out.borrow_mut().get_or_insert(frame);
        }
        let field = scope.create_element("input");
        let style = "position: absolute; left: 50px; top: 300px; width: 200px; height: 30px";
        field.set_attribute("style", style);
        root.append_child(&field);
        root
    });
    app.mount_component(VP.0 as f32, VP.1 as f32);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    let frame = frame.borrow_mut().take().unwrap();
    Page {
        app,
        frame,
        surfaces,
        log,
    }
}

impl Page {
    fn send(&mut self, event: PlatformEvent) {
        self.app.handle_event(event, VP, 1.0);
    }

    fn act(&mut self, step: Do) {
        let named = |id: Pointer, down: bool| {
            set_current_pointer(Some(if id == MOUSE {
                SurfacePointer::mouse(down)
            } else {
                SurfacePointer {
                    id: (1 << 32) + id,
                    kind: SurfacePointerKind::Touch,
                    pressure: 0.5,
                    primary: false,
                }
            }));
        };
        match step {
            Down(id, button, (x, y)) => {
                named(id, true);
                self.send(PlatformEvent::MouseMove { x, y });
                self.send(PlatformEvent::MouseDown { x, y, button });
            }
            Up(id, button, (x, y)) => {
                named(id, false);
                self.send(PlatformEvent::MouseMove { x, y });
                self.send(PlatformEvent::MouseUp { x, y, button });
            }
            Cancel(id) => {
                named(id, false);
                self.send(PlatformEvent::PointerCancel);
            }
            Blur => self.send(PlatformEvent::WindowFocus(false)),
        }
        set_current_pointer(None);
    }
}

#[test]
fn a_surface_hears_one_end_for_each_press_it_heard() {
    // What the mouse events say, then the pointer events where they differ.
    type Row = (
        &'static str,
        &'static [Do],
        &'static [&'static str],
        Option<&'static [&'static str]>,
    );
    let rows: &[Row] = &[
        (
            "a release of a press elsewhere is not the focused surface's",
            &[
                Down(MOUSE, Left, A),
                Up(MOUSE, Left, A),
                Up(MOUSE, Right, A),
                Up(MOUSE, Left, A),
            ],
            &["a down Left 10,20", "a up Left 10,20"],
            None,
        ),
        (
            "nor is another finger's, or another button's",
            &[
                Down(1, Left, A),
                Up(2, Left, A),
                Up(1, Right, A),
                Up(1, Left, EMPTY),
            ],
            &["a down Left 10,20", "a up Left 650,450"],
            None,
        ),
        (
            "a chord on another surface is released there",
            &[
                Down(MOUSE, Left, A),
                Down(MOUSE, Right, B),
                Up(MOUSE, Right, EMPTY),
                Up(MOUSE, Left, EMPTY),
            ],
            &[
                "a down Left 10,20",
                "b down Right 10,20",
                "b up Right 300,450",
                "a up Left 650,450",
            ],
            None,
        ),
        (
            "a blur ends each press, with its own button",
            &[
                Down(MOUSE, Left, A),
                Down(MOUSE, Right, A),
                Down(1, Left, B),
                Blur,
                Up(MOUSE, Right, A),
                Up(MOUSE, Left, A),
                Up(1, Left, B),
            ],
            &[
                "a down Left 10,20",
                "a down Right 10,20",
                "b down Left 10,20",
                "a up Left 10,20",
                "a up Right 10,20",
                "b up Left 10,20",
            ],
            Some(&[
                "a down Left 10,20",
                "a down Right 10,20",
                "b down Left 10,20",
                "a cancel",
                "b cancel",
            ]),
        ),
        (
            "a right press whose release was missed ends at the next",
            &[
                Down(MOUSE, Right, A),
                Down(MOUSE, Right, B),
                Up(MOUSE, Right, B),
            ],
            &[
                "a down Right 10,20",
                "a up Right 360,20",
                "b down Right 10,20",
                "b up Right 10,20",
            ],
            Some(&[
                "a down Right 10,20",
                "a cancel",
                "b down Right 10,20",
                "b up Right 10,20",
            ]),
        ),
        (
            "and alone, while the left button holds the surface",
            &[
                Down(MOUSE, Left, A),
                Down(MOUSE, Right, A),
                Down(MOUSE, Right, A),
                Up(MOUSE, Right, A),
                Up(MOUSE, Left, A),
            ],
            &[
                "a down Left 10,20",
                "a down Right 10,20",
                "a up Right 10,20",
                "a down Right 10,20",
                "a up Right 10,20",
                "a up Left 10,20",
            ],
            None,
        ),
        (
            "a right button held through left clicks stays held",
            &[
                Down(MOUSE, Left, A),
                Down(MOUSE, Right, A),
                Up(MOUSE, Left, A),
                Down(MOUSE, Left, A),
                Up(MOUSE, Left, A),
                Up(MOUSE, Right, A),
            ],
            &[
                "a down Left 10,20",
                "a down Right 10,20",
                "a up Left 10,20",
                "a down Left 10,20",
                "a up Left 10,20",
                "a up Right 10,20",
            ],
            None,
        ),
        (
            "a cancelled finger's press ends where that finger was",
            &[
                Down(1, Left, A),
                Down(2, Left, B),
                Cancel(1),
                Up(1, Left, A),
                Up(2, Left, B),
            ],
            &[
                "a down Left 10,20",
                "b down Left 10,20",
                "a up Left 10,20",
                "b up Left 10,20",
            ],
            Some(&[
                "a down Left 10,20",
                "b down Left 10,20",
                "a cancel",
                "b up Left 10,20",
            ]),
        ),
        (
            "a menu that opens meanwhile does not keep the release",
            &[
                Down(MOUSE, Left, A),
                Down(MOUSE, Right, FIELD),
                Up(MOUSE, Left, FIELD),
            ],
            &["a down Left 10,20", "a up Left 10,260"],
            None,
        ),
    ];
    for (what, steps, mouse, pointer) in rows {
        for pointer_events in [false, true] {
            let mut page = page(pointer_events);
            for step in *steps {
                page.act(*step);
            }
            let expected = match pointer {
                Some(pointer) if pointer_events => pointer,
                _ => mouse,
            };
            let heard = page.log.borrow();
            assert_eq!(
                *heard, *expected,
                "{what} (pointer events {pointer_events})"
            );
            assert!(page.app.surface_captures.is_empty() && page.app.surface_chords.is_empty());
        }
    }
}

/// A surface whose element leaves the document while it is held hears its
/// press cancelled, once, and one that is hidden still hears its release.
#[test]
fn a_surface_removed_or_hidden_while_held_hears_the_end() {
    for removed in [true, false] {
        let mut page = page(true);
        page.act(Down(MOUSE, Left, A));
        page.act(Down(MOUSE, Right, A));
        if removed {
            page.frame.remove();
        } else {
            page.frame.set_attribute("style", "display: none");
        }
        assert!(crate::render_surface::surface_is_registered(
            page.surfaces[0].id()
        ));
        page.app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
        page.act(Up(MOUSE, Right, EMPTY));
        page.act(Up(MOUSE, Left, EMPTY));
        let heard: Vec<String> = page
            .log
            .borrow()
            .iter()
            .map(|s| s.split(' ').take(3).collect::<Vec<_>>().join(" "))
            .collect();
        let ends: &[&str] = if removed {
            &["a cancel"]
        } else {
            &["a up Right", "a up Left"]
        };
        let mut expected = vec!["a down Left", "a down Right"];
        expected.extend(ends);
        assert_eq!(heard, expected, "removed: {removed}");
    }
}
