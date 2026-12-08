//! A session put away between edits, keeping only its identity: [`Parked`].
//!
//! A replica's yrs client id is its identity in the CRDT, and every new session
//! ([`CollabSession::new`], [`CollabSession::from_bytes`]) takes a random one. A
//! program that edits a document now and then, opening a session for each edit and
//! dropping it after, therefore writes every edit as a new client. yrs squashes the
//! runs one client writes in sequence into one item, but never across clients, so such
//! a document keeps one item boundary per edit for ever: 200 edits of a 10,000
//! character note made it 85% heavier in memory and 32% larger on disk than the same
//! edits from one client (measured with this crate's sessions, 2026-12-07). Keeping the
//! session alive between edits avoids that, but holds a second copy of the whole
//! document for as long as it is kept.
//!
//! [`CollabSession::park`] keeps the identity and drops the document:
//! [`Parked::resume`] joins later bytes as the same client, so the next edit continues
//! the runs of the last. It is safe where pinning an id is not (see the `testing` module, behind
//! `test-util`, for what two live replicas with one id do) because:
//!
//! - **One live replica per identity.** `park` consumes the session and `resume`
//!   consumes the [`Parked`], which is neither `Clone` nor `Copy`: there is never a
//!   session and a parked identity, or two sessions, from one park.
//! - **Only the bytes that hold exactly what it wrote.** `resume` refuses bytes in which
//!   the parked client's clock is behind the one it was parked at (they lack its last
//!   insertions, and writing on would reuse their ids) or ahead of it (another replica
//!   wrote as it), and bytes holding updates still waiting on edits they lack (yrs
//!   leaves those out of the state vector, so the clock cannot speak for them). It gives
//!   the [`Parked`] back with the refusal ([`NotResumed`]). Bytes that are behind become
//!   resumable once they catch up; a caller that cannot wait starts a fresh session
//!   instead.
//!
//! The clock counts insertions only: a delete does not advance it. Bytes that lack the
//! parked client's last edit when that edit only deleted therefore still resume, and the
//! resumed session does not hold that delete (it is not lost to replicas that received
//! it). That never reuses an id, so it cannot make replicas diverge; the delete reaches
//! these bytes the way any delta does.
//!
//! "Updates still waiting" includes deletes: a delete aimed at an item the bytes do not
//! hold yet, whoever wrote either, is pending too (yrs' `has_missing_updates` counts
//! pending delete sets), so such bytes are refused although no id is at stake. That is
//! stricter than it needs to be, and temporary: once the missing item arrives the bytes
//! resume.

use yrs::ClientID;

use crate::error::{CollabError, Result};
use crate::session::CollabSession;

/// A session's identity, parked by [`CollabSession::park`]: its yrs client id and the
/// next clock it will write. Deliberately neither `Clone` nor `Copy`; see the
/// module docs.
///
/// ```compile_fail
/// fn needs_clone<T: Clone>() {}
/// needs_clone::<rinch_editor_collab::Parked>();
/// ```
///
/// ```compile_fail
/// # fn twice(parked: rinch_editor_collab::Parked, bytes: &[u8]) {
/// let _ = parked.resume(bytes);
/// let _ = parked.resume(bytes); // `parked` was moved by the first resume
/// # }
/// ```
#[derive(Debug)]
pub struct Parked {
    client_id: ClientID,
    clock: u32,
}

/// Why [`Parked::resume`] did not resume, with the [`Parked`] it was given, untouched.
#[derive(Debug)]
pub struct NotResumed {
    /// The identity, still parked: resume it again later, or drop it.
    pub parked: Parked,
    /// Why: [`CollabError::NotResumable`] for bytes that do not hold exactly what the
    /// parked client wrote, or whatever [`CollabSession::from_bytes`] refuses the bytes
    /// for.
    pub error: CollabError,
}

impl std::fmt::Display for NotResumed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.error.fmt(f)
    }
}

impl std::error::Error for NotResumed {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.error)
    }
}

impl CollabSession {
    /// Put this session away, keeping only its identity (see [`crate::parked`]): the
    /// document is dropped. Take what it recorded ([`CollabSession::save_incremental`])
    /// first: a delta left in the session is lost with it, as when it is dropped, and
    /// the parked identity then resumes only from bytes that somehow hold it.
    pub fn park(self) -> Parked {
        let (client_id, clock) = self.identity();
        Parked { client_id, clock }
    }
}

impl Parked {
    /// Join `bytes` (a peer's saved CRDT, as for [`CollabSession::from_bytes`]) as the
    /// parked client, so what it records next continues what it wrote before. Refused,
    /// with the identity given back, unless the parked client's clock in `bytes` is the
    /// one it was parked at and `bytes` hold no updates waiting on edits they lack (see
    /// the [module docs](crate::parked) for what the clock does not cover: deletes).
    pub fn resume(self, bytes: &[u8]) -> std::result::Result<CollabSession, NotResumed> {
        self.check(bytes).map_err(|error| NotResumed {
            parked: self,
            error,
        })
    }

    /// The session `bytes` resume as, or why they do not.
    fn check(&self, bytes: &[u8]) -> Result<CollabSession> {
        let session = CollabSession::join(bytes, Some(self.client_id))?;
        if session.has_pending_updates() {
            // The state vector leaves pending updates out, so one written as this client
            // at or past its clock would go unseen by the check below.
            return Err(CollabError::NotResumable(format!(
                "the bytes hold updates waiting on edits they lack, which may include client {}'s",
                self.client_id.get(),
            )));
        }
        let (_, found) = session.identity();
        if found != self.clock {
            let how = if found < self.clock {
                "lack its last edits"
            } else {
                "hold edits it never made"
            };
            return Err(CollabError::NotResumable(format!(
                "client {} wrote {} clock ticks before it was parked, and the bytes, which {how}, say {found}",
                self.client_id.get(),
                self.clock,
            )));
        }
        Ok(session)
    }
}
