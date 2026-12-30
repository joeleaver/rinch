# HTML cleaning (rinch-html)

`rinch_html::clean` runs a document through these steps, in order (`crates/rinch-html/src/clean.rs`, `clean_inner`):

1. With a user sheet: `depth::cap`, then `user_sheet::mark` marks the elements the app's sheet matches, each mark sealed (`seal.rs`).
2. `media::resolve`: resolves `@media` blocks.
3. `depth::cap`, as a document; then `inline_sheets` (css-inline) inlines `<style>` sheets.
4. `depth::cap`, as a fragment; then ammonia (`within_limits`, which reads the result once more), under rinch's allow-list, narrowed by `Policy::allow` (`allow.rs`, `AllowList::narrow`) when set. Its attribute filter opens the sealed marks and drops every other.
5. `allow::carry`: renames carried attributes, only when `Policy::allow` carries any.

## Every text is capped just before it is parsed

A stack overflow aborts the process, so no document may cause one. css-inline writes its tree recursively, and rinch-dom reads the cleaned result recursively. Each step's input is checked as that step parses it.

**The guarantee:** the exact text css-inline or ammonia is given has already been parsed, by the same html5ever, with the same options, into `depth::Arena`, a flat list nothing recurses over. `depth::cap` passes a text on only if that tree is at most `MAX_DEPTH` (512) deep. Otherwise it cuts the tree, writes it and reads *that* text again. An element past the depth goes, its text stays (a `<br>` before each block). An ordinary document passes on the first read, unchanged. **No limit here may lose a reader's words, links, pictures or paragraphs:** a mail left unclosed is often far past what its writer meant.

A text over the parse's budget (below) is never written from what was made of it so far and read again: that holds the formatting opened again in every block. `cap` reads the **original** again, more simply each time (`parse::Manner`):

1. `InBlocks` (`blocks.rs`): formatting ends with the block it was opened in, so each paragraph keeps its own look.
2. `Flat` (`flat.rs`): the whole text as a flat row of blocks. Nothing is open in it but a block and a link, so it is always within the limits.

`parse::As` names what a parse depends on: document or fragment (in a `div`), and whether an `<annotation-xml>` can hold HTML (ammonia's tree says so, css-inline's doesn't). **When you bump html5ever, css-inline or ammonia, check that those still hold** and that all three still use one html5ever version. A new step that parses the document gets its own `cap` straight before it.

Ammonia 4.2.4 doesn't recurse. Its output is parsed again, by `HtmlView` or an app, and the elements it takes out can change how the rest is read. So `within_limits` reads the output too, and if it is past a limit, cleans a simpler reading of the document instead (the same two manners).

### Every place that parses or writes text

A new one gets a row here.

| Place | Its input | Its output |
|---|---|---|
| `depth::cap` (three times), `within_limits` | any text; the parse has a budget | elements up to 1 MB plus twice the text (their values counted before escaping), and the text, escaped |
| `user_sheet::mark` | a capped tree | one mark per matched element, of the app's own rules |
| `media::resolve`, `queries` | any text, one pass per level of `@media`, at most 16 | never longer than the input |
| `chain.rs`, `lookup.rs`, `work.rs` | the sheets of a parsed tree, each selector read alone | numbers |
| css-inline | a capped text, its sheets within `MAX_WORK` | `AtMost`: 16 MB plus eight times the document, or it is shown without its sheets |
| ammonia | a capped text | written once from the tree it parsed; read again by `within_limits` |
| `allow::carry` | ammonia's output, one pass, no parse | 19 bytes more per carried attribute |
| `style.rs` | one attribute | no more declarations than it has |
| `text` | any text, one pass | the words |

### Three more limits

- **Cost of a parse** (`parse.rs`, `Budget`). html5ever walks its open elements for nearly every tag, and opens unclosed formatting elements again in every block. A parse has a budget that grows with the text: steps over open elements (128 M plus 32 a byte), size of the elements made (1 MB plus twice the text), and 2,048 open elements (each formatting element counts twice). An element opened again counts as the tags it will be written as, so what is written of a text within its budget is within it too. The counts are the parser's own, so a mail's thousands of unclosed `<p>` and `<td>` don't count as open. Past the budget html5ever gets no more tokens, and `flat.rs` puts the rest of the text into a flat row of blocks: the words, line breaks, links and pictures stay, nesting and formatting go.
- **Attributes** (`MAX_ATTRS`, 256 on one element). html5ever and css-inline compare each new attribute with all the element has. The rest are left out, and the text is written again. html5ever hands nothing over until a tag ends, so `feed.rs` feeds it 4 KB at a time. Once it is inside a tag with more than 256 attributes, the rest of them aren't fed, and reading goes on at the tag's own `>`. Only the surplus attributes go: the tag and everything around it are read as usual, in the flat part too.
- **The document's own sheets** (`chain.rs`). The `selectors` crate goes one call deeper per combinator that matches, and css-inline tries every selector on every element it may match. A document with a selector of more than 64 combinators and brackets, or whose sheets are too much work for its size, is shown without its sheets, and so is one that would come out of css-inline at more than 16 MB plus eight times its size (`clean.rs`, `AtMost`). The app's user sheet is trusted and not checked.

`feed.rs` doesn't guess where the tokenizer is. Each token says how far the tokenizer has read, and what it has read since then can only be the start of a tag, a comment, a doctype or a CDATA section, told apart by their first characters. Inside a tag a copy of html5ever's own tag states counts the attributes. **When you bump html5ever, compare `feed.rs` (`Scan`) with the tag states of its `tokenizer/mod.rs`, and check that a comment, a doctype and a CDATA section still end with a token.**

`work.rs` estimates the steps the sheets take. `lookup.rs` finds the list css-inline looks a selector up in, by compiling it with the same `selectors` crate and following the same rules: the first id, class or lower-case name of its last part, or else its first attribute, or else every element. Each selector counts for the elements in that list, as often as they are in it, and each declaration for the ones its element already has. A combinator counts what the `selectors` crate walks for it: one element for `>`, the comments and texts between for `+`, all siblings for `~`, all ancestors for a space. The estimate may be too high, not too low: too low lets a costly sheet through, too high only shows a mail without its sheets. Its tests hold sheets on both sides.

`chain.rs` must never count less than css-inline matches. It doesn't guess where a selector starts: it runs cssparser's own rule parser, as css-inline does, takes each prelude whole, and splits it with a copy of css-inline's own scan. **When you bump css-inline, compare `chain.rs` (`selectors`, `Rules`) with its `parser.rs`, `lookup.rs` with how it looks up elements (its hash included, `rustc-hash`), and `work.rs` with how it sets declarations.**

Pin: `tests/it/any_parse.rs`: words kept, time, and stack depth, each document of the last in a child process, the cleaner on a 1 MiB thread (what wasm gets) and rinch-dom's `set_inner_html` on 2 MiB. In a debug build that read needs a little over 1 MiB at 512 levels, the cleaner under 768 KiB.

## Carrying runs after the cleaning, never before it

A carried attribute, such as OFSCP's `img[data-attachment]`, is kept as itself through ammonia, which is told to keep it on the elements named. A pass over ammonia's output then renames it to `CARRIED` + its name. That pass doesn't parse. Ammonia keeps no element whose text is raw, and html5ever writes `<` and `"` in texts and values as entities, so in its output each `<` starts a tag and each value ends at the next `"`. **When you bump ammonia or html5ever, check that this still holds.** Ammonia drops any attribute the document wrote under a carried name, as it drops any attribute it wasn't told to keep. So in the output, only a carried value has such a name.

The rename must not run before ammonia. HTML doesn't always parse the same way twice: `<form><math><mtext></form><form><mglyph><style></math>…` is text on one parse and elements on the next. A strip-and-rename pre-pass works on one parse, and ammonia then parses the written-out document again, so an element the pre-pass saw only as text reaches ammonia with its forged attribute (rinch#3094 review).

## A mark is sealed until the parse that counts

The user sheet's selectors need the document as written, so its marks must go in before the cleaning, and the document is parsed twice more after that (css-inline, ammonia). A mark is accepted only if rinch wrote it (#3095): `user_sheet::mark` writes `data-rinch-user="<seal> <element> <rules>"`, and ammonia's attribute filter keeps only a value with this document's seal, on that kind of element, cut back to `<rules>`. The seal is a SHA-256 of the document (128 bits of it): a document can't contain its own hash, and cleaning stays repeatable and needs no random source on the web.

The rule for any new step: **never trust something because an earlier parse saw it, or didn't.** Decide in ammonia's parse or on its output, or seal what you write before it.

One limit: a later parse can read a marked element's start tag as part of the tag before it (after an unclosed quote in what was raw text). If both are the same kind of element, that one gets the mark and the marked one is gone. The document gains nothing, as it could have written there whatever the rule matched.

## What can't be carried

`rel` can't be carried. Rinch sets `link_rel` on every link, and ammonia asserts that `rel` isn't also an allowed attribute, so `AllowList::carried_attributes` skips it (`WRITTEN_BY_THE_CLEANER`).

## `<pre>` and re-serializing

The parser drops one newline straight after `<pre>`, `<textarea>` and `<listing>`. html5ever's serializer doesn't write it back, so each parse and write would cost a text one leading newline. `depth`'s serializer (`Children::serialize`) writes an extra `\n` when such an element's text starts with one, so `cap` is lossless. Ammonia's own serializer still drops one, as it always has. Pins: `depth::tests::a_preformatted_texts_leading_newline_survives_a_write`, `tests/it/allow.rs` `carrying_does_not_cost_a_preformatted_text_its_leading_newline`.
