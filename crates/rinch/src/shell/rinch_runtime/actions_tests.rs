//! The runtime's input-dispatch tests: pointer lock (#2092) and the window
//! roles (#2416 stage 3a).

use super::*;

mod pointer_lock_2092_tests {
    //! The shell's half of a pointer lock (#2092): winit's device motion,
    //! summed over a turn and handed to the app as one `PointerMotion` only
    //! when something listens, and the lock a hidden window gives back.
    use super::*;
    use crate::pointer_lock::test_host::install;
    use crate::render_surface::{RenderSurfaceHandle, SurfaceEvent, create_render_surface};
    use crate::window::{PointerLockError, PointerLockMode, pointer_lock, request_pointer_lock};
    use rinch_core::Component;
    use std::cell::RefCell;
    use std::rc::Rc;

    thread_local! {
        static SURFACE: RefCell<Option<RenderSurfaceHandle>> = const { RefCell::new(None) };
    }

    fn component(scope: &mut RenderScope) -> NodeHandle {
        let root = scope.create_element("div");
        let surface = SURFACE.with(|s| s.borrow().clone()).unwrap();
        let canvas = crate::render_surface::RenderSurface {
            surface: Some(surface),
            ..Default::default()
        }
        .render(scope, &[]);
        root.append_child(&canvas);
        root
    }

    /// The `PointerMotion` steps a surface heard.
    type Heard = Rc<RefCell<Vec<(f32, f32)>>>;

    fn device_motion(dx: f64, dy: f64) -> DeviceEvent {
        DeviceEvent::PointerMotion { delta: (dx, dy) }
    }

    /// A runtime whose app has mounted a surface, and what the surface heard.
    fn runtime() -> (RinchRuntime, RenderSurfaceHandle, Heard) {
        crate::window::set_pointer_lock_host(None);
        let surface = create_render_surface();
        SURFACE.with(|s| *s.borrow_mut() = Some(surface.clone()));
        let mut runtime = RinchRuntime::new("t", 640, 480, component, &[]);
        runtime.main.app.mount_component(640.0, 480.0);
        let heard: Heard = Rc::default();
        let h = heard.clone();
        surface.set_event_handler(move |e| {
            if let SurfaceEvent::PointerMotion { dx, dy } = e {
                h.borrow_mut().push((dx, dy));
            }
        });
        (runtime, surface, heard)
    }

    #[test]
    fn device_motion_nobody_wants_is_dropped() {
        let (mut runtime, _surface, _heard) = runtime();
        runtime.main.note_device_event(&device_motion(5.0, 5.0));
        assert!(runtime.main.take_pointer_motion().is_none());
    }

    #[test]
    fn device_motion_is_summed_and_reaches_the_locked_surface() {
        let (mut runtime, surface, heard) = runtime();
        let _log = install(Ok(Some(PointerLockMode::Locked)));
        surface.request_pointer_lock().unwrap();
        for (dx, dy) in [(3.0, -1.0), (0.5, 2.25), (-10.0, 0.0)] {
            runtime.main.note_device_event(&device_motion(dx, dy));
        }
        // Not motion: ignored.
        runtime.main.note_device_event(&DeviceEvent::MouseWheel {
            delta: winit::event::MouseScrollDelta::LineDelta(0.0, 1.0),
        });
        let motion = runtime
            .main
            .take_pointer_motion()
            .expect("the turn's motion");
        assert!(runtime.main.take_pointer_motion().is_none(), "taken once");
        runtime.main.app.handle_event(motion, (640, 480), 1.0);
        assert_eq!(*heard.borrow(), [(-6.5, 1.25)]);
        crate::window::set_pointer_lock_host(None);
    }

    /// A confined pointer that moved while locked: when the lock ends, its
    /// real position is the app's next move, so hover is not left stale.
    #[test]
    fn the_position_a_lock_held_back_is_restored_when_it_ends() {
        let (mut runtime, surface, _heard) = runtime();
        let _log = install(Ok(Some(PointerLockMode::Confined)));
        surface.request_pointer_lock().unwrap();
        runtime.main.held_pointer_move = Some((310.0, 205.0, SurfacePointer::mouse(false)));
        runtime.main.restore_held_pointer_move();
        assert!(
            runtime.main.pending_pointer_move.is_none(),
            "still locked: held"
        );
        crate::window::exit_pointer_lock();
        runtime.main.restore_held_pointer_move();
        assert_eq!(
            runtime.main.pending_pointer_move.map(|(x, y, _)| (x, y)),
            Some((310.0, 205.0))
        );
        assert!(runtime.main.held_pointer_move.is_none());
        crate::window::set_pointer_lock_host(None);
    }

    /// Hiding the window destroys it: the lock is given back first, through
    /// it, and nothing can lock until a window is shown again.
    #[test]
    fn hiding_the_window_releases_the_lock() {
        let (mut runtime, _surface, _heard) = runtime();
        let log = install(Ok(Some(PointerLockMode::Locked)));
        request_pointer_lock().unwrap();
        runtime.hide_window();
        assert_eq!(pointer_lock(), None);
        assert_eq!(log.borrow().unlocks, 1);
        assert_eq!(request_pointer_lock(), Err(PointerLockError::Unsupported));
    }
}

/// #2416 stage 3a: the DevTools window is one of the runtime's windows, and a
/// close asked of a window is that window's.
mod windows_3a_tests {
    use super::*;

    fn component(scope: &mut RenderScope) -> NodeHandle {
        scope.create_element("div")
    }

    fn devtools_window() -> ShellWindow {
        ShellWindow::new(RinchApp::new(component), "DevTools", 480, 600)
    }

    #[test]
    fn the_roles_are_the_open_windows_main_first() {
        let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
        assert_eq!(runtime.roles().collect::<Vec<_>>(), [WindowRole::Main]);
        runtime.devtools = Some(devtools_window());
        assert_eq!(
            runtime.roles().collect::<Vec<_>>(),
            [WindowRole::Main, WindowRole::DevTools]
        );
        // Each role names its own window.
        assert_eq!(runtime.w(WindowRole::Main).title, "t");
        assert_eq!(runtime.w(WindowRole::DevTools).title, "DevTools");
    }

    #[test]
    fn the_main_windows_close_ends_the_loop() {
        let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
        runtime.devtools = Some(devtools_window());
        assert!(runtime.close_soon(WindowRole::Main));
        assert!(!runtime.devtools_closing, "DevTools is not closed with it");
        runtime.settle_devtools_close();
        assert!(runtime.devtools.is_some());
    }

    #[test]
    fn devtools_close_closes_devtools_after_the_handler() {
        let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
        runtime.ensure_devtools_store();
        runtime.devtools_store.unwrap().visible.set(true);
        runtime.devtools = Some(devtools_window());
        assert!(
            !runtime.close_soon(WindowRole::DevTools),
            "the loop goes on"
        );
        // Still there for the rest of the handler that asked …
        assert!(runtime.devtools.is_some());
        assert_eq!(runtime.w(WindowRole::DevTools).title, "DevTools");
        // … and gone once it returns.
        runtime.settle_devtools_close();
        assert!(runtime.devtools.is_none());
        assert!(!runtime.devtools_closing);
        assert!(!runtime.devtools_store.unwrap().visible.get());
        assert_eq!(runtime.roles().collect::<Vec<_>>(), [WindowRole::Main]);
    }
}
