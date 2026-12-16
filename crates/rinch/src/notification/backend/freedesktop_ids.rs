//! Server id ↔ rinch id for the freedesktop backend ([`super::freedesktop`]),
//! and what a server going away ends.
//!
//! A server id means something only to the server that issued it: a
//! notification server that restarts (plasmashell, dunst, mako) numbers from
//! the start again, and its ids then name other notifications. So every
//! mapping records the **unique bus name** of the server that answered its
//! `Notify`, and a signal is matched on (sender, id).
//!
//! **A server that leaves ends only its own state** ([`Ids::owner_left`],
//! #3635). Two actors write here: the task that reads the bus (signals and
//! `NameOwnerChanged`, in the bus's order) and the command loop (a `Notify`
//! reply). So a restarted server's first mapping can be recorded before the
//! old server's departure is handled. Ending "everything but the new owner"
//! then depended on which ran first; ending what the departed unique name
//! issued does not, as unique names are never reused on a bus. Each mapping
//! keeps the bus position of its `Notify` reply, and each departure its own
//! position, so a reply that the bus delivered before its server left is
//! ended even when it is recorded after the departure was handled
//! ([`Ids::insert`]), and a reply from after the same name came back is not.
//! Positions and unique names hold for one connection to one bus, so a new
//! connection starts from nothing ([`Ids::reset`]). The bus task ends a
//! connection's notifications when that connection ends, after handling what
//! it delivered ([`Ids::lost`], #3645).

use std::collections::HashMap;

use zbus::message::Sequence;

use super::click_tokens::ServerTokens;
use crate::notification::{DismissReason, Event};

/// Early signals kept at most (see [`Ids::early`]).
const EARLY_CAP: usize = 32;
/// Departures remembered at most (see [`Ids::departed`]). One is needed only
/// until the replies its server sent before leaving have been recorded,
/// which follows at once; a server restart is rare.
const DEPARTED_CAP: usize = 16;

/// Server id ↔ rinch id, shared by the bus task and the command loop.
///
/// `S` is a position in the connection's stream of messages
/// ([`zbus::Message::recv_position`]); tests use plain numbers.
pub(super) struct Ids<S = Sequence> {
    /// (server's unique name, server id) → (rinch id, bus position of the
    /// `Notify` reply that issued it).
    by_server: HashMap<(String, u32), (u64, S)>,
    pub(super) by_local: HashMap<u64, (String, u32)>,
    /// Signals for a server id not (yet) mapped: a server may close a
    /// notification before its `Notify` reply has been read (one that drops
    /// everything while "do not disturb" is on). Signals for other apps'
    /// notifications land here too, so it is bounded. A departure leaves
    /// them: a server that clicks and leaves right after answering `Notify`
    /// has its click read here before the reply is recorded (#3635), and a
    /// unique name is never reused, so they can mislead nobody.
    early: Vec<((String, u32), Event)>,
    /// The `ActivationToken`s waiting for their click (#3115), kept here so
    /// that a departure drops those of the server that went
    /// ([`Ids::owner_left`]), as it does its mappings (#3626).
    pub(super) tokens: ServerTokens,
    /// Unique names that lost the service's name, with the bus position of
    /// the `NameOwnerChanged` that said so (the latest, if one left twice).
    departed: Vec<(String, S)>,
    /// The connection these were read from is gone ([`Ids::lost`]): a
    /// `Notify` reply it delivered and that is recorded only now names a
    /// notification nobody can reach any more.
    lost: bool,
}

impl<S> Default for Ids<S> {
    fn default() -> Self {
        Self {
            by_server: HashMap::new(),
            by_local: HashMap::new(),
            early: Vec::new(),
            tokens: ServerTokens::default(),
            departed: Vec::new(),
            lost: false,
        }
    }
}

impl<S: Ord + Copy> Ids<S> {
    /// The rinch id a signal from `sender` about `server` is for, forgetting
    /// the pair (a click or a close ends a notification). An unknown pair
    /// keeps `ev` for [`Ids::insert`].
    pub(super) fn take(&mut self, sender: &str, server: u32, ev: Event) -> Option<u64> {
        let key = (sender.to_string(), server);
        let Some((local, _)) = self.by_server.remove(&key) else {
            if self.early.len() == EARLY_CAP {
                self.early.remove(0);
            }
            self.early.push((key, ev));
            return None;
        };
        self.by_local.remove(&local);
        Some(local)
    }

    /// Map `(sender, server)` to `local`, issued by a `Notify` reply at bus
    /// position `at`, or answer what `local` already came to: the event that
    /// arrived first, or `Dismissed(Unknown)` when `sender` left the service
    /// after sending that reply (the departure was handled first; the
    /// notification went with its server). A pair still mapped to an older
    /// notification means that one is gone (its id was reused); it is
    /// answered in `stale`.
    pub(super) fn insert(
        &mut self,
        sender: &str,
        server: u32,
        local: u64,
        at: S,
        stale: &mut Vec<u64>,
    ) -> Option<Event> {
        let key = (sender.to_string(), server);
        if let Some(i) = self.early.iter().position(|(k, _)| *k == key) {
            return Some(self.early.remove(i).1);
        }
        if self.lost || self.left_after(sender, at) {
            return Some(Event::Dismissed(DismissReason::Unknown));
        }
        if let Some((old, _)) = self.by_server.insert(key.clone(), (local, at)) {
            self.by_local.remove(&old);
            stale.push(old);
        }
        self.by_local.insert(local, key);
        None
    }

    /// Whether `sender` lost the service's name after bus position `at`.
    fn left_after(&self, sender: &str, at: S) -> bool {
        self.departed
            .iter()
            .any(|(name, left)| name == sender && *left > at)
    }

    /// `old` lost the service's name (the `NameOwnerChanged` at bus position
    /// `at`): every notification it issued before then ended with it. Forget
    /// them and answer them, and drop the tokens it sent (no click of its can
    /// come after its departure on the bus's order). Nothing another server
    /// issued is touched, whenever this runs.
    pub(super) fn owner_left(&mut self, old: &str, at: S) -> Vec<u64> {
        match self.departed.iter_mut().find(|(name, _)| name == old) {
            Some((_, left)) => *left = (*left).max(at),
            None => {
                if self.departed.len() == DEPARTED_CAP {
                    self.departed.remove(0);
                }
                self.departed.push((old.to_string(), at));
            }
        }
        let gone: Vec<(String, u32)> = self
            .by_server
            .iter()
            .filter(|((owner, _), (_, issued))| owner == old && *issued < at)
            .map(|(key, _)| key.clone())
            .collect();
        let mut ended = Vec::with_capacity(gone.len());
        for key in gone {
            if let Some((local, _)) = self.by_server.remove(&key) {
                self.by_local.remove(&local);
                ended.push(local);
            }
        }
        self.tokens.owner_left(old);
        ended
    }

    /// The connection was lost, and every signal it delivered has been
    /// handled (#3645): end every mapping and answer them, drop the tokens,
    /// and answer any reply recorded from now on `Dismissed(Unknown)`
    /// ([`Ids::insert`]). The early signals stay, as across a departure: a
    /// click read before its reply is recorded is still the click.
    pub(super) fn lost(&mut self) -> Vec<u64> {
        let gone = self.by_local.keys().copied().collect();
        self.by_server.clear();
        self.by_local.clear();
        self.tokens = ServerTokens::default();
        self.departed.clear();
        self.lost = true;
        gone
    }

    /// Forget everything: the connection it was read from is gone. Bus
    /// positions count from the start on each connection, and a restarted
    /// bus hands out unique names from the start again, so nothing kept
    /// would mean the same on the next one. Answers every rinch id that was
    /// mapped (they can no longer be reached).
    pub(super) fn reset(&mut self) -> Vec<u64> {
        let gone = self.by_local.keys().copied().collect();
        *self = Self::default();
        gone
    }

    /// Forget `local`'s mapping, if it has one (its server is gone).
    pub(super) fn end(&mut self, local: u64) -> bool {
        let Some(key) = self.by_local.remove(&local) else {
            return false;
        };
        self.by_server.remove(&key);
        true
    }
}

#[cfg(test)]
#[path = "freedesktop_ids_tests.rs"]
mod tests;
