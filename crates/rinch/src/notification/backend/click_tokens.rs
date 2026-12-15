//! The xdg-activation token of a click on a notification (Linux, #3115).
//!
//! On Wayland the app needs a token from the click to raise its window. The
//! notification server sends it in its own signal, `ActivationToken(id,
//! token)`, just before the `ActionInvoked(id, key)` it belongs to (Desktop
//! Notifications 1.2); the portal puts it in `ActionInvoked`'s platform data
//! ([`portal_token`]). The backend reports the click as
//! [`Event::Activated`], which the main thread delivers inside
//! `input_token::with_input_token`, so the app's `on_click` (or action) can
//! raise the window with it.

use zbus::zvariant::{OwnedValue, Value};

use crate::notification::Event;

/// Tokens kept for clicks not yet reported, at most. Every app's
/// notifications' signals reach every listener on the interface, and a
/// token whose click never comes (another app's, which rinch does not
/// report) would otherwise stay for good.
const CAP: usize = 32;

/// The `ActivationToken`s a server sent, by (server's unique name, server
/// id), until their `ActionInvoked` takes them.
#[derive(Default)]
pub(crate) struct ServerTokens {
    tokens: Vec<((String, u32), String)>,
}

impl ServerTokens {
    /// Keep `token` for the next click on `(sender, server)`'s notification;
    /// a newer token for it replaces an older one.
    pub(crate) fn insert(&mut self, sender: &str, server: u32, token: String) {
        self.forget(sender, server);
        if self.tokens.len() == CAP {
            self.tokens.remove(0);
        }
        self.tokens.push(((sender.to_string(), server), token));
    }

    /// The token kept for `(sender, server)`'s notification, taken.
    pub(crate) fn take(&mut self, sender: &str, server: u32) -> Option<String> {
        let i = self
            .tokens
            .iter()
            .position(|((s, id), _)| *id == server && s == sender)?;
        Some(self.tokens.remove(i).1)
    }

    /// Drop the token kept for `(sender, server)`'s notification (it closed).
    pub(crate) fn forget(&mut self, sender: &str, server: u32) {
        let _ = self.take(sender, server);
    }

    /// The server `old` lost the service's name: drop every token it sent
    /// (#3626). Signals are matched on their sender, so no click can take
    /// those any more. Another server's tokens stay, even a server that took
    /// the name before this departure was handled (#3635).
    pub(crate) fn owner_left(&mut self, old: &str) {
        self.tokens.retain(|((s, _), _)| s != old);
    }

    /// How many tokens are kept.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.tokens.len()
    }
}

/// `ev`, carrying `token` when there is one.
pub(crate) fn with_token(ev: Event, token: Option<String>) -> Event {
    match token {
        Some(token) => Event::Activated {
            token,
            event: Box::new(ev),
        },
        None => ev,
    }
}

/// The key the portal and the notification servers name an activation
/// token by in platform data.
const TOKEN_KEY: &str = "activation-token";

/// The activation token in the portal's `ActionInvoked` parameters: the
/// `activation-token` (`s`) of the `platform-data` vardict (`a{sv}`), which
/// is the parameter after the action's target since version 2 of the
/// interface. Read from any vardict among them, so a target the app never
/// sets (rinch sets none) does not move it. `None` from an older portal, or
/// on a desktop that sends none.
pub(crate) fn portal_token(params: &[OwnedValue]) -> Option<String> {
    params.iter().rev().find_map(|param| {
        let Value::Dict(dict) = &**param else {
            return None;
        };
        let value: Option<Value<'_>> = dict.get(&TOKEN_KEY).ok().flatten();
        match value? {
            Value::Str(token) if !token.is_empty() => Some(token.to_string()),
            // A variant inside the variant (`a{sv}`'s `v`).
            Value::Value(inner) => match *inner {
                Value::Str(token) if !token.is_empty() => Some(token.to_string()),
                _ => None,
            },
            _ => None,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn a_token_is_taken_by_its_own_notifications_click_only_3115() {
        let mut tokens = ServerTokens::default();
        tokens.insert(":1.5", 41, "t41".into());
        tokens.insert(":1.5", 42, "t42".into());
        assert_eq!(tokens.take(":1.9", 41), None, "another server's 41");
        assert_eq!(tokens.take(":1.5", 41).as_deref(), Some("t41"));
        assert_eq!(tokens.take(":1.5", 41), None, "taken once");
        tokens.forget(":1.5", 42);
        assert_eq!(tokens.take(":1.5", 42), None, "a close drops it");
    }

    #[test]
    fn tokens_whose_click_never_comes_are_bounded_3115() {
        let mut tokens = ServerTokens::default();
        for id in 0..(CAP as u32 + 5) {
            tokens.insert(":1.5", id, format!("t{id}"));
        }
        assert_eq!(tokens.tokens.len(), CAP);
        assert_eq!(tokens.take(":1.5", 0), None, "the oldest went first");
        assert_eq!(tokens.take(":1.5", CAP as u32 + 4).as_deref(), Some("t36"));
        tokens.insert(":1.5", 7, "newer".into());
        assert_eq!(tokens.take(":1.5", 7).as_deref(), Some("newer"));
    }

    #[test]
    fn the_portals_token_is_read_from_its_platform_data_3115() {
        let dict = |token: &str| -> OwnedValue {
            let mut map: HashMap<&str, Value<'_>> = HashMap::new();
            map.insert(TOKEN_KEY, Value::from(token));
            map.insert("other", Value::from(3u32));
            Value::from(map).try_into().unwrap()
        };
        let target: OwnedValue = Value::from("a-target").try_into().unwrap();
        assert_eq!(
            portal_token(&[target.try_clone().unwrap(), dict("kwin-7")]).as_deref(),
            Some("kwin-7")
        );
        assert_eq!(portal_token(&[dict("kwin-8")]).as_deref(), Some("kwin-8"));
        assert_eq!(portal_token(&[target]), None, "version 1: no platform data");
        assert_eq!(portal_token(&[]), None);
        assert_eq!(portal_token(&[dict("")]), None, "empty is no token");
    }
}
