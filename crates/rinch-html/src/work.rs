//! About how many steps css-inline takes to match a document's sheets
//! ([`chain`](crate::chain)).
//!
//! It counts as the `selectors` crate walks: a selector is tried from its
//! right end, on every element in the list css-inline looks it up in
//! ([`lookup`](crate::lookup)).
//!
//! - ` ` tries what is left of it on each ancestor, `~` on each sibling
//!   before, `>` and `+` on one element. Whether that fails or not, no
//!   ancestor or sibling is come back to once a ` ` further left has run out
//!   of ancestors, or a `~` of siblings, so what those cost adds up instead of
//!   multiplying ([`Selector::level`]).
//! - Where an element is among its siblings (`:nth-child()`) is kept once
//!   found, so finding it for all of them takes one walk.
//! - A declaration is looked for among those its element already has.
//!
//! The counts may be too high, for a sheet no one writes, and must not be too
//! low.

use std::collections::HashMap;

use cssparser::{ParseError, Parser, Token};

use crate::chain::MAX_CHAIN;
use crate::depth::{Arena, Id, Kind};
use crate::lookup::{List, Lookup, lists};

/// What the cost of matching depends on in a document.
#[derive(Default)]
pub(crate) struct Size {
    /// All its nodes.
    all: f64,
    /// The most elements one selector is tried on: one is in the list of a
    /// class as often as it names it.
    tried: f64,
    /// The most classes one element names, or 1.
    classes: f64,
    /// The most children of one node.
    siblings: f64,
    /// The most elements above one another.
    depth: f64,
    /// The most children an element's ancestors have together.
    reach: f64,
    /// The most comments and texts in a row, which a step to the element
    /// before goes over.
    gap: f64,
    /// The most kinds of element among one node's children.
    types: f64,
    /// Finding an attribute among those of the element that has the most.
    find: f64,
    /// The longest value of each attribute, and all its values together, in
    /// [`text`]'s steps.
    values: HashMap<String, (f64, f64)>,
    /// How many declarations all `style` attributes have.
    styles: f64,
}

/// The steps it takes to look through `bytes` of text.
fn text(bytes: usize) -> f64 {
    bytes as f64 / 64.0
}

/// About how many declarations a `style` attribute has.
fn declarations(style: &str) -> f64 {
    1.0 + style.matches(';').count() as f64
}

impl Size {
    pub(crate) fn of(arena: &Arena) -> Self {
        let nodes = arena.nodes.borrow();
        let mut size = Self {
            all: nodes.len() as f64,
            depth: arena.depth() as f64,
            ..Self::default()
        };
        let (mut attributes, mut classes) = (0, 0);
        let mut types = std::collections::HashSet::new();
        for node in nodes.iter() {
            size.siblings = size.siblings.max(node.children.len() as f64);
            types.clear();
            let mut gap = 0;
            for &child in &node.children {
                if let Kind::Element { name, .. } = &nodes[child].kind {
                    types.insert(name);
                    gap = 0;
                } else {
                    gap += 1;
                    size.gap = size.gap.max(f64::from(gap));
                }
            }
            size.types = size.types.max(types.len() as f64);
            let Kind::Element { attrs, .. } = &node.kind else {
                continue;
            };
            attributes = attributes.max(attrs.len());
            for a in attrs {
                let name = a.name.local.to_ascii_lowercase();
                if &*name == "style" {
                    size.styles += declarations(&a.value);
                } else if &*name == "class" {
                    let named = a.value.split_ascii_whitespace().count();
                    classes += named;
                    size.classes = size.classes.max(named as f64);
                }
                let (longest, together) = size.values.entry(name.to_string()).or_default();
                let value = text(a.value.len());
                *longest = longest.max(value);
                *together += value;
            }
        }
        size.find = attributes as f64 / 16.0;
        size.tried = size.all.max(classes as f64);
        size.classes = size.classes.max(1.0);
        let mut stack: Vec<(Id, usize)> = vec![(0, 0)];
        while let Some((id, above)) = stack.pop() {
            let reach = above + nodes[id].children.len();
            size.reach = size.reach.max(reach as f64);
            stack.extend(nodes[id].children.iter().map(|&c| (c, reach)));
            if let Kind::Element {
                contents: Some(c), ..
            } = nodes[id].kind
            {
                stack.push((c, reach));
            }
        }
        size
    }

    /// One look at an element.
    fn look(&self) -> f64 {
        1.0 + self.find
    }
}

/// What a list of elements comes to ([`lists`]).
#[derive(Default)]
struct Listed {
    /// How many it has.
    elements: f64,
    /// The most times it has the same one.
    repeats: f64,
    /// How many declarations it gets from the rules looked up in it.
    declared: f64,
}

/// The steps it takes to match `rules` (each a selector and how many
/// declarations it has) and to set what they declare, of `properties`
/// different ones, on `arena`'s elements. `reading` is the most steps that
/// reading one value takes.
pub(crate) fn matching(
    arena: &Arena,
    rules: &[(Selector<'_>, f64)],
    properties: f64,
    reading: f64,
) -> f64 {
    let nodes = arena.nodes.borrow();
    let mut in_lists: Vec<Vec<List>> = nodes.iter().map(|node| lists(&node.kind)).collect();
    let mut listed: HashMap<List, Listed> = HashMap::new();
    for lists in &in_lists {
        for same in lists.chunk_by(|a, b| a == b) {
            let list = listed.entry(same[0]).or_default();
            list.elements += same.len() as f64;
            list.repeats = list.repeats.max(same.len() as f64);
        }
    }
    // All that is in the document is walked over for it, comments included.
    let top = &nodes[0].children;
    top.iter().for_each(|&id| in_lists[id].push(List::Root));
    let root = Listed {
        elements: top.len() as f64,
        repeats: 1.0,
        declared: 0.0,
    };
    listed.insert(List::Root, root);

    let mut steps = 0.0;
    for (selector, declarations) in rules {
        let Some(lookup) = Lookup::of(selector.text) else {
            continue;
        };
        let missing = |two: &[List; 2]| !two.iter().any(|list| listed.contains_key(list));
        if lookup.needs.iter().any(missing) {
            continue;
        }
        if let Some(tried) = listed.get(&lookup.tried) {
            steps += tried.elements * selector.walk + tried.repeats * selector.once;
        }
        if let Some(matched) = listed.get_mut(&lookup.matched) {
            matched.declared += declarations;
        }
    }
    for (node, lists) in nodes.iter().zip(&in_lists) {
        let Kind::Element { attrs, .. } = &node.kind else {
            continue;
        };
        let declared = lists.iter().map(|list| listed[list].declared).sum::<f64>();
        if declared == 0.0 {
            continue;
        }
        let have = declared.min(properties);
        let style = attrs.iter().find(|a| &*a.name.local == "style");
        let own = style.map_or(0.0, |a| declarations(&a.value));
        steps += setting(declared, have, reading) + have * own / 4.0;
    }
    steps
}

/// The steps it takes to set `declared` declarations on an element that ends
/// up with `have`.
fn setting(declared: f64, have: f64, reading: f64) -> f64 {
    declared * (1.0 + have / 4.0 + reading)
}

/// No fewer than [`matching`], and found without looking at the elements.
pub(crate) fn at_most(
    size: &Size,
    rules: &[(Selector<'_>, f64)],
    properties: f64,
    reading: f64,
) -> f64 {
    let declared: f64 = rules.iter().map(|(_, declarations)| declarations).sum();
    let walks: f64 = rules
        .iter()
        .map(|(selector, _)| size.tried * selector.walk + size.classes * selector.once)
        .sum();
    let have = declared.min(properties);
    walks + size.tried * setting(declared, have, reading) + have * size.styles / 4.0
}

/// The steps it takes, once for all rules, to find where elements are among
/// their siblings from the wrong end.
pub(crate) fn counting(size: &Size, rules: &[(Selector<'_>, f64)]) -> f64 {
    if rules.iter().any(|(selector, _)| selector.counts_back) {
        size.siblings * size.all
    } else {
        0.0
    }
}

/// One selector, as much as its cost needs.
#[derive(Default)]
pub(crate) struct Selector<'a> {
    text: &'a str,
    /// Its combinators and brackets.
    pub(crate) chain: usize,
    /// About how many steps trying it on one element takes.
    walk: f64,
    /// How many it takes besides, on all elements together.
    once: f64,
    /// Whether it asks where an element is among its siblings on the way from
    /// the last of them to the first.
    counts_back: bool,
    /// Whether it asks that at all, so far.
    counts: bool,
}

/// What is left of where a selector is being read, in steps
/// ([`Selector::level`]).
#[derive(Default)]
struct Left {
    /// Back to the last ` ` or `~`.
    run: f64,
    /// The values the last part looks through (`[src*=x]`): the longest, and
    /// all of them.
    values: (f64, f64),
    /// Before that, back to the last ` `.
    siblings: f64,
    /// Before that.
    ancestors: f64,
}

impl Left {
    fn new(size: &Size) -> Self {
        Self {
            run: size.look(),
            ..Self::default()
        }
    }

    /// What it all costs, tried on one element, but for its `values`.
    fn all(&self, size: &Size) -> f64 {
        self.run + self.siblings * size.siblings + self.ancestors
    }
}

impl<'a> Selector<'a> {
    pub(crate) fn read(text: &'a str, size: &Size) -> Self {
        let mut selector = Self {
            text,
            ..Self::default()
        };
        selector.walk = selector.level(&mut Parser::new(text), size, true);
        selector
    }

    /// Reads a selector, or a list of them in one's brackets, and answers how
    /// many steps it takes on one element.
    fn level(&mut self, css: &mut Parser<'_>, size: &Size, top: bool) -> f64 {
        let mut before_comma = 0.0;
        let mut left = Left::new(size);
        // Whether there is anything a combinator could come after.
        let mut started = false;
        // The combinator just read: ` ` until there is another sign.
        let mut combinator = None;
        // `.`, `:` or neither, before a name.
        let mut before = ' ';
        while let Ok(token) = css.next_including_whitespace_and_comments() {
            let token = token.clone();
            match &token {
                Token::Comment(_) => continue,
                Token::WhiteSpace(_) => {
                    if started {
                        combinator.get_or_insert(' ');
                    }
                    before = ' ';
                    continue;
                }
                Token::Delim(sign @ ('>' | '+' | '~')) => {
                    // Two in a row are an error; the dearest counts.
                    if !(combinator == Some('~') && *sign != '~') {
                        combinator = Some(*sign);
                    }
                    before = ' ';
                    continue;
                }
                _ => {}
            }
            if let Some(sign) = combinator.take() {
                self.chain += 1;
                self.step(sign, &mut left, size);
            }
            started = true;
            match &token {
                Token::Ident(name) | Token::Function(name) if before == ':' => {
                    left.run += self.pseudo(&name.to_ascii_lowercase(), size);
                }
                Token::Ident(_) => {
                    left.run += size.look();
                    if before == '.' {
                        // It is compared with each class the element names.
                        left.run += size.values.get("class").map_or(0.0, |v| v.0);
                        left.run += size.classes / 4.0;
                    }
                }
                Token::IDHash(_) | Token::Hash(_) => left.run += size.look(),
                Token::Comma => {
                    before_comma += left.all(size) + left.values.0;
                    left = Left::new(size);
                    started = false;
                    if top {
                        // Not one css-inline splits at.
                        return before_comma + self.level(css, size, false);
                    }
                }
                _ => {}
            }
            let nth = matches!(&token, Token::Function(name)
                if before == ':' && name.to_ascii_lowercase().starts_with("nth-"));
            before = match token {
                Token::Delim('.') => '.',
                Token::Colon => ':',
                _ => ' ',
            };
            let value = matches!(token, Token::SquareBracketBlock);
            if value
                || matches!(
                    token,
                    Token::Function(_) | Token::ParenthesisBlock | Token::CurlyBracketBlock
                )
            {
                self.chain += 1;
                let read: Result<f64, ParseError<()>> = css.parse_nested_block(|css| {
                    Ok(if value {
                        attribute(css, size, &mut left.values)
                    } else if nth && !after_of(css) {
                        0.0
                    } else {
                        self.level(css, size, false)
                    })
                });
                match read {
                    Ok(steps) => left.run += steps,
                    // Nested deeper than cssparser goes.
                    Err(_) => self.chain += MAX_CHAIN + 1,
                }
            }
        }
        // Each element it is looked up by is tried once.
        if top {
            self.once += left.values.1;
        } else {
            left.run += left.values.0;
        }
        before_comma + left.all(size)
    }

    /// Goes on to the right of a combinator.
    fn step(&mut self, sign: char, left: &mut Left, size: &Size) {
        let look = size.look();
        left.run += std::mem::take(&mut left.values).0;
        match sign {
            '>' => left.run += look,
            '+' => left.run += look + size.gap,
            '~' => {
                left.siblings += left.run + look;
                left.run = 0.0;
                self.counts_back |= self.counts;
            }
            _ => {
                left.ancestors += size.depth * (left.run + look) + size.reach * left.siblings;
                left.siblings = 0.0;
                left.run = 0.0;
            }
        }
        left.run += look;
    }

    /// The steps `:name` takes.
    fn pseudo(&mut self, name: &str, size: &Size) -> f64 {
        let edge = matches!(name, "first-child" | "last-child" | "only-child" | "empty");
        if !edge && (name.contains("child") || name.ends_with("of-type")) {
            self.counts = true;
            // For each kind of element there is a walk of its own.
            let walks = if name.ends_with("of-type") {
                2.0 * size.types
            } else {
                2.0
            };
            self.once += walks * size.all;
            return size.look() + 4.0;
        }
        size.look() + if edge { 2.0 * size.gap } else { 0.0 }
    }
}

/// The steps `[name=value]` takes, its brackets' inside to be read, but for
/// looking through the element's value, which is added to `values`.
fn attribute(css: &mut Parser<'_>, size: &Size, values: &mut (f64, f64)) -> f64 {
    let start = css.position();
    let mut value = (0.0, 0.0);
    let mut searched = false;
    while let Ok(token) = css.next() {
        match token {
            Token::Ident(name) => {
                if let Some(v) = size.values.get(&*name.to_ascii_lowercase()) {
                    value = (value.0 + v.0, value.1 + v.1);
                }
            }
            Token::SubstringMatch | Token::IncludeMatch => searched = true,
            _ => {}
        }
    }
    if searched {
        *values = (values.0 + value.0, values.1 + value.1);
    }
    size.look() + text(css.slice_from(start).len())
}

/// Reads an `:nth-child()`'s numbers; whether a selector comes after them.
fn after_of(css: &mut Parser<'_>) -> bool {
    while let Ok(token) = css.next() {
        if matches!(token, Token::Ident(name) if name.eq_ignore_ascii_case("of")) {
            return true;
        }
    }
    false
}
