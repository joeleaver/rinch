//! Watching a device rinch made for its loss, from the moment it is made.
//!
//! A device can be lost before it is published: a driver that fails while the
//! first surface is configured, say. wgpu drops device-lost errors without
//! giving them to an error scope ("surfaced via callback"), and reports such
//! a loss to a callback set later only as `Destroyed`, with no message, at the
//! next poll. So the callback is set as soon as the device exists: the code
//! that sets the device up asks [`DeviceWatch::loss`] whether it survived, and
//! the log has the driver's own reason.

use std::sync::{Arc, Mutex};

use wgpu::{Device, DeviceLostReason};

use super::GpuSlot;
use crate::device_life::DeviceLife;

/// What rinch's device-lost callback on one device found, and whom it tells.
pub(crate) struct DeviceWatch {
    /// What everyone drawing on the device asks before a poll.
    life: DeviceLife,
    state: Mutex<State>,
}

enum State {
    /// Being set up, or kept by a hidden window's renderer: published nowhere,
    /// so its loss is only noted.
    Unpublished,
    /// Published in the slot at the generation: its loss is the slot's to
    /// hear of.
    Published(&'static GpuSlot, u64),
    Lost(DeviceLostReason, String),
}

impl DeviceWatch {
    /// Watch `device`, which rinch has just made.
    pub(crate) fn new(device: &Device) -> Arc<Self> {
        let watch = Arc::new(Self::unpublished());
        let w = watch.clone();
        device.set_device_lost_callback(move |reason, message| w.lost(reason, message));
        watch
    }

    /// A watch on no device yet: [`Self::lost`] is what the callback calls.
    pub(super) fn unpublished() -> Self {
        Self {
            life: DeviceLife::default(),
            state: Mutex::new(State::Unpublished),
        }
    }

    /// The device's life, marked lost by the callback.
    pub(crate) fn life(&self) -> &DeviceLife {
        &self.life
    }

    /// The device was lost.
    pub(super) fn lost(&self, reason: DeviceLostReason, message: String) {
        self.life.note_lost();
        let before = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::replace(&mut *state, State::Lost(reason, message.clone()))
        };
        if let State::Published(slot, generation) = before {
            slot.lost(generation, reason, &message);
        }
    }

    /// The device is published in `slot` at `generation`: `slot` hears of its
    /// loss, one that came before this call included.
    pub(super) fn published(&self, slot: &'static GpuSlot, generation: u64) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let State::Lost(reason, message) = &*state {
            slot.lost(generation, *reason, message);
        } else {
            *state = State::Published(slot, generation);
        }
    }

    /// How the device was lost, if it was. It is not polled for this: wgpu
    /// panics when the driver answers a poll with "device lost", and calls the
    /// callback with no poll for every loss but `Device::destroy`, which
    /// nobody calls on a device that was handed to no one yet.
    pub(crate) fn loss(&self) -> Option<String> {
        match &*self.state.lock().unwrap_or_else(|e| e.into_inner()) {
            State::Lost(reason, message) => Some(describe(*reason, message)),
            _ => None,
        }
    }
}

/// A loss for the log: the reason, and the message when there is one.
pub(super) fn describe(reason: DeviceLostReason, message: &str) -> String {
    if message.is_empty() {
        format!("{reason:?}")
    } else {
        format!("{reason:?}: {message}")
    }
}
