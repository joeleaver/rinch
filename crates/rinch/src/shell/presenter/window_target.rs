//! A presenter thread's window: its surface, and on Wayland its queue.

use std::time::{Duration, Instant};

use super::mailbox::Mailbox;
use super::picture::Picture;
use super::present::{FrameWork, Outcome};
use super::thread::{Presented, Target};
use super::{UiFrame, WindowPresenter};

/// When to try again after `gpu_submit::configure` answered `false` (#3891).
const CONFIGURE_AGAIN: Duration = Duration::from_millis(20);

/// When to try again after the surface gave no texture.
const ACQUIRE_AGAIN: Duration = Duration::from_millis(100);

/// The window a presenter thread presents to.
///
/// `presenter` goes first: its surface was made on the one the queue uses.
pub(super) struct WindowTarget {
    pub(super) presenter: WindowPresenter,
    /// The last present failed, and that was logged.
    pub(super) failing: bool,
    /// `None` off Wayland.
    #[cfg(freedesktop)]
    pub(super) wayland: Option<super::wayland::SurfaceQueue>,
}

impl WindowTarget {
    /// Whether the last present's frame callback is outstanding, once the
    /// surface's queue has been read for it.
    fn awaits_callback(&mut self) -> bool {
        #[cfg(freedesktop)]
        if let Some(wayland) = &mut self.wayland
            && self.presenter.pacing.gate.awaiting
            && !wayland.awaits()
        {
            self.presenter.pacing.gate.callback_arrived();
        }
        self.presenter.pacing.gate.awaiting
    }

    /// Ask for the callback of the present about to go out, when one is
    /// wanted: it must be in the commit the present makes.
    fn ask_callback(&mut self) {
        #[cfg(freedesktop)]
        if let Some(wayland) = &mut self.wayland {
            let step = self.presenter.next_step();
            if step == (crate::shell::frame_pacing::PresentStep::Present { paced: true }) {
                wayland.ask_callback();
            }
        }
    }
}

impl Target for WindowTarget {
    fn resize(&mut self, width: u32, height: u32) {
        self.presenter.resize_at_next_present(width, height);
    }

    fn set_vsync(&mut self, on: bool) {
        self.presenter.set_vsync(on);
    }

    fn ready(&mut self) -> bool {
        !self.awaits_callback()
    }

    fn present(&mut self, frame: &UiFrame) -> Presented {
        let encoder =
            self.presenter
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("rinch presenter encoder"),
                });
        let work = FrameWork {
            encoder,
            rendered: false,
        };
        self.ask_callback();
        let done = self.presenter.present(frame, work);
        let failed_before = std::mem::replace(&mut self.failing, done.result.is_err());
        if let Err(e) = done.result
            && !failed_before
            && !self.presenter.life.is_lost()
        {
            tracing::error!("rinch: a window's frame could not be presented: {e}");
        }
        if done.outcome == Outcome::Presented {
            #[cfg(freedesktop)]
            if let Some(wayland) = &mut self.wayland {
                wayland.committed();
            }
            Presented::Yes
        } else if self.presenter.take_configure_failed() {
            Presented::Later(CONFIGURE_AGAIN)
        } else {
            Presented::Later(ACQUIRE_AGAIN)
        }
    }

    fn commit(&mut self) {
        #[cfg(freedesktop)]
        if let Some(wayland) = &mut self.wayland {
            wayland.commit();
        }
    }

    fn capture(&mut self, frame: &UiFrame) -> Picture {
        self.presenter.compose_offscreen(frame)
    }

    fn lost(&self) -> bool {
        self.presenter.life.is_lost()
    }

    fn wait(&mut self, mailbox: &Mailbox, with_frame: bool, until: Option<Instant>) {
        // Still outstanding when `ready` last looked, which is what the caller's
        // `with_frame` and `until` go by.
        #[cfg(freedesktop)]
        if self.presenter.pacing.gate.awaiting && self.wayland.is_some() {
            // Come since then (the event loop reads the connection too): the
            // caller looks again, for a frame it has left in the mailbox.
            if self.awaits_callback()
                && let Some(wayland) = &mut self.wayland
            {
                wayland.wait(until);
            }
            return;
        }
        mailbox.wait(with_frame, until);
    }
}
