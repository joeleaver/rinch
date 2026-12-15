//! The messages between the app and a decoder process, and how they travel:
//! one message per `SOCK_SEQPACKET` packet, with at most one descriptor.
//!
//! The app decodes what the child sends as it would a file from a stranger: a
//! message that is too long, does not decode, or brings descriptors it should
//! not is an error, never a panic.

use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::path::PathBuf;

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};

use crate::player::{PlaybackState, Polling};

/// The longest message.
pub(super) const MAX_MESSAGE: usize = 64 * 1024;

/// The longest text the app keeps from a child (an error's reason).
const MAX_TEXT: usize = 4096;

/// From the app to the decoder process.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Command {
    /// The first message, with the file's descriptor.
    Init(Init),
    /// Something asked of the player, numbered from 1.
    Control { seq: u64, control: Control },
    /// The app has copied the picture in `slot` out of buffer `generation`.
    FrameDone { generation: u32, slot: u8 },
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Init {
    /// The libmpv the app loaded, by its real path.
    pub library: PathBuf,
    pub max_side: u32,
    pub max_pixels: u32,
    pub paused: bool,
    pub volume: f32,
    pub muted: bool,
    /// mpv's `ao`, when it is not mpv's default.
    pub audio_output: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Control {
    Play,
    Pause,
    Seek(f64),
    Volume(f32),
    Muted(bool),
}

/// From the decoder process to the app.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Report {
    /// The player is made and the file is loading.
    Ready,
    /// The player could not be made. The process ends after this.
    Failed(Failure),
    State(Snapshot),
    /// A new buffer of two slots, each `slot_bytes` long, with its descriptor.
    Buffer {
        generation: u32,
        slot_bytes: u64,
    },
    Frame(FrameReady),
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Failure {
    RequiredOption { name: String, message: String },
    Other(String),
}

/// The child's player, as its signals say.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Snapshot {
    /// The last [`Command::Control`] carried out.
    pub ack: u64,
    pub playing: bool,
    pub position: f64,
    pub duration: f64,
    pub volume: f32,
    pub muted: bool,
    pub buffered: f64,
    pub state: PlaybackState,
    pub seeking: bool,
    pub polling: Polling,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct FrameReady {
    pub generation: u32,
    pub slot: u8,
    pub width: u32,
    pub height: u32,
}

/// Why a message could not be read.
pub(super) type DecodeError = String;

// ── Encoding ──────────────────────────────────────────────────────────────

#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn u8(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }
    fn bool(&mut self, v: bool) -> &mut Self {
        self.u8(v as u8)
    }
    fn u32(&mut self, v: u32) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn u64(&mut self, v: u64) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn f32(&mut self, v: f32) -> &mut Self {
        self.u32(v.to_bits())
    }
    fn f64(&mut self, v: f64) -> &mut Self {
        self.u64(v.to_bits())
    }
    fn bytes(&mut self, v: &[u8]) -> &mut Self {
        self.u32(v.len() as u32);
        self.0.extend_from_slice(v);
        self
    }
    /// At most [`MAX_TEXT`] bytes of it, cut at a character.
    fn text(&mut self, v: &str) -> &mut Self {
        self.bytes(cut(v).as_bytes())
    }
}

fn cut(text: &str) -> &str {
    if text.len() <= MAX_TEXT {
        return text;
    }
    let mut end = MAX_TEXT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        if self.0.len() < n {
            return Err("a message ended early".into());
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }
    fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.take(1)?[0])
    }
    fn bool(&mut self) -> Result<bool, DecodeError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            n => Err(format!("{n} is not a flag")),
        }
    }
    fn u32(&mut self) -> Result<u32, DecodeError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, DecodeError> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> Result<f32, DecodeError> {
        Ok(f32::from_bits(self.u32()?))
    }
    fn f64(&mut self) -> Result<f64, DecodeError> {
        Ok(f64::from_bits(self.u64()?))
    }
    fn bytes(&mut self) -> Result<&'a [u8], DecodeError> {
        let len = self.u32()? as usize;
        self.take(len)
    }
    fn text(&mut self) -> Result<String, DecodeError> {
        let bytes = self.bytes()?;
        if bytes.len() > MAX_TEXT {
            return Err("a text is too long".into());
        }
        String::from_utf8(bytes.to_vec()).map_err(|_| "a text is not UTF-8".into())
    }
    fn end(self) -> Result<(), DecodeError> {
        match self.0.is_empty() {
            true => Ok(()),
            false => Err("a message is longer than its kind".into()),
        }
    }
}

impl Command {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        match self {
            Self::Init(init) => {
                use std::os::unix::ffi::OsStrExt;
                w.u8(0).bytes(init.library.as_os_str().as_bytes());
                w.u32(init.max_side).u32(init.max_pixels).bool(init.paused);
                w.f32(init.volume).bool(init.muted);
                match &init.audio_output {
                    Some(ao) => w.u8(1).text(ao),
                    None => w.u8(0),
                };
            }
            Self::Control { seq, control } => {
                w.u8(1).u64(*seq);
                match *control {
                    Control::Play => w.u8(0),
                    Control::Pause => w.u8(1),
                    Control::Seek(s) => w.u8(2).f64(s),
                    Control::Volume(v) => w.u8(3).f32(v),
                    Control::Muted(m) => w.u8(4).bool(m),
                };
            }
            Self::FrameDone { generation, slot } => {
                w.u8(2).u32(*generation).u8(*slot);
            }
        }
        w.0
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut r = Reader(bytes);
        let command = match r.u8()? {
            0 => {
                use std::os::unix::ffi::OsStrExt;
                let library = PathBuf::from(std::ffi::OsStr::from_bytes(r.bytes()?));
                Self::Init(Init {
                    library,
                    max_side: r.u32()?,
                    max_pixels: r.u32()?,
                    paused: r.bool()?,
                    volume: r.f32()?,
                    muted: r.bool()?,
                    audio_output: match r.bool()? {
                        true => Some(r.text()?),
                        false => None,
                    },
                })
            }
            1 => {
                let seq = r.u64()?;
                let control = match r.u8()? {
                    0 => Control::Play,
                    1 => Control::Pause,
                    2 => Control::Seek(r.f64()?),
                    3 => Control::Volume(r.f32()?),
                    4 => Control::Muted(r.bool()?),
                    n => return Err(format!("no control {n}")),
                };
                Self::Control { seq, control }
            }
            2 => Self::FrameDone {
                generation: r.u32()?,
                slot: r.u8()?,
            },
            n => return Err(format!("no command {n}")),
        };
        r.end()?;
        Ok(command)
    }
}

fn encode_state(w: &mut Writer, state: &PlaybackState) {
    match state {
        PlaybackState::Idle => w.u8(0),
        PlaybackState::Loading => w.u8(1),
        PlaybackState::Playing => w.u8(2),
        PlaybackState::Paused => w.u8(3),
        PlaybackState::Ended => w.u8(4),
        PlaybackState::Error(reason) => w.u8(5).text(reason),
    };
}

fn decode_state(r: &mut Reader) -> Result<PlaybackState, DecodeError> {
    Ok(match r.u8()? {
        0 => PlaybackState::Idle,
        1 => PlaybackState::Loading,
        2 => PlaybackState::Playing,
        3 => PlaybackState::Paused,
        4 => PlaybackState::Ended,
        5 => PlaybackState::Error(r.text()?),
        n => return Err(format!("no state {n}")),
    })
}

fn polling_code(polling: Polling) -> u8 {
    match polling {
        Polling::WhilePlaying => 0,
        Polling::Needed => 1,
        Polling::Done => 2,
    }
}

impl Report {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        match self {
            Self::Ready => {
                w.u8(0);
            }
            Self::Failed(Failure::RequiredOption { name, message }) => {
                w.u8(1).u8(0).text(name).text(message);
            }
            Self::Failed(Failure::Other(message)) => {
                w.u8(1).u8(1).text(message);
            }
            Self::State(s) => {
                w.u8(2)
                    .u64(s.ack)
                    .bool(s.playing)
                    .f64(s.position)
                    .f64(s.duration);
                w.f32(s.volume).bool(s.muted).f64(s.buffered);
                encode_state(&mut w, &s.state);
                w.bool(s.seeking).u8(polling_code(s.polling));
            }
            Self::Buffer {
                generation,
                slot_bytes,
            } => {
                w.u8(3).u32(*generation).u64(*slot_bytes);
            }
            Self::Frame(f) => {
                w.u8(4)
                    .u32(f.generation)
                    .u8(f.slot)
                    .u32(f.width)
                    .u32(f.height);
            }
        }
        w.0
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut r = Reader(bytes);
        let report = match r.u8()? {
            0 => Self::Ready,
            1 => Self::Failed(match r.u8()? {
                0 => Failure::RequiredOption {
                    name: r.text()?,
                    message: r.text()?,
                },
                1 => Failure::Other(r.text()?),
                n => return Err(format!("no failure {n}")),
            }),
            2 => Self::State(Snapshot {
                ack: r.u64()?,
                playing: r.bool()?,
                position: r.f64()?,
                duration: r.f64()?,
                volume: r.f32()?,
                muted: r.bool()?,
                buffered: r.f64()?,
                state: decode_state(&mut r)?,
                seeking: r.bool()?,
                polling: match r.u8()? {
                    0 => Polling::WhilePlaying,
                    1 => Polling::Needed,
                    2 => Polling::Done,
                    n => return Err(format!("no polling {n}")),
                },
            }),
            3 => Self::Buffer {
                generation: r.u32()?,
                slot_bytes: r.u64()?,
            },
            4 => Self::Frame(FrameReady {
                generation: r.u32()?,
                slot: r.u8()?,
                width: r.u32()?,
                height: r.u32()?,
            }),
            n => return Err(format!("no report {n}")),
        };
        r.end()?;
        Ok(report)
    }
}

// ── Transport ─────────────────────────────────────────────────────────────

/// Send one message, with `fd` if given. `wait`: block until there is room;
/// otherwise a full socket is `ErrorKind::WouldBlock`. Never `SIGPIPE`.
pub(super) fn send(
    socket: BorrowedFd<'_>,
    message: &[u8],
    fd: Option<BorrowedFd<'_>>,
    wait: bool,
) -> io::Result<()> {
    debug_assert!(message.len() <= MAX_MESSAGE);
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    let fds;
    if let Some(fd) = fd {
        fds = [fd];
        control.push(SendAncillaryMessage::ScmRights(&fds));
    }
    let mut flags = SendFlags::NOSIGNAL;
    if !wait {
        flags |= SendFlags::DONTWAIT;
    }
    let sent = sendmsg(socket, &[IoSlice::new(message)], &mut control, flags)?;
    if sent != message.len() {
        return Err(io::Error::other("a message was cut short"));
    }
    Ok(())
}

/// What [`recv`] got.
#[derive(Debug)]
pub(super) enum Received {
    /// A message of this many bytes at the start of the buffer, with the
    /// descriptor that came with it.
    Message(usize, Option<OwnedFd>),
    /// Nothing yet (only without waiting).
    Nothing,
    /// The other end is closed.
    Closed,
}

/// Receive one message into `buffer`, which is [`MAX_MESSAGE`] long. A
/// message that was longer, or brought more than one descriptor, is an error
/// (`InvalidData`); descriptors that came with it are closed.
pub(super) fn recv(socket: BorrowedFd<'_>, buffer: &mut [u8], wait: bool) -> io::Result<Received> {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(4))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let mut flags = RecvFlags::CMSG_CLOEXEC;
    if !wait {
        flags |= RecvFlags::DONTWAIT;
    }
    let got = match recvmsg(socket, &mut [IoSliceMut::new(buffer)], &mut control, flags) {
        Ok(got) => got,
        Err(rustix::io::Errno::AGAIN) if !wait => return Ok(Received::Nothing),
        Err(rustix::io::Errno::CONNRESET) => return Ok(Received::Closed),
        Err(e) => return Err(e.into()),
    };
    let mut fds: Vec<OwnedFd> = Vec::new();
    for message in control.drain() {
        if let RecvAncillaryMessage::ScmRights(rights) = message {
            fds.extend(rights);
        }
    }
    let invalid = |what: &str| Err(io::Error::new(io::ErrorKind::InvalidData, what.to_owned()));
    if got.flags.contains(ReturnFlags::TRUNC) {
        return invalid("a message was too long");
    }
    if got.flags.contains(ReturnFlags::CTRUNC) || fds.len() > 1 {
        return invalid("a message brought more than one descriptor");
    }
    if got.bytes == 0 {
        // No message is empty, so this is the other end's close.
        return Ok(Received::Closed);
    }
    Ok(Received::Message(got.bytes, fds.pop()))
}
