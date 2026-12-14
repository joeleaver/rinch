//! The names rinch gives macOS action buttons and their categories (#3307).
//! Platform-neutral so it is tested everywhere.

use crate::notification::Event;

/// The prefix of every category rinch registers: the ones it may replace.
pub(crate) const CATEGORY_PREFIX: &str = "rinch-category-";
const ACTION_PREFIX: &str = "rinch-action-";

/// The identifier of the button at `index`.
pub(crate) fn action_identifier(index: usize) -> String {
    format!("{ACTION_PREFIX}{index}")
}

/// What a response's action identifier means, if it is one of rinch's
/// buttons.
pub(crate) fn action_event(identifier: &str) -> Option<Event> {
    let i = identifier.strip_prefix(ACTION_PREFIX)?;
    if i.is_empty() || !i.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    i.parse().ok().map(Event::Action)
}

/// The category for a set of button labels: the same labels in the same
/// order name the same category, so it is registered once. The labels are
/// written out (length-prefixed, so no two sets read alike), not hashed:
/// a hash collision would show one notification another's buttons.
pub(crate) fn category_id(labels: &[String]) -> String {
    let mut id = String::from(CATEGORY_PREFIX);
    for label in labels {
        id.push_str(&format!("{}:{label};", label.len()));
    }
    id
}
