//! The activation token of a tray click reaches the app's callback (#3115).

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::*;
use crate::tray::token::{TOKEN_WAIT, set_event_loop_on_wayland, token_wait, wait_for_token};

/// Which callback ran, and the token it saw.
type Seen = Rc<RefCell<Vec<(&'static str, Option<String>)>>>;

/// A token that comes while the click waits is the click's; with none, the
/// wait ends at its limit; with no wait, it is read once.
#[test]
fn a_click_waits_for_a_late_token_up_to_its_limit_3115() {
    let start = Instant::now();
    let arrives = Duration::from_millis(5);
    let late = || (start.elapsed() >= arrives).then(|| "late".to_string());
    assert_eq!(
        wait_for_token(late, Duration::from_secs(5)).as_deref(),
        Some("late")
    );
    assert!(start.elapsed() < Duration::from_secs(1), "not to the limit");

    let start = Instant::now();
    assert_eq!(wait_for_token(|| None, Duration::from_millis(20)), None);
    assert!(start.elapsed() >= Duration::from_millis(20));

    let asked = std::cell::Cell::new(0);
    let never = || {
        asked.set(asked.get() + 1);
        None
    };
    assert_eq!(wait_for_token(never, Duration::ZERO), None);
    assert_eq!(asked.get(), 1);
}

/// A click waits for a token where one can raise the app's windows: by the
/// backend the shell's event loop runs on, not by the session's variables
/// (#3626). An app forced onto X11 in a Wayland session does not wait; an
/// event loop on Wayland does, whatever the environment says. Only with no
/// rinch event loop (an embedding app's own) is the session's the guess.
#[test]
fn a_click_waits_for_a_token_only_on_a_wayland_event_loop_3626() {
    assert_eq!(
        token_wait(Some(false), true),
        Duration::ZERO,
        "X11 in Wayland"
    );
    assert_eq!(token_wait(Some(true), false), TOKEN_WAIT);
    assert_eq!(token_wait(Some(true), true), TOKEN_WAIT);
    assert_eq!(token_wait(Some(false), false), Duration::ZERO);
    assert_eq!(token_wait(None, true), TOKEN_WAIT, "no loop: the session's");
    assert_eq!(token_wait(None, false), Duration::ZERO);
}

/// A StatusNotifierHost on Wayland hands the click's token to the item with
/// `ProvideXdgActivationToken`: before the click, as the specification says,
/// or just after it, as KDE does. Either way the app's `on_activate`, and a
/// menu item's callback, run with it as `input_activation_token()`, and a
/// click with no token runs with none. The host is the child itself, calling
/// the item over a private bus. The child records its event loop as on
/// Wayland, with no Wayland display named in its environment, so the click
/// waits for a late token because of the recorded backend alone (#3626).
#[test]
fn a_hosts_activation_token_reaches_the_click_callbacks_3115() {
    let bus = bus::PrivateBus::start("tokens");
    let out = bus::run_child_with(
        "token::token_child",
        "tokens",
        "",
        &bus,
        &[("WAYLAND_DISPLAY", None), ("WAYLAND_SOCKET", None)],
    );
    assert!(out.contains("CHILD-TOKENS-OK"), "{out}");
}

/// Runs only as the child of the test above (`RINCH_2474_CHILD` set).
#[test]
fn token_child() {
    if std::env::var("RINCH_2474_CHILD").as_deref() != Ok("tokens") {
        return;
    }
    set_event_loop_on_wayland(true);
    let seen: Seen = Rc::default();
    let (a, m) = (seen.clone(), seen.clone());
    let token = crate::input_token::input_activation_token;

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let _entered = rt.enter();
    let conn = rt.block_on(zbus::Connection::session()).unwrap();
    let (registered, heard) = std::sync::mpsc::channel();
    rt.block_on(conn.object_server().at(
        "/StatusNotifierWatcher",
        no_host::LateWatcher { registered },
    ))
    .unwrap();
    rt.block_on(conn.request_name("org.kde.StatusNotifierWatcher"))
        .unwrap();

    let tray =
        TrayIconBuilder::new()
            .on_activate(move || a.borrow_mut().push(("activate", token())))
            .with_menu(Menu::new().item(
                MenuItem::new("Open").on_click(move || m.borrow_mut().push(("item", token()))),
            ))
            .build()
            .expect("the tray builds");
    let (service, _) = heard
        .recv_timeout(Duration::from_secs(10))
        .expect("the item registered");

    // A call from the host, made on the runtime and not waited for.
    let send = |path: &'static str, iface: &'static str, member: &'static str, body: Body| {
        let (conn, service) = (conn.clone(), service.clone());
        rt.spawn(async move {
            let reply = match body {
                Body::Click => {
                    conn.call_method(
                        Some(service.as_str()),
                        path,
                        Some(iface),
                        member,
                        &(0i32, 0i32),
                    )
                    .await
                }
                Body::Token(t) => {
                    conn.call_method(Some(service.as_str()), path, Some(iface), member, &(t,))
                        .await
                }
                Body::MenuClick(id) => {
                    let data = zbus::zvariant::Value::from(0i32);
                    conn.call_method(
                        Some(service.as_str()),
                        path,
                        Some(iface),
                        member,
                        &(id, "clicked", data, 0u32),
                    )
                    .await
                }
            };
            reply.unwrap_or_else(|e| panic!("{member}: {e}"));
        })
    };
    const SNI: (&str, &str) = ("/StatusNotifierItem", "org.kde.StatusNotifierItem");
    let click = || send(SNI.0, SNI.1, "Activate", Body::Click);
    let give = |t: &str| {
        send(
            SNI.0,
            SNI.1,
            "ProvideXdgActivationToken",
            Body::Token(t.into()),
        )
    };
    // The first item of the menu: dbusmenu id 1 (the root is 0).
    let menu_click = || {
        send(
            "/MenuBar",
            "com.canonical.dbusmenu",
            "Event",
            Body::MenuClick(1),
        )
    };
    let ran = |n: usize| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while seen.borrow().len() < n {
            assert!(
                Instant::now() < deadline,
                "callback {n} never ran: {:?}",
                seen.borrow()
            );
            rinch_core::drain_main_callbacks();
            std::thread::sleep(Duration::from_millis(2));
        }
    };

    // The token before the click (the specification's order).
    rt.block_on(give("before")).unwrap();
    rt.block_on(click()).unwrap();
    ran(1);
    assert_eq!(seen.borrow()[0], ("activate", Some("before".into())));

    // The click first and the token 5 ms after it (KDE's order), while the
    // click waits for it. ksni gives a token to a click only within 20 ms of
    // its start, so a host stalled past that is retried with a fresh token,
    // once a stale one has aged out of ksni's queue (100 ms); with no wait,
    // or a runtime whose one thread the waiting click holds, every attempt
    // runs with no token.
    let late = |who: &'static str, start: &dyn Fn() -> tokio::task::JoinHandle<()>| {
        for attempt in 0..3 {
            let token = format!("{who}-late-{attempt}");
            let n = seen.borrow().len() + 1;
            let clicked = start();
            std::thread::sleep(Duration::from_millis(5));
            rt.block_on(give(&token)).unwrap();
            rt.block_on(clicked).unwrap();
            ran(n);
            if seen.borrow()[n - 1] == (who, Some(token)) {
                std::thread::sleep(Duration::from_millis(150));
                return;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        panic!(
            "no late token reached the {who} callback: {:?}",
            seen.borrow()
        );
    };
    late("activate", &click);
    late("item", &menu_click);

    // No token at all: the click runs once the wait is over, with none.
    let n = seen.borrow().len() + 1;
    rt.block_on(click()).unwrap();
    ran(n);
    assert_eq!(seen.borrow()[n - 1], ("activate", None));
    eprintln!("CHILD-TOKENS-OK");
    drop(tray);
}

/// What a host's call carries.
enum Body {
    Click,
    Token(String),
    MenuClick(i32),
}
