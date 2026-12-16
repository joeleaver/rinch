//! Live regions (design 4.3): what a screen reader announces when it changes.

use accesskit::{Live, Role};
use rinch_dom::Node;

/// How a region announces its changes, if it is one: `aria-live`, else the
/// implicit politeness of `status` and `log` (polite) and `alert`
/// (assertive). `aria-live="off"` makes an implicit region silent. The second
/// value is whether the whole region is read out (`aria-atomic`, implicitly
/// true for `status` and `alert`).
pub(crate) fn live(node: &Node, role: Role) -> Option<(Live, bool)> {
    let attrs = node.attributes();
    let politeness = match attrs
        .get("aria-live")
        .map(|v| v.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("polite") => Live::Polite,
        Some("assertive") => Live::Assertive,
        Some("off") => return None,
        _ => match role {
            Role::Status | Role::Log => Live::Polite,
            Role::Alert => Live::Assertive,
            _ => return None,
        },
    };
    let atomic = match attrs.get("aria-atomic").map(|v| v.trim()) {
        Some("true") => true,
        Some("false") => false,
        _ => matches!(role, Role::Status | Role::Alert),
    };
    Some((politeness, atomic))
}

/// The role a live region is sent as. A bare `<div aria-live>` is a section,
/// not a generic container: AT-SPI's adapter filters generic containers out,
/// and drops the change events of the nodes it filters, so a generic region
/// would never be announced.
pub(crate) fn region_role(role: Role) -> Role {
    if role == Role::GenericContainer {
        Role::Section
    } else {
        role
    }
}
