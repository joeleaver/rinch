//! `fetch_async` (issue #1767): sequential requests awaited in one task, which
//! resumes on the main thread after each. The test plays the runtime as
//! `native_roundtrip` does (`support::main_thread`: this thread the main
//! thread, a queueing dispatcher pumped by hand, in its turn).

use std::cell::RefCell;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rinch_core::spawn_local;
use rinch_http::{Request, fetch_async};

use crate::support::main_thread::{Job, init, queue};

/// Serve `bodies` in order, one connection each (`Connection: close`).
fn serve(bodies: &'static [&'static str]) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for body in bodies {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    format!("http://{addr}/")
}

#[test]
fn awaited_requests_resume_the_task_on_the_main_thread() {
    let _main = init();
    let main = std::thread::current().id();

    let url = serve(&["first", "second"]);
    let log: Rc<RefCell<Vec<String>>> = Rc::default();
    let l = log.clone();
    let handle = spawn_local(async move {
        let first = fetch_async(Request::get(url.clone())).await.unwrap();
        assert_eq!(std::thread::current().id(), main);
        l.borrow_mut().push(first.text());
        let second = fetch_async(Request::get(url)).await.unwrap();
        assert_eq!(std::thread::current().id(), main);
        l.borrow_mut().push(second.text());
    });

    let deadline = Instant::now() + Duration::from_secs(10);
    while !handle.is_finished() {
        assert!(
            Instant::now() < deadline,
            "task did not finish: {:?}",
            log.borrow()
        );
        let jobs: Vec<Job> = queue().lock().unwrap().drain(..).collect();
        for job in jobs {
            job();
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(*log.borrow(), ["first", "second"]);
}
