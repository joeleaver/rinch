//! The messages, and what the app refuses of them.

use std::os::fd::AsFd;
use std::path::PathBuf;

use rustix::net::{AddressFamily, SocketFlags, SocketType, socketpair};

use crate::native::isolated::wire::{
    self, Command, Control, Failure, FrameReady, Init, MAX_MESSAGE, Received, Report, Snapshot,
};
use crate::player::{PlaybackState, Polling};

fn commands() -> Vec<Command> {
    let init = Init {
        library: PathBuf::from("/usr/lib/libmpv.so.2"),
        max_side: 8192,
        max_pixels: 1 << 25,
        paused: true,
        volume: 0.5,
        muted: false,
        audio_output: Some("null".into()),
    };
    let controls = [
        Control::Play,
        Control::Pause,
        Control::Seek(12.5),
        Control::Volume(0.25),
        Control::Muted(true),
    ];
    let mut all = vec![
        Command::Init(init.clone()),
        Command::Init(Init {
            audio_output: None,
            ..init
        }),
        Command::FrameDone {
            generation: 7,
            slot: 1,
        },
    ];
    all.extend(
        (1..)
            .zip(controls)
            .map(|(seq, control)| Command::Control { seq, control }),
    );
    all
}

fn reports() -> Vec<Report> {
    let snapshot = |state| Snapshot {
        ack: 3,
        playing: true,
        position: 1.5,
        duration: 20.0,
        volume: 0.75,
        muted: true,
        buffered: 2.0,
        state,
        seeking: true,
        polling: Polling::Needed,
    };
    vec![
        Report::Ready,
        Report::Failed(Failure::RequiredOption {
            name: "vd".into(),
            message: "no".into(),
        }),
        Report::Failed(Failure::Other("gone".into())),
        Report::State(snapshot(PlaybackState::Playing)),
        Report::State(snapshot(PlaybackState::Error("why".into()))),
        Report::Buffer {
            generation: 2,
            slot_bytes: 4096,
        },
        Report::Frame(FrameReady {
            generation: 2,
            slot: 1,
            width: 32,
            height: 32,
        }),
    ]
}

#[test]
fn every_message_reads_back_as_written() {
    for command in commands() {
        assert_eq!(Command::decode(&command.encode()), Ok(command));
    }
    for report in reports() {
        assert_eq!(Report::decode(&report.encode()), Ok(report));
    }
}

#[test]
fn a_message_cut_short_or_with_more_is_refused() {
    for report in reports() {
        let bytes = report.encode();
        for len in 0..bytes.len() {
            assert!(
                Report::decode(&bytes[..len]).is_err(),
                "{report:?} cut to {len}"
            );
        }
        let longer = [&bytes[..], &[0]].concat();
        assert!(Report::decode(&longer).is_err(), "{report:?} with more");
    }
}

#[test]
fn a_long_reason_is_cut_where_it_is_sent() {
    let long = "é".repeat(5000);
    let report = Report::State(Snapshot {
        ack: 0,
        playing: false,
        position: 0.0,
        duration: 0.0,
        volume: 1.0,
        muted: false,
        buffered: 0.0,
        state: PlaybackState::Error(long),
        seeking: false,
        polling: Polling::Done,
    });
    let Ok(Report::State(read)) = Report::decode(&report.encode()) else {
        panic!("not read back");
    };
    let PlaybackState::Error(reason) = read.state else {
        panic!("not an error");
    };
    assert!(reason.len() <= 4096 && reason.chars().all(|c| c == 'é'));
}

#[test]
fn a_message_too_long_or_with_two_descriptors_is_refused() {
    let (a, b) = socketpair(
        AddressFamily::UNIX,
        SocketType::SEQPACKET,
        SocketFlags::CLOEXEC,
        None,
    )
    .unwrap();
    let mut buffer = vec![0; MAX_MESSAGE];

    let too_long = vec![1; MAX_MESSAGE + 1];
    rustix::net::send(&a, &too_long, rustix::net::SendFlags::empty()).unwrap();
    let e = wire::recv(b.as_fd(), &mut buffer, true).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidData, "{e}");

    let fds = [a.as_fd(), b.as_fd()];
    let mut space = [std::mem::MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(2))];
    let mut control = rustix::net::SendAncillaryBuffer::new(&mut space);
    control.push(rustix::net::SendAncillaryMessage::ScmRights(&fds));
    rustix::net::sendmsg(
        &a,
        &[std::io::IoSlice::new(b"x")],
        &mut control,
        rustix::net::SendFlags::empty(),
    )
    .unwrap();
    let e = wire::recv(b.as_fd(), &mut buffer, true).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidData, "{e}");

    wire::send(a.as_fd(), b"ok", None, true).unwrap();
    assert!(matches!(
        wire::recv(b.as_fd(), &mut buffer, false),
        Ok(Received::Message(2, None))
    ));
    assert!(matches!(
        wire::recv(b.as_fd(), &mut buffer, false),
        Ok(Received::Nothing)
    ));
    drop(a);
    assert!(matches!(
        wire::recv(b.as_fd(), &mut buffer, true),
        Ok(Received::Closed)
    ));
}
