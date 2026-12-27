//! A stand-in tray on an event thread of its own, as on Windows and macOS.

use super::*;
use crate::menu::{MenuItem, dispatch_menu_event};
use crate::shell::event_host::test_host::TestHost;
use crate::tray::reentry;
use rinch_core::Signal;
use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// What was done to the event thread's tray, in order.
#[derive(Clone, Debug, PartialEq)]
enum Did {
    Build {
        tooltip: Option<String>,
        icon: Option<u32>,
        activate: Option<String>,
    },
    Icon(u32),
    Tooltip(String),
    Menu(bool),
}

type Tell = Box<dyn Fn(bool) + Send>;

thread_local! {
    static DID: RefCell<Vec<Did>> = const { RefCell::new(Vec::new()) };
    /// The menu the stand-in shows.
    static SHOWN: RefCell<Option<muda::Menu>> = const { RefCell::new(None) };
    /// App code a swap of the menu lets in, once (one thread only).
    static LET_IN: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

fn did(what: Did) {
    DID.with_borrow_mut(|d| d.push(what));
}

/// Tells its plan that the icon is there no more as it goes.
struct FakeTray(Tell);

impl NativeTray for FakeTray {
    fn set_icon(&self, icon: &TrayIconImage) -> TrayResult<()> {
        did(Did::Icon(icon.width()));
        Ok(())
    }
    fn set_tooltip(&self, tooltip: String) -> TrayResult<()> {
        if tooltip == "refused" {
            return Err(TrayError::MenuError(tooltip));
        }
        did(Did::Tooltip(tooltip));
        Ok(())
    }
    fn set_menu(&self, menu: Option<muda::Menu>) {
        let _ = reentry::call("set_menu", move || {
            if let Some(app) = LET_IN.take() {
                app();
            }
            did(Did::Menu(menu.is_some()));
            SHOWN.set(menu);
            Ok::<_, std::convert::Infallible>(())
        });
    }
}

impl Drop for FakeTray {
    fn drop(&mut self) {
        // Long enough that a caller which did not wait is seen not to have.
        std::thread::sleep(std::time::Duration::from_millis(50));
        (self.0)(false);
    }
}

fn create(plan: TrayPlan, menu: Option<muda::Menu>) -> TrayResult<Rc<dyn NativeTray>> {
    if plan.tooltip.as_deref() == Some("refused") {
        return Err(TrayError::CreateFailed("refused".into()));
    }
    did(Did::Build {
        tooltip: plan.tooltip,
        icon: plan.icon.map(|i| i.width()),
        activate: plan.activate_id,
    });
    SHOWN.set(menu);
    Ok(Rc::new(FakeTray(plan.tell)))
}

fn icon(width: u32) -> TrayIconImage {
    TrayIconImage::from_rgba(vec![0; width as usize * 4], width, 1).unwrap()
}

fn plan(tooltip: &str) -> TrayPlan {
    TrayPlan {
        tooltip: Some(tooltip.into()),
        icon: Some(icon(3)),
        activate_id: Some("activate".into()),
        tell: Box::new(|_| {}),
    }
}

/// What the event thread's tray was told since the last look.
fn told() -> Vec<Did> {
    ask_event_thread(|_| DID.take()).expect("the event thread runs")
}

/// The ids and marks of the items on show.
fn shown() -> Vec<(String, Option<bool>)> {
    ask_event_thread(|_| {
        let Some(menu) = SHOWN.with_borrow(Clone::clone) else {
            return Vec::new();
        };
        menu.items()
            .into_iter()
            .filter_map(|item| match item {
                muda::MenuItemKind::MenuItem(m) => Some((m.id().0.clone(), None)),
                muda::MenuItemKind::Check(c) => Some((c.id().0.clone(), Some(c.is_checked()))),
                _ => None,
            })
            .collect()
    })
    .expect("the event thread runs")
}

/// A counter, and a menu whose one item adds to it.
fn counting() -> (Rc<Cell<u32>>, Menu) {
    let runs = Rc::new(Cell::new(0));
    let r = runs.clone();
    let menu = Menu::new().item(MenuItem::new("Go").on_click(move || r.set(r.get() + 1)));
    (runs, menu)
}

fn tray_with(menu: Menu) -> HostedTray {
    HostedTray::build(plan("tip"), Some(menu), create).expect("the stand-in builds")
}

/// Every call reaches the event thread's tray, in order, and its errors come
/// back. On this thread there is no tray at all.
#[test]
fn a_tray_is_built_and_changed_on_the_event_thread() {
    let _host = TestHost::start();
    let tray = tray_with(counting().1);
    tray.set_icon(&icon(2)).unwrap();
    tray.set_tooltip("new".into()).unwrap();
    assert!(matches!(
        tray.set_tooltip("refused".into()),
        Err(TrayError::MenuError(_))
    ));
    tray.set_menu(None);
    assert_eq!(
        told(),
        [
            Did::Build {
                tooltip: Some("tip".into()),
                icon: Some(3),
                activate: Some("activate".into())
            },
            Did::Icon(2),
            Did::Tooltip("new".into()),
            Did::Menu(false),
        ]
    );
    assert!(DID.with_borrow(Vec::is_empty), "nothing ran here");
}

/// A tray that cannot be made is an error, and its menu goes with it.
#[test]
fn a_failed_build_leaves_nothing_registered() {
    let _host = TestHost::start();
    let held = Rc::new(());
    let h = held.clone();
    let menu = Menu::new().item(MenuItem::new("Go").on_click(move || {
        let _ = &h;
    }));
    let failed = HostedTray::build(plan("refused"), Some(menu), create);
    assert!(matches!(failed, Err(TrayError::CreateFailed(_))));
    assert_eq!(Rc::strong_count(&held), 1, "the callbacks are released");
}

/// A menu replaced while it is open: the click that ends it arrives after the
/// swap, and does nothing. The new menu's items work.
#[test]
fn a_menu_replaced_while_open_leaves_its_items_dead() {
    let _host = TestHost::start();
    let (old, menu) = counting();
    let tray = tray_with(menu);
    // Open: the person sees these items until they pick one.
    let open = shown();
    let (new, menu) = counting();
    tray.set_menu(Some(menu));
    assert!(!dispatch_menu_event(&open[0].0));
    assert_eq!((old.get(), new.get()), (0, 0));
    assert!(dispatch_menu_event(&shown()[0].0));
    assert_eq!((old.get(), new.get()), (0, 1));
}

/// "Start" replacing itself with "Stop", from its own callback.
#[test]
fn a_callback_can_replace_its_own_menu() {
    let _host = TestHost::start();
    replaces_its_own_menu();
}

#[test]
fn a_callback_can_replace_its_own_menu_in_place() {
    replaces_its_own_menu();
}

fn replaces_its_own_menu() {
    let slot: Rc<RefCell<Option<HostedTray>>> = Rc::default();
    let (stopped, stop) = counting();
    let s = slot.clone();
    let start = Menu::new().item(MenuItem::new("Start").on_click(move || {
        let tray = s.borrow();
        tray.as_ref().expect("built").set_menu(Some(stop.clone()));
    }));
    *slot.borrow_mut() = Some(tray_with(start));
    let start = shown()[0].0.clone();
    assert!(dispatch_menu_event(&start));
    let stop = shown()[0].0.clone();
    assert_ne!(start, stop, "the new menu is on show");
    assert!(!dispatch_menu_event(&start), "the old item is dead");
    assert!(dispatch_menu_event(&stop));
    assert_eq!(stopped.get(), 1);
    slot.take();
}

/// A checkbox and a radio group in the tray follow their signals, before and
/// after the menu is replaced.
#[test]
fn marks_follow_their_signals_through_a_replacement() {
    let _host = TestHost::start();
    let on = Signal::new(false);
    let model = Signal::new(1u8);
    let menu = || {
        Menu::new()
            .item(MenuItem::checkbox("Mute", on))
            .item(MenuItem::radio("One", model, 1))
            .item(MenuItem::radio("Two", model, 2))
    };
    let marks = || shown().into_iter().map(|(_, m)| m).collect::<Vec<_>>();
    let tray = tray_with(menu());
    on.set(true);
    assert_eq!(marks(), [Some(true), Some(true), Some(false)]);
    tray.set_menu(Some(menu()));
    model.set(2);
    assert_eq!(marks(), [Some(true), Some(false), Some(true)]);
}

/// Dropping the tray takes the icon away before its callbacks go: the drop
/// waits for the event thread.
#[test]
fn a_dropped_trays_icon_goes_before_its_callbacks() {
    /// Notes, as the callback goes, whether the icon has gone.
    struct AsksWhenDropped(Arc<AtomicBool>, Rc<Cell<Option<bool>>>);
    impl Drop for AsksWhenDropped {
        fn drop(&mut self) {
            self.1.set(Some(self.0.load(Ordering::SeqCst)));
        }
    }
    let _host = TestHost::start();
    let icon_gone = Arc::new(AtomicBool::new(false));
    let seen = Rc::new(Cell::new(None));
    let asks = AsksWhenDropped(icon_gone.clone(), seen.clone());
    let menu = Menu::new().item(MenuItem::new("Go").on_click(move || {
        let _ = &asks;
    }));
    let mut plan = plan("tip");
    plan.tell = Box::new(move |there| icon_gone.store(!there, Ordering::SeqCst));
    let tray = HostedTray::build(plan, Some(menu), create).unwrap();
    let item = shown()[0].0.clone();
    assert_eq!(seen.get(), None, "control: the menu keeps its callback");
    drop(tray);
    assert_eq!(seen.get(), Some(true));
    assert!(!dispatch_menu_event(&item));
}

/// With the event loop over, nothing a tray is asked hangs or fails, and a
/// new one is an error.
#[test]
fn a_tray_outlives_the_event_loop_quietly() {
    let mut host = TestHost::start();
    let tray = tray_with(counting().1);
    host.end();
    tray.set_tooltip("late".into()).unwrap();
    tray.set_menu(None);
    drop(tray);
    assert!(HostedTray::build(plan("tip"), None, create).is_err());
}

/// App code a swap lets in that sets the menu again wins, and its items work:
/// what is kept is the menu on show.
#[test]
fn a_menu_set_during_a_swap_is_the_one_that_works() {
    let tray = Rc::new(tray_with(counting().1));
    let (outer, outer_menu) = counting();
    let (inner, inner_menu) = counting();
    let t = tray.clone();
    LET_IN.set(Some(Box::new(move || t.set_menu(Some(inner_menu)))));
    tray.set_menu(Some(outer_menu));
    assert!(dispatch_menu_event(&shown()[0].0));
    assert_eq!((outer.get(), inner.get()), (0, 1));
}

/// App code a swap lets in that drops the tray: the icon goes. The table is
/// free while the swap runs.
#[test]
fn a_tray_dropped_during_a_swap_goes() {
    let icon_gone = Arc::new(AtomicBool::new(false));
    let gone = icon_gone.clone();
    let mut plan = plan("tip");
    plan.tell = Box::new(move |there| gone.store(!there, Ordering::SeqCst));
    let tray = HostedTray::build(plan, None, create).unwrap();
    let (runs, menu) = counting();
    let other = tray_with(menu);
    LET_IN.set(Some(Box::new(move || drop(tray))));
    other.set_menu(Some(counting().1));
    assert!(icon_gone.load(Ordering::SeqCst));
    assert_eq!(runs.get(), 0);
}

/// `std::process::exit` from a Quit item runs the thread-local destructors on
/// Windows: the table must not take the icons, or the menus, down with it.
#[test]
fn a_threads_end_makes_no_call_into_the_system() {
    let icon_gone = Arc::new(AtomicBool::new(false));
    let gone = icon_gone.clone();
    std::thread::spawn(move || {
        let mut plan = plan("tip");
        plan.tell = Box::new(move |there| gone.store(!there, Ordering::SeqCst));
        // `exit` drops nothing the app holds.
        std::mem::forget(HostedTray::build(plan, None, create).unwrap());
    })
    .join()
    .unwrap();
    assert!(!icon_gone.load(Ordering::SeqCst));
}
