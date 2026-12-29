//! Signals do not end a connection (#3884).
//!
//! Stopping a process and letting it go on interrupts a socket read that has a
//! time limit, with no handler for any signal: Ctrl+Z and `fg`, a debugger, a
//! frozen container. The connection is therefore one of a child process, which
//! this one stops again and again while it waits for a message.

use std::cell::{Cell, RefCell};
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::thread::sleep;
use std::time::Duration;

use rinch_ws::connect;
use tungstenite::Message;

use crate::common::{self, pump_until};

const URL: &str = "RINCH_WS_TEST_INTERRUPTED_URL";

#[test]
fn a_connection_in_the_child() {
    let Ok(url) = std::env::var(URL) else {
        return;
    };
    let _main = common::init();
    let ws = connect(url).unwrap();
    let said = Rc::new(RefCell::new(Vec::new()));
    let over = Rc::new(Cell::new(false));
    let (s, o) = (said.clone(), over.clone());
    ws.on_message(move |m| {
        s.borrow_mut().push(format!("{m:?}"));
        o.set(true);
    });
    let s = said.clone();
    ws.on_error(move |e| s.borrow_mut().push(format!("{e:?}")));
    let (s, o) = (said.clone(), over.clone());
    ws.on_close(move |c| {
        s.borrow_mut().push(format!("{c:?}"));
        o.set(true);
    });
    pump_until(|| over.get(), Duration::from_secs(30));
    println!("the child heard {:?}", said.borrow());
}

#[test]
fn a_process_that_is_stopped_and_goes_on_keeps_its_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "interrupted_3884::a_connection_in_the_child",
            "--exact",
            "--nocapture",
        ])
        .env(URL, format!("ws://{}/", listener.local_addr().unwrap()))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut socket = tungstenite::accept(listener.accept().unwrap().0).unwrap();
    // More often than the waits of 50 ms are long, so one is always met.
    for _ in 0..20 {
        for signal in ["-STOP", "-CONT"] {
            let sent = Command::new("kill")
                .args([signal, &child.id().to_string()])
                .status()
                .unwrap();
            assert!(sent.success());
            sleep(Duration::from_millis(15));
        }
    }
    let _ = socket.send(Message::Text("still here".into()));
    let heard: Vec<String> = BufReader::new(child.stdout.take().unwrap())
        .lines()
        .map(Result::unwrap)
        .filter(|l| l.contains("the child heard"))
        .collect();
    assert!(child.wait().unwrap().success());
    assert_eq!(heard.len(), 1);
    assert!(
        heard[0].ends_with(r#"the child heard ["Text(\"still here\")"]"#),
        "{heard:?}"
    );
}
