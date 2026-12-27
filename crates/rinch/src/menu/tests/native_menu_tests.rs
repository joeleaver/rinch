//! The native menus across the two threads (#3893, stage E3): the plan the
//! interface sends, muda's objects on the event thread, and the ids and marks
//! that travel between them. muda builds its objects without a display, so
//! these inspect the real ones; nothing is ever shown.

use super::*;
use crate::menu::plan::{MenuPlan, PlanEntry, PlanItem, Planned};
use crate::shell::event_host::ask_event_thread;
use crate::shell::event_host::test_host::TestHost;

/// One item of a muda menu, as the event thread sees it. Submenus are flat.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    id: String,
    label: String,
    checked: Option<bool>,
}

fn walk(items: Vec<muda::MenuItemKind>, out: &mut Vec<Seen>) {
    for item in items {
        match item {
            muda::MenuItemKind::MenuItem(m) => out.push(Seen {
                id: m.id().0.clone(),
                label: m.text(),
                checked: None,
            }),
            muda::MenuItemKind::Check(c) => out.push(Seen {
                id: c.id().0.clone(),
                label: c.text(),
                checked: Some(c.is_checked()),
            }),
            muda::MenuItemKind::Submenu(s) => walk(s.items(), out),
            _ => {}
        }
    }
}

/// The items of `menu`, asked of the event thread; `None` once it has let go
/// of the menu.
fn seen(key: host::MenuKey) -> Option<Vec<Seen>> {
    ask_event_thread(move |_| {
        let menu = host::menu(key)?;
        let mut out = Vec::new();
        walk(menu.items(), &mut out);
        Some(out)
    })
    .expect("the event thread runs")
}

fn marks(menu: &NativeMenu) -> Vec<bool> {
    let items = seen(menu.key()).expect("a live menu");
    items.iter().filter_map(|i| i.checked).collect()
}

/// Hold the event thread until the answer is dropped or sent to, so what is
/// posted meanwhile can be counted.
fn hold_event_thread() -> std::sync::mpsc::Sender<()> {
    let (release, held) = std::sync::mpsc::channel::<()>();
    let (started, wait) = std::sync::mpsc::channel();
    crate::shell::event_host::on_event_thread(move |_| {
        let _ = started.send(());
        let _ = held.recv();
    });
    wait.recv().expect("the event thread runs");
    release
}

fn items(plan: &MenuPlan) -> Vec<&PlanItem> {
    fn of(entry: &PlanEntry) -> Vec<&PlanItem> {
        match entry {
            PlanEntry::Item(item) => vec![item],
            PlanEntry::Submenu { menu, .. } => items(menu),
            PlanEntry::Separator => vec![],
        }
    }
    plan.entries.iter().flat_map(of).collect()
}

/// What the event thread is given can be sent there: no `Rc`, no signal.
/// (`on_event_thread` asks the same of the closures; this names the types.)
#[test]
fn a_plan_and_a_menus_handle_are_send() {
    fn send<T: Send>() {}
    send::<MenuPlan>();
    send::<NativeMenu>();
    send::<host::MenuKey>();
}

/// The plan carries what the item shows, in the menu's order and nesting.
#[test]
fn a_plan_says_what_the_menu_said() {
    let on = Signal::new(true);
    let menu = Menu::new()
        .item(MenuItem::new("Open").shortcut("Ctrl+O").on_click(|| {}))
        .separator()
        .submenu(
            "More",
            Menu::new()
                .item(MenuItem::checkbox("Mute", on))
                .item(MenuItem::new("Off").enabled(false)),
        );
    let planned = Planned::tray(menu);
    let [
        PlanEntry::Item(open),
        PlanEntry::Separator,
        PlanEntry::Submenu { label, menu: more },
    ] = &planned.plan.entries[..]
    else {
        panic!("{:?}", planned.plan)
    };
    assert_eq!(
        (&*open.label, open.enabled, open.checked),
        ("Open", true, None)
    );
    assert_eq!(open.accelerator, parse_shortcut("Ctrl+O"));
    assert_eq!(label, "More");
    let more = items(more);
    assert_eq!((&*more[0].label, more[0].checked), ("Mute", Some(true)));
    assert_eq!((&*more[1].label, more[1].enabled), ("Off", false));
}

/// The OS matches a window bar's chords once the bar is attached, never a
/// tray's: rinch keeps matching those (#1170).
#[test]
fn only_a_window_bars_chords_are_the_systems() {
    let menu = || {
        Menu::new().item(
            MenuItem::new("Go")
                .shortcut("Ctrl+Shift+F9")
                .on_click(|| {}),
        )
    };
    let native = |planned: &Planned| {
        let id = &items(&planned.plan)[0].id;
        MENU_SHORTCUTS.with_borrow(|entries| {
            let entry = entries.iter().find(|e| e.menu_id == *id);
            entry.expect("registered").native_bar
        })
    };
    assert!(!native(&Planned::tray(menu())));
    assert!(native(&Planned::bar(vec![("File", menu())])));
}

/// A greyed-out item registers neither its callback nor its chord.
#[test]
fn a_disabled_item_is_planned_and_not_registered() {
    let (runs, cb) = probe();
    let item = MenuItem::new("Off")
        .shortcut("Ctrl+Shift+F9")
        .enabled(false)
        .on_click(move || cb());
    let planned = Planned::tray(Menu::new().item(item));
    let id = items(&planned.plan)[0].id.clone();
    assert!(!dispatch_menu_event(&id));
    assert_eq!(runs.get(), 0);
    assert!(MENU_SHORTCUTS.with_borrow(|entries| entries.iter().all(|e| e.menu_id != id)));
}

/// The ids round trip: what a click on muda's own item reports runs that
/// item's callback on the interface, and only that one.
#[test]
fn a_native_items_id_finds_its_callback() {
    let _host = TestHost::start();
    let (a, a_cb) = probe();
    let (b, b_cb) = probe();
    let bar = build_native_menu_bar(vec![
        (
            "File",
            Menu::new().item(MenuItem::new("A").on_click(move || a_cb())),
        ),
        (
            "Edit",
            Menu::new().submenu(
                "Deep",
                Menu::new().item(MenuItem::new("B").on_click(move || b_cb())),
            ),
        ),
    ]);
    let items = seen(bar.key()).expect("built there");
    assert_eq!(
        items.iter().map(|i| &*i.label).collect::<Vec<_>>(),
        ["A", "B"]
    );
    assert!(dispatch_menu_event(&items[1].id));
    assert_eq!((a.get(), b.get()), (0, 1));
    assert!(dispatch_menu_event(&items[0].id));
    assert_eq!((a.get(), b.get()), (1, 1));
}

/// Two interface threads never mint one id: muda reports every click in the
/// process to one handler (#3895).
#[test]
fn native_ids_are_unique_across_threads() {
    let ids = || {
        let menu = (0..50).fold(Menu::new(), |m, i| m.item(MenuItem::new(format!("{i}"))));
        let planned = Planned::tray(menu);
        items(&planned.plan)
            .iter()
            .map(|i| i.id.clone())
            .collect::<Vec<_>>()
    };
    let other = std::thread::spawn(ids).join().unwrap();
    let mine = ids();
    let all: HashSet<&String> = mine.iter().chain(&other).collect();
    assert_eq!(all.len(), 100);
}

/// A write of a checkbox's signal is one command, and building the menu sends
/// no mark: the plan carries it.
#[test]
fn a_mark_moved_by_a_signal_is_one_command() {
    let host = TestHost::start();
    let on = Signal::new(false);
    let release = hold_event_thread();
    let (menu, _registration) = build_native_menu(Menu::new().item(MenuItem::checkbox("Mute", on)));
    assert_eq!(host.queue.len(), 1, "the build, and no mark");
    on.set(true);
    assert_eq!(host.queue.len(), 2, "one command for one write");
    drop(release);
    assert_eq!(marks(&menu), [true]);
}

/// Checkbox and radio items follow their signals over there, and a mark muda
/// flipped itself (it does, on a click) goes back to what the signal says.
#[test]
fn a_native_check_item_follows_its_signal() {
    let _host = TestHost::start();
    follows_its_signal();
}

/// The same with one thread, as the program runs today.
#[test]
fn a_native_check_item_follows_its_signal_in_place() {
    follows_its_signal();
}

fn follows_its_signal() {
    let on = Signal::new(true);
    let model = Signal::new(1u8);
    let menu = Menu::new()
        .item(MenuItem::checkbox("Mute", on))
        .item(MenuItem::radio("One", model, 1))
        .item(MenuItem::radio("Two", model, 2));
    let (menu, registration) = build_native_menu(menu);
    assert_eq!(marks(&menu), [true, true, false], "the signals' state");

    on.set(false);
    model.set(2);
    assert_eq!(
        marks(&menu),
        [false, false, true],
        "an app write moves them"
    );

    // muda unchecks a selected check item when it is clicked; the dispatch
    // that follows writes the same value back, which re-asserts the mark.
    let key = menu.key();
    let id = ask_event_thread(move |_| {
        let items = host::menu(key).unwrap().items();
        let muda::MenuItemKind::Check(two) = &items[2] else {
            panic!("every toggle item is a check item")
        };
        two.set_checked(false);
        two.id().0.clone()
    })
    .unwrap();
    assert_eq!(marks(&menu), [false, false, false], "control");
    assert!(dispatch_menu_event(&id));
    assert_eq!(model.get(), 2);
    assert_eq!(marks(&menu), [false, false, true], "it stays marked");

    drop(registration);
    on.set(true);
    assert_eq!(
        marks(&menu),
        [false, false, true],
        "a released menu is no longer synced"
    );
}

/// A bar replaced: the event thread lets go of the old one, and a click on
/// one of its items that was already on its way finds nothing.
#[test]
fn a_click_on_an_item_just_removed_does_nothing() {
    let _host = TestHost::start();
    let (old, old_cb) = probe();
    let (new, new_cb) = probe();
    let item = |cb: Rc<dyn Fn()>| Menu::new().item(MenuItem::new("Go").on_click(move || cb()));
    let first = build_native_menu_bar(vec![("File", item(old_cb))]);
    let first_key = first.key();
    let clicked = seen(first_key).unwrap()[0].id.clone();

    let second = build_native_menu_bar(vec![("File", item(new_cb))]);
    drop(first);
    assert_eq!(seen(first_key), None, "let go of over there");
    assert!(!dispatch_menu_event(&clicked), "the late click");
    assert_eq!((old.get(), new.get()), (0, 0));

    let live = seen(second.key()).unwrap()[0].id.clone();
    assert_ne!(live, clicked);
    assert!(dispatch_menu_event(&live));
    assert_eq!((old.get(), new.get()), (0, 1));
}

/// Issue #1032 (review of #1663, F2): the plan registers the item's own frame,
/// not the builder's. Made in root 9 / document 7, built in root 3 / document
/// 5, clicked from root 4 / document 2.
#[test]
fn a_native_item_runs_under_the_document_and_root_it_was_made_in() {
    use rinch_core::{
        current_context_root, current_dispatching_doc, push_context_root, push_dispatching_doc,
    };
    type Runs = Rc<RefCell<Vec<(u64, Option<u64>)>>>;
    let runs: Runs = Rc::default();
    let r = runs.clone();
    let menu = {
        let _root = push_context_root(9);
        let _doc = push_dispatching_doc(7);
        Menu::new().item(MenuItem::new("Item").on_click(move || {
            r.borrow_mut()
                .push((current_context_root(), current_dispatching_doc()))
        }))
    };
    let (menu, _registration) = {
        let _root = push_context_root(3);
        let _doc = push_dispatching_doc(5);
        build_native_menu(menu)
    };
    let items = seen(menu.key()).unwrap();
    assert_eq!(items.len(), 1, "control: one plain item");
    {
        let _root = push_context_root(4);
        let _doc = push_dispatching_doc(2);
        assert!(dispatch_menu_event(&items[0].id));
    }
    assert_eq!(*runs.borrow(), [(9, Some(7))]);
}

/// A menu the app made with muda itself (the public
/// `run_rinch_with_window_props_and_menu`) is held like one of rinch's.
#[test]
fn an_apps_own_muda_menu_is_held_by_key() {
    let menu = muda::Menu::new();
    menu.append(&muda::MenuItem::with_id("mine", "Mine", true, None))
        .unwrap();
    let held = NativeMenuBar::adopt(menu);
    let key = held.key();
    assert_eq!(seen(key).unwrap()[0].id, "mine");
    drop(held);
    assert_eq!(seen(key), None);
}
