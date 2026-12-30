//! `fetch` and `fetch_async` on a native `rinch::worker`'s thread (#3908): the
//! worker's loop resumes them there, and nothing goes to the interface thread.

use std::sync::mpsc::channel;
use std::time::Duration;

use rinch_core::spawn_local;
use rinch_core::worker_loop::WorkerLoop;
use rinch_http::{Request, fetch, fetch_async};

use crate::support::main_thread::init;
use crate::support::server::{Server, answer};

#[test]
fn a_workers_requests_are_answered_on_the_worker() {
    init();
    let server = Server::answering(|head| {
        let path = head.split_whitespace().nth(1).unwrap_or_default();
        answer("200 OK", path.as_bytes())
    });
    let (called, awaited) = (server.url("/called"), server.url("/awaited"));
    let (tx, rx) = channel();
    let work = WorkerLoop::new();
    let running = work.clone();
    let worker = std::thread::spawn(move || {
        let on_message = |_| {
            let here = std::thread::current().id();
            let t = tx.clone();
            fetch(Request::get(called.clone()), move |r| {
                t.send((r.unwrap().text(), std::thread::current().id() == here))
                    .unwrap();
            });
            let (t, url) = (tx.clone(), awaited.clone());
            spawn_local(async move {
                let r = fetch_async(Request::get(url)).await.unwrap();
                t.send((r.text(), std::thread::current().id() == here))
                    .unwrap();
            });
        };
        running.run(on_message, |what, _| panic!("the {what} panicked"));
    });
    work.send(Vec::new());
    // This thread, the one that made the worker, drains nothing meanwhile.
    let mut got: Vec<_> = (0..2)
        .map(|_| rx.recv_timeout(Duration::from_secs(20)).expect("answered"))
        .collect();
    got.sort();
    assert_eq!(got, [("/awaited".into(), true), ("/called".into(), true)]);
    work.close();
    worker.join().unwrap();
}
