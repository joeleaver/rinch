//! Declaration-level arithmetic on an element's inline `style` attribute.
//!
//! An element's inline style has more than one author. A component writes its
//! own declarations from `render` — every custom property it publishes to its
//! stylesheet travels that way — and the caller can then hand it a `style:`
//! prop, and a style shorthand (`p:`, `mt:`, `w:` …) is a third. The `style:`
//! prop used to be applied by writing the whole attribute, which erased the
//! other two (issue #647).
//!
//! [`StyleProp`] applies one author's declarations **over** whatever is already
//! there, last-wins per property, and remembers enough to take them off again
//! on a re-run without disturbing anyone else's.
//!
//! "Per property" is CSS's own notion of one property, not a string match:
//! names are folded with [`normalize_property_name`], so `COLOR` and `color`
//! are one and `--Foo` and `--foo` are two (#711).
//!
//! **The fold reaches a name iff that name came through the parser.**
//! `StyleProp`'s memory of what it wrote and the declarations already on the
//! node both did, so neither restates the rule. A name a caller hands
//! `set_style` did **not** — it never passes through [`split_declarations`] —
//! so the three sites that compare one call [`normalize_property_name`]
//! themselves: `RinchDocument::merged_inline_style`,
//! `MockDomDocument::set_style` and
//! `rinch-dom`'s `paint::contenteditable::get_style_property`. A new by-name
//! consumer has to ask which side its name comes from, and call the function
//! if the answer is "a caller". Dropping any one of those three calls is a
//! mutant the suite kills, which is the same statement in a form that fails.
//!
//! It works by rewriting the whole attribute from its own parsed contents,
//! rather than by handing each declaration to
//! [`set_style`](super::NodeHandle::set_style). That is one code path for both
//! backends, and it carries `!important` with no special handling, which the
//! per-declaration route would need: measured in Chrome 150,
//! `el.style.setProperty("color", "red !important")` is a **no-op** (the value
//! does not parse; the attribute stays absent), while
//! `el.setAttribute("style", "color: red !important")` keeps it and
//! `getPropertyPriority("color")` answers `"important"`. A per-declaration
//! route *can* carry a priority — `setProperty("color", "red", "important")`
//! works, also measured — but only by splitting it out of the value first,
//! which means a second CSS parser in the write path and a third rule about
//! where priority lives. The same probe is where the web half of the bug was
//! confirmed: `setAttribute("style", …)` replaces the whole declaration block
//! there too, so `rinch-web` had this defect identically.

use std::borrow::Cow;

mod scan;
mod style_prop;
#[cfg(test)]
mod style_prop_tests;
#[cfg(test)]
mod tests;

use scan::{Scanner, mask_comments, split_top_level, strip_comments, top_level_colon};
pub use style_prop::StyleProp;

/// Split an inline-style string into its `(property, value)` declarations.
///
/// Quote- and bracket-aware: a `;` or `:` inside `"…"`, `'…'` or `url(…)` is
/// part of the value, not a separator. That matters for the shape that reaches
/// inline styles most often — a `background-image:
/// url("data:image/svg+xml;base64,…")`, whose value carries both. A `\` escapes
/// the byte after it, so `url(http://a/x\)y;z.png)` is one token too.
///
/// `/* … */` comments are removed first — from a property name as readily as a
/// value, and each leaves a **space**, since a comment ends the token before it.
/// Two places CSS does not see one, so neither does this: inside a string, and
/// inside an unquoted `url(…)`. See `strip_comments`.
///
/// **A custom property's value is the one place a comment is not simply
/// removed (#713).** CSSOM stores a custom property's value as the raw token
/// text, trimmed of leading/trailing whitespace — comments included — but
/// with an *interior* comment kept verbatim, because nothing retokenizes a
/// `var()` substitution value for serialisation the way an ordinary property's
/// value is reconstructed from its parsed tokens. Measured in Chrome 150:
/// `--x: 1px /* c */ 2px` reads back as `"1px /* c */ 2px"` (the comment
/// survives, byte for byte) while `--x: /* c */red` reads back as `"red"` (a
/// *leading* comment is trimmed like whitespace, and so is a trailing one, by
/// the same rule). An ordinary property gets no such treatment — `color: red
/// /* c */ blue` still loses its comment to a single space, same as any other
/// declaration — only a name starting with `--` does. `mask_comments` is
/// what makes the leading/trailing trim exact: it stands in for
/// `strip_comments` but keeps every comment's **length**, so a custom
/// property's value can be located by trimming the masked (comment-as-spaces)
/// text and slicing the *same byte range* out of the untouched original —
/// trimming removes a leading or trailing comment (it reads as whitespace)
/// while leaving an interior one exactly as the author wrote it.
///
/// **Property names are compared ASCII case-insensitively** and come out
/// lowercased, because that is what CSS does with them — `COLOR` and `color`
/// are one property, and `MARGIN-left: 7px` serialises through Chrome 150's
/// CSSOM as `margin-left: 7px` (#711). A **custom property** is the exception
/// and stays exactly as written: `--Foo` and `--foo` are two properties, in
/// Chrome and here. See [`normalize_property_name`].
///
/// A property declared twice collapses the way CSSOM collapses it: the earlier
/// declaration is dropped and the **last** one keeps its own position — but
/// the value that survives is the **important** one where the two disagree,
/// which is not always the last. Both halves are measured in Chrome 150:
/// `margin: 1px; color: red !important; gap: 2px; color: blue` serialises as
/// `margin: 1px; gap: 2px; color: red !important`, so the slot moved to the
/// end while the value stayed at the first declaration's. Two importants
/// collapse to the last, as two plain ones do.
///
/// **Where that stops being CSSOM's rule (#722):** this collapse is *syntactic*
/// and a browser's is *post-validity*. Blink drops an invalid declaration when it
/// parses it, so the duplicate never competes — `color: notacolor !important;
/// color: blue` and `color: red !important !important; color: blue` both
/// compute blue in Chrome 150, where rinch keeps the important declaration,
/// Stylo then rejects it, and the property falls to its initial value. The
/// deviation is older than the priority arm (`color: blue; color: notacolor`
/// has always diverged the same way) but the arm widened it, since the
/// unconditional collapse used to discard those two for the wrong reason.
/// Closing it means deciding validity here, which this parser deliberately does
/// not do — it keeps values verbatim and leaves every question about them to
/// Stylo, so it is **#722** rather than something to patch here. Pinned by
/// `inline_style_case_tests::a_duplicate_collapses_before_validity_not_after`,
/// which flips when #722 is closed.
///
/// Measured in Chrome 150, because the position is not cosmetic. For
/// `margin: 1px; color: red; gap: 2px; color: blue`, `style.cssText` is
/// `margin: 1px; gap: 2px; color: blue;` — `color` at the *last* position, not
/// the first. (The attribute itself reads back as the author wrote it until
/// something touches the CSSOM, so `getAttribute` is not where the collapse
/// shows.) It is behaviourally observable wherever a shorthand and one of its
/// longhands are involved: Chrome gives `inset: 0px; left: 25px; inset: 4px` a
/// computed `left` of `4px`, because the surviving `inset` sits after the
/// `left` it overrides — where collapsing at the first position gives
/// `inset: 4px; left: 25px` and a computed `left` of `25px`.
///
/// **This is the whole workspace's inline-style parser** (#670).
/// `RinchDocument::set_styles` and `MockDomDocument::set_style` both split and
/// re-join with this pair, so an attribute is collapsed the same way whoever
/// rewrites it. `rinch-dom` used to keep its own `parse_style_string`, which
/// split on a bare `;`/`:` and collapsed at the *first* position — so a
/// `url(data:…)` already in the attribute was destroyed by the next unrelated
/// `set_style`, and a duplicate that survived this module's **verbatim** path
/// (which passes the author's string through unchanged) was collapsed the
/// other way as soon as a second author touched the node. Both are gone;
/// `rsx_style_prop::a_duplicate_in_a_style_prop_collapses_the_same_way_for_
/// the_other_author` is what pins the two authors agreeing, at Chrome's value.
///
/// Not every `;`-splitter in the workspace is this one: a few *read-only*
/// lookups still scan a style string for one property
/// (`rinch-editor-core`'s `serialize::html::parse_style`,
/// `rinch-visual-test`'s `strip_css_variables`), in crates that do not depend
/// on `rinch-core`. They cannot destroy a value — nothing round-trips through
/// them — and are **Refs #705**.
///
/// A part with no top-level `:`, or an empty property name, is dropped — it is
/// not a declaration.
///
/// Values are kept verbatim, `!important` included, so a round trip through
/// [`serialize_declarations`] preserves what the author wrote.
///
/// **This collapse is syntactic, not post-validity (#722).** It decides which
/// of two same-named declarations keeps the slot from the text alone — it has
/// no Stylo and no cascade, so it cannot tell a valid declaration from one
/// that will be rejected. A browser's CSSOM collapse runs *after* validity: an
/// invalid declaration (`color: notacolor`, or a value broken by a doubled
/// `!important`) is dropped while parsing and never competes for the slot at
/// all. Where both candidates are valid the two answers agree (nothing to
/// reject, so the position/priority rule this function applies is exactly
/// Chrome's), which is every case this function's own tests measure. Where
/// one candidate is invalid they can diverge: `color: notacolor !important;
/// color: blue` collapses to the (important, syntactically-first-wins-the-tie)
/// invalid declaration here, and Stylo then rejects it outright, leaving the
/// property at its initial value — black — where Chrome computes blue.
///
/// Closing that gap needs a parser that knows validity, which lives only in
/// Stylo (or a browser's CSSOM) — not in this crate. [`split_declarations_keeping_duplicates`]
/// is the other half: it skips this collapse entirely, so a caller that can
/// feed its *result* to that validity-aware parser (rinch-dom's
/// `merged_inline_style`, which hands the re-joined string to Stylo) lets the
/// cascade pick the winner the way a browser would, duplicates and all. A
/// caller with no such parser downstream — `StyleProp`'s composition
/// bookkeeping, `MockDomDocument`, the read-only scanners in #705 — has no way
/// to ask the question either, so this collapsed form is what they keep using.
/// `StyleProp::apply` collapses only the properties it writes or takes back
/// ([`collapse_declarations_where`]) and leaves every other duplicate in the
/// string it writes, so Stylo decides those (#1355).
pub fn split_declarations(css: &str) -> Vec<(String, String)> {
    let mut decls = split_declarations_keeping_duplicates(css);
    collapse_declarations_where(&mut decls, |_| true);
    decls
}

/// [`split_declarations`]'s syntactic collapse, applied in place to the
/// properties `collapse` answers `true` for; every other property keeps each
/// of its declarations where it stands.
///
/// For a collapsed property the slot is the **last** declaration's and the
/// value is the `!important` one where the two disagree (#670, #711). A
/// caller that writes or removes a property has an unambiguous answer for it,
/// so collapsing just that name is safe; a property it does not touch is left
/// for a validity-aware parser to decide (#722, #1355).
pub fn collapse_declarations_where(
    decls: &mut Vec<(String, String)>,
    mut collapse: impl FnMut(&str) -> bool,
) {
    let mut out: Vec<(String, String)> = Vec::with_capacity(decls.len());
    for (name, value) in decls.drain(..) {
        if collapse(&name)
            && let Some(at) = out.iter().position(|(k, _)| *k == name)
        {
            let (_, displaced) = out.remove(at);
            // The slot moves to the last declaration's position either way;
            // only the *value* is decided by priority. `is_important` is not
            // comment-aware (nothing here needs it to be, ordinarily — see
            // its own doc), so a custom property's possibly-commented raw
            // value is checked through `strip_comments`, which already knows
            // how to look past one (including the `url(...)` exemption); a
            // comment-free value — every non-custom one — passes through
            // that call unchanged (its fast path borrows, no-op).
            let mut value = value;
            if is_important(&strip_comments(&displaced)) && !is_important(&strip_comments(&value)) {
                value = displaced;
            }
            out.push((name, value));
        } else {
            out.push((name, value));
        }
    }
    *decls = out;
}

/// [`split_declarations`] with its duplicate-property collapse switched off:
/// every declaration comes back, verbatim, in the order it was written,
/// including a repeated property name.
///
/// This is the half of **#722** `rinch-core` *can* give a caller: it cannot
/// decide which of two same-named declarations is valid (that needs Stylo or
/// a browser's CSSOM, neither of which this crate depends on), so instead of
/// guessing it hands every candidate back and lets whatever parses the
/// re-joined string decide. `rinch-dom`'s `merged_inline_style` is the
/// intended caller: it uses this to read the properties it is *not* touching
/// this call back out of the existing attribute untouched, duplicates and
/// all, so a `set_style`/`set_styles` call that leaves `color` alone does not
/// collapse someone else's ambiguous `color: notacolor !important; color:
/// blue` before Stylo ever sees it. A property this call *is* writing gets an
/// unambiguous new value supplied by the caller, so collapsing every existing
/// occurrence of just that one name to the single new value is correct (no
/// validity question is left to answer) — that collapse is the merge
/// function's own job, not this parser's.
///
/// Same tokenizing as `split_declarations` — comments, quotes, `url(…)`
/// brackets, custom-property verbatim recovery, case folding — only the
/// per-name collapse at the end is skipped.
pub fn split_declarations_keeping_duplicates(css: &str) -> Vec<(String, String)> {
    let stripped = strip_comments(css);
    // Comments the same length as the ones they replace, so a byte offset
    // found in `masked` names the identical byte in `css` — see the
    // `mask_comments` doc. Only consulted for a custom property's value.
    let masked = mask_comments(css);
    let masked_base = masked.as_ptr() as usize;
    let masked_parts = split_top_level(&masked);
    let mut out: Vec<(String, String)> = Vec::new();
    for (part, masked_part) in split_top_level(&stripped).into_iter().zip(masked_parts) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let Some(colon) = top_level_colon(part) else {
            continue;
        };
        let name = part[..colon].trim();
        let mut value = part[colon + 1..].trim().to_string();
        if name.is_empty() {
            continue;
        }
        let name = normalize_property_name(name);

        // Custom property: recover the verbatim value (comments and all)
        // from the length-preserving masked copy, trimmed the same way —
        // trimming eats a leading or trailing comment (it reads as
        // whitespace in the masked text) while leaving an interior one
        // exactly where the byte offsets say it is in `css`.
        if name.starts_with("--")
            && let Some(mc) = top_level_colon(masked_part)
        {
            let masked_value = masked_part[mc + 1..].trim();
            value = if masked_value.is_empty() {
                String::new()
            } else {
                let start = masked_value.as_ptr() as usize - masked_base;
                css[start..start + masked_value.len()].to_string()
            };
        }

        out.push((name.into_owned(), value));
    }
    out
}

/// A property name as CSS compares it: ASCII-lowercased, unless it is a
/// **custom property**.
///
/// CSS property names are ASCII case-insensitive (css-syntax-3 tokenises them
/// as identifiers and every consumer matches them that way), so `COLOR` and
/// `color` are one property and the two cannot both be declared. Custom
/// properties are case-**sensitive** by css-variables-1 §2, which is not a
/// quirk to be normalised away: a design system may legitimately publish
/// `--Foo` and `--foo` as two variables. Measured in Chrome 150,
/// `style="--Foo: 1px; --foo: 2px"` has `length === 2` and
/// `setProperty("--Foo", …)` on a block already holding `--foo` adds a second
/// entry rather than overwriting the first.
///
/// This is the rule for **both** ends of an inline style: the names
/// [`split_declarations`] parses out of an attribute, and the name a caller
/// hands `set_style`. CSSOM lowercases at both too — `setProperty("COLOR",
/// "green")` on an empty block gives `cssText === "color: green;"` and
/// `length === 1`, also measured — and if only one end normalised, a
/// `set_style("COLOR", …)` would add a second declaration of a property the
/// block already had.
///
/// The common case (already lowercase) borrows.
pub fn normalize_property_name(name: &str) -> Cow<'_, str> {
    if name.starts_with("--") || !name.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Borrowed(name)
    } else {
        Cow::Owned(name.to_ascii_lowercase())
    }
}

/// Whether a declaration value ends in a **top-level** `!important`.
///
/// Expects comments already stripped (as [`split_declarations`] leaves a
/// non-custom value). Public for rinch-dom's merge, which asks it of a value
/// before it pays for a Stylo parse (#1298).
///
/// "Top-level" is `Scanner`'s rule, and it is what keeps
/// `content: "a !important"` an ordinary declaration — measured in Chrome 150,
/// which serialises that pair back as `content: "a !important"; color: blue`
/// with the `color` still overridable. `url(x)!important` is important, because
/// the `!` is outside the brackets; `url(a!important)` is not.
///
/// The spelling is loose on both sides of the word, as CSS is: `red!important`,
/// `red ! IMPORTANT` and `red !ImPoRtAnT` are all important (the last two
/// measured). Comments are gone before this runs, and each left a space, so a
/// `red /*c*/ !important` has already become `red   !important`.
pub fn is_important(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut scanner = Scanner::new();
    let mut bang = None;
    for i in 0..bytes.len() {
        if scanner.step(bytes, i) && bytes[i] == b'!' {
            bang = Some(i);
        }
    }
    bang.is_some_and(|at| value[at + 1..].trim().eq_ignore_ascii_case("important"))
}

/// Render declarations back into an inline-style string.
///
/// The spelling matches what `RinchDocument::set_styles` writes — `"a: 1; b: 2"`
/// — so a node whose style has been touched by both reads the same either way.
pub fn serialize_declarations(decls: &[(String, String)]) -> String {
    decls
        .iter()
        .map(|(k, v)| format!("{}: {}", k, v))
        .collect::<Vec<_>>()
        .join("; ")
}

/// The declarations of `css`, borrowed, **if `css` is already in the form
/// [`serialize_declarations`] writes**: `name: value` pairs joined by `"; "`,
/// names as [`normalize_property_name`] leaves them, nothing to trim, no
/// comment, no empty part or value. `None` for anything else, which is not a
/// verdict on the style, only that this cheap reading does not apply.
///
/// For such a string, `serialize_declarations(&split_declarations_keeping_duplicates(css))`
/// is `css` again, and these are its pairs in order, without the allocation
/// of either. It is what lets `RinchDocument::set_styles` see that a write
/// leaves the attribute as it is before it pays for a merge (#3389): every
/// attribute rinch itself writes is in this form.
pub fn canonical_declarations(css: &str) -> Option<CanonicalDeclarations<'_>> {
    if css.is_empty() || css.contains("/*") {
        return None;
    }
    let declarations = CanonicalDeclarations { rest: Some(css) };
    let mut check = declarations.clone();
    while let Some(part) = check.next_part() {
        part?;
    }
    Some(declarations)
}

/// The pairs of a style string in [`serialize_declarations`]'s own form; see
/// [`canonical_declarations`].
#[derive(Clone, Debug)]
pub struct CanonicalDeclarations<'a> {
    /// What is left to read; `None` once the last declaration is read.
    rest: Option<&'a str>,
}

impl<'a> CanonicalDeclarations<'a> {
    /// The next part as a pair, `Some(None)` where it is not in the
    /// serialised form, `None` past the end.
    fn next_part(&mut self) -> Option<Option<(&'a str, &'a str)>> {
        let rest = self.rest?;
        let bytes = rest.as_bytes();
        let mut scanner = Scanner::new();
        let end = (0..bytes.len()).find(|&i| scanner.step(bytes, i) && bytes[i] == b';');
        let part = match end {
            Some(at) => {
                // The serialiser's separator is exactly `"; "`.
                self.rest = rest[at + 1..].strip_prefix(' ');
                if self.rest.is_none() {
                    return Some(None);
                }
                &rest[..at]
            }
            None => {
                self.rest = None;
                rest
            }
        };
        Some(Self::pair(part))
    }

    /// `name: value`, each already trimmed, normalised and non-empty.
    fn pair(part: &'a str) -> Option<(&'a str, &'a str)> {
        let colon = top_level_colon(part)?;
        let name = &part[..colon];
        let value = part[colon + 1..].strip_prefix(' ')?;
        let trimmed = |s: &str| !s.is_empty() && s.trim() == s;
        let normalised = matches!(normalize_property_name(name), Cow::Borrowed(_));
        (trimmed(name) && trimmed(value) && normalised).then_some((name, value))
    }
}

impl<'a> Iterator for CanonicalDeclarations<'a> {
    /// A `(name, value)` pair, in the order written.
    type Item = (&'a str, &'a str);

    fn next(&mut self) -> Option<Self::Item> {
        // Every part is a pair: `canonical_declarations` read them all first.
        self.next_part().flatten()
    }
}
