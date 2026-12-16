//! What a UI runtime needs to mark misspelled words (#2862, stage 2).
//!
//! The rinch runtime's text fields and its rich-text editor share this:
//!
//! - **Which fields are checked**: [`attribute_state`] reads a `spellcheck`
//!   attribute as HTML's enumerated states, [`resolve_inherited`] takes the
//!   nearest ancestor's state (HTML's inheritance rule), and
//!   [`input_type_is_checked`] keeps the non-prose `<input>` types out.
//! - **The app's configuration** ([`SpellcheckConfig`]): the switch, the
//!   dictionaries (the system's for the user's locales by default, or the
//!   app's own checker), the personal dictionary, the skip rules and the
//!   debounce. It is held per UI thread ([`set_config`]); the runtime installs
//!   it at startup from the `App` builder.
//! - **Checking off the UI thread**: a [`Session`] is a cheap, `Send` snapshot
//!   of the configuration that checks byte ranges of a text from any thread,
//!   loading the system dictionaries there the first time; [`spawn`] runs a
//!   job on one shared background thread.
//! - **Keeping marks across an edit**: [`map_through_edit`] moves marks
//!   through a text change and [`edit_region`] says which part of the new text
//!   needs checking again, so only the edited words are re-checked.
//!
//! Nothing here runs on its own: a thread that never calls [`set_config`] has
//! no session ([`session`] answers `None`), and no thread is started until the
//! first [`spawn`].

mod config;
mod edits;
mod fields;
mod snapshot;
mod state;
mod worker;

pub use config::*;
pub use edits::*;
pub use fields::*;
pub use snapshot::*;
pub use state::*;
pub use worker::*;

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)] // one mark is a list of one
mod tests;
