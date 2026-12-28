//! The dialogs the interface waits in. While one is open it answers nothing,
//! which the event thread must not take for an interface that is stuck, and
//! its windows take no input, raw surfaces included.
#![cfg_attr(not(feature = "file-dialogs"), allow(dead_code))]

use std::time::Instant;

use super::{is_interface_thread, on_event_thread};

/// The blocking dialogs that are open, as the event thread knows them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Dialogs {
    open: u32,
    closed: Option<Instant>,
}

impl Dialogs {
    #[cfg(test)]
    pub(crate) const fn none() -> Self {
        Self {
            open: 0,
            closed: None,
        }
    }

    pub(crate) fn opened(&mut self) {
        self.open += 1;
    }

    pub(crate) fn closed_at(&mut self, now: Instant) {
        self.open = self.open.saturating_sub(1);
        self.closed = Some(now);
    }

    pub(crate) fn are_open(self) -> bool {
        self.open > 0
    }

    /// When the last of them closed.
    pub(crate) fn closed(self) -> Option<Instant> {
        self.closed
    }
}

/// While it lives, the interface waits for the user in a file or message
/// dialog that blocks it. The event thread hears of it before the dialog is
/// asked for.
pub(crate) struct BlockingDialog(());

impl BlockingDialog {
    /// `None` on any thread but an interface's own: only that one is judged.
    pub(crate) fn open() -> Option<Self> {
        is_interface_thread().then(|| {
            on_event_thread(|side| side.dialogs().opened());
            Self(())
        })
    }
}

impl Drop for BlockingDialog {
    fn drop(&mut self) {
        let now = Instant::now();
        on_event_thread(move |side| side.dialogs().closed_at(now));
    }
}
