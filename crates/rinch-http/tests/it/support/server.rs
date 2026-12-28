//! A server on this machine that knows who connected to it. The unit tests in
//! `src/native/tests.rs` use this file as well.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Seen {
    peers: Mutex<Vec<SocketAddr>>,
    more: Condvar,
}

pub struct Server {
    pub address: SocketAddr,
    seen: Arc<Seen>,
    /// Connections [`Server::connections`] made itself.
    probes: Mutex<Vec<SocketAddr>>,
}

impl Server {
    /// Answer each request with what `answer` makes of its head, keeping the
    /// connection for the next one.
    pub fn answering(answer: impl Fn(&str) -> Vec<u8> + Send + Sync + 'static) -> Self {
        Self::serving(move |head, stream| {
            let _ = stream.write_all(&answer(head));
        })
    }

    /// Call `serve` with the head of each request and its connection. Its
    /// writes may fail: the client is free to go.
    pub fn serving(serve: impl Fn(&str, &mut TcpStream) + Send + Sync + 'static) -> Self {
        Self::raw(move |mut stream| {
            while let Some(head) = read_head(&mut stream) {
                serve(&head, &mut stream);
            }
        })
    }

    /// Call `serve` with each connection.
    pub fn raw(serve: impl Fn(TcpStream) + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let seen = Arc::new(Seen::default());
        let (s, serve) = (seen.clone(), Arc::new(serve));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let stream = stream.unwrap();
                if let Ok(peer) = stream.peer_addr() {
                    s.peers.lock().unwrap().push(peer);
                    s.more.notify_all();
                }
                let serve = serve.clone();
                std::thread::spawn(move || serve(stream));
            }
        });
        Self {
            address,
            seen,
            probes: Mutex::default(),
        }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.address)
    }

    /// How many connections were made to it. Connections are accepted in the
    /// order they were made, so once one made here is seen, any before it is.
    pub fn connections(&self) -> usize {
        let probe = TcpStream::connect(self.address).unwrap();
        let me = probe.local_addr().unwrap();
        self.probes.lock().unwrap().push(me);
        let peers = self.seen.peers.lock().unwrap();
        let (peers, waited) = self
            .seen
            .more
            .wait_timeout_while(peers, Duration::from_secs(20), |p| !p.contains(&me))
            .unwrap();
        assert!(!waited.timed_out(), "the server is gone");
        peers.len() - self.probes.lock().unwrap().len()
    }
}

/// The head of the next request, once its body has been read too. `None` once
/// the client has gone.
pub fn read_head(stream: &mut impl Read) -> Option<String> {
    let head = read_head_only(stream)?;
    let length = head
        .lines()
        .find_map(|l| {
            l.to_ascii_lowercase()
                .strip_prefix("content-length: ")?
                .parse()
                .ok()
        })
        .unwrap_or(0);
    stream.read_exact(&mut vec![0; length]).ok()?;
    Some(head)
}

/// [`read_head`] with the body still to be read.
pub fn read_head_only(stream: &mut impl Read) -> Option<String> {
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).ok()? == 0 {
            return None;
        }
        head.push(byte[0]);
    }
    Some(String::from_utf8_lossy(&head).into_owned())
}

/// An answer with `head`, a status line and headers, and `body`.
pub fn answer(head: &str, body: &[u8]) -> Vec<u8> {
    let mut all = format!("HTTP/1.1 {head}\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
    all.extend_from_slice(body);
    all
}

pub fn redirect_to(url: &str) -> Vec<u8> {
    answer(&format!("302 Found\r\nLocation: {url}"), b"")
}
