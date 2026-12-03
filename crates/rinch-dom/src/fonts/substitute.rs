use super::cache::{STACK_CACHE_LIMIT, SYSTEM_MATCH_CACHE};
use super::defaults::FontDefaults;
#[cfg(doc)]
use super::set_font_defaults;
use parley::fontique::{Collection, FamilyId, GenericFamily};

#[cfg(test)]
mod tests;

/// Blink's alternate family for `name`, tried when `name` itself is not
/// installed (`AlternateFamilyName`, `alternate_font_family.h`): Courier and
/// Courier New, Times and Times New Roman, Arial and Helvetica, each way
/// (Courier New to Courier except on Windows). ASCII case-insensitive.
///
/// Why (#2250): a mail stack such as `Helvetica Neue, Helvetica, Lucida
/// Grande, tahoma, verdana, arial, sans-serif` on a Linux host without
/// Helvetica is drawn in Arial by Chrome (166.53px, Arial's width), where
/// rinch fell through to Tahoma. Not fontconfig's best match: `fc-match
/// Helvetica` there is Nimbus Sans (165.77px), which Chrome does not use
/// (not a replacement it accepts, `system_substitute`).
pub fn alternate_family_name(name: &str) -> Option<&'static str> {
    let is = |s: &str| name.eq_ignore_ascii_case(s);
    if is("Courier") {
        Some("Courier New")
    } else if is("Courier New") && !cfg!(target_os = "windows") {
        Some("Courier")
    } else if is("Times") {
        Some("Times New Roman")
    } else if is("Times New Roman") {
        Some("Times")
    } else if is("Arial") {
        Some("Helvetica")
    } else if is("Helvetica") {
        Some("Arial")
    } else {
        None
    }
}

/// The family `name` is drawn in here, as [`resolve_family`] finds it.
pub(super) fn installed_family(
    collection: &mut Collection,
    name: &str,
    system: &mut SystemMatcher<'_>,
) -> Option<FamilyId> {
    resolve_family(collection, name, system).map(|(id, _)| id)
}

/// The family a named family `name` is drawn in, in Chrome's order, and the
/// name to write in its place (`None` when it is `name` itself):
///
/// 1. `name`, if this collection has it;
/// 2. else the family the system substitutes for `name`, where Chrome
///    accepts it ([`system_substitute`], #2336);
/// 3. else `name`'s [alternate](alternate_family_name), if the collection has
///    it, or else the system's substitute for the alternate.
///
/// That is Blink's order: `FontCache` asks the font manager for `name`, which
/// on Linux takes fontconfig's match when it is acceptable, and only when
/// that fails asks again for the alternate. So with Liberation Sans and
/// Nimbus Sans installed and no Arial, `Helvetica` is Liberation Sans:
/// fontconfig's Nimbus Sans is not acceptable for Helvetica, and Arial's
/// match, Liberation Sans, is (Chrome 156).
pub(super) fn resolve_family(
    collection: &mut Collection,
    name: &str,
    system: &mut SystemMatcher<'_>,
) -> Option<(FamilyId, Option<String>)> {
    if let Some(family) = collection.family_by_name(name) {
        return Some((family.id(), None));
    }
    if let Some(found) = substitute_family(collection, name, system) {
        return Some(found);
    }
    let alternate = alternate_family_name(name)?;
    if let Some(family) = collection.family_by_name(alternate) {
        return Some((family.id(), Some(alternate.to_owned())));
    }
    substitute_family(collection, alternate, system)
}

/// The system's substitute for a missing `name`, where Chrome accepts it,
/// with the family the collection has under that name.
fn substitute_family(
    collection: &mut Collection,
    name: &str,
    system: &mut SystemMatcher<'_>,
) -> Option<(FamilyId, Option<String>)> {
    let answer = system(collection, name)?;
    let substitute = system_substitute(name, &answer)?;
    let family = collection.family_by_name(substitute)?;
    Some((family.id(), Some(substitute.to_owned())))
}

/// What the system's font configuration answers for a family name: the
/// query's first family after the configuration's substitutions, and the
/// family names of the font it matches (fontique's
/// `Collection::system_family_match`, fontconfig's `FcConfigSubstitute` and
/// `FcFontMatch`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SystemMatch {
    pub(crate) configured: String,
    pub(crate) matched: Vec<String>,
}

/// Asks the system for a family name's [`SystemMatch`].
pub(crate) type SystemMatcher<'a> = dyn FnMut(&mut Collection, &str) -> Option<SystemMatch> + 'a;

/// The system matcher a layout uses: fontique's fontconfig query, asked once
/// per name ([`memoized`]), where `defaults` follow the system's substitutes,
/// else none. fontique answers on Linux and the BSDs only, so elsewhere this
/// finds nothing.
pub(super) fn system_matcher(
    defaults: &FontDefaults,
) -> impl FnMut(&mut Collection, &str) -> Option<SystemMatch> + use<> {
    gated(
        defaults,
        memoized(|collection: &mut Collection, name: &str| {
            let answer = collection.system_family_match(name)?;
            Some(SystemMatch {
                configured: answer.configured,
                matched: answer.matched,
            })
        }),
    )
}

/// `query`, remembered per thread by family name (ASCII case-insensitive),
/// negative answers included, and keyed like the stack cache by the
/// context's first `sans-serif` and `serif` faces.
///
/// Why (review of #2349): one `FcFontMatch` costs about 0.9 ms with 1,300
/// fonts installed, and mail and web stacks repeat the same missing names
/// (`-apple-system`, `'Segoe UI'`, `'Helvetica Neue'`) in many different
/// stacks. Asked per stack, 100 distinct stacks of 10 missing names took
/// 526–877 ms on the UI thread; asked per name, it is one query per name.
/// Cleared wherever the stack cache is ([`set_font_defaults`], its size
/// limit). A context with neither generic is not remembered, as in the stack
/// cache (every such context would share the key).
fn memoized<Q>(mut query: Q) -> impl FnMut(&mut Collection, &str) -> Option<SystemMatch> + use<Q>
where
    Q: FnMut(&mut Collection, &str) -> Option<SystemMatch>,
{
    move |collection: &mut Collection, name: &str| {
        let sans = collection.generic_families(GenericFamily::SansSerif).next();
        let serif = collection.generic_families(GenericFamily::Serif).next();
        let context = (sans, serif);
        if context == (None, None) {
            return query(collection, name);
        }
        let key = (context, name.to_ascii_lowercase());
        if let Some(hit) = SYSTEM_MATCH_CACHE.with(|cache| cache.borrow().get(&key).cloned()) {
            return hit;
        }
        let answer = query(collection, name);
        SYSTEM_MATCH_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() >= STACK_CACHE_LIMIT {
                cache.clear();
            }
            cache.insert(key, answer.clone());
        });
        answer
    }
}

/// `query`, or nothing where `defaults` turn system substitutes off.
fn gated<Q>(
    defaults: &FontDefaults,
    mut query: Q,
) -> impl FnMut(&mut Collection, &str) -> Option<SystemMatch> + use<Q>
where
    Q: FnMut(&mut Collection, &str) -> Option<SystemMatch>,
{
    let on = defaults.system_substitutes;
    move |collection: &mut Collection, name: &str| if on { query(collection, name) } else { None }
}

/// The name of the font the system matched for the family `name`, where
/// Chrome draws `name` in it, else `None` (Skia's
/// `SkFontConfigInterfaceDirect::isAcceptableMatch`, which Chrome on Linux
/// uses for every family it looks up).
///
/// fontconfig always matches *some* font, so Chrome accepts the match only
/// when one of its family names is
///
/// - the family the configuration put first (`configured`): an alias the
///   configuration prefers, such as a user's rule mapping Arial to another
///   family;
/// - `name` itself;
/// - or a metric-compatible replacement of `name` ([`metric_compatible`]):
///   Liberation Sans or Arimo for Arial, Liberation Serif or Tinos for Times
///   New Roman, and so on.
///
/// `sans`, `serif` and `monospace` written as family names (and an empty
/// name) accept any match, as Chrome's fixed-width default `Monospace` does.
///
/// Measured in Chrome 156 on a host with Liberation and no msttcorefonts
/// (#2336): `Arial` is drawn in Liberation Sans, `Times New Roman` in
/// Liberation Serif, `Courier New` in Liberation Mono, `'MS PGothic'` in
/// Noto Sans CJK JP, and a family a configuration rule *prepends* in front
/// of a name is drawn for it; but `Calibri` without Carlito, `Georgia`, and a
/// family a rule only *appends* (fontconfig's `fc-match` answer) are not:
/// the list moves on to its next family.
pub(crate) fn system_substitute<'m>(name: &str, answer: &'m SystemMatch) -> Option<&'m str> {
    let any = name.is_empty()
        || ["sans", "serif", "monospace"]
            .iter()
            .any(|g| name.eq_ignore_ascii_case(g));
    if any {
        return answer.matched.first().map(String::as_str);
    }
    answer
        .matched
        .iter()
        .find(|m| {
            m.eq_ignore_ascii_case(&answer.configured)
                || m.eq_ignore_ascii_case(name)
                || metric_compatible(name, m)
        })
        .map(String::as_str)
}

/// Whether `a` and `b` are metric-compatible replacements for each other in
/// Chrome's table (Skia's `GetFontEquivClass`, `SkFontConfigInterface_direct`):
/// both in one of its classes. ASCII case-insensitive, as Skia's `strcasecmp`
/// is.
pub fn metric_compatible(a: &str, b: &str) -> bool {
    let class = |name: &str| {
        METRIC_COMPATIBLE
            .iter()
            .position(|class| class.iter().any(|n| n.eq_ignore_ascii_case(name)))
    };
    let a = class(a);
    a.is_some() && a == class(b)
}

/// Chrome's metric-compatible classes (Skia's `kFontEquivMap`): the
/// families each class may draw in each other's place. A name may be in more
/// than one class (Noto Serif CJK JP is both MS PMincho's and MS Mincho's);
/// as in Skia, its first class is the one it is judged by.
const METRIC_COMPATIBLE: &[&[&str]] = &[
    &["Arial", "Arimo", "Liberation Sans"],
    &["Times New Roman", "Tinos", "Liberation Serif"],
    &["Courier New", "Cousine", "Liberation Mono"],
    &["Symbol", "Symbol Neu"],
    // MS PGothic
    &[
        "MS PGothic",
        "\u{ff2d}\u{ff33} \u{ff30}\u{30b4}\u{30b7}\u{30c3}\u{30af}",
        "Noto Sans CJK JP",
        "IPAPGothic",
        "MotoyaG04Gothic",
    ],
    // MS Gothic
    &[
        "MS Gothic",
        "\u{ff2d}\u{ff33} \u{30b4}\u{30b7}\u{30c3}\u{30af}",
        "Noto Sans Mono CJK JP",
        "IPAGothic",
        "MotoyaG04GothicMono",
    ],
    // MS PMincho
    &[
        "MS PMincho",
        "\u{ff2d}\u{ff33} \u{ff30}\u{660e}\u{671d}",
        "Noto Serif CJK JP",
        "IPAPMincho",
        "MotoyaG04Mincho",
    ],
    // MS Mincho
    &[
        "MS Mincho",
        "\u{ff2d}\u{ff33} \u{660e}\u{671d}",
        "Noto Serif CJK JP",
        "IPAMincho",
        "MotoyaG04MinchoMono",
    ],
    // SimSun
    &[
        "Simsun",
        "\u{5b8b}\u{4f53}",
        "Noto Serif CJK SC",
        "MSung GB18030",
        "Song ASC",
    ],
    // NSimSun
    &[
        "NSimsun",
        "\u{65b0}\u{5b8b}\u{4f53}",
        "Noto Serif CJK SC",
        "MSung GB18030",
        "N Song ASC",
    ],
    // SimHei
    &[
        "Simhei",
        "\u{9ed1}\u{4f53}",
        "Noto Sans CJK SC",
        "MYingHeiGB18030",
        "MYingHeiB5HK",
    ],
    // PMingLiU
    &[
        "PMingLiU",
        "\u{65b0}\u{7d30}\u{660e}\u{9ad4}",
        "Noto Serif CJK TC",
        "MSung B5HK",
    ],
    // MingLiU
    &[
        "MingLiU",
        "\u{7d30}\u{660e}\u{9ad4}",
        "Noto Serif CJK TC",
        "MSung B5HK",
    ],
    // PMingLiU_HKSCS
    &[
        "PMingLiU_HKSCS",
        "\u{65b0}\u{7d30}\u{660e}\u{9ad4}_HKSCS",
        "Noto Serif CJK TC",
        "MSung B5HK",
    ],
    // MingLiU_HKSCS
    &[
        "MingLiU_HKSCS",
        "\u{7d30}\u{660e}\u{9ad4}_HKSCS",
        "Noto Serif CJK TC",
        "MSung B5HK",
    ],
    &["Cambria", "Caladea"],
    &["Calibri", "Carlito"],
];
