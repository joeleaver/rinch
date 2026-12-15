//! The Markdown reader keeps at most the HTML reader's limit of containers
//! (#3467).
//!
//! It used to nest without end: `">".repeat(5000)` read into a document 5,002
//! levels deep, and everything that walks a document recurses per level. Past
//! the limit a container is flattened into the innermost one kept: no text is
//! lost and every block is still its own line. Each document is read on a
//! 1 MiB stack, and walked (written as HTML and as Markdown) there too.

use rinch_editor_core::serialize::{
    Construct, MarkdownError, doc_from_markdown, doc_from_markdown_strict, doc_to_markdown,
    html_reader_max_depth, node_to_html,
};
use rinch_editor_core::{Node, Schema};

const STACK: usize = 1 << 20;

/// How many containers deep `node` is: 0 for a textblock or a leaf.
/// Iterative, so a document of any depth is measured on a small stack.
fn container_depth(node: &Node) -> usize {
    let mut deepest = 0;
    let mut stack = vec![(node.clone(), 0usize)];
    while let Some((n, d)) = stack.pop() {
        if n.is_textblock() || n.is_leaf() {
            deepest = deepest.max(d);
            continue;
        }
        for c in n.content().children() {
            stack.push((c.clone(), d + 1));
        }
    }
    // The document itself is not counted.
    deepest.saturating_sub(1)
}

/// The text of each textblock, in order. Iterative, as above.
fn lines(node: &Node) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![node.clone()];
    while let Some(n) = stack.pop() {
        if n.is_textblock() {
            let text: String = n
                .content()
                .children()
                .iter()
                .filter_map(Node::text)
                .collect();
            out.push(text);
            continue;
        }
        stack.extend(n.content().children().iter().rev().cloned());
    }
    out
}

/// Run `f` on a [`STACK`] thread.
fn small_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(f)
        .unwrap()
        .join()
        .expect("ran out of stack, or failed");
}

/// Read `md` leniently on a small stack and check what was kept: no deeper
/// than the limit, the `want` lines, and written as HTML and as Markdown
/// there too.
fn read_flattened(md: String, want: &'static [&'static str]) {
    small_stack(move || {
        let schema = Schema::starter_kit();
        let doc = doc_from_markdown(&schema, &md).expect("reads");
        let depth = container_depth(&doc);
        assert!(
            depth <= html_reader_max_depth(),
            "the document is {depth} containers deep"
        );
        assert!(depth > 100, "positive control: it nests up to the limit");
        let got = lines(&doc);
        let got: Vec<&str> = got
            .iter()
            .map(String::as_str)
            .filter(|l| !l.is_empty())
            .collect();
        assert_eq!(got, want);
        assert!(node_to_html(&doc).contains("deep"));
        assert!(doc_to_markdown(&doc).contains("deep"));
        assert!(matches!(
            doc_from_markdown_strict(&schema, &md),
            Err(MarkdownError::Unsupported {
                construct: Construct::Nesting,
                ..
            })
        ));
    });
}

#[test]
fn deep_quotes_are_flattened_at_the_limit() {
    read_flattened(
        format!("{} deep\n\nafter\n", ">".repeat(5000)),
        &["deep", "after"],
    );
}

#[test]
fn deep_list_markers_are_flattened_at_the_limit() {
    read_flattened(
        format!("{}deep\n\nafter\n", "- ".repeat(5000)),
        &["deep", "after"],
    );
    read_flattened(
        format!("{}deep\n\nafter\n", "1. ".repeat(5000)),
        &["deep", "after"],
    );
}

#[test]
fn deep_indented_lists_keep_every_item_as_its_own_line() {
    let mut md = String::new();
    for i in 0..400 {
        md.push_str(&"  ".repeat(i));
        md.push_str(&format!("- item{i}\n"));
    }
    small_stack(move || {
        let doc = doc_from_markdown(&Schema::starter_kit(), &md).expect("reads");
        assert!(container_depth(&doc) <= html_reader_max_depth());
        let want: Vec<String> = (0..400).map(|i| format!("item{i}")).collect();
        assert_eq!(lines(&doc), want);
    });
}

/// A flattened item's task marker stays as its text.
#[test]
fn a_flattened_task_item_keeps_its_marker_as_text() {
    let md = format!("{}- [x] deep\n\nafter\n", "> ".repeat(300));
    read_flattened(md, &["[x] deep", "after"]);
}

/// Before another block pulldown consumes the marker with no event of its
/// own, so a flattened item's marker comes from its source: a line of its
/// own before the block, the checked state kept as written.
#[test]
fn a_flattened_task_marker_before_another_block_is_kept() {
    let q = "> ".repeat(300);
    read_flattened(
        format!("{q}- [x] # deep\n\nafter\n"),
        &["[x]", "deep", "after"],
    );
    read_flattened(
        format!("{q}- [x] - [ ] deep\n\nafter\n"),
        &["[x]", "[ ] deep", "after"],
    );
    read_flattened(
        format!("{q}- [ ] ```\n{q}  deep\n{q}  ```\n\nafter\n"),
        &["[ ]", "deep", "after"],
    );
    // Pulldown reports the marker late, inside the block it starts or a
    // quote after it, or in the next item: it is placed once, as the kept
    // reader gives back a marker in a mixed list (a line before the heading).
    read_flattened(
        format!("{q}- [x] deep\n{q}  ---\n\nafter\n"),
        &["[x]", "deep", "after"],
    );
    read_flattened(
        format!("{q}- [x] > deep\n\nafter\n"),
        &["[x]", "deep", "after"],
    );
    read_flattened(
        format!("{q}- [x] a\n{q}- [ ] # deep\n{q}- c\n\nafter\n"),
        &["[x] a", "[ ]", "deep", "c", "after"],
    );
    // Indented code is no marker.
    read_flattened(
        format!("{q}-     [x] deep\n\nafter\n"),
        &["[x] deep", "after"],
    );
    // The writer's empty item, with and without its trailing space.
    read_flattened(format!("{q}- [ ] \n\ndeep\n"), &["[ ]", "deep"]);
    read_flattened(format!("{q}- [x]\n\ndeep\n"), &["[x]", "deep"]);
}

/// A table needs three levels (table, row, cell): one opened two levels
/// below the limit is flattened, three below is kept.
#[test]
fn a_table_is_kept_only_with_room_for_its_cells() {
    small_stack(|| {
        let schema = Schema::starter_kit();
        let limit = html_reader_max_depth();
        let table = |depth: usize| {
            let q = "> ".repeat(depth);
            format!("{q}| a |\n{q}|---|\n{q}| deep |\n")
        };
        let doc = doc_from_markdown_strict(&schema, &table(limit - 3)).expect("room");
        assert_eq!(container_depth(&doc), limit);
        let md = table(limit - 2);
        let doc = doc_from_markdown(&schema, &md).unwrap();
        assert_eq!(container_depth(&doc), limit - 2);
        assert_eq!(lines(&doc), ["a", "deep"]);
        assert!(doc_from_markdown_strict(&schema, &md).is_err());
    });
}

/// A pipe table and an HTML table block under quotes past the limit: their
/// cells' paragraphs are kept as lines.
#[test]
fn tables_past_the_limit_keep_their_cells_as_lines() {
    let quotes = "> ".repeat(300);
    read_flattened(
        format!("{quotes}| a | b |\n{quotes}|---|---|\n{quotes}| deep | c |\n\nafter\n"),
        &["a", "b", "deep", "c", "after"],
    );
    read_flattened(
        format!("{quotes}<table><tr><td><p>deep</p></td><td><p>c</p></td></tr></table>\n\nafter\n"),
        &["deep", "c", "after"],
    );
}

/// Up to the limit nothing is flattened: quotes exactly the limit deep read
/// as that many quotes, and strict takes them; one more is flattened.
#[test]
fn the_limit_itself_is_kept() {
    small_stack(|| {
        let schema = Schema::starter_kit();
        let limit = html_reader_max_depth();
        let md = format!("{} deep\n", ">".repeat(limit));
        let doc = doc_from_markdown_strict(&schema, &md).expect("at the limit");
        assert_eq!(container_depth(&doc), limit);
        let md = format!("{} deep\n", ">".repeat(limit + 1));
        assert_eq!(
            container_depth(&doc_from_markdown(&schema, &md).unwrap()),
            limit
        );
        assert!(doc_from_markdown_strict(&schema, &md).is_err());
        // A list needs two levels (the list and its item), so one opened one
        // level below the limit is flattened, not built without room for
        // its item.
        let md = format!("{}- deep\n", ">".repeat(limit - 1));
        let doc = doc_from_markdown(&schema, &md).unwrap();
        assert_eq!(container_depth(&doc), limit - 1);
        assert_eq!(lines(&doc), ["deep"]);
    });
}

/// A flattened list's lines are the lines the kept reader gives a list that
/// is no task list (a plain item makes it mixed), markers given back as text:
/// whatever way pulldown reports each marker. (A nested list is left out:
/// kept, it is a task list of its own.)
#[test]
fn flattened_markers_read_as_a_mixed_list_reads() {
    let shapes = [
        "- [x] deep\n",
        "- [x] *deep* end\n",
        "- [x] # deep\n",
        "- [x] deep\n  ---\n",
        "- [x] > deep\n",
        "- [ ] ```\n  deep\n  ```\n",
        "-     [x] deep\n",
        "- [x] a\n- [ ] # deep\n- c\n",
        "- [x]\tdeep\n",
        "- [ ] deep\n\n  second\n",
        // A paragraph of hard breaks: the marker starts it (#3479).
        "- [x] <br>\n",
        "- [x] <br><br>\n",
        // A `<br>` block with lines under it: the marker starts the
        // paragraph it reads as, or is that paragraph when it is empty
        // (#3497).
        "- [x] <br>\n  text\n",
        "- [x] <br>\n  <p>x</p>\n",
        "- [x] <br>\n  <blockquote>q</blockquote>\n",
    ];
    small_stack(move || {
        let schema = Schema::starter_kit();
        let deep = "> ".repeat(300);
        for shape in shapes {
            let quoted = |q: &str| -> String {
                let list = format!("{shape}- plain\n");
                list.lines().map(|l| format!("{q}{l}\n")).collect()
            };
            let kept = lines(&doc_from_markdown(&schema, &quoted("")).unwrap());
            let flat = doc_from_markdown(&schema, &quoted(&deep)).unwrap();
            assert!(container_depth(&flat) <= html_reader_max_depth());
            assert_eq!(lines(&flat), kept, "{shape:?}");
        }
    });
}

/// A flattened quote or item that held no block is an empty line, as a kept
/// one is an empty paragraph (#3479); one that held a nested list is that
/// list's lines and no empty line.
#[test]
fn flattened_empty_containers_read_as_kept_ones_read() {
    let shapes = [
        "-\n- [x] b\n- plain\n",
        "- a\n-\n- b\n",
        "- a\n-\n  - c\n- b\n",
        "1. a\n2.\n",
        "a\n\n>\n\nb\n",
        "> a\n>\n> > \n",
    ];
    small_stack(move || {
        let schema = Schema::starter_kit();
        let deep = "> ".repeat(300);
        for shape in shapes {
            let quoted =
                |q: &str| -> String { shape.lines().map(|l| format!("{q}{l}\n")).collect() };
            let kept = lines(&doc_from_markdown(&schema, &quoted("")).unwrap());
            assert!(
                kept.iter().any(String::is_empty) || shape.contains("  - c"),
                "positive control: {shape:?} kept has an empty line: {kept:?}"
            );
            let flat = doc_from_markdown(&schema, &quoted(&deep)).unwrap();
            assert!(container_depth(&flat) <= html_reader_max_depth());
            assert!(container_depth(&flat) > 100, "positive control: it nests");
            assert_eq!(lines(&flat), kept, "{shape:?}");
        }
    });
}
