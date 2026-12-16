//! The User-Agent stylesheet.

use super::RinchDocument;
use servo_arc::Arc as ServoArc;
use style::context::QuirksMode;

impl RinchDocument {
    /// Load the User-Agent stylesheet with default display values for HTML elements.
    /// Without this, all elements default to display: inline in Stylo.
    pub(super) fn load_ua_stylesheet(&mut self) {
        use style::media_queries::MediaList;
        use style::stylesheets::{
            AllowImportRules, DocumentStyleSheet, Origin, Stylesheet, UrlExtraData,
        };

        // Basic UA stylesheet defining block-level elements
        // Note: Stylo's initial border-width is 'medium' (3px), so we reset it to 0
        let ua_css = r#"
            * {
                border-width: 0;
            }

            /* #3277: Chrome takes `color-scheme: normal` as light only, but
               servo's Device answers the preferred scheme for an element
               whose `color-scheme` names neither. Light here keeps a page
               that never names a scheme light under a dark preference
               (`light-dark()`, `Canvas`…); `color-scheme: light dark` on the
               page follows it (`crate::color_scheme`). */
            :root {
                color-scheme: light;
            }

            html, body, div, section, article, aside, header, footer, main, nav,
            h1, h2, h3, h4, h5, h6, p, blockquote, pre, figure, figcaption,
            ul, ol, menu, dir, dl, dt, dd, form, fieldset, legend, hr,
            address, details, summary {
                display: block;
            }

            /* #725: `li` is `display: list-item`, not plain `block` — the
               only thing that makes `resolve_list_marker` draw a marker for
               it at all (it reads Stylo's `Display::is_list_item`). Its box
               lays out as a `block` one does: `DisplayValue::ListItem` maps
               to `taffy::Display::Block` and `DisplayMode::Block`. */
            li {
                display: list-item;
            }

            head, style, script, link, meta, title, noscript {
                display: none;
            }

            span, a, em, strong, b, i, u, s, sub, sup, small, mark, abbr, cite,
            code, kbd, samp, var, q, dfn, time, label, br, wbr {
                display: inline;
            }

            /* The `dir` attribute (HTML's rendering section, #2588): an
               explicit `ltr`/`rtl` sets `direction`, and every `dir`
               isolates its element, as do `<bdi>` and `<output>`; `<bdo>`
               overrides. `dir=auto` (and a `<bdi>` with no `dir`) takes its
               `direction` from its text's first strong letter, which is not
               a rule: the cascade maps it as a presentational hint
               (`legacy_hints::auto_direction`, #2272). A `<textarea>` or
               `<pre>` with `dir=auto` is `plaintext`, as in Chrome, so each
               of its paragraphs takes its own. (HTML also isolates `div`, `p`
               and the other block elements; that only shows when one is made
               `display: inline`, and is left out.) */
            [dir=ltr i] {
                direction: ltr;
            }
            [dir=rtl i] {
                direction: rtl;
            }
            bdi, output, [dir] {
                unicode-bidi: isolate;
            }
            textarea[dir=auto i], pre[dir=auto i] {
                unicode-bidi: plaintext;
            }
            bdo, bdo[dir] {
                unicode-bidi: isolate-override;
            }

            /* `bolder`, not `bold`: the HTML Standard's rule and Chrome's.
               A `<strong>` is one step heavier than its parent, by CSS Fonts'
               relative-weight table (under 350: 400; under 550: 700; under
               900: 900), so inside a bold heading it is 900, and under a 300
               parent it is 400. `bold` gave 700 everywhere, the same answer
               only under a parent of 350 to 549. Where a family has a face
               heavier than its bold (a host whose Arial includes Arial Black),
               a `<strong>` in a bold heading takes that face, as in Chrome. */
            strong, b {
                font-weight: bolder;
            }

            em, i {
                font-style: italic;
            }

            /* The heading scale, verbatim from the HTML Standard's rendering
               section and measured against Chrome 150 (issue #627). rinch used
               to name h1–h6 only in the `display: block` rule above, so a bare
               `<h1>` computed 16px/400/no-margin — body text — while `rinch-web`
               ran on the browser's own UA sheet and rendered a heading. That
               divergence is the defect; these are the browser's numbers.

               `em`, not px, at both sites and deliberately: the scale is
               relative to the *inherited* size (an `<h1>` in a 32px container is
               64px), and an `em` in `margin` resolves against the element's
               **own** computed font-size, so an author `font-size` moves the
               margins with it — `<h1 style="font-size: 12px">` gets 8.04px of
               margin in Chrome, not 21.44px. Both facts are invisible at the
               default root size, where 2em is exactly 32px and 0.67em of either
               font-size is exactly 21.44px; `ua_heading_typography_tests` samples
               off that fixed point.

               Cascade rules, never a post-cascade patch — #616/#618 deleted the
               tag fixup that used to stamp `font-weight` after the cascade,
               precisely because an author `font-weight: normal` could not beat
               it. An author declaration beats these, which is the #616
               handshake `an_author_declaration_beats_the_new_ua_heading_rules`
               pins. */
            h1 { font-size: 2em;    margin-block: 0.67em; }
            h2 { font-size: 1.5em;  margin-block: 0.83em; }
            h3 { font-size: 1.17em; margin-block: 1em; }
            h4 { font-size: 1em;    margin-block: 1.33em; }
            h5 { font-size: 0.83em; margin-block: 1.67em; }
            h6 { font-size: 0.67em; margin-block: 2.33em; }

            h1, h2, h3, h4, h5, h6 {
                font-weight: bold;
            }

            /* A `<th>` is bold, and centred under a parent of no alignment.

               `font-weight` is plainly real. `text-align` is real as a computed
               value everywhere, and takes visible effect wherever the cell is
               given a block display — which the rich-text editor does
               (`rinch-editor-view/src/styles.rs`: `td, th { display: block }`).
               On a *default* `<th>` it is inert, because rinch reads alignment
               from the IFC root and a `display: inline` cell establishes no
               inline formatting context.

               **`-moz-center-or-inherit`, not `center`, and the difference is
               observable.** The HTML Standard makes this rule conditional — it
               matches "th elements that have a parent node whose computed value
               for the 'text-align' property is its initial value" — so a `<th>`
               under an alignment its parent actually declares must *inherit*
               that, not be re-centred. Chrome implements the condition as its
               own private `-internal-center`; measured in Chrome 150, a `<th>`
               under a `text-align: right` ancestor computes `right`, under
               `justify` computes `justify`, and — the case that pins the wording
               — a `<th>` in a `<table style="text-align: start">` inside a
               `text-align: right` div computes `center` again, because the
               condition is on the **parent node**, not on any ancestor.

               Stylo 0.11 carries exactly this value (`MozCenterOrInherit`, whose
               own doc comment quotes the same spec paragraph). It is not
               gecko-gated, and it parses whenever `chrome_rules_enabled()` — i.e.
               for any non-author origin, which this sheet is
               (`Origin::UserAgent`, below). **An author stylesheet cannot use it**
               and will have the declaration dropped; that asymmetry is the whole
               reason the value exists.

               Spelling it `center` instead is a silent, *unconditional* centring
               that matches Chrome only where the parent declares no alignment —
               which is every fixture that does not go looking, and was the
               surviving mutant this rule shipped with. `a_th_inherits_an_alignment_its_parent_declares`
               samples off that fixed point. */
            th {
                font-weight: bold;
                text-align: -moz-center-or-inherit;
            }

            center { display: block; text-align: -moz-center-or-inherit; }

            /* The HTML Standard's tables section (rendering 15.3.8). */
            table {
                display: table;
                box-sizing: border-box;
                border-spacing: 2px;
                border-collapse: separate;
                text-indent: initial;
            }
            caption { display: table-caption; text-align: center; }
            colgroup { display: table-column-group; }
            col { display: table-column; }
            thead { display: table-header-group; vertical-align: middle; }
            tbody { display: table-row-group; vertical-align: middle; }
            tfoot { display: table-footer-group; vertical-align: middle; }
            tr { display: table-row; vertical-align: inherit; }
            table > tr { vertical-align: middle; }
            td, th { display: table-cell; vertical-align: inherit; padding: 1px; }

            u, ins {
                text-decoration-line: underline;
            }

            s, strike, del {
                text-decoration-line: line-through;
            }

            /* #2357: a link in content whose styles are isolated
               (`isolate_styles`, an `HtmlView`) gets the browser's link style,
               Chrome's `a:-webkit-any-link` rule with `-webkit-link`'s colour:
               no app sheet reaches it there to say otherwise, and the same
               content on the web is styled by the browser's own sheet. Scoped
               to isolated content so that an app's own links are unchanged. */
            [rinch-style-isolated] a[href] {
                color: #0000ee;
                text-decoration-line: underline;
                cursor: pointer;
            }

            /* And the browser's keyboard focus ring there (#2357 review):
               Chrome's UA `:focus-visible { outline: auto 1px
               -webkit-focus-ring-color }`. A theme's `:focus-visible` rule
               no longer reaches isolated content, so without this a
               keyboard-focused link in mail showed no ring at all. `auto` is
               drawn solid here; the colour is Chrome's ring colour on a
               light page. */
            [rinch-style-isolated] :focus-visible {
                outline: auto 1px #101010;
            }

            /* `svg` is here for the same reason `img` is: in a browser it is an
               inline **replaced** element — an atomic inline — and `inline-block`
               is the model rinch already uses for one. Stylo gives an unknown
               element `display: inline`, and a `display: inline` element that is
               IFC content owns no box at all (`is_flowed_inline_element`, #635),
               so a bare `<svg>` measured 0x0 and painted nothing wherever it was
               flowed: `<div>Save<svg/></div>` was already blank before #592.
               #592 widened that to every `inline-block` — a `<button>` with an
               icon, an icon-only Tooltip/Popover/HoverCard/DropdownMenu target —
               because an inline-block's interior stopped being a Taffy flex
               container, which had been blockifying the svg into a flex item and
               sizing it from its declared width/height by accident. */
            img, input, button, select, textarea, svg {
                display: inline-block;
            }

            /* SVG content transforms about its user space's origin (#3308):
               Chrome's UA sheet gives every SVG element but the outermost
               `<svg>` `transform-origin: 0 0`, where CSS's initial value is
               `50% 50%`. rinch keeps no namespaces, so the rule names the
               SVG elements a `transform` applies to (SVG 2 §8.5, `<a>`
               aside: it is HTML's too here); the tags are SVG's alone and
               matched case-sensitively (#683). A nested `<svg>` is left out:
               no selector here can tell its parent is SVG content. */
            g, path, rect, circle, ellipse, line, polyline, polygon, text,
            use, image, foreignObject, clipPath, defs, switch {
                transform-origin: 0 0;
            }

            /* Chrome's UA sheet: an iframe's 2px inset border (#1173). It sits
               outside its 300x150 default object size, so a bare iframe
               measures 304x154 there. */
            iframe {
                border: 2px inset;
            }

            /* The text controls' own box and font (issue #1194). Every value is
               Chrome 153's, measured with `getComputedStyle` under a parent
               declaring `font: italic bold 20px/40px serif`, letter- and
               word-spacing, `text-transform: uppercase` and `text-align:
               right` — so each one here is a value the control does *not*
               inherit. Chrome writes the font as `-webkit-small-control`,
               which computes `normal 400 13.3333px/normal`, family Arial for an
               `<input>` and monospace for a `<textarea>` and the date/time
               inputs. `white-space` and `overflow-wrap` still inherit on an
               `<input>` and are reset on a `<textarea>`.

               With #1177 a control's width is its font's average character
               width times `size`/`cols`, so the font is not cosmetic: a raw
               input under a 16px serif body is 158px wide in Chrome, from its
               own 13.3333px Arial. The rinch theme's `font-family: inherit` on
               form controls still wins (an author rule), and keeps the size,
               as it does in Chrome under the same sheet.

               Cascade rules, so an author declaration beats every one of them —
               except `overflow` on an `<input>`, which Chrome forces to `clip`
               with `!important` (an author `overflow: auto` still computes
               `clip`), and not on a checkbox, radio or range. A textarea's
               `overflow: auto` is not a rule at all: Chrome computes `visible`
               on one as `auto` after the cascade, whoever declared it, and
               rinch does the same in `apply_stylo_styles_to_taffy` — which
               covers the default too, so a UA `overflow: auto` here would be
               dead.

               The box rule covers the text states and the date/time family.
               The button types (`submit`, `reset`, `button`) and `color` carry
               padding and borders of their own in Chrome that rinch does not
               model, and keep none here; `<button>` and `<select>` are not
               touched by the font rule (#1194 is about the text controls). */
            input, textarea {
                font-style: normal;
                font-weight: normal;
                font-size: 13.333333px;
                line-height: normal;
                letter-spacing: normal;
                word-spacing: normal;
                text-transform: none;
                text-indent: 0;
                text-align: start;
            }

            input {
                font-family: Arial;
                padding: 1px 2px;
                border: 2px inset rgb(118, 118, 118);
            }

            input:is([type=checkbox i], [type=radio i], [type=range i], [type=file i],
                     [type=image i], [type=hidden i], [type=submit i], [type=reset i],
                     [type=button i], [type=color i]) {
                padding: 0;
                border: 0 none;
            }

            input:is([type=date i], [type=month i], [type=week i], [type=time i],
                     [type=datetime-local i]) {
                font-family: monospace;
                padding: 0;
                padding-inline-start: 1px;
            }

            input:not([type=checkbox i], [type=radio i], [type=range i]) {
                overflow: clip !important;
            }

            /* Chrome 159's range margin and cursor (#3738); its 129x16 box is
               `form_control::range_track::range_content_size`. */
            input[type=range i] {
                margin: 2px;
                cursor: default;
            }

            textarea {
                font-family: monospace;
                padding: 2px;
                border: 1px solid rgb(118, 118, 118);
                white-space: pre-wrap;
                overflow-wrap: break-word;
            }

            /* A closed <select> shows the selected option's label (painted by the
               backend) plus a dropdown arrow — its <option>/<optgroup> children are
               not laid out, so its size comes from its widest option label,
               answered as its content size by a Taffy measure (issue #1098,
               #1129: author `width`/`min-*`/`max-*` apply to it as to any box's).
               Chrome 153's values,
               measured: no padding and no `min-width` — the label inset and the
               arrow box are the control's own inner box, kept inside any author
               padding (`select::SELECT_ARROW_BOX`) — a 1px grey border, and a
               line-height forced to `normal`, which an author declaration does
               not move (`!important` from the UA origin outranks every author
               declaration, important ones included). `overflow: clip
               !important` is Chrome 155's computed value whatever the author
               declares (`auto`, `scroll` and `hidden` all compute `clip`): a
               clip box is no scroll container, so as a flex or grid item its
               automatic minimum size is its label width (#1129). The
               interactive popup is drawn by the app/shell layer (issue #121). */
            option, optgroup {
                display: none;
            }

            /* A browser renders no child of a text control or of a replaced
               element (#1178, #1288). A `<textarea>`'s text children are its
               default value (`form_control::control_value`) and an `<input>`
               is void, so only the DOM can put an element in one; a canvas's
               children are fallback content, a video's `<source>`/`<track>`,
               an iframe's ignored. Text and non-atomic inline children leave
               the element hollow (#1159, #1173); an **element** child gets no
               box at all here, so a block, atomic-inline or out-of-flow child
               is neither laid out (where it replaced the element's measure:
               a Taffy node with children never calls one) nor painted nor hit.
               `!important` so an author `display` cannot bring it back.
               Chrome still lets canvas fallback content take focus by Tab;
               rinch does not (#1294). Spelled as a plain selector list, not
               `:is(...)`, which cost ~1.2k instructions per element cascade.
               Chrome reports such a child's computed `display` as `block`
               (it has no box either way); rinch reports `none`. */
            textarea > *, input > *, canvas > *, video > *, iframe > * {
                display: none !important;
            }

            /* The controls Chrome 156 sizes as border boxes (`box-sizing`,
               read since #1278; every other element is `content-box`, the
               initial value, and `table` is above). */
            select, button, meter, progress,
            input:is([type=button i], [type=submit i], [type=reset i],
                     [type=checkbox i], [type=radio i], [type=color i],
                     [type=search i]) {
                box-sizing: border-box;
            }

            select {
                padding: 0;
                border: 1px solid rgb(118, 118, 118);
                line-height: normal !important;
                white-space: nowrap;
                overflow: clip !important;
            }

            /* Default list indentation (matches browser default).

               `menu` and `dir` are here, and in every list rule below, because
               Chrome 150 gives them **exactly** `ul`'s treatment — measured:
               `display: block`, `margin-block: 1em`, `padding-left: 40px`, and
               the nested-list zero in both directions (a `<menu>` inside a
               `<ul>` and a `<ul>` inside a `<menu>` are both 0). `dir` is
               obsolete in HTML and `menu` is rare, but rinch named neither tag
               in any rule at all, so both were `display: inline` — a silent
               desktop/web divergence for one token per rule. */
            ul, ol, menu, dir {
                padding-inline-start: 40px;
            }

            /* The list marker `resolve_list_marker` generates (#1356), a
               `<rinch-marker>` element. A browser's `::marker` takes only a
               few properties and no rule for the item's children reaches it;
               this one is an element in the tree, which no `span` or other
               element-name rule matches. What a universal rule (`li *`,
               `#t > *`), or a rule naming `rinch-marker` itself, could set on it
               is reset here with `!important`: its box, font, colour,
               visibility, opacity, background, outline, shadows and filter,
               so it takes the item's font, colour and visibility and paints
               nothing else. A property not listed here (`text-decoration`,
               `cursor`, …) such a rule does still reach. It is never
               positioned: an `outside` marker is a static block here, painted
               and clipped in its item's flow as a `::marker` is, and only its
               Taffy box is out of flow (`taffy_style_from_computed`), placed by
               `crate::list_marker` beside the item's first line, in the list's
               padding; an `inside` one stays inline content at the start of the
               item. After the `font` reset, Chrome's own `::marker` rule:
               `font-variant-numeric: tabular-nums`, so the numbers of a list
               line up whatever the item's numeric variant (#3379). */
            [rinch-list-marker] {
                font: inherit !important;
                font-variant-numeric: tabular-nums !important;
                color: inherit !important;
                visibility: inherit !important;
                opacity: 1 !important;
                background: none !important;
                outline: none !important;
                text-shadow: none !important;
                box-shadow: none !important;
                filter: none !important;
                letter-spacing: inherit !important;
                word-spacing: inherit !important;
                text-transform: none !important;
                margin: 0 !important;
                padding: 0 !important;
                border: 0 !important;
                float: none !important;
                transform: none !important;
                white-space: pre !important;
                text-indent: 0 !important;
                vertical-align: baseline !important;
                position: static !important;
            }
            [rinch-list-marker="inside"] {
                display: inline !important;
            }
            [rinch-list-marker="outside"] {
                display: block !important;
                width: auto !important;
                height: auto !important;
                min-width: 0 !important;
                min-height: 0 !important;
                max-width: none !important;
                max-height: none !important;
            }

            /* Default marker shape (#725): Chrome's own html.css rules,
               verbatim. `:is()` matches in this Stylo. An `ol` counts as a
               nesting level, so measured in Chrome 153 (`getComputedStyle`):
               `ul` disc, `ul ul` circle, `ul ul ul` square, `ol > li > ul`
               circle, `ol ol ul` and `ul ol ul` square, `menu` disc. Only
               disc / circle / square / decimal are drawn as such
               (`resolve_list_marker`); any other keyword still draws *a*
               marker (the old bullet/number fallback) rather than none. A
               `menu`/`dir` item gets no marker yet (#1370). */
            ul {
                list-style-type: disc;
            }
            ol {
                list-style-type: decimal;
            }
            menu, dir {
                list-style-type: disc;
            }
            :is(dir, menu, ol, ul) :is(dir, menu, ul) {
                list-style-type: circle;
            }
            :is(dir, menu, ol, ul) :is(dir, menu, ol, ul) :is(dir, menu, ul) {
                list-style-type: square;
            }

            /* The block-level default margins, from the HTML Standard's
               rendering section and measured in Chrome 150 (issue #674).
               rinch had the list *indentation* above but none of the spacing,
               so runs of `<p>` butted together and lists sat flush against
               their neighbours — while `rinch-web`, running on the browser's
               own UA sheet, spaced them. Same divergence class as #627.

               `1em`, and an `em` in `margin` resolves against the element's
               **own** computed font-size: a `<p>` in a 20px container carries
               20px of margin, not 16. Invisible at the default root size,
               where 1em is exactly 16px — `ua_block_defaults_tests` samples
               off that fixed point with a 20px container throughout. */
            p, blockquote, figure, ul, ol, menu, dir, pre {
                margin-block: 1em;
            }

            blockquote, figure {
                margin-inline: 40px;
            }

            dd {
                margin-inline-start: 40px;
            }

            /* A list nested in a list carries **no** block margin — Chrome's
               own rule, spelled the same way, and a *descendant* combinator,
               not a child one: measured, a `<ul>` inside `<li>` inside `<ul>`
               (a grandchild) computes 0. Without it every nesting level of a
               bulleted list would add 2em of dead space.

               `:is()` rather than the sixteen pairs written out. Verified to
               match in this Stylo build before it was used here — rinch's
               selector surface has real gaps (see `docs/src/guide/theming.md`),
               so a selector functional pseudo-class is not something to
               assume. */
            :is(ul, ol, menu, dir) :is(ul, ol, menu, dir) {
                margin-block: 0;
            }

            /* Preserving whitespace is the entire point of `<pre>`, and rinch
               honours `white-space: pre` in the IFC already (`ifc/` maps it
               to parley's `WhiteSpaceCollapse::Preserve` and drops the wrap
               width) — the UA sheet simply never asked for it, so a bare
               `<pre>` collapsed its runs of spaces and its newlines onto one
               line. This is a real rule, not a rule that pretends: measured,
               `<pre>a  b\nc</pre>` lays out as **two** lines with it and one
               without. */
            pre {
                white-space: pre;
            }

            /* Monospace belongs in the UA sheet, not only in the theme.
               `rinch-theme` ships `code, pre, kbd, samp { font-family:
               var(--rinch-font-family-monospace) }`, so a themed build was
               already right and a **theme-less** one computed `serif` for a
               bare `<code>`. An author declaration still wins, so this changes
               nothing where the theme is loaded.

               rinch does **not** reproduce Chrome's monospace font-size quirk:
               Chrome renders a `medium`-sized monospace element at 13px rather
               than 16px (measured: a bare `<code>` is 13px, and 16px once an
               ancestor declares a size). That is a font-preference behaviour,
               not a stylesheet line, and nothing in rinch carries a per-family
               default size — so rinch's `<code>` stays at the inherited size.
               Deliberate, and the reason no fixture here pins 13px. */
            code, kbd, samp, pre {
                font-family: monospace;
            }

            /* rinch's own default, not Chrome's (Chrome's UA sheet sets no
               `user-select`): an app's text is unselectable unless something
               says `text` (`auto` at the root resolves to not selectable), and
               code is the text a user most often wants to copy. A UA rule, so
               any author rule or inline style overrides it per element
               (#2231; it was patched on by tag after the cascade before, which
               only an inline style could beat). */
            code, kbd, samp, pre {
                user-select: text;
            }

            /* A draggable element is not selectable, as in Chrome 158
               (measured, #2247): `<span draggable="true">` inside
               `user-select: text` computes `none`, and so does its
               descendants' `auto`; `draggable="TRUE"` too (an enumerated
               attribute, ASCII case-insensitive), while `draggable=""`,
               `"false"` and `"auto"` stay `text`. An author's `user-select`
               on the element wins, as it does in Chrome, so this is a UA rule
               (#2231). A selection dragged across a draggable inline in
               selectable text leaves its text out. */
            [draggable="true" i] {
                user-select: none;
            }

            /* `<hr>` rendered *nothing* before this (issue #674): the
               `* { border-width: 0 }` reset at the top of this sheet — which is
               here to undo Stylo's `medium` initial — applied to `<hr>` too,
               and nothing put it back, so it was a zero-height box with no
               border. The `hr` selector's specificity beats `*`, so this wins
               wherever it is placed in the sheet.

               Every value is Chrome 150's, measured. Two of them are easy to
               get subtly wrong:

               - **`color: gray`, not `border-color: gray`.** The border colour
                 is `currentcolor`; the UA sheet colours the *element*. Measured:
                 `<hr style="color: red">` computes a red border in Chrome, which
                 `an_authored_color_repaints_the_hr_border` pins. Writing
                 `border-color` instead would sit on the fixed point — identical
                 for every `<hr>` that does not declare a `color`.
               - **`margin-inline: auto`.** With `width: auto` it resolves to 0
                 and is invisible; give the rule a width and it centres
                 (`<hr style="width: 100px">` measures margin-left = margin-right
                 = 331px in a 762px body).

               `border-style: inset` is the spec's word and Stylo parses it, but
               rinch's `border_style_from_stylo` maps `groove`/`ridge`/`inset`/
               `outset` to `Solid` — a pre-existing mapping this change does not
               touch. So the *computed* box matches Chrome exactly (1px on each
               side, height 0, total 2px) while the paint is a flat grey rule
               rather than Chrome's shaded one. */
            hr {
                color: gray;
                border-style: inset;
                border-width: 1px;
                margin-block: 0.5em;
                margin-inline: auto;
                height: 0;
                overflow: hidden;
            }

            /* Chrome computes `smaller` as a 1.2 divisor in this range:
               13.3333px from a 16px parent, 16.6667px from a 20px one, and it
               compounds through nesting (a `<small>` in a `<small>` is
               11.1111px). Stylo implements the keyword — verified before it was
               used here, by declaring `font-size: smaller` as an author style
               and reading back 16.6667 from a 20px parent — so this is the
               keyword rather than the `0.83em` approximation the audit
               suggested, which would have given 13.28px and missed Chrome by
               0.05px at every level.

               `vertical-align: sub`/`super` is the other half of `<sub>`/`<sup>`
               (issue #724, #674 §5): `ComputedStyle::vertical_align` and its
               `ifc::vertical_align_shift_px` consumer now give it an effect on
               a text run, so the two rules below land it. */
            small, sub, sup {
                font-size: smaller;
            }
            sub {
                vertical-align: sub;
            }
            sup {
                vertical-align: super;
            }

            /* Default body margin - set to 0 for GUI apps */
            /* overflow-y: auto enables viewport scrolling like browsers */
            body {
                margin: 0;
                overflow-y: auto;
            }

            /* A `data-viewport` node is a compositing hole: the game/video frame
               shows through it (paint clears the node's box when it reaches it, #1866,
               unless the node stamps `data-viewport-ready="false"` to say
               nothing will fill the hole yet — issue #186) and a
               pointer landing on it belongs to whatever renders into it, not to
               the rinch UI. That routing is decided by hit-testing the hole, so
               the hole must be HITTABLE — `pointer-events: none` on it makes the
               UI claim the mouse everywhere instead (issue #207). Declaring it
               here also beats a `pointer-events: none` inherited from a HUD root
               (issue #195) while still losing to any author declaration on the
               hole itself, so an app can still opt out. */
            [data-viewport] {
                pointer-events: auto;
                background: transparent;
            }
        "#;

        let url_data = UrlExtraData::from(url::Url::parse("about:ua-stylesheet").unwrap());
        let media = ServoArc::new(self.tree.guard.wrap(MediaList::empty()));

        let stylesheet = Stylesheet::from_str(
            ua_css,
            url_data,
            Origin::UserAgent, // Use UserAgent origin for lowest priority
            media,
            self.tree.guard.clone(),
            None, // stylesheet_loader
            None, // error_reporter
            QuirksMode::NoQuirks,
            AllowImportRules::No,
        );

        let doc_stylesheet = DocumentStyleSheet(ServoArc::new(stylesheet));
        let guard = self.tree.guard.read();
        self.stylist.append_stylesheet(doc_stylesheet, &guard);
        self.stylist
            .force_stylesheet_origins_dirty(Origin::UserAgent.into());
    }
}
