use super::cache::{STACK_CACHE, STACK_CACHE_LIMIT, SYSTEM_MATCH_CACHE};
use super::defaults::{FontDefaults, font_defaults};
use super::substitute::{SystemMatcher, installed_family, resolve_family, system_matcher};
#[cfg(doc)]
use super::{alternate_family_name, set_font_defaults};
use parley::fontique::{Collection, GenericFamily};

#[cfg(test)]
mod tests;

/// The `font-family` to hand parley for a computed stack. **Every** parley
/// layout rinch builds from a computed `font-family` takes its family from
/// here, so no two sites can resolve a stack differently.
///
/// An empty stack is `sans-serif`. Otherwise two things are done to it, both
/// what Chrome does:
///
/// - **A missing family is replaced by the family it is drawn in**, in its
///   place in the list: fontconfig's substitute where Chrome accepts it
///   (#2336), else its alternate where that is installed (#2250): Helvetica
///   by Arial, Times by Times New Roman, Courier by Courier New and back
///   ([`alternate_family_name`], Blink's table). See `resolve_family`.
/// - **A stack that resolves to no family** in this font context — every name
///   missing (a typo, a web font the host lacks) and no generic, or only
///   generics this platform left empty — **ends in the default font**, by
///   name (#2255): the first family of this thread's
///   [`FontDefaults::standard`] the context has, Times New Roman (or
///   Times) by default as in Chrome; else the `sans-serif` slot's first
///   face. Chrome on a host with no Times New Roman draws such a stack in
///   fontconfig's "Sans" (DejaVu Sans, 609.94px on a DejaVu-only host), not
///   in its serif setting, so the default `standard` names Times alone.
///
/// Why the default font is appended at all (#1198): CSS falls back to the user
/// agent's default font once the list is exhausted, and parley has none. An
/// ordinary character goes to the script fallback, but a character with the
/// Unicode `Emoji` property — which the ASCII digits, `#` and `*` have, as
/// keycap bases — is queried against the stack and then the `emoji` generic,
/// **ahead of** the script fallback. In a stack that resolved to nothing,
/// every digit was drawn from the colour-emoji face at 1.245em while the
/// letters beside it were not. And Chrome draws such a stack in its standard
/// font: `font-family: Oswald` measured 501.66px in Chrome (Times New Roman)
/// and 547px in rinch (the script fallback) for one 74-character line.
///
/// One face by name, not a generic: a generic expands to the platform's whole
/// list, whose text faces (DejaVu Sans, FreeSans) cover many emoji and would
/// win them ahead of the `emoji` generic. One face covers the digits and
/// letters and, where it has no emoji (Times New Roman, Noto Sans), leaves an
/// emoji to the `emoji` generic as before. **Accepted consequence:** where
/// that face is DejaVu, an emoji in such a stack is drawn in DejaVu's
/// monochrome glyph: the appended face is named, and a named family that
/// covers an emoji draws it ([`TextFamily`], #1204), as Chrome draws U+1F600
/// under `'DejaVu Sans'`.
///
/// A stack that resolves to anything gets no default, emoji included, so a
/// theme's stack (which ends in a generic) is never changed by it. A context
/// with no face to append appends nothing, and one with no generic family at
/// all (wasm or an embed before any font is registered) gets its stack back
/// as written (no alternates either), without a lookup.
///
/// fontconfig's substitutes are followed where Chrome follows them (#2336):
/// a missing family is drawn in fontconfig's match when that is a
/// metric-compatible replacement (Liberation Sans for a missing Arial) or the
/// family the configuration puts first (`resolve_family`,
/// `system_substitute`; [`FontDefaults::system_substitutes`] turns it off).
///
/// Cached per thread, keyed by the context's first `sans-serif` and `serif`
/// faces (unique per loaded collection, and changed by a claim on either
/// slot) and the stack, so a layout pays one lookup; [`set_font_defaults`]
/// drops the cache. A family
/// registered after a stack was cached as resolving to nothing leaves the
/// appended face behind the newly found one, which changes nothing it draws;
/// registration cannot make a resolving stack stop resolving.
pub fn parley_font_family(
    font_cx: &mut parley::FontContext,
    stack: &str,
) -> parley::style::FontFamily<'static> {
    use parley::style::FontFamily;
    use std::borrow::Cow;
    if stack.is_empty() {
        return FontFamily::Source(Cow::Borrowed(STACK_FALLBACK_GENERIC));
    }
    let collection = &mut font_cx.collection;
    let sans = collection.generic_families(GenericFamily::SansSerif).next();
    let serif = collection.generic_families(GenericFamily::Serif).next();
    let key = (sans, serif);
    if key == (None, None) {
        // No generic at all (wasm or an embed before any font is registered):
        // used as written, as before #2255, with no scan per call. Not
        // cached, because every such context would share the key.
        return FontFamily::Source(Cow::Owned(stack.to_owned()));
    }
    let cached = STACK_CACHE.with(|cache| {
        cache
            .borrow()
            .get(&key)
            .and_then(|stacks| stacks.get(stack).cloned())
    });
    let finished = match cached {
        Some(finished) => finished,
        None => {
            let finished = finish_stack(collection, stack);
            STACK_CACHE.with(|cache| {
                let mut cache = cache.borrow_mut();
                if cache.values().map(|m| m.len()).sum::<usize>() >= STACK_CACHE_LIMIT {
                    cache.clear();
                    SYSTEM_MATCH_CACHE.with(|cache| cache.borrow_mut().clear());
                }
                cache
                    .entry(key)
                    .or_default()
                    .insert(stack.to_owned(), finished.clone());
            });
            finished
        }
    };
    FontFamily::Source(Cow::Owned(finished.unwrap_or_else(|| stack.to_owned())))
}

/// [`parley_font_family`]'s answer for a non-empty `stack`, uncached:
/// `Some(rewritten stack)`, or `None` to use it as written.
fn finish_stack(collection: &mut Collection, stack: &str) -> Option<String> {
    let defaults = font_defaults();
    finish_stack_with(collection, stack, &defaults, &mut system_matcher(&defaults))
}

/// [`finish_stack`] with these defaults and this system matcher.
pub(super) fn finish_stack_with(
    collection: &mut Collection,
    stack: &str,
    defaults: &FontDefaults,
    system: &mut SystemMatcher<'_>,
) -> Option<String> {
    let (with_alternates, resolves) = with_alternates(collection, stack, system);
    if resolves {
        return with_alternates;
    }
    let base = with_alternates.as_deref().unwrap_or(stack);
    default_face(collection, defaults, system).map(|face| format!("{base}, {face}"))
}

/// `stack` with each missing named family that is drawn in another family
/// ([`resolve_family`]: a system substitute or an alternate) replaced by it
/// in its place (`Some` only when one was), and whether the result names a
/// family this collection has. Read the way parley reads it
/// (`parse_css_list`, stopping at the first parse error).
///
/// Past the first family that resolves, a name is checked by the name map
/// alone (`family_id`, which loads no faces) and only a missing one is
/// resolved: the rest cannot change, but a missing one is what a character
/// the first family lacks reaches, and Chrome looks it up the same way.
fn with_alternates(
    collection: &mut Collection,
    stack: &str,
    system: &mut SystemMatcher<'_>,
) -> (Option<String>, bool) {
    use parley::style::FontFamilyName;
    let mut items: Vec<String> = Vec::new();
    let mut changed = false;
    let mut resolves = false;
    for family in FontFamilyName::parse_css_list(stack).map_while(Result::ok) {
        match family {
            FontFamilyName::Named(name) => {
                let mut item = name.to_string();
                if !resolves || collection.family_id(&name).is_none() {
                    if let Some((_, replacement)) = resolve_family(collection, &name, system) {
                        resolves = true;
                        if let Some(replacement) = replacement {
                            changed = true;
                            item = replacement;
                        }
                    }
                }
                items.extend(quote_family(&item));
            }
            FontFamilyName::Generic(generic) => {
                resolves |= collection.generic_families(generic).next().is_some();
                items.push(generic.to_string());
            }
        }
    }
    (changed.then(|| items.join(", ")), resolves)
}

/// The default font a stack that resolves to nothing ends in, as a quoted
/// family name: the first family of this thread's [`FontDefaults::standard`]
/// this collection has (a named family, its system substitute or its
/// alternate, or a generic's first face), else the `sans-serif` slot's first face; `None` if neither exists.
fn default_face(
    collection: &mut Collection,
    defaults: &FontDefaults,
    system: &mut SystemMatcher<'_>,
) -> Option<String> {
    use parley::style::FontFamilyName;
    let mut id = None;
    for family in FontFamilyName::parse_css_list(&defaults.standard).map_while(Result::ok) {
        id = match family {
            FontFamilyName::Named(name) => installed_family(collection, &name, system),
            FontFamilyName::Generic(generic) => collection.generic_families(generic).next(),
        };
        if id.is_some() {
            break;
        }
    }
    let id = id.or_else(|| collection.generic_families(GenericFamily::SansSerif).next())?;
    collection.family_name(id).and_then(quote_family)
}

/// The families a text is shaped with: [`parley_font_family`]'s for the whole
/// text, and for each emoji-presentation cluster in it the same stack with
/// every generic replaced by its primary face (#1204).
///
/// Why: parley shapes a cluster with the Unicode `Emoji` property against the
/// stack and then the `emoji` generic, and a generic such as `sans-serif`
/// expands to the platform's whole list (fontconfig's trimmed sort list:
/// about 180 families on a Linux desktop). Its text faces cover many emoji —
/// DejaVu Sans has U+1F600, FreeSans U+2B1C — so they won the emoji ahead of
/// the `emoji` generic, and U+1F600 under `sans-serif` (and under the theme's
/// `DEFAULT_FONT_FAMILY`) was drawn as a monochrome text glyph.
///
/// Chrome 153 on the same host treats a generic as its one primary face and
/// keeps a named family in its place: U+1F600 is Noto Color Emoji under
/// `sans-serif`, DejaVu Sans under `'DejaVu Sans'`, and Segoe UI Emoji under
/// the theme's stack, which names it after `sans-serif`. That is what the
/// rewritten stack gives an emoji cluster: named families in order, each
/// generic as its primary face, then parley's `emoji` generic. An `emoji`
/// generic written in the stack is kept as it is.
///
/// Only an emoji-presentation cluster gets it ([`emoji_presentation_ranges`]).
/// A text-default `Emoji` character — the digits, `#`, `*`, ©, U+2764 alone —
/// keeps the stack as written, so #1198's digits stay in the text face, and
/// U+2764 is a text glyph as it is in Chrome.
pub struct TextFamily {
    family: parley::style::FontFamily<'static>,
    emoji: Option<(
        parley::style::FontFamily<'static>,
        Vec<std::ops::Range<usize>>,
    )>,
}

impl TextFamily {
    /// Push the families onto a ranged builder of `text` (the text this was
    /// made for): the stack as the default, the emoji stack over each
    /// emoji-presentation cluster.
    pub fn push_to<B: parley::style::Brush>(self, builder: &mut parley::RangedBuilder<'_, B>) {
        use parley::style::StyleProperty;
        builder.push_default(StyleProperty::FontFamily(self.family));
        if let Some((family, ranges)) = self.emoji {
            for range in ranges {
                builder.push(StyleProperty::FontFamily(family.clone()), range);
            }
        }
    }
}

/// [`TextFamily`] for `text` under the computed `stack`. Every ranged parley
/// layout rinch builds from a computed `font-family` takes its families from
/// here.
pub fn parley_text_family(
    font_cx: &mut parley::FontContext,
    stack: &str,
    text: &str,
) -> TextFamily {
    let family = parley_font_family(font_cx, stack);
    let ranges = emoji_presentation_ranges(text);
    let emoji = if ranges.is_empty() {
        None
    } else {
        emoji_stack(&mut font_cx.collection, &family).map(|f| (f, ranges))
    };
    TextFamily { family, emoji }
}

/// The family an emoji-presentation cluster under `stack` is shaped with, or
/// `None` when it is the stack itself (no generic other than `emoji` in it).
/// For a builder that pushes its text piece by piece (the IFC's tree
/// builder); see [`TextFamily`].
pub fn parley_emoji_font_family(
    font_cx: &mut parley::FontContext,
    stack: &str,
) -> Option<parley::style::FontFamily<'static>> {
    let family = parley_font_family(font_cx, stack);
    emoji_stack(&mut font_cx.collection, &family)
}

/// `family` with each generic but `emoji` replaced by the first family of its
/// slot (dropped when the slot is empty), then the `emoji` generic, then those
/// generics as written; `None` if it holds no generic but `emoji`.
fn emoji_stack(
    collection: &mut Collection,
    family: &parley::style::FontFamily<'_>,
) -> Option<parley::style::FontFamily<'static>> {
    use parley::style::{FontFamily, FontFamilyName};
    use std::borrow::Cow;
    let FontFamily::Source(source) = family else {
        return None;
    };
    let mut replaced: Vec<GenericFamily> = Vec::new();
    let mut out: Vec<FontFamilyName<'static>> = Vec::new();
    for name in FontFamilyName::parse_css_list(source).map_while(Result::ok) {
        match name {
            FontFamilyName::Generic(GenericFamily::Emoji) => {
                out.push(FontFamilyName::Generic(GenericFamily::Emoji));
            }
            FontFamilyName::Generic(generic) => {
                replaced.push(generic);
                let primary = collection.generic_families(generic).next();
                if let Some(name) = primary.and_then(|id| collection.family_name(id)) {
                    out.push(FontFamilyName::Named(Cow::Owned(name.to_owned())));
                }
            }
            FontFamilyName::Named(name) => {
                out.push(FontFamilyName::Named(Cow::Owned(name.into_owned())));
            }
        }
    }
    if replaced.is_empty() {
        return None;
    }
    // Then the `emoji` generic, then each replaced generic whole: the emoji
    // face wins over a generic's later text faces, and those faces stay
    // behind it as coverage. Without the tail, a cluster the first face and
    // the emoji face both lack fell to the script fallback, or to `.notdef`
    // where there is none (embed and wasm app fonts) — review of #1270.
    // parley appends `emoji` once more, which changes nothing.
    out.push(FontFamilyName::Generic(GenericFamily::Emoji));
    out.extend(replaced.into_iter().map(FontFamilyName::Generic));
    Some(FontFamily::List(Cow::Owned(out)))
}

/// The byte ranges of `text`'s emoji-presentation grapheme clusters, adjacent
/// ones merged: a cluster whose base has the `Emoji` property and that holds
/// U+FE0F (VARIATION SELECTOR-16), or one holding an `Emoji_Presentation`
/// character and no U+FE0E (VARIATION SELECTOR-15). U+FE0F after any other
/// base (`𝄞`, Thai `ก`) is no emoji variation sequence (UTS #51) and is text. That takes in a modifier sequence (`☝🏽`, whose modifier has
/// the property), a flag (regional indicators have it) and a keycap written
/// with U+FE0F; a keycap without it (`1⃣`) is text, as in Chrome.
///
/// Every `Emoji_Presentation` character and U+FE0F is at or above U+231A,
/// whose UTF-8 lead byte is 0xE2, so a text with no byte that high is answered
/// without segmenting it.
pub fn emoji_presentation_ranges(text: &str) -> Vec<std::ops::Range<usize>> {
    use icu_properties::CodePointSetData;
    use icu_properties::props::{Emoji, EmojiPresentation};
    let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
    if text.bytes().all(|b| b < 0xE2) {
        return ranges;
    }
    let presentation = CodePointSetData::new::<EmojiPresentation>();
    let emoji_property = CodePointSetData::new::<Emoji>();
    if !text
        .chars()
        .any(|c| c == '\u{fe0f}' || presentation.contains(c))
    {
        return ranges;
    }
    let segmenter = icu_segmenter::GraphemeClusterSegmenter::new();
    let mut start = 0;
    for end in segmenter.segment_str(text).skip(1) {
        let cluster = &text[start..end];
        let base_is_emoji = cluster
            .chars()
            .next()
            .is_some_and(|c| emoji_property.contains(c));
        let emoji = (base_is_emoji && cluster.contains('\u{fe0f}'))
            || (!cluster.contains('\u{fe0e}') && cluster.chars().any(|c| presentation.contains(c)));
        if emoji {
            match ranges.last_mut() {
                Some(last) if last.end == start => last.end = end,
                _ => ranges.push(start..end),
            }
        }
        start = end;
    }
    ranges
}

/// The generic an empty stack means, and whose primary face finishes a stack
/// that resolves to nothing when [`FontDefaults::standard`] resolves to
/// nothing too.
pub const STACK_FALLBACK_GENERIC: &str = "sans-serif";

/// `name` as a CSS string that parley's `parse_css_list` reads back as that
/// name, so a family name with spaces or commas survives. parley's parser has
/// no escapes, so the quote is one the name does not contain; a name holding
/// both quote characters cannot be written. Used for the face appended here
/// and for every name in a computed `font-family` (#1223).
pub(crate) fn quote_family(name: &str) -> Option<String> {
    let quote = ['"', '\''].into_iter().find(|q| !name.contains(*q))?;
    Some(format!("{quote}{name}{quote}"))
}

/// A `'static` family as one of any shorter lifetime, moving it as it is.
///
/// `FontFamily::List` holds a `Cow<'a, [FontFamilyName<'a>]>`, whose
/// lifetime is invariant (it is in the `ToOwned::Owned` projection), so a
/// `FontFamily<'static>` is no `FontFamily<'a>` by subtyping. Each variant's
/// own value is covariant, so taking it apart and putting it back together
/// shortens it without a copy. A span's properties carry `'a` since they
/// borrow the element's feature lists (#3382).
// Not a needless match: returning `family` itself does not compile (E0521).
#[allow(clippy::needless_match)]
pub(crate) fn shorten_family<'a>(
    family: parley::style::FontFamily<'static>,
) -> parley::style::FontFamily<'a> {
    use parley::style::FontFamily;
    use std::borrow::Cow;
    match family {
        FontFamily::Source(source) => FontFamily::Source(source),
        FontFamily::Single(name) => FontFamily::Single(name),
        FontFamily::List(Cow::Borrowed(list)) => FontFamily::List(Cow::Borrowed(list)),
        FontFamily::List(Cow::Owned(list)) => FontFamily::List(Cow::Owned(list)),
    }
}
