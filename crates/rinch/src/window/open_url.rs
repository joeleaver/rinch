//! [`open_url`]: opening a URL with the system's handler.

use super::platform;

/// Why [`open_url`] did not open the URL.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum OpenUrlError {
    /// The string is not a URL rinch will hand on: it has no scheme
    /// (`https:`, `mailto:`, `file:` …), its "scheme" is one letter (a Windows
    /// path, `C:\…`, which the system would open as a program), it starts with
    /// `-` (it would read as an option to the desktop launcher), or it holds a
    /// control character.
    Invalid,
    /// The URL's scheme runs code rather than naming something to open:
    /// `javascript:`, `vbscript:` or `data:`. In a browser such a URL would run
    /// in (or with the reach of) the app's own page — `window.open` gives a
    /// `javascript:` URL the opener's origin — so it is refused everywhere.
    ScriptScheme,
    /// This platform has no way to open a URL from rinch (Android, for now).
    Unsupported,
    /// The browser refused to open a new tab — a popup blocker, usually
    /// because the call was not made from a user gesture (a click handler).
    Blocked,
    /// The desktop launcher (`xdg-open`, `open`, `ShellExecuteW`) could not be
    /// started; the text says why.
    Launch(String),
}

impl std::fmt::Display for OpenUrlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenUrlError::Invalid => f.write_str("not a URL with a scheme"),
            OpenUrlError::ScriptScheme => {
                f.write_str("javascript:, vbscript: and data: URLs are not opened")
            }
            OpenUrlError::Unsupported => f.write_str("opening a URL is not supported here"),
            OpenUrlError::Blocked => f.write_str("the browser blocked the new tab"),
            OpenUrlError::Launch(why) => write!(f, "could not start the URL launcher: {why}"),
        }
    }
}

impl std::error::Error for OpenUrlError {}

/// Whether [`open_url`] hands `url` on: a scheme of two or more characters
/// (RFC 3986: a letter, then letters, digits, `+`, `-` or `.`, then `:`; a
/// one-letter one is a Windows drive), no leading `-`, no control character,
/// and not a scheme that runs code.
pub(super) fn check_url(url: &str) -> Result<(), OpenUrlError> {
    if url.starts_with('-') || url.chars().any(char::is_control) {
        return Err(OpenUrlError::Invalid);
    }
    let Some((scheme, _)) = url.split_once(':') else {
        return Err(OpenUrlError::Invalid);
    };
    let mut chars = scheme.chars();
    let well_formed = scheme.len() >= 2
        && chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !well_formed {
        return Err(OpenUrlError::Invalid);
    }
    if ["javascript", "vbscript", "data"]
        .iter()
        .any(|s| scheme.eq_ignore_ascii_case(s))
    {
        return Err(OpenUrlError::ScriptScheme);
    }
    Ok(())
}

/// Open `url` in the system's default handler: the default browser for
/// `http(s):`, the mail client for `mailto:`, and so on.
///
/// - **Desktop**: `xdg-open` (Linux and the BSDs), `open` (macOS) or
///   `ShellExecuteW` (Windows), started without waiting for it. `Ok` means the
///   launcher started; whether a handler then opened the URL is not reported.
/// - **Web**: a new tab (`window.open(url, "_blank")`, with `opener` cleared so
///   the page cannot reach back). Browsers allow this only during a user
///   gesture; outside one it is usually [`OpenUrlError::Blocked`].
/// - **iOS**: `UIApplication`'s `openURL:`. `Ok` means iOS was asked.
/// - **Android**: [`OpenUrlError::Unsupported`].
///
/// Refused on every target: what is not a URL ([`OpenUrlError::Invalid`],
/// a one-letter "scheme" — a Windows path — included) and `javascript:`,
/// `vbscript:` and `data:` ([`OpenUrlError::ScriptScheme`]).
///
/// **Everything else is handed to the system as given, and the system may run
/// a program with it.** A `file:` URL opens that file with its default
/// application — an executable or a script runs; a custom scheme
/// (`steam:`, `ms-settings:`, an app's own) goes to whatever program
/// registered it, with the rest of the URL as its input. So never pass a URL
/// an untrusted party chose (a link in a document, a message, a web response)
/// without checking that its scheme is one you mean to open — usually just
/// `https:` (and `http:`, `mailto:`).
pub fn open_url(url: &str) -> Result<(), OpenUrlError> {
    check_url(url)?;
    platform::open_url(url)
}
