//! Peers, tracks and device events answer on the thread that asked (#3903):
//! an interface thread beside the main one, as a `RinchContext`'s own is, and
//! a `rinch::worker`'s handler.
//!
//! The main thread of each test never pumps while the other works, so an
//! answer that went to it would be missed (and found in its queue).

use crate::common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread::ThreadId;
use std::time::Duration;

use common::{T, drive, init, main_queue_len, pump_until};
use rinch_core::Signal;
use rinch_core::worker_loop::WorkerLoop;
use rinch_rtc::{
    Channel, ChannelOptions, ChannelState, Description, Gathering, Peer, PeerState, Reliability,
    RtcConfig, RtcError, SendError,
};

fn interface_thread<R: Send + 'static>(
    f: impl FnOnce() -> R + Send + 'static,
) -> std::thread::JoinHandle<R> {
    std::thread::spawn(|| {
        rinch_core::mark_host_thread();
        f()
    })
}

/// Every candidate inside the descriptions.
fn peer() -> Peer {
    Peer::new(RtcConfig {
        gathering: Gathering::Complete,
        ..Default::default()
    })
    .unwrap()
}

fn chat(peer: &Peer) -> Channel {
    peer.create_data_channel("chat", ChannelOptions::negotiated(0, Reliability::Reliable))
        .unwrap()
}

async fn negotiate(a: &Peer, b: &Peer) {
    let offer = a.create_offer().await.unwrap();
    b.set_remote_description(offer).await.unwrap();
    let answer = b.create_answer().await.unwrap();
    a.set_remote_description(answer).await.unwrap();
}

/// And `shutdown()` from the main thread ends what the second one has, without
/// a callback.
#[test]
fn a_loopback_pair_on_a_second_interface_thread() {
    let _main = init();
    let (ready, is_ready) = mpsc::channel::<()>();
    let (shut, is_shut) = mpsc::channel::<()>();
    let thread = interface_thread(move || {
        let here = std::thread::current().id();
        let (a, b) = (peer(), peer());
        let (to, from) = (chat(&a), chat(&b));
        // A signal of this thread: writing it on another would panic or be
        // queued away from here.
        let text = Signal::new(String::new());
        let ran_on: Rc<RefCell<Vec<ThreadId>>> = Rc::default();
        let r = ran_on.clone();
        a.on_connection_state(move |_| r.borrow_mut().push(std::thread::current().id()));
        let r = ran_on.clone();
        from.on_message(move |m| {
            r.borrow_mut().push(std::thread::current().id());
            text.set(String::from_utf8(m).unwrap());
        });
        drive(negotiate(&a, &b), T);
        assert!(pump_until(|| to.state() == ChannelState::Open, T));
        to.send("hello").unwrap();
        assert!(pump_until(|| text.get() == "hello", T));
        a.close();
        assert!(pump_until(|| a.state() == PeerState::Closed, T));
        assert!(ran_on.borrow().len() >= 3, "states and a message");
        assert!(ran_on.borrow().iter().all(|id| *id == here));

        // An open pair, and a peer with an offer asked for and not awaited yet.
        let (a, b, waiting) = (peer(), peer(), peer());
        let (to, from) = (chat(&a), chat(&b));
        let _chat = chat(&waiting);
        drive(negotiate(&a, &b), T);
        assert!(pump_until(
            || to.state() == ChannelState::Open && from.state() == ChannelState::Open,
            T
        ));
        let ran = Rc::new(Cell::new(0));
        for p in [&a, &b, &waiting] {
            let n = ran.clone();
            p.on_connection_state(move |_| n.set(n.get() + 1));
        }
        for c in [&to, &from] {
            let n = ran.clone();
            c.on_close(move || n.set(n.get() + 1));
            let n = ran.clone();
            c.on_message(move |_| n.set(n.get() + 1));
        }
        to.send("queued, and never read").unwrap();
        let offer = waiting.create_offer();
        ready.send(()).unwrap();
        is_shut.recv_timeout(T).unwrap();

        // Before this thread has run anything of its queue.
        for p in [&a, &b, &waiting] {
            assert_eq!(p.state(), PeerState::Closed);
        }
        assert_eq!(to.state(), ChannelState::Closed);
        assert_eq!(from.send("x"), Err(SendError::NotOpen));
        assert_eq!(drive(offer, T).unwrap_err(), RtcError::Closed);
        let _ = pump_until(|| false, Duration::from_millis(200));
        assert_eq!(ran.get(), 0, "no callback after shutdown()");
        // One made after it is a new peer.
        let after = peer();
        assert_eq!(after.state(), PeerState::New);
        let _chat = chat(&after);
        drive(after.create_offer(), T).unwrap();
    });
    let was_ready = is_ready.recv_timeout(T);
    if was_ready.is_ok() {
        assert_eq!(main_queue_len(), 0, "nothing went to the main thread");
        rinch_rtc::shutdown();
        shut.send(()).unwrap();
    }
    thread.join().unwrap();
}

#[test]
fn a_thread_that_ends_closes_its_peers_and_runs_nothing() {
    let _main = init();
    let far = peer();
    let far_chat = chat(&far);
    let closed = Rc::new(Cell::new(0));
    let c = closed.clone();
    far_chat.on_close(move || c.set(c.get() + 1));

    let ran = Arc::new(AtomicUsize::new(0));
    let r = ran.clone();
    let (offer_tx, offer) = mpsc::channel::<Description>();
    let (answer, answer_rx) = mpsc::channel::<Description>();
    let (channel_tx, channel) = mpsc::channel::<Channel>();
    let (end, end_rx) = mpsc::channel::<()>();
    let thread = std::thread::spawn(move || {
        rinch_core::mark_host_thread();
        let near = peer();
        let near_chat = chat(&near);
        let n = r.clone();
        near_chat.on_close(move || {
            n.fetch_add(1, Ordering::SeqCst);
        });
        let n = r.clone();
        near_chat.on_message(move |_| {
            n.fetch_add(1, Ordering::SeqCst);
        });
        offer_tx
            .send(drive(near.create_offer(), T).unwrap())
            .unwrap();
        let answer = answer_rx.recv_timeout(T).unwrap();
        drive(near.set_remote_description(answer), T).unwrap();
        assert!(pump_until(|| near_chat.state() == ChannelState::Open, T));
        channel_tx.send(near_chat).unwrap();
        end_rx.recv_timeout(T).unwrap();
        // The peer is open, and no handle of it will ever drop.
        std::mem::forget(near);
    });
    drive(
        far.set_remote_description(offer.recv_timeout(T).unwrap()),
        T,
    )
    .unwrap();
    answer.send(drive(far.create_answer(), T).unwrap()).unwrap();
    assert!(pump_until(|| far_chat.state() == ChannelState::Open, T));

    // Another thread's channel reads as closed here, and its own thread keeps
    // it.
    let near_chat = channel.recv_timeout(T).unwrap();
    assert_eq!(near_chat.state(), ChannelState::Closed);
    assert_eq!(near_chat.send("x"), Err(SendError::NotOpen));
    near_chat.close();
    let _ = pump_until(|| false, Duration::from_millis(200));
    assert_eq!(closed.get(), 0);

    // On its way as the thread ends.
    far_chat.send("too late").unwrap();
    end.send(()).unwrap();
    thread.join().unwrap();
    assert!(
        pump_until(|| closed.get() == 1, T),
        "the far side hears the close"
    );
    assert_eq!(ran.load(Ordering::SeqCst), 0, "no callback ran");
    assert_eq!(Arc::strong_count(&ran), 1, "every callback was dropped");
    assert_eq!(near_chat.state(), ChannelState::Closed);
}

#[test]
fn a_worker_handlers_peers_answer_between_its_messages() {
    let _main = init();
    let worker = WorkerLoop::new();
    let (tx, rx) = mpsc::channel::<(ThreadId, Vec<u8>)>();
    let run = worker.clone();
    let thread = std::thread::spawn(move || {
        let mut open = Vec::new();
        run.run(
            |_| {
                let (a, b) = (peer(), peer());
                let (to, from) = (chat(&a), chat(&b));
                let hello = to.clone();
                to.on_open(move || hello.send("from a worker").unwrap());
                let tx = tx.clone();
                from.on_message(move |m| {
                    tx.send((std::thread::current().id(), m)).unwrap();
                });
                open.push((a.clone(), b.clone()));
                rinch_core::spawn_local(async move { negotiate(&a, &b).await });
            },
            |what, _| panic!("the worker's {what} panicked"),
        );
    });
    worker.send(Vec::new());
    let (ran_on, message) = rx.recv_timeout(T).unwrap();
    assert_eq!(ran_on, thread.thread().id());
    assert_eq!(message, b"from a worker");
    worker.close();
    thread.join().unwrap();
    assert_eq!(main_queue_len(), 0, "nothing went to the main thread");
}

#[cfg(feature = "media")]
#[test]
fn media_and_device_events_come_to_every_thread_that_listens() {
    use rinch_rtc::{media, testing};
    use std::sync::atomic::AtomicBool;

    let _main = init();
    testing::device_poll_ms(50);
    let fake = testing::fake_devices();
    fake.add_audio_output("spk-a");
    fake.add_audio_output("spk-b");
    let main_lost: Rc<RefCell<Vec<String>>> = Rc::default();
    let l = main_lost.clone();
    media::on_audio_output_lost(move |id| l.borrow_mut().push(id));

    let devices = fake.clone();
    let thread = interface_thread(move || {
        let (audio, writer) = media::LocalTrack::audio_source(media::AudioSourceOptions {
            sample_rate: 48_000,
            channels: 1,
        })
        .unwrap();
        let run = Arc::new(AtomicBool::new(true));
        common::media::tone(writer, 48_000, run.clone());
        let levels = Rc::new(Cell::new(0));
        let changes = Rc::new(Cell::new(0));
        let lost: Rc<RefCell<Vec<String>>> = Rc::default();
        let c = changes.clone();
        media::on_devices_changed(move || c.set(c.get() + 1));
        let l = lost.clone();
        media::on_audio_output_lost(move |id| l.borrow_mut().push(id));
        drive(media::set_audio_output(Some("spk-b")), T).unwrap();

        let pair = common::media::Pair::new();
        pair.a.add_track(&audio).unwrap();
        pair.connect(1);
        let n = levels.clone();
        pair.remotes.borrow()[0].on_level(move |l| {
            if l.speaking {
                n.set(n.get() + 1);
            }
        });
        pair.until("the remote track's level", || levels.get() > 0);
        pair.until("sound on the chosen output", || {
            testing::playing_on() == Some(Some("spk-b".into()))
        });
        pair.until("the watcher's first look", testing::device_watcher_ready);
        devices.remove("spk-b");
        pair.until("the lost output and the changed list", || {
            !lost.borrow().is_empty() && changes.get() > 0
        });
        assert_eq!(*lost.borrow(), ["spk-b"]);
        assert_eq!(testing::playing_on(), Some(None));

        // `shutdown()` closes the pair and its remote track. The local track it
        // was sending goes on, as do the device listeners.
        let own = Rc::new(Cell::new(0));
        let n = own.clone();
        audio.on_level(move |l| {
            if l.speaking {
                n.set(n.get() + 1);
            }
        });
        pair.until("the local track's level", || own.get() > 0);
        rinch_rtc::shutdown();
        assert_eq!(pair.a.state(), PeerState::Closed);
        assert!(pair.remotes.borrow()[0].ended());
        assert_eq!(audio.status(), media::LocalStatus::Live);
        let (heard, own_before, changes_before) = (levels.get(), own.get(), changes.get());
        devices.add_audio_output("spk-c");
        assert!(
            pump_until(
                || own.get() > own_before + 5 && changes.get() > changes_before,
                T
            ),
            "the local track and the device listener go on"
        );
        assert_eq!(levels.get(), heard, "no level of the closed peer's track");
        run.store(false, Ordering::Relaxed);
    });
    thread.join().unwrap();

    // The main thread's listener heard of it too, on the main thread.
    assert!(pump_until(|| !main_lost.borrow().is_empty(), T));
    assert_eq!(*main_lost.borrow(), ["spk-b"]);
    // The output is the process's: it outlives the thread whose call opened it.
    assert_eq!(fake.open_outputs(), 1);
    assert_eq!(testing::playing_on(), Some(None));
    // The thread's listener was the last that needed the watcher.
    assert!(pump_until(|| !testing::device_watcher_running(), T));
}
