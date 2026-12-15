//! The tree builder's own invariants.

use super::*;

/// [`SCOPE_NAMES`] is exactly the names [`is_special`] and
/// [`is_foreign`] accept: a name missing from it would be invisible to
/// a tag that looks past [`MAX_SCAN`] open elements.
#[test]
fn scope_names_are_the_special_and_foreign_elements() {
    for name in SCOPE_NAMES {
        assert!(is_special(name) || is_foreign(name), "{name}");
    }
    // Every HTML element name, and the foreign ones: opening one that is
    // special and not listed trips the assertion in `open`.
    let all = "a abbr acronym address applet area article aside audio b base basefont bdi bdo \
               bgsound big blink blockquote body br button canvas caption center cite code col \
               colgroup data datalist dd del details dfn dialog dir div dl dt em embed fieldset \
               figcaption figure font footer form frame frameset h1 h2 h3 h4 h5 h6 head header \
               hgroup hr html i iframe img input ins kbd keygen label legend li link listing \
               main map mark marquee menu meta meter nav nobr noembed noframes noscript object \
               ol optgroup option output p param picture plaintext pre progress q rb rp rt rtc \
               ruby s samp script search section select slot small source span strike strong \
               style sub summary sup table tbody td template textarea tfoot th thead time title \
               tr track tt u ul var video wbr xmp svg math foreignobject desc annotation-xml";
    let mut listed = 0;
    for name in all.split_whitespace() {
        if is_special(name) || is_foreign(name) {
            assert!(SCOPE_NAMES.contains(&name), "{name}");
            listed += 1;
        }
        HtmlFragmentParser::new(&format!("<{name}>x")).parse();
    }
    assert_eq!(listed, SCOPE_NAMES.len());
}
