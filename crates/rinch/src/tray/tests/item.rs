use super::*;

/// Issue #1529: the item's id is the app's own, not the constant
/// `"rinch-app"` every rinch app used to share. A test binary is never
/// named `rinch-app`, so this fails on the constant.
#[test]
fn the_tray_item_id_is_the_apps_own() {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()))
        .expect("the test binary has a path");
    assert_ne!(exe, "rinch-app");

    let default = TrayIconBuilder::new();
    let tray = RinchKsniTray {
        id: default.item_id(),
        title: String::new(),
        tooltip: String::new(),
        icon_pixmap: Vec::new(),
        menu_entries: Vec::new(),
        activate_id: None,
        reach: None,
    };
    assert_eq!(ksni::Tray::id(&tray), exe, "derived from the executable");

    let named = TrayIconBuilder::new().with_id("com.example.notes");
    let tray = RinchKsniTray {
        id: named.item_id(),
        ..tray
    };
    assert_eq!(
        ksni::Tray::id(&tray),
        "com.example.notes",
        "with_id wins, verbatim"
    );
}

/// Issue #1536: the item's `Title` is a stable name. Plasma sorts tray
/// items by it, so a title that followed the tooltip moved the icon on
/// every `set_tooltip`.
#[test]
fn the_title_is_stable_across_set_tooltip() {
    let mut tray = RinchKsniTray {
        id: "com.example.notes".into(),
        title: "com.example.notes".into(),
        tooltip: "Idle".into(),
        icon_pixmap: Vec::new(),
        menu_entries: Vec::new(),
        activate_id: None,
        reach: None,
    };
    let before = ksni::Tray::title(&tray);
    let pending = KsniPending {
        tooltip: Some("Listening…".into()),
        ..Default::default()
    };
    pending.apply(&mut tray);
    assert_eq!(ksni::Tray::tool_tip(&tray).title, "Listening…");
    assert_eq!(ksni::Tray::title(&tray), before, "title unchanged");
    assert_eq!(before, "com.example.notes", "defaults to the tray id");

    let b = TrayIconBuilder::new().with_id("com.example.notes");
    assert_eq!(b.item_title(), "com.example.notes", "the id by default");
    let b = b.with_title("Notes").with_tooltip("Idle");
    assert_eq!(b.item_title(), "Notes", "with_title wins");
}

/// Issue #1529: a declared `WindowProps::app_id` is the id when the
/// builder names none, and `with_id` beats it.
#[test]
fn a_declared_app_id_is_the_tray_id_unless_with_id_names_one() {
    assert_eq!(tray_item_id_from(None, Some("d")), "d");
    assert_eq!(tray_item_id_from(Some("e"), Some("d")), "e");
}

/// Issue #1520: a primary click on the icon runs `on_activate`'s callback
/// on the main thread, through the registry (so the #183 lifetime rule
/// holds), and not `show_current_window`.
#[test]
fn activate_runs_the_on_activate_callback() {
    use std::cell::Cell;
    let ran = Rc::new(Cell::new(0));
    let r = ran.clone();
    let builder = TrayIconBuilder::new().on_activate(move || r.set(r.get() + 1));
    let (activate_id, registration) = register_activate(builder.activate);
    assert!(activate_id.is_some() && registration.is_some());
    let mut tray = RinchKsniTray {
        id: String::new(),
        title: String::new(),
        tooltip: String::new(),
        icon_pixmap: Vec::new(),
        menu_entries: Vec::new(),
        activate_id,
        reach: None,
    };
    ksni::Tray::activate(&mut tray, 0, 0);
    assert_eq!(
        ran.get(),
        0,
        "it runs on the main thread's next drain, not inline"
    );
    rinch_core::drain_main_callbacks();
    assert_eq!(ran.get(), 1);
    drop(registration);
    ksni::Tray::activate(&mut tray, 0, 0);
    rinch_core::drain_main_callbacks();
    assert_eq!(ran.get(), 1, "a released callback does not run");
}

/// Issue #1032: `on_activate`'s callback, and a tray menu item's, run
/// under the document and in the context root current where they were
/// made, not where the click is dispatched (the main-thread queue, under
/// no document). Fired from inside root 4 / document 2, off the fixed
/// point.
#[test]
fn activate_and_items_run_under_the_document_and_root_they_were_made_in() {
    type Seen = Rc<RefCell<Vec<(u64, Option<u64>)>>>;
    use rinch_core::{
        current_context_root, current_dispatching_doc, push_context_root, push_dispatching_doc,
    };
    use std::cell::RefCell;
    let seen: Seen = Rc::default();
    let record = |s: Seen| {
        move || {
            s.borrow_mut()
                .push((current_context_root(), current_dispatching_doc()))
        }
    };
    let (builder, menu) = {
        let _root = push_context_root(9);
        let _doc = push_dispatching_doc(7);
        (
            TrayIconBuilder::new().on_activate(record(seen.clone())),
            Menu::new().item(MenuItem::new("Item").on_click(record(seen.clone()))),
        )
    };
    let (activate_id, _registration) = register_activate(builder.activate);
    let activate_id = activate_id.expect("registered");
    let mut item_registration = crate::menu::MenuRegistration::default();
    let item_id = menu
        .take_entries()
        .into_iter()
        .find_map(|e| match e {
            crate::menu::MenuEntryKind::Item {
                callback,
                callback_owner,
                callback_frame,
                ..
            } => {
                let cb = callback?;
                item_registration.register_callback(
                    "tray-1032-item",
                    cb,
                    callback_owner,
                    callback_frame,
                );
                Some("tray-1032-item")
            }
            _ => None,
        })
        .expect("an item");
    {
        let _root = push_context_root(4);
        let _doc = push_dispatching_doc(2);
        assert!(crate::menu::dispatch_menu_event(&activate_id));
        assert!(crate::menu::dispatch_menu_event(item_id));
        assert_eq!(
            (current_context_root(), current_dispatching_doc()),
            (4, Some(2))
        );
    }
    assert_eq!(*seen.borrow(), [(9, Some(7)), (9, Some(7))]);
}
