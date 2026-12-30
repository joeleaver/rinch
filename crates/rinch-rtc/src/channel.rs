//! [`Channel`]: one data channel, and the [`ChannelOptions`] it is made with.

use crate::registry::{self, ChannelEntry, with_peer};
use crate::{
    ChannelState, DEFAULT_MAX_MESSAGE_SIZE, DEFAULT_SEND_BUFFER_LIMIT, RtcError, SendError, backend,
};

// ---------------------------------------------------------------- channels

/// How a channel delivers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Reliability {
    /// Ordered and reliable.
    #[default]
    Reliable,
    /// Unordered; each message is retransmitted at most `max_retransmits`
    /// times (0: sent once).
    Unreliable { max_retransmits: u16 },
}

/// Options for [`Peer::create_data_channel`](crate::Peer::create_data_channel).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelOptions {
    pub reliability: Reliability,
    /// `Some(id)`: pre-negotiated, declared with the same id and options on
    /// both sides; no in-band announcement and no `on_data_channel`. Declare
    /// negotiated channels before any in-band one, and keep their ids low.
    ///
    /// An id already used by an open channel of the same peer is refused
    /// with [`RtcError::InvalidState`]: another negotiated channel, or an
    /// in-band one whose id the stack has reported (the web reports it once
    /// the channel opens; webrtc-rs 0.21 never does, so on native only
    /// negotiated ids are checked).
    pub negotiated: Option<u16>,
    /// Bytes [`Channel::send`] may have buffered before it refuses with
    /// [`SendError::QueueFull`]. Default [`DEFAULT_SEND_BUFFER_LIMIT`], at
    /// most [`MAX_SEND_BUFFER_LIMIT`](crate::MAX_SEND_BUFFER_LIMIT).
    pub send_buffer_limit: usize,
}

impl Default for ChannelOptions {
    fn default() -> Self {
        Self::new(Reliability::Reliable)
    }
}

impl ChannelOptions {
    /// An in-band channel (announced to the other side, which hears it in
    /// [`Peer::on_data_channel`](crate::Peer::on_data_channel)).
    pub fn new(reliability: Reliability) -> Self {
        Self {
            reliability,
            negotiated: None,
            send_buffer_limit: DEFAULT_SEND_BUFFER_LIMIT,
        }
    }

    /// A channel pre-negotiated by `id`.
    pub fn negotiated(id: u16, reliability: Reliability) -> Self {
        Self {
            negotiated: Some(id),
            ..Self::new(reliability)
        }
    }

    /// The same options with another send-buffer limit.
    pub fn with_send_buffer_limit(mut self, bytes: usize) -> Self {
        self.send_buffer_limit = bytes;
        self
    }
}

// ----------------------------------------------------------------- Channel

/// One data channel (`RTCDataChannel`). Cheap to clone. Dropping a handle
/// does not close the channel: it lives as long as its peer, or until
/// [`close`](Self::close).
#[derive(Clone, PartialEq, Eq)]
pub struct Channel {
    pub(crate) peer: u64,
    pub(crate) key: u64,
}

impl std::fmt::Debug for Channel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Channel")
            .field("label", &self.label())
            .field("state", &self.state())
            .finish()
    }
}

impl Channel {
    pub(crate) fn from_parts(peer: u64, key: u64) -> Self {
        Self { peer, key }
    }

    fn with<R>(&self, f: impl FnOnce(&mut ChannelEntry) -> R) -> Option<R> {
        with_peer(self.peer, |e| e.channels.get_mut(&self.key).map(f)).flatten()
    }

    /// The label it was created with.
    pub fn label(&self) -> String {
        self.with(|c| c.label.clone()).unwrap_or_default()
    }

    /// The SCTP stream id. A pre-negotiated channel's is its `negotiated`
    /// id. An in-band channel's is reported on the web once it opens, and
    /// not at all on native (webrtc-rs 0.21 does not expose it): `None`
    /// there.
    pub fn id(&self) -> Option<u16> {
        self.with(|c| c.id).flatten()
    }

    /// The channel's state; `Closed` once its peer is gone.
    pub fn state(&self) -> ChannelState {
        self.with(|c| c.state).unwrap_or(ChannelState::Closed)
    }

    /// The largest message the other side accepts: its SDP's
    /// `a=max-message-size` (RFC 8841), capped by what the local stack
    /// supports. [`DEFAULT_MAX_MESSAGE_SIZE`] until the channel opens, and
    /// when the remote SDP does not say, on both backends.
    pub fn max_message_size(&self) -> usize {
        self.with(|c| c.max_message_size)
            .unwrap_or(DEFAULT_MAX_MESSAGE_SIZE)
    }

    /// Bytes queued and not yet sent. On native this is kept on the peer's
    /// thread, counted up by `send` and corrected by the worker after each
    /// write and at the low-water mark, so it can overstate, never
    /// understate.
    pub fn buffered_amount(&self) -> usize {
        self.with(|c| c.buffered()).unwrap_or(0)
    }

    /// The buffered amount at or below which
    /// [`on_buffered_amount_low`](Self::on_buffered_amount_low) fires.
    /// Default 0 (fires when the queue drains).
    pub fn set_buffered_amount_low_threshold(&self, bytes: usize) {
        if self.with(|c| c.low_threshold = bytes).is_some() {
            backend::set_low_threshold(self.peer, self.key, bytes);
        }
    }

    /// Queue a message. Refused, and nothing queued, when the channel is
    /// not open, when the message exceeds
    /// [`max_message_size`](Self::max_message_size), or when it would take
    /// [`buffered_amount`](Self::buffered_amount) past the channel's
    /// `send_buffer_limit` (a message onto an empty queue is always
    /// admitted, so one larger than the limit can still go).
    pub fn send(&self, bytes: impl Into<Vec<u8>>) -> Result<(), SendError> {
        let bytes = bytes.into();
        let len = bytes.len();
        self.with(|c| {
            if c.state != ChannelState::Open {
                return Err(SendError::NotOpen);
            }
            if len > c.max_message_size {
                return Err(SendError::TooLarge {
                    len,
                    max: c.max_message_size,
                });
            }
            let buffered = c.buffered();
            if buffered != 0 && buffered + len > c.limit {
                return Err(SendError::QueueFull {
                    buffered,
                    limit: c.limit,
                });
            }
            c.pending += len;
            Ok(())
        })
        .unwrap_or(Err(SendError::NotOpen))?;
        backend::send(self.peer, self.key, bytes);
        Ok(())
    }

    /// Close this channel; its `on_close` fires once it has closed.
    pub fn close(&self) {
        let first = self.with(|c| {
            let open = matches!(c.state, ChannelState::Connecting | ChannelState::Open);
            if open {
                c.state = ChannelState::Closing;
            }
            open
        });
        if first == Some(true) {
            backend::close_channel(self.peer, self.key);
        }
    }

    fn install<T: 'static>(
        &self,
        pick: fn(&mut registry::ChannelCallbacks) -> &mut Option<registry::Slot<T>>,
        cb: Box<dyn FnMut(T)>,
    ) {
        let key = self.key;
        registry::install(
            self.peer,
            move |e| e.channels.get_mut(&key).map(|c| pick(&mut c.cbs)),
            cb,
        );
    }

    /// The channel opened.
    pub fn on_open(&self, mut cb: impl FnMut() + 'static) -> &Self {
        self.install(|c| &mut c.open, Box::new(move |()| cb()));
        self
    }

    /// A message arrived. A text message from a browser arrives as its
    /// UTF-8 bytes.
    pub fn on_message(&self, cb: impl FnMut(Vec<u8>) + 'static) -> &Self {
        self.install(|c| &mut c.message, Box::new(cb));
        self
    }

    /// The channel closed (either side closed it, or the peer closed). Fires
    /// once.
    pub fn on_close(&self, mut cb: impl FnMut() + 'static) -> &Self {
        self.install(|c| &mut c.close, Box::new(move |()| cb()));
        self
    }

    /// The channel failed; `on_close` follows.
    pub fn on_error(&self, cb: impl FnMut(RtcError) + 'static) -> &Self {
        self.install(|c| &mut c.error, Box::new(cb));
        self
    }

    /// The buffered amount fell to the low-water threshold or below.
    pub fn on_buffered_amount_low(&self, mut cb: impl FnMut() + 'static) -> &Self {
        self.install(|c| &mut c.buffered_amount_low, Box::new(move |()| cb()));
        self
    }
}
