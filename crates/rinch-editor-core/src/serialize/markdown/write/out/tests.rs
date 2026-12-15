//! [`MdOut`] against the writer it replaced, which wrote each container's
//! content to a string of its own, trimmed it and prefixed every line of it
//! (`reference` below, that writer's functions as they were). On random
//! trees of containers and leaf blocks, with the awkward text the stream has
//! to get right — trailing whitespace, blank lines, `\r` before a newline,
//! a rule first in a task item — the two write the same bytes.

use super::MdOut;

/// The old writer: a container's Markdown is its content's, trimmed and
/// prefixed line by line. Its trim is CommonMark's white space only, as
/// [`MdOut`]'s is since #3523; it used to trim any Unicode white space, which
/// dropped a no-break space the reader keeps as text.
mod reference {
    pub fn trim_md_end(md: &str) -> String {
        let trimmed = md.trim_end_matches([' ', '\t', '\n', '\r']);
        let marker = ["- [ ]", "- [x]", "* [ ]", "* [x]"]
            .iter()
            .any(|m| trimmed.ends_with(m));
        if marker && trimmed.len() < md.len() {
            format!("{trimmed} ")
        } else {
            trimmed.to_string()
        }
    }

    pub fn prefix_lines(text: &str, prefix: &str) -> String {
        text.lines()
            .map(|line| format!("{prefix}{line}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn prefix_lines_nonblank(text: &str, prefix: &str) -> String {
        text.lines()
            .map(|line| {
                if line.is_empty() {
                    String::new()
                } else {
                    format!("{prefix}{line}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn prefix_first_then_rest(text: &str, first: &str, rest: &str) -> String {
        let mut out = String::new();
        for (i, line) in text.lines().enumerate() {
            if i == 0 {
                out.push_str(&format!("{first}{line}"));
            } else {
                out.push('\n');
                if !line.is_empty() {
                    out.push_str(&format!("{rest}{line}"));
                }
            }
        }
        out
    }
}

enum Tree {
    /// A leaf block's Markdown, its closing newlines included.
    Leaf(String),
    Quote(Vec<Tree>),
    List(Vec<Item>),
}

struct Item {
    /// `- `, `1. `, …
    marker: String,
    /// A task item: its `- [ ] ` and whether its marker shares the first
    /// line (its first block is a paragraph).
    task: Option<(String, bool)>,
    content: Vec<Tree>,
}

fn reference_blocks(trees: &[Tree]) -> String {
    trees.iter().map(reference_block).collect()
}

fn reference_block(tree: &Tree) -> String {
    use reference::*;
    match tree {
        Tree::Leaf(s) => s.clone(),
        Tree::Quote(content) => {
            let inner = reference_blocks(content);
            format!("{}\n\n", prefix_lines(&trim_md_end(&inner), "> "))
        }
        Tree::List(items) => {
            let mut out = String::new();
            for item in items {
                let md = reference_blocks(&item.content);
                let md = trim_md_end(md.trim_start_matches('\n'));
                let indent = " ".repeat(item.marker.len());
                match &item.task {
                    Some((first, _)) if md.is_empty() => out.push_str(first),
                    Some((first, true)) => {
                        out.push_str(&prefix_first_then_rest(&md, first, &indent))
                    }
                    Some((first, false)) => {
                        let md = match md.strip_prefix("---") {
                            Some(rest) => format!("***{rest}"),
                            None => md,
                        };
                        out.push_str(first);
                        out.push('\n');
                        out.push_str(&prefix_lines_nonblank(&md, &indent));
                    }
                    None if md.is_empty() => out.push_str(item.marker.trim_end()),
                    None => out.push_str(&prefix_first_then_rest(&md, &item.marker, &indent)),
                }
                out.push('\n');
            }
            out.push('\n');
            out
        }
    }
}

fn stream_blocks(out: &mut MdOut, trees: &[Tree]) {
    for tree in trees {
        match tree {
            Tree::Leaf(s) => out.write(s),
            Tree::Quote(content) => {
                out.open_quote();
                stream_blocks(out, content);
                out.close();
                out.write("\n\n");
            }
            Tree::List(items) => {
                for item in items {
                    let indent = item.marker.len();
                    match &item.task {
                        Some((first, true)) => out.open_item(first.clone(), indent),
                        Some((first, false)) => out.open_task_block(first.clone(), indent),
                        None => out.open_item(item.marker.clone(), indent),
                    }
                    stream_blocks(out, &item.content);
                    if !out.close() {
                        match &item.task {
                            Some((first, _)) => out.write_solid(first),
                            None => out.write_solid(item.marker.trim_end()),
                        }
                    }
                    out.write("\n");
                }
                out.write("\n");
            }
        }
    }
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Leaf text. Not `[ ]` at the end of a line: text never ends one unescaped,
/// and the old trim read one there as a task marker.
const LEAVES: &[&str] = &[
    "a",
    "a ",
    "  ",
    "",
    "\t",
    "\u{3000}",
    "b\n\nc",
    "c \nd",
    "\r",
    "\r\r",
    "x\r\ny",
    "x\r\r\ny",
    "\r\nz",
    "\r\r\nz",
    "\r\r\r\n\r\nw",
    "---",
    "--- x",
    "-",
    "```\n\r\n\n```",
    "l\\\n m",
];

fn trees(rng: &mut Rng, depth: usize) -> Vec<Tree> {
    let n = rng.below(4) + usize::from(depth == 0);
    (0..n).map(|_| tree(rng, depth)).collect()
}

fn tree(rng: &mut Rng, depth: usize) -> Tree {
    let roll = if depth >= 6 { 0 } else { rng.below(10) };
    match roll {
        0..=4 => {
            let text = LEAVES[rng.below(LEAVES.len())];
            let end = if rng.below(4) == 0 { "\n" } else { "\n\n" };
            Tree::Leaf(format!("{text}{end}"))
        }
        5..=6 => Tree::Quote(trees(rng, depth + 1)),
        _ => {
            let items = (0..1 + rng.below(3))
                .map(|i| {
                    let (marker, task) = match rng.below(3) {
                        0 => (format!("{}. ", 9 + i), None),
                        1 => ("* ".to_string(), None),
                        _ => {
                            let first = ["- [ ] ", "- [x] "][rng.below(2)].to_string();
                            ("- ".to_string(), Some((first, rng.below(2) == 0)))
                        }
                    };
                    Item {
                        marker,
                        task,
                        content: trees(rng, depth + 1),
                    }
                })
                .collect();
            Tree::List(items)
        }
    }
}

#[test]
fn writes_what_the_string_per_level_writer_wrote() {
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    for case in 0..20_000 {
        let doc = trees(&mut rng, 0);
        let want = reference::trim_md_end(&reference_blocks(&doc));
        let mut out = MdOut::new();
        stream_blocks(&mut out, &doc);
        let got = out.finish();
        assert_eq!(got, want, "case {case}");
    }
}

#[test]
fn a_line_ending_in_k_containers_drops_up_to_k_carriage_returns() {
    // Two items deep: each level drops one `\r` before the newline; a line of
    // one `\r` is blank (no indent), one of three keeps one.
    let mut out = MdOut::new();
    out.open_item("- ".into(), 2);
    out.write("a\n\n");
    out.open_item("- ".into(), 2);
    out.write("b\r\r\r\nc\n\r\n\r\r\r\nd\n\n");
    assert!(out.close());
    out.write("\n\n");
    assert!(out.close());
    assert_eq!(out.finish(), "- a\n\n  - b\r\n    c\n\n    \r\n    d");
}

#[test]
fn a_blank_line_takes_the_prefixes_from_the_innermost_quote_out() {
    let mut out = MdOut::new();
    out.open_item("- ".into(), 2);
    out.open_quote();
    out.open_item("1. ".into(), 3);
    out.write("a\n\nb\n\n");
    assert!(out.close());
    out.write("\n\n");
    assert!(out.close());
    out.write("\n\n");
    assert!(out.close());
    assert_eq!(out.finish(), "- > 1. a\n  > \n  >    b");
}
