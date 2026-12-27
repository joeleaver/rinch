//! The keyboard: focus, keys, blur, and the Escape of a lock.

use super::*;
use RawButton::Left;

#[test]
fn a_press_gives_the_keyboard_first_and_holds_the_pointer_to_its_release() {
    let mut d = desk();
    d.button(Left, true, 5.0);
    d.expect(&["1:Entered", "1:KeyboardGained", "1:down Left 5,5"]);
    // Over the hole, over the other surface, over nothing: all surface 1's.
    for x in [50.0, 130.0, 250.0] {
        d.moved(x);
    }
    d.button(Left, false, 130.0);
    d.expect(&[
        "1:move 50,5",
        "1:move 130,5",
        "1:move 250,5",
        "1:up Left 130,5",
        "1:Left",
        "2:Entered",
    ]);
}

#[test]
fn a_press_elsewhere_takes_the_keyboard_before_the_interface_says_so() {
    let mut d = desk();
    d.button(Left, true, 5.0);
    d.press_key("KeyW");
    d.button(Left, false, 5.0);
    d.heard();
    d.button(Left, true, 130.0);
    d.expect(&[
        "1:keyup KeyW",
        "1:KeyboardLost",
        "1:Left",
        "2:Entered",
        "2:KeyboardGained",
        "2:down Left 30,5",
    ]);
    // The real release: not surface 2's, and the interface's to see.
    assert!(!d.release_key("KeyW"));
    d.button(Left, false, 130.0);
    d.button(Left, true, 250.0);
    d.expect(&["2:up Left 30,5", "2:KeyboardLost", "2:Left"]);
}

#[test]
fn without_focus_on_press_the_interface_decides() {
    let mut d = desk_with(RawInputOptions {
        focus_on_press: false,
        ..RawInputOptions::default()
    });
    d.button(Left, true, 5.0);
    d.expect(&["1:Entered", "1:down Left 5,5"]);
    d.keyboard(Some(1));
    d.expect(&["1:KeyboardGained"]);
    // A press on the surface that has it keeps it.
    d.button(Left, false, 5.0);
    d.button(Left, true, 6.0);
    d.expect(&["1:up Left 5,5", "1:down Left 6,5"]);
}

#[test]
fn a_blur_releases_what_is_held_and_then_says_so() {
    let mut d = desk();
    d.button(Left, true, 5.0);
    d.press_key("ShiftLeft");
    d.press_key("KeyW");
    d.touch(7, RawTouchPhase::Started, 8.0);
    d.facts.keyboard = Some(1);
    d.lock(Some(Some(1)));
    d.heard();
    d.window_focus(false);
    d.expect(&[
        "1:up Left 5,5",
        "1:touch 7 Cancelled 8,5",
        "1:LockLost",
        "1:keyup ShiftLeft",
        "1:keyup KeyW",
        "1:KeyboardLost",
    ]);
    // Late facts, late releases: nothing comes back while blurred.
    d.keyboard(Some(1));
    d.release_key("KeyW");
    d.button(Left, false, 5.0);
    d.expect(&[]);
    d.facts.lock = None;
    d.window_focus(true);
    d.expect(&["1:KeyboardGained"]);
}

#[test]
fn escape_ends_the_lock_and_is_nobodys_key() {
    for keys in [RawKeys::Shared, RawKeys::Exclusive] {
        let mut d = desk_with(RawInputOptions {
            keys,
            ..RawInputOptions::default()
        });
        d.button(Left, true, 5.0);
        d.facts.keyboard = Some(1);
        d.lock(Some(Some(1)));
        d.heard();
        // Not taken, exclusive or not: the interface releases the lock.
        assert!(!d.press_key("Escape"));
        d.expect(&["1:up Left 5,5", "1:LockLost"]);
        d.facts.lock = None;
        d.publish();
        assert!(!d.key("Escape", true, Some(true)));
        assert!(!d.release_key("Escape"));
        d.expect(&[]);
        // The next Escape is a key like any other.
        assert_eq!(d.press_key("Escape"), keys == RawKeys::Exclusive);
        d.expect(&["1:keydown Escape"]);
    }
}

#[test]
fn keys_go_down_repeat_and_come_up() {
    let mut d = desk();
    assert!(!d.press_key("KeyW"));
    d.expect(&[]);
    d.keyboard(Some(1));
    // Held since before: its repeat and release were never the surface's.
    d.key("KeyW", true, Some(true));
    d.release_key("KeyW");
    d.press_key("KeyA");
    d.key("KeyA", true, Some(true));
    d.release_key("KeyA");
    // A platform that cannot tell a repeat: a second press is one.
    d.key("KeyS", true, None);
    d.key("KeyS", true, None);
    // One that can: a second fresh press means a missed release.
    d.press_key("KeyD");
    d.press_key("KeyD");
    d.expect(&[
        "1:KeyboardGained",
        "1:keydown KeyA",
        "1:keyrepeat KeyA",
        "1:keyup KeyA",
        "1:keydown KeyS",
        "1:keyrepeat KeyS",
        "1:keydown KeyD",
        "1:keyup KeyD",
        "1:keydown KeyD",
    ]);
}

#[test]
fn exclusive_keys_are_taken_to_their_release_even_after_the_keyboard_went() {
    let mut d = desk_with(RawInputOptions {
        keys: RawKeys::Exclusive,
        ..RawInputOptions::default()
    });
    assert!(!d.press_key("KeyQ"), "nobody has the keyboard");
    d.keyboard(Some(1));
    assert!(d.press_key("KeyW"));
    assert!(d.key("KeyW", true, Some(true)));
    d.heard();
    d.keyboard(None);
    d.expect(&["1:keyup KeyW", "1:KeyboardLost"]);
    assert!(!d.router.holds(1), "it has heard every release it is owed");
    // The interface did not see it go down, so it sees neither of these.
    assert!(d.key("KeyW", true, Some(true)));
    assert!(d.release_key("KeyW"));
    assert!(
        !d.release_key("KeyQ"),
        "pressed when it was the interface's"
    );
    assert!(!d.press_key("KeyW"));
    d.expect(&[]);
}

/// Its release may go to another window, so the next press is a press, also
/// where the platform cannot tell it from a repeat.
#[test]
fn a_blur_forgets_an_exclusive_key() {
    let mut d = desk_with(RawInputOptions {
        keys: RawKeys::Exclusive,
        ..RawInputOptions::default()
    });
    d.keyboard(Some(1));
    d.key("KeyW", true, None);
    d.window_focus(false);
    d.window_focus(true);
    d.heard();
    assert!(d.key("KeyW", true, None));
    d.expect(&["1:keydown KeyW"]);
}

#[test]
fn a_surface_that_wants_no_keys_hears_nothing_of_the_keyboard() {
    let mut d = desk_with(RawInputOptions {
        keys: RawKeys::None,
        ..RawInputOptions::default()
    });
    d.button(Left, true, 5.0);
    d.keyboard(Some(1));
    assert!(!d.press_key("KeyW"));
    d.expect(&["1:Entered", "1:down Left 5,5"]);
}

#[test]
fn keys_that_go_to_a_menu_window_are_not_the_surfaces() {
    let mut d = desk();
    d.keyboard(Some(1));
    d.press_key("KeyW");
    d.heard();
    d.facts.keys_elsewhere = true;
    d.publish();
    d.press_key("KeyA");
    d.expect(&["1:keyup KeyW", "1:KeyboardLost"]);
}

#[test]
fn meta_up_on_a_mac_brings_the_other_keys_up() {
    let mut d = desk();
    d.keyboard(Some(1));
    for code in ["ShiftLeft", "MetaLeft", "KeyC"] {
        d.press_key(code);
    }
    d.release_key("MetaLeft");
    d.heard();
    d.router.meta_released_on_mac();
    d.run();
    d.release_key("ShiftLeft");
    d.expect(&["1:keyup KeyC", "1:keyup ShiftLeft"]);
}
