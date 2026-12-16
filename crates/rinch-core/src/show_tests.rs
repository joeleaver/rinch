use crate::reactive::{Effect, Scope};
use std::cell::Cell;
use std::rc::Rc;

#[test]
fn test_show_cleanup() {
    // Test that nested effects are disposed when Show toggles
    let effect_ran = Rc::new(Cell::new(0));
    let cleanup_ran = Rc::new(Cell::new(false));

    // Create a scope that tracks disposal
    let scope = Scope::new();

    let effect_ran_clone = effect_ran.clone();
    scope.add_effect(Effect::new(move || {
        effect_ran_clone.set(effect_ran_clone.get() + 1);
    }));

    let cleanup_ran_clone = cleanup_ran.clone();
    scope.on_cleanup(move || {
        cleanup_ran_clone.set(true);
    });

    // Effect ran once on creation
    assert_eq!(effect_ran.get(), 1);
    assert!(!cleanup_ran.get());

    // Dispose scope (simulating Show toggle)
    scope.dispose();

    // Cleanup ran
    assert!(cleanup_ran.get());
}

/// A branch body's resources are attributed to the branch's own child scope,
/// not to the parent that hosts the `show` (issue #141).
///
/// Both entry paths are covered by the single push in
/// `insert_content_after_marker`: the initial render, and the effect-driven
/// swap when the condition flips.
#[test]
fn a_branch_body_is_attributed_to_its_own_child_scope() {
    use crate::dom::traits::DomTree;
    use crate::dom::{RenderScope, mock::MockDomDocument};
    use crate::reactive::{Owner, Signal, current_owner};
    use std::cell::RefCell;

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();

    let showing = Signal::new(true);
    let owners: Rc<RefCell<Vec<Option<Owner>>>> = Rc::new(RefCell::new(Vec::new()));

    let then_owners = owners.clone();
    let else_owners = owners.clone();
    let marker = crate::show::show_dom(
        &mut scope,
        &parent,
        move || showing.get(),
        move |s: &mut RenderScope| {
            then_owners.borrow_mut().push(current_owner());
            Signal::new(0);
            s.create_element("div")
        },
        Some(move |s: &mut RenderScope| {
            else_owners.borrow_mut().push(current_owner());
            Signal::new(0);
            s.create_element("span")
        }),
    );
    let _ = marker;

    showing.set(false); // flip: disposes the then-scope, builds the else-scope

    let owners = owners.borrow();
    assert_eq!(owners.len(), 2, "one initial render plus one swap");

    let then_owner = owners[0].clone().expect("the branch runs under an owner");
    let else_owner = owners[1].clone().expect("the branch runs under an owner");
    assert_ne!(
        then_owner, else_owner,
        "each branch gets its own child scope"
    );
    assert_ne!(
        else_owner,
        scope.owner(),
        "a branch is not attributed to the scope hosting the `show`"
    );
    assert!(
        !then_owner.is_alive(),
        "flipping the condition must have disposed the then-branch's scope"
    );
    assert_eq!(
        else_owner.owned_counts().map(|c| c.signals),
        Some(1),
        "the live branch's signal belongs to that branch"
    );
    assert_eq!(
        scope.owned_counts().signals,
        0,
        "and not to the parent render scope"
    );
}

/// A store created inside a branch dies with that branch (issue #141 PR3).
///
/// This is the claim SD2 rests on — "a `create_store` inside a `match` arm
/// removes its entry when the arm flips" — exercised on a real render path
/// rather than a bare `Scope`.
#[test]
fn a_store_created_in_a_branch_dies_with_the_branch() {
    use crate::context::{clear_context, create_store, try_use_store};
    use crate::dom::traits::DomTree;
    use crate::dom::{RenderScope, mock::MockDomDocument};
    use crate::reactive::Signal;
    use std::cell::RefCell;

    #[derive(Clone, Debug, PartialEq)]
    struct BranchStore(&'static str);

    clear_context();
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();

    let showing = Signal::new(true);
    let marker = crate::show::show_dom(
        &mut scope,
        &parent,
        move || showing.get(),
        move |s: &mut RenderScope| {
            create_store(BranchStore("in-branch"));
            s.create_element("div")
        },
        Some(move |s: &mut RenderScope| s.create_element("span")),
    );
    let _ = marker;

    assert_eq!(
        try_use_store::<BranchStore>(),
        Some(BranchStore("in-branch")),
        "the store resolves while its branch is mounted"
    );

    showing.set(false); // flip: the then-branch's scope is disposed

    assert_eq!(
        try_use_store::<BranchStore>(),
        None,
        "flipping the branch must reclaim the store it created"
    );
    clear_context();
}

/// A branch cleanup that reads a signal must not subscribe the show's
/// condition-watching effect (issue #494).
///
/// Flipping the condition disposes the outgoing branch from inside the show
/// effect, so its `on_cleanup`s run with that effect as the current
/// observer — a tracked read there would re-run the show on every later
/// write to that signal, for the rest of the show's life, driven by a scope
/// that no longer exists. The DOM is identical either way, so the assertion
/// counts condition evaluations, not final state, with a positive control
/// proving the counter can see a re-run.
#[test]
fn a_branch_cleanup_that_reads_a_signal_does_not_subscribe_the_show_effect() {
    use crate::dom::traits::DomTree;
    use crate::dom::{RenderScope, mock::MockDomDocument};
    use crate::reactive::{Signal, on_cleanup};
    use std::cell::RefCell;

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();

    let cond = Signal::new(true);
    let probe = Signal::new(0u32);
    let passes = Rc::new(Cell::new(0usize));

    let count = passes.clone();
    let _marker = crate::show::show_dom(
        &mut scope,
        &parent,
        move || {
            count.set(count.get() + 1);
            cond.get()
        },
        move |s: &mut RenderScope| {
            // Registered against the branch's own scope (the ambient
            // owner), read by the disposal fixpoint when the condition
            // flips.
            on_cleanup(move || {
                let _ = probe.get();
            });
            s.create_element("div")
        },
        Some(move |s: &mut RenderScope| s.create_element("span")),
    );

    cond.set(false); // dispose the then-branch, running its cleanup
    let passes_before = passes.get();

    probe.set(1);
    assert_eq!(
        passes.get(),
        passes_before,
        "a write to a signal only the branch cleanup read must not re-run the show effect"
    );

    // Positive control: a write the show effect legitimately tracks.
    cond.set(true);
    assert_eq!(passes.get(), passes_before + 1);
}

/// A signal value owned by the outgoing branch runs its `Drop` during the
/// same disposal (fixpoint step 6), and a read from it must not subscribe
/// the show effect either (issue #494) — the value-drop half, through a
/// real reconcile site.
#[test]
fn a_branch_signal_values_drop_that_reads_a_signal_does_not_subscribe_the_show_effect() {
    use crate::dom::traits::DomTree;
    use crate::dom::{RenderScope, mock::MockDomDocument};
    use crate::reactive::Signal;
    use std::cell::RefCell;

    /// Reads `probe` on drop — user code at value-teardown time.
    struct ReadsSignalOnDrop {
        probe: Signal<u32>,
    }
    impl Drop for ReadsSignalOnDrop {
        fn drop(&mut self) {
            let _ = self.probe.get();
        }
    }

    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let body = doc.borrow().body();
    let mut scope = RenderScope::new(doc.clone(), body);
    let parent = scope.parent();

    let cond = Signal::new(true);
    let probe = Signal::new(0u32);
    let passes = Rc::new(Cell::new(0usize));

    let count = passes.clone();
    let _marker = crate::show::show_dom(
        &mut scope,
        &parent,
        move || {
            count.set(count.get() + 1);
            cond.get()
        },
        move |s: &mut RenderScope| {
            // Owned by the branch scope: freed with the branch, its value
            // dropped by the fixpoint's final step.
            Signal::new(ReadsSignalOnDrop { probe });
            s.create_element("div")
        },
        Some(move |s: &mut RenderScope| s.create_element("span")),
    );

    cond.set(false); // dispose the then-branch, dropping its signal's value
    let passes_before = passes.get();

    probe.set(1);
    assert_eq!(
        passes.get(),
        passes_before,
        "a write to a signal only the freed value's Drop read must not re-run the show effect"
    );

    cond.set(true);
    assert_eq!(passes.get(), passes_before + 1);
}
