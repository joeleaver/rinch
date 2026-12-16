use super::*;
use std::cell::RefCell;
use std::rc::Rc;

/// What the fake saw, in order, and whether an exception is pending.
#[derive(Default)]
struct State {
    pending: bool,
    calls: Vec<&'static str>,
    /// What the pending exception's `toString()` answers.
    text: Option<&'static str>,
    /// Whether `toString()` itself throws.
    to_string_throws: bool,
    /// Local references `take_throwable` made and nobody released.
    live_refs: usize,
    /// Every other local reference alive on the thread (issue #1217):
    /// the ones a body makes and never deletes, as `jni`'s
    /// `get_string` does.
    locals: usize,
    /// The `locals` count at each live `PushLocalFrame`, innermost last.
    frames: Vec<usize>,
    /// Whether `PushLocalFrame` fails (and throws).
    push_fails: bool,
}

/// A `JNIEnv` stand-in that records every call. Cloneable (the state is
/// shared) so a scope can hold one while the test inspects another, which
/// is how the real scope holds an `unsafe_clone`.
#[derive(Clone, Default)]
struct FakeEnv(Rc<RefCell<State>>);

impl FakeEnv {
    /// A JNI call: illegal with an exception pending, which is the whole
    /// bug — the fake panics where ART's CheckJNI would abort.
    fn call(&mut self, name: &'static str, throws: bool) -> Result<(), &'static str> {
        let mut s = self.0.borrow_mut();
        assert!(
            !s.pending,
            "JNI call `{name}` made with an exception pending (CheckJNI would abort)"
        );
        s.calls.push(name);
        if throws {
            s.pending = true;
            Err("java exception")
        } else {
            Ok(())
        }
    }
    /// A JNI call that throws an exception whose `toString()` is `text`.
    fn throw(&mut self, name: &'static str, text: &'static str) -> Result<(), &'static str> {
        self.0.borrow_mut().text = Some(text);
        self.call(name, true)
    }
    /// A JNI call that makes `n` local references and deletes none —
    /// `get_string`'s `FindClass` and `GetObjectClass` are `make_locals(2)`.
    fn make_locals(&mut self, n: usize) {
        self.call("makeLocals", false).unwrap();
        self.0.borrow_mut().locals += n;
    }
    fn locals(&self) -> usize {
        self.0.borrow().locals
    }
    fn calls(&self) -> Vec<&'static str> {
        self.0.borrow().calls.clone()
    }
    fn pending(&self) -> bool {
        self.0.borrow().pending
    }
}

impl PendingException for FakeEnv {
    type Throwable = &'static str;
    fn exception_pending(&mut self) -> bool {
        self.0.borrow_mut().calls.push("ExceptionCheck");
        self.0.borrow().pending
    }
    fn take_throwable(&mut self) -> Option<&'static str> {
        let mut s = self.0.borrow_mut();
        s.calls.push("ExceptionOccurred");
        // ExceptionOccurred answers null once nothing is pending — which
        // is what it answers after a describe, since describe clears.
        if !s.pending {
            return None;
        }
        s.live_refs += 1;
        Some(s.text.unwrap_or("java.lang.RuntimeException"))
    }
    fn describe_exception(&mut self) {
        let mut s = self.0.borrow_mut();
        // Describe needs the exception it prints...
        assert!(s.pending, "ExceptionDescribe with nothing pending");
        s.calls.push("ExceptionDescribe");
        // ...and, per the JNI specification, clears it as it prints it.
        s.pending = false;
    }
    fn clear_exception(&mut self) {
        let mut s = self.0.borrow_mut();
        s.calls.push("ExceptionClear");
        s.pending = false;
    }
    fn throwable_text(&mut self, throwable: &&'static str) -> Option<String> {
        let mut s = self.0.borrow_mut();
        assert!(
            !s.pending,
            "toString() called with an exception pending (CheckJNI would abort)"
        );
        s.calls.push("toString");
        // The real one reads the answer with `jni`'s `get_string`, whose
        // type check leaves two locals behind (issue #1217).
        s.locals += 2;
        if s.to_string_throws {
            s.pending = true;
            return None;
        }
        Some(throwable.to_string())
    }
    fn release_throwable(&mut self, _: &'static str) {
        let mut s = self.0.borrow_mut();
        s.calls.push("DeleteLocalRef");
        s.live_refs -= 1;
    }
}

impl LocalFrames for FakeEnv {
    fn enter_local_frame(&mut self, _capacity: i32) -> bool {
        let mut s = self.0.borrow_mut();
        s.calls.push("PushLocalFrame");
        if s.push_fails {
            s.pending = true;
            return false;
        }
        let mark = s.locals;
        s.frames.push(mark);
        true
    }
    fn leave_local_frame(&mut self) {
        let mut s = self.0.borrow_mut();
        s.calls.push("PopLocalFrame");
        let mark = s.frames.pop().expect("PopLocalFrame with no frame pushed");
        s.locals = mark;
    }
}

/// `bridge::with_jni_env`'s body, over the fake.
fn with_env<R>(env: &FakeEnv, f: impl FnOnce(&mut FakeEnv) -> R) -> R {
    run_framed(&mut env.clone(), env.clone(), env.clone(), "test", f)
}

#[test]
fn a_body_releases_every_local_it_made() {
    // Issue #1217: the `android_main` thread never returns to Java, so a
    // local made on it lives until something deletes it. 1000 pastes,
    // each a `get_string` leaving two behind.
    let env = FakeEnv::default();
    for _ in 0..1000 {
        with_env(&env, |e| e.make_locals(2));
    }
    assert_eq!(env.locals(), 0, "the bodies' locals leaked");
    assert_eq!(env.0.borrow().frames.len(), 0, "a frame was left pushed");
}

#[test]
fn locals_made_while_settling_a_failure_are_released_too() {
    // `jni_try` reads the exception's text with `toString` and
    // `get_string`, whose two locals it cannot delete.
    let env = FakeEnv::default();
    let r: Result<(), String> = with_env(&env, |e| {
        jni_try(e, "readContentUri", |e| e.throw("readContentUri", "x"))?;
        Ok(())
    });
    assert!(r.is_err());
    assert_eq!(env.locals(), 0, "toString's locals leaked");
    let calls = env.calls();
    assert_eq!(calls.first(), Some(&"PushLocalFrame"));
    assert_eq!(calls.last(), Some(&"PopLocalFrame"));
    assert!(!env.pending());
}

#[test]
fn a_panicking_body_still_pops_its_frame() {
    let env = FakeEnv::default();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        with_env(&env, |e| {
            e.make_locals(2);
            panic!("body panicked");
        })
    }));
    assert!(r.is_err());
    assert_eq!(env.locals(), 0);
    assert_eq!(env.0.borrow().frames.len(), 0);
}

#[test]
fn nested_bodies_pop_their_own_frames() {
    let env = FakeEnv::default();
    with_env(&env, |e| {
        e.make_locals(3);
        with_env(e, |e| e.make_locals(5));
        assert_eq!(e.locals(), 3, "the inner frame freed only its own");
    });
    assert_eq!(env.locals(), 0);
}

#[test]
fn a_failed_push_is_settled_and_the_body_runs_without_a_frame() {
    let env = FakeEnv::default();
    env.0.borrow_mut().push_fails = true;
    // The fake panics on a call made with an exception pending, which
    // is what the push's `OutOfMemoryError` would be left as.
    with_env(&env, |e| e.make_locals(2));
    assert!(!env.pending());
    assert_eq!(env.locals(), 2, "no frame, so nothing was freed");
    assert!(
        !env.calls().contains(&"PopLocalFrame"),
        "popped a frame that was never pushed"
    );
}

#[test]
fn a_swallowed_failure_leaves_nothing_pending_for_the_next_call() {
    let mut env = FakeEnv::default();
    // The #419 shape: one wrapper gives up on a throwing call...
    let first = jni_ok(&mut env, "startSensor", |e| e.call("startSensor", true));
    assert_eq!(first, None);
    // ...and the next, unrelated call must not find it pending.
    let second = jni_ok(&mut env, "getResources", |e| e.call("getResources", false));
    assert_eq!(second, Some(()));
    assert_eq!(
        env.calls(),
        [
            "startSensor",
            "ExceptionCheck",
            "ExceptionOccurred",
            "ExceptionDescribe",
            "ExceptionClear",
            "toString",
            "ExceptionCheck",
            "DeleteLocalRef",
            "getResources",
        ]
    );
}

#[test]
fn jni_try_names_the_exception_in_its_error() {
    // Issue #1205: the app's `Err` must say which exception was thrown
    // and why, not only jni's "Java exception was thrown".
    let mut env = FakeEnv::default();
    let r: Result<(), String> = jni_try(&mut env, "readContentUri", |e| {
        e.throw(
            "readContentUri",
            "java.lang.SecurityException: Permission Denial: reading uri",
        )
    });
    assert_eq!(
        r,
        Err("readContentUri: java exception: \
             java.lang.SecurityException: Permission Denial: reading uri"
            .to_string())
    );
    assert!(!env.pending());
}

#[test]
fn jni_try_settles_then_hands_the_error_on() {
    let mut env = FakeEnv::default();
    let r: Result<(), String> = jni_try(&mut env, "readContentUri", |e| e.call("x", true));
    assert_eq!(
        r,
        Err("readContentUri: java exception: java.lang.RuntimeException".to_string())
    );
    assert!(!env.pending());
}

#[test]
fn the_throwable_is_taken_before_describe_and_read_after_the_clear() {
    // Issue #1205's ordering. `ExceptionOccurred` before describe, which
    // clears as it prints (so the fake would answer null after it);
    // `toString` after the clear, since a Java call with an exception
    // pending is illegal (the fake panics); the reference released.
    let mut env = FakeEnv::default();
    let r: Result<(), String> = jni_try(&mut env, "copyToClipboard", |e| {
        e.throw("copyToClipboard", "java.lang.IllegalStateException: gone")
    });
    assert_eq!(
        r,
        Err("copyToClipboard: java exception: java.lang.IllegalStateException: gone".into())
    );
    assert_eq!(
        env.calls(),
        [
            "copyToClipboard",
            "ExceptionCheck",
            "ExceptionOccurred",
            "ExceptionDescribe",
            "ExceptionClear",
            "toString",
            "ExceptionCheck",
            "DeleteLocalRef",
        ]
    );
    assert_eq!(
        env.0.borrow().live_refs,
        0,
        "the throwable's local ref leaked"
    );
}

#[test]
fn a_to_string_that_throws_is_settled_and_the_text_given_up() {
    let mut env = FakeEnv::default();
    env.0.borrow_mut().to_string_throws = true;
    let r: Result<(), String> = jni_try(&mut env, "readImageUri", |e| {
        e.throw("readImageUri", "java.io.FileNotFoundException: x")
    });
    assert_eq!(r, Err("readImageUri: java exception".into()));
    assert!(!env.pending(), "toString's own exception must not leak");
    assert_eq!(env.0.borrow().live_refs, 0);
    // And the thread is usable: the fake panics on a call made pending.
    assert_eq!(
        jni_ok(&mut env, "next", |e| e.call("next", false)),
        Some(())
    );
    assert_eq!(
        env.calls(),
        [
            "readImageUri",
            "ExceptionCheck",
            "ExceptionOccurred",
            "ExceptionDescribe",
            "ExceptionClear",
            "toString",
            "ExceptionCheck",
            "ExceptionClear",
            "DeleteLocalRef",
            "next",
        ]
    );
}

#[test]
fn a_success_touches_no_exception_function() {
    let mut env = FakeEnv::default();
    assert_eq!(jni_ok(&mut env, "ok", |e| e.call("ok", false)), Some(()));
    assert_eq!(env.calls(), ["ok"]);
}

#[test]
fn a_failure_with_nothing_pending_neither_describes_nor_clears() {
    // A `jni` error that is not a Java exception (a bad signature, a null
    // argument, a wrong return type) leaves nothing to settle.
    let mut env = FakeEnv::default();
    let r: Option<()> = jni_ok(&mut env, "bad sig", |_| Err("InvalidArgList"));
    assert_eq!(r, None);
    assert_eq!(env.calls(), ["ExceptionCheck"]);
}

#[test]
fn the_scope_settles_what_a_question_mark_left_pending() {
    let env = FakeEnv::default();
    let run = |mut e: FakeEnv| -> Result<(), &'static str> {
        let _scope = ExceptionScope::new(e.clone(), "clipboard");
        e.call("pasteFromClipboard", true)?;
        e.call("never reached", false)
    };
    assert!(run(env.clone()).is_err());
    assert!(!env.pending(), "the scope must clear on the way out");
    assert_eq!(
        env.calls(),
        [
            "pasteFromClipboard",
            "ExceptionCheck",
            "ExceptionDescribe",
            "ExceptionClear",
        ]
    );
}

#[test]
fn the_scope_leaves_a_clean_thread_alone() {
    let env = FakeEnv::default();
    drop(ExceptionScope::new(env.clone(), "clean"));
    assert_eq!(env.calls(), ["ExceptionCheck"]);
}
