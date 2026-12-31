use super::*;

/// The flag falls even when the apply unwinds.
///
/// The batched writes an `ApplyGuard` spans flush effects before the batch
/// returns, so a panic in any subscriber lands inside the guarded window.
/// A flag left up there would mute `onchange` permanently. The panic this
/// test provokes is deliberate — its message on stderr is expected output.
#[test]
fn the_flag_falls_when_an_apply_panics() {
    let flag = Rc::new(Window::default());

    let raised = flag.clone();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _applying = ApplyGuard::raise(&raised);
        assert!(raised.is_open(), "raised for the duration of the apply");
        panic!("a subscriber blew up mid-apply");
    }));

    assert!(outcome.is_err(), "the panic was not swallowed");
    assert!(!flag.is_open(), "and the picker is not left muted");
}
