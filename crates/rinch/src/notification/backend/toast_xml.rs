//! The XML of a Windows toast, and what its activation arguments mean.
//! Platform-neutral so it is tested everywhere.

use std::path::Path;

use crate::notification::{Event, Request};

/// The most buttons a toast may carry: Windows refuses a toast with more
/// (the `<actions>` schema's limit).
pub(crate) const MAX_TOAST_ACTIONS: usize = 5;

/// The activation argument of a click on the toast's body.
const BODY_ARGUMENT: &str = "rinch-body";
/// The prefix of a button's activation argument; the button's index follows.
const ACTION_PREFIX: &str = "rinch-action:";

/// The toast's XML: the generic template, title and body as text (escaped),
/// the image as the app-logo override, and the first
/// [`MAX_TOAST_ACTIONS`] action buttons, each activating the app in the
/// foreground with an argument of rinch's own ([`activation_event`]).
pub(crate) fn toast_xml(req: &Request) -> String {
    let mut xml =
        format!("<toast launch=\"{BODY_ARGUMENT}\"><visual><binding template=\"ToastGeneric\">");
    xml.push_str(&format!("<text>{}</text>", xml_escape(&req.title)));
    if !req.body.is_empty() {
        xml.push_str(&format!("<text>{}</text>", xml_escape(&req.body)));
    }
    if let Some(icon) = &req.icon {
        xml.push_str(&format!(
            "<image placement=\"appLogoOverride\" src=\"{}\"/>",
            xml_escape(&file_uri(icon))
        ));
    }
    xml.push_str("</binding></visual>");
    if !req.actions.is_empty() {
        xml.push_str("<actions>");
        for (i, label) in req.actions.iter().take(MAX_TOAST_ACTIONS).enumerate() {
            xml.push_str(&format!(
                "<action content=\"{}\" arguments=\"{ACTION_PREFIX}{i}\" activationType=\"foreground\"/>",
                xml_escape(label)
            ));
        }
        xml.push_str("</actions>");
    }
    xml.push_str("</toast>");
    xml
}

/// What a toast's `Activated` arguments mean: a button's index, else a click
/// on the body (the `launch` argument, or none at all).
pub(crate) fn activation_event(arguments: &str) -> Event {
    match arguments.strip_prefix(ACTION_PREFIX) {
        Some(i) if !i.is_empty() && i.bytes().all(|b| b.is_ascii_digit()) => i
            .parse()
            .ok()
            .filter(|&i: &usize| i < MAX_TOAST_ACTIONS)
            .map_or(Event::Clicked, Event::Action),
        _ => Event::Clicked,
    }
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // XML 1.0 has no representation for the other C0 controls.
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

fn file_uri(path: &Path) -> String {
    format!("file:///{}", path.to_string_lossy().replace('\\', "/"))
}
