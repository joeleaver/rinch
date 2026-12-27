//! Keys: whose each press is, and the releases a surface is owed.

use super::*;

/// A key event, before it is anyone's.
#[derive(Debug, Clone)]
pub(crate) struct KeyInput {
    pub(crate) code: String,
    pub(crate) key: String,
    pub(crate) text: Option<String>,
    pub(crate) pressed: bool,
    /// `None`: the platform cannot tell a repeat from a press.
    pub(crate) repeat: Option<bool>,
    pub(crate) modifiers: RawModifiers,
}

/// A key whose press a surface had, until it comes up.
pub(super) struct HeldKey {
    code: String,
    key: String,
    pub(super) owner: usize,
    /// The surface has heard the press and not yet a release.
    told: bool,
    /// The interface did not see the press, so it sees no release.
    exclusive: bool,
}

impl HeldKey {
    /// Whether surface `id` has yet to hear of the release.
    pub(super) fn owed_to(&self, id: usize) -> bool {
        self.told && self.owner == id
    }
}

impl Router {
    /// Whether the surface with the keyboard keeps its keys from the
    /// interface.
    fn keyboard_exclusive(&self) -> bool {
        self.surfaces
            .iter()
            .any(|s| s.keyboard && s.live() && s.member.slot.options.keys == RawKeys::Exclusive)
    }

    /// A key went down, repeated or came up. Answers whether it is the
    /// surface's alone: the interface must not act on it.
    pub(crate) fn key(&mut self, input: KeyInput, place: &dyn Place) -> bool {
        self.modifiers = input.modifiers;
        // A key the platform has no code for is told apart by its meaning.
        let index = self
            .keys
            .iter()
            .position(|k| k.code == input.code && (!input.code.is_empty() || k.key == input.key));
        if !input.pressed {
            let Some(i) = index else { return false };
            let held = self.keys.remove(i);
            if held.told {
                self.tell(
                    held.owner,
                    RawInput::Key {
                        code: input.code,
                        key: input.key,
                        text: None,
                        repeat: false,
                        pressed: false,
                        modifiers: input.modifiers,
                    },
                );
            }
            return held.exclusive;
        }
        let repeat = input.repeat.unwrap_or(index.is_some());
        if repeat {
            let Some(i) = index else {
                // Held since before the surface had the keyboard.
                return self.keyboard_exclusive();
            };
            let held = &self.keys[i];
            let (owner, exclusive) = (held.owner, held.exclusive);
            if held.told {
                self.tell_press(owner, input, true);
            }
            return exclusive;
        }
        // A fresh press of a key on record: its release was missed.
        if let Some(i) = index {
            let held = self.keys.remove(i);
            if held.told {
                let modifiers = self.modifiers;
                self.tell(
                    held.owner,
                    RawInput::Key {
                        code: held.code,
                        key: held.key,
                        text: None,
                        repeat: false,
                        pressed: false,
                        modifiers,
                    },
                );
            }
        }
        // The Escape that ends the pointer lock is the lock's: the interface
        // releases it, and nobody else hears the key, its repeats or its
        // release.
        let lock_escape = input.key == "Escape" && self.lock.is_some();
        if lock_escape {
            self.lock = None;
            self.settle(place);
        }
        let Some(s) = self.surfaces.iter().find(|s| s.keyboard && s.live()) else {
            return false;
        };
        let owner = s.id();
        let exclusive = !lock_escape && s.member.slot.options.keys == RawKeys::Exclusive;
        self.keys.push(HeldKey {
            code: input.code.clone(),
            key: input.key.clone(),
            owner,
            told: !lock_escape,
            exclusive,
        });
        if !lock_escape {
            self.tell_press(owner, input, false);
        }
        exclusive
    }

    /// Meta came up on a Mac: a browser there sends no release for a key let
    /// go while it was down, so every held key but the modifiers comes up now.
    #[cfg(any(test, all(target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) fn meta_released_on_mac(&mut self) {
        let is_modifier = |k: &HeldKey| {
            ["Shift", "Control", "Alt", "Meta", "CapsLock"]
                .iter()
                .any(|m| k.code.starts_with(m))
        };
        let (kept, up) = std::mem::take(&mut self.keys)
            .into_iter()
            .partition(is_modifier);
        self.keys = kept;
        let modifiers = self.modifiers;
        for held in Vec::into_iter(up).filter(|k| k.told) {
            self.tell(
                held.owner,
                RawInput::Key {
                    code: held.code,
                    key: held.key,
                    text: None,
                    repeat: false,
                    pressed: false,
                    modifiers,
                },
            );
        }
    }

    fn tell_press(&mut self, owner: usize, input: KeyInput, repeat: bool) {
        self.tell(
            owner,
            RawInput::Key {
                code: input.code,
                key: input.key,
                text: input.text,
                repeat,
                pressed: true,
                modifiers: input.modifiers,
            },
        );
    }

    /// Surface `i` no longer has the keyboard: its keys come up first.
    pub(super) fn lose_keyboard(&mut self, i: usize) {
        if !std::mem::take(&mut self.surfaces[i].keyboard) {
            return;
        }
        let id = self.surfaces[i].id();
        let mut up = Vec::new();
        for key in self.keys.iter_mut().filter(|k| k.owner == id) {
            if std::mem::take(&mut key.told) {
                up.push((key.code.clone(), key.key.clone()));
            }
        }
        // An exclusive key stays on record: the interface did not see it go
        // down, so its real release is not the interface's either.
        self.keys.retain(|k| k.owner != id || k.exclusive);
        for (code, key) in up {
            let modifiers = self.modifiers;
            self.tell(
                id,
                RawInput::Key {
                    code,
                    key,
                    text: None,
                    repeat: false,
                    pressed: false,
                    modifiers,
                },
            );
        }
        self.tell(id, RawInput::KeyboardLost);
    }
}
