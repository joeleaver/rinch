//! What crosses between the page and its surface worker, as bytes. Both sides
//! are the same build, so there is no version; a message that does not decode
//! is reported, not trusted.

use super::FromWorker;
use super::steps::Step;
use crate::raw_input::{RawButton, RawInput, RawModifiers, RawTouchPhase};
use crate::render_surface::{SurfacePointer, SurfacePointerKind};
use crate::worker::WorkerMessage;

/// The page's word to the worker's instance.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum ToWorker {
    /// Can you draw? Answered with `CanDraw` or `NoGpu`; nothing else is sent
    /// before.
    Probe,
    /// The worker's init.
    Start(Vec<u8>),
    Step(Step),
    /// The canvas handed over just before (`Worker::give_object`) is the
    /// surface's, at this size.
    Canvas(u32, u32),
    /// The surface has no canvas.
    NoCanvas,
    Size(u32, u32),
    /// Draw, though nothing happened.
    Frame,
}

#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
    fn u8(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }
    fn bool(&mut self, v: bool) -> &mut Self {
        self.u8(v.into())
    }
    fn u32(&mut self, v: u32) -> &mut Self {
        self.0.extend(v.to_le_bytes());
        self
    }
    fn u64(&mut self, v: u64) -> &mut Self {
        self.0.extend(v.to_le_bytes());
        self
    }
    fn f32(&mut self, v: f32) -> &mut Self {
        self.u32(v.to_bits())
    }
    fn f64(&mut self, v: f64) -> &mut Self {
        self.u64(v.to_bits())
    }
    fn at(&mut self, (x, y): (f32, f32)) -> &mut Self {
        self.f32(x).f32(y)
    }
    fn str(&mut self, v: &str) -> &mut Self {
        self.u32(v.len() as u32);
        self.0.extend(v.as_bytes());
        self
    }
    fn modifiers(&mut self, m: &RawModifiers) -> &mut Self {
        self.u8(u8::from(m.shift)
            | u8::from(m.ctrl) << 1
            | u8::from(m.alt) << 2
            | u8::from(m.meta) << 3)
    }
    fn pointer(&mut self, p: &SurfacePointer) -> &mut Self {
        let kind = match p.kind {
            SurfacePointerKind::Mouse => 0,
            SurfacePointerKind::Pen => 1,
            SurfacePointerKind::Eraser => 2,
            SurfacePointerKind::Touch => 3,
            SurfacePointerKind::Unknown => 4,
        };
        self.u64(p.id).u8(kind).f32(p.pressure).bool(p.primary)
    }
}

struct In<'a>(&'a [u8]);

impl In<'_> {
    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }
    fn u8(&mut self) -> Option<u8> {
        self.bytes::<1>().map(|[b]| b)
    }
    fn bool(&mut self) -> Option<bool> {
        self.u8().map(|b| b != 0)
    }
    fn u32(&mut self) -> Option<u32> {
        self.bytes().map(u32::from_le_bytes)
    }
    fn u64(&mut self) -> Option<u64> {
        self.bytes().map(u64::from_le_bytes)
    }
    fn f32(&mut self) -> Option<f32> {
        self.u32().map(f32::from_bits)
    }
    fn f64(&mut self) -> Option<f64> {
        self.u64().map(f64::from_bits)
    }
    fn at(&mut self) -> Option<(f32, f32)> {
        Some((self.f32()?, self.f32()?))
    }
    fn str(&mut self) -> Option<String> {
        let len = self.u32()? as usize;
        let (head, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        String::from_utf8(head.to_vec()).ok()
    }
    fn modifiers(&mut self) -> Option<RawModifiers> {
        let bits = self.u8()?;
        Some(RawModifiers {
            shift: bits & 1 != 0,
            ctrl: bits & 2 != 0,
            alt: bits & 4 != 0,
            meta: bits & 8 != 0,
        })
    }
    fn pointer(&mut self) -> Option<SurfacePointer> {
        Some(SurfacePointer {
            id: self.u64()?,
            kind: match self.u8()? {
                0 => SurfacePointerKind::Mouse,
                1 => SurfacePointerKind::Pen,
                2 => SurfacePointerKind::Eraser,
                3 => SurfacePointerKind::Touch,
                4 => SurfacePointerKind::Unknown,
                _ => return None,
            },
            pressure: self.f32()?,
            primary: self.bool()?,
        })
    }
}

fn write_input(out: &mut Out, input: &RawInput) {
    match input {
        RawInput::PointerMoved { at, pointer } => out.u8(0).at(*at).pointer(pointer),
        RawInput::Motion { delta } => out.u8(1).f64(delta.0).f64(delta.1),
        RawInput::Button {
            button,
            pressed,
            at,
            pointer,
            modifiers,
        } => {
            let (kind, number) = match button {
                RawButton::Left => (0, 0),
                RawButton::Right => (1, 0),
                RawButton::Middle => (2, 0),
                RawButton::Back => (3, 0),
                RawButton::Forward => (4, 0),
                RawButton::Other(n) => (5, *n),
            };
            out.u8(2)
                .u8(kind)
                .u32(number.into())
                .bool(*pressed)
                .at(*at)
                .pointer(pointer)
                .modifiers(modifiers)
        }
        RawInput::Wheel {
            delta,
            at,
            modifiers,
        } => out.u8(3).at(*delta).at(*at).modifiers(modifiers),
        RawInput::Touch {
            id,
            phase,
            at,
            pressure,
        } => {
            let phase = match phase {
                RawTouchPhase::Started => 0,
                RawTouchPhase::Moved => 1,
                RawTouchPhase::Ended => 2,
                RawTouchPhase::Cancelled => 3,
            };
            out.u8(4).u64(*id).u8(phase).at(*at).f32(*pressure)
        }
        RawInput::Key {
            code,
            key,
            text,
            repeat,
            pressed,
            modifiers,
        } => {
            out.u8(5).str(code).str(key).bool(text.is_some());
            if let Some(text) = text {
                out.str(text);
            }
            out.bool(*repeat).bool(*pressed).modifiers(modifiers)
        }
        RawInput::KeyboardGained => out.u8(6),
        RawInput::KeyboardLost => out.u8(7),
        RawInput::LockGained => out.u8(8),
        RawInput::LockLost => out.u8(9),
        RawInput::Entered => out.u8(10),
        RawInput::Left => out.u8(11),
        RawInput::Resized {
            width,
            height,
            scale,
        } => out.u8(12).u32(*width).u32(*height).f64(*scale),
    };
}

fn read_input(from: &mut In<'_>) -> Option<RawInput> {
    Some(match from.u8()? {
        0 => RawInput::PointerMoved {
            at: from.at()?,
            pointer: from.pointer()?,
        },
        1 => RawInput::Motion {
            delta: (from.f64()?, from.f64()?),
        },
        2 => {
            let (kind, number) = (from.u8()?, from.u32()?);
            RawInput::Button {
                button: match kind {
                    0 => RawButton::Left,
                    1 => RawButton::Right,
                    2 => RawButton::Middle,
                    3 => RawButton::Back,
                    4 => RawButton::Forward,
                    5 => RawButton::Other(number.try_into().ok()?),
                    _ => return None,
                },
                pressed: from.bool()?,
                at: from.at()?,
                pointer: from.pointer()?,
                modifiers: from.modifiers()?,
            }
        }
        3 => RawInput::Wheel {
            delta: from.at()?,
            at: from.at()?,
            modifiers: from.modifiers()?,
        },
        4 => RawInput::Touch {
            id: from.u64()?,
            phase: match from.u8()? {
                0 => RawTouchPhase::Started,
                1 => RawTouchPhase::Moved,
                2 => RawTouchPhase::Ended,
                3 => RawTouchPhase::Cancelled,
                _ => return None,
            },
            at: from.at()?,
            pressure: from.f32()?,
        },
        5 => RawInput::Key {
            code: from.str()?,
            key: from.str()?,
            text: if from.bool()? {
                Some(from.str()?)
            } else {
                None
            },
            repeat: from.bool()?,
            pressed: from.bool()?,
            modifiers: from.modifiers()?,
        },
        6 => RawInput::KeyboardGained,
        7 => RawInput::KeyboardLost,
        8 => RawInput::LockGained,
        9 => RawInput::LockLost,
        10 => RawInput::Entered,
        11 => RawInput::Left,
        12 => RawInput::Resized {
            width: from.u32()?,
            height: from.u32()?,
            scale: from.f64()?,
        },
        _ => return None,
    })
}

/// `bytes` behind a `kind`: an app's message, moved rather than read.
fn tagged(kind: u8, mut bytes: Vec<u8>) -> Vec<u8> {
    bytes.push(kind);
    bytes
}

// The kind is the last byte, so an app's message keeps its buffer both ways.
impl WorkerMessage for ToWorker {
    fn into_bytes(self) -> Vec<u8> {
        let mut out = Out::default();
        let kind = match self {
            Self::Probe => 0,
            Self::Start(init) => return tagged(1, init),
            Self::Step(Step::Message(message)) => return tagged(2, message),
            Self::Step(Step::Input(input)) => {
                write_input(&mut out, &input);
                3
            }
            Self::Canvas(w, h) => {
                out.u32(w).u32(h);
                4
            }
            Self::NoCanvas => 5,
            Self::Size(w, h) => {
                out.u32(w).u32(h);
                6
            }
            Self::Frame => 7,
        };
        tagged(kind, out.0)
    }

    fn from_bytes(mut bytes: Vec<u8>) -> Option<Self> {
        let kind = bytes.pop()?;
        let mut from = In(&bytes);
        Some(match kind {
            0 => Self::Probe,
            1 => Self::Start(bytes),
            2 => Self::Step(Step::Message(bytes)),
            3 => Self::Step(Step::Input(read_input(&mut from)?)),
            4 => Self::Canvas(from.u32()?, from.u32()?),
            5 => Self::NoCanvas,
            6 => Self::Size(from.u32()?, from.u32()?),
            7 => Self::Frame,
            _ => return None,
        })
    }
}

impl WorkerMessage for FromWorker {
    fn into_bytes(self) -> Vec<u8> {
        match self {
            Self::Reply(bytes) => tagged(0, bytes),
            Self::Error(why) => tagged(1, why.into_bytes()),
            Self::Failed(why) => tagged(2, why.into_bytes()),
            Self::NoGpu(why) => tagged(3, why.into_bytes()),
            Self::CanDraw => vec![4],
            Self::Lock(on) => vec![5 + u8::from(on)],
        }
    }

    fn from_bytes(mut bytes: Vec<u8>) -> Option<Self> {
        let kind = bytes.pop()?;
        let text = |bytes| String::from_utf8(bytes).ok();
        Some(match kind {
            0 => Self::Reply(bytes),
            1 => Self::Error(text(bytes)?),
            2 => Self::Failed(text(bytes)?),
            3 => Self::NoGpu(text(bytes)?),
            4 => Self::CanDraw,
            5 | 6 => Self::Lock(kind == 6),
            _ => return None,
        })
    }
}
