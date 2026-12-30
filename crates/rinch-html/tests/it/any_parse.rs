//! No document overflows the stack, whatever it holds (#3095).

use std::process::{Command, Stdio};

use rinch_core::dom::DomTree;
use rinch_dom::RinchDocument;
use rinch_html::{AllowList, Policy, clean, clean_at, queries, text};

/// What a wasm module gets, for the cleaner itself.
const STACK: usize = 1 << 20;

/// What a Rust thread gets, for rinch-dom reading the result (on the web the
/// browser's DOM does).
const DOM_STACK: usize = 2 << 20;

/// Set in the child process that cleans one of the documents.
const CASE: &str = "RINCH_HTML_ANY_PARSE_CASE";

/// Deep nesting and long selectors.
fn documents() -> [String; 7] {
    let deep = "<div>".repeat(2_500);
    let formulas = "<form><math><mtext></form><form><mglyph><style></math>";
    let siblings = "<i></i>".repeat(2_500);
    let long = |combinator: &str| {
        let selector = format!("{}i", combinator.repeat(2_000));
        format!("<style>{selector}{{color:red}}</style>{siblings}")
    };
    [
        format!("<style>p{{color:red}}</style>{deep}x"),
        format!("{formulas}{deep}x"),
        long("i+"),
        long("i~"),
        long("i+").replace("{color", ",;{color"),
        long("i~").replace("{color", ",x;y,b{color"),
        format!(
            "<style>{}i{}{{color:red}}</style><i style=\"width:{}1px\">",
            ":not(".repeat(2_000),
            ")".repeat(2_000),
            "calc(".repeat(2_000)
        ),
    ]
}

/// Every public way through the cleaner; what came out.
fn every_entry(document: &str) -> Vec<String> {
    let mut out = Vec::new();
    let narrow = AllowList::new()
        .tags(["div", "p", "b", "i"])
        .carry("*", "data-x");
    for user_css in ["", "div, p { color: red }"] {
        for allow in [None, Some(narrow.clone())] {
            let policy = Policy {
                user_css: user_css.into(),
                allow,
                ..Policy::default()
            };
            for cleaned in [clean(document, &policy), clean_at(document, &policy, 400.0)] {
                text(&cleaned.html);
                clean(&cleaned.html, &policy);
                out.push(cleaned.html);
            }
        }
    }
    text(document);
    queries(document);
    out
}

fn on_a_stack_of<T: Send + 'static>(size: usize, f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(size)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap()
}

/// A stack overflow ends the process, so each document has one of its own:
/// this test again, told which.
#[test]
fn every_document_stays_within_the_stack() {
    if let Ok(case) = std::env::var(CASE) {
        let document = documents()[case.parse::<usize>().unwrap()].clone();
        let cleaned = on_a_stack_of(STACK, move || every_entry(&document));
        on_a_stack_of(DOM_STACK, move || {
            for html in cleaned {
                let mut dom = RinchDocument::new();
                let body = dom.body();
                dom.set_inner_html(body, &html);
            }
        });
        return;
    }
    let children: Vec<_> = (0..documents().len())
        .map(|case| {
            Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "any_parse::every_document_stays_within_the_stack",
                ])
                .env(CASE, case.to_string())
                .stderr(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()
                .unwrap()
        })
        .collect();
    let children: Vec<_> = children
        .into_iter()
        .map(|child| child.wait_with_output().unwrap())
        .collect();
    let failed: Vec<_> = (0..)
        .zip(&children)
        .filter(|(_, child)| !child.status.success())
        .map(|(case, child)| format!("{case}: {}", String::from_utf8_lossy(&child.stderr)))
        .collect();
    assert!(failed.is_empty(), "{failed:#?}");
}

/// How many of the words `W0W`, `W1W`… are not in what `document` is cleaned
/// to.
fn lost(document: &str, words: usize) -> usize {
    let html = clean(document, &Policy::default()).html;
    (0..words)
        .filter(|n| !html.contains(&format!("W{n}W")))
        .count()
}

#[test]
fn a_sloppy_mail_keeps_all_its_words() {
    let looks = |n: usize| format!("color=\"#{:06x}\" face=\"Verdana, Arial\" size=2", n % 8);
    for (what, paragraph) in [
        // Every look is opened again in every paragraph.
        ("open fonts", "<p><font {look}>{word}"),
        // Each paragraph nests one deeper than the last.
        (
            "fonts open past their paragraph",
            "<p><font {look}>{word}</p>",
        ),
        ("open blocks", "<div {look}>{word}"),
    ] {
        let document: String = (0..1_500)
            .map(|n| {
                paragraph
                    .replace("{look}", &looks(n))
                    .replace("{word}", &format!("W{n}W"))
            })
            .collect();
        assert_eq!(lost(&document, 1_500), 0, "{what}");
    }
}

/// So does one with many looks, with its links, pictures and paragraphs, and
/// each paragraph's own look.
#[test]
fn a_mail_of_many_looks_keeps_its_links_pictures_and_blocks() {
    for (looks, blocks) in [(25, 400), (40, 300), (100, 300), (200, 400), (1_000, 1_000)] {
        for (block, open, close) in [
            ("<div", "<div>", "</div>"),
            ("<p", "<p>", ""),
            ("<li", "<ul><li>", "</ul>"),
        ] {
            let document: String = (0..blocks)
                .map(|n| {
                    let look = format!("color=#{:06x} face=arial", n % looks);
                    format!(
                        "{open}<font {look}>W{n}W <a href=http://x.y/{n}>go</a>\
                         <img src=data:image/{n}>{close}"
                    )
                })
                .collect();
            let html = clean(&document, &Policy::default()).html;
            let what = format!("{open} {looks} {blocks}");
            assert_eq!(lost(&document, blocks), 0, "{what}");
            for kept in ["href=\"http://x.y/", "src=\"data:image/", block] {
                let count = html.matches(kept).count();
                assert!(count >= blocks, "{what}: {count} {kept}");
            }
            let last = format!("color=\"#{:06x}\"", (blocks - 1) % looks);
            assert!(html.contains(&last), "{what}");
            assert!(html.len() < 4 << 20, "{what}: {}", html.len());
        }
    }
}

/// What comes out can be parsed again within the same limits, by a browser or
/// an app, whatever the cleaning took out.
#[test]
fn the_result_is_no_more_work_than_the_document() {
    let looks: String = (0..450)
        .map(|n| format!("<b data-x={n} dir=a{n}>"))
        .collect();
    let blocks: String = (0..3_000).map(|n| format!("<div>W{n}W</div>")).collect();
    let document = format!("<p>{looks}<object>{blocks}");
    let narrow = AllowList::new()
        .tags(["div", "p", "b"])
        .carry("*", "data-x");
    for allow in [None, Some(narrow)] {
        let policy = Policy {
            allow,
            ..Policy::default()
        };
        let html = clean(&document, &policy).html;
        assert!((0..3_000).all(|n| html.contains(&format!("W{n}W"))));
        assert!(html.len() < 4 << 20, "{}", html.len());
        let mut again = html.clone();
        for _ in 0..2 {
            again = clean(&again, &policy).html;
            assert!(again.len() < 4 << 20, "{} {}", html.len(), again.len());
        }
        assert!(again.matches("<div>").count() >= 3_000);
    }
}

/// Comments, pictures in the text and tags too long to keep whole cost no
/// words, and what comes after them keeps its formatting.
#[test]
fn what_follows_a_long_tag_or_comment_is_read_as_usual() {
    let line = "QUJD".repeat(19) + "\r\n";
    let comment = "    <td>\"cell\"</td>\r\n".repeat(8_000);
    let attributes: String = (0..40_000).map(|n| format!("a{n}='>' ")).collect();
    for (what, long) in [
        (
            "picture",
            format!(
                "<img src=\"data:image/png;base64,{}\">",
                line.repeat(34_000)
            ),
        ),
        ("comment", format!("<!--{comment}-->")),
        ("attributes", format!("<i {attributes}>in</i>")),
        ("end tag", format!("<i>in</i {attributes}>")),
    ] {
        let document = format!("<!-- logo -->{long}<p>one</p>{long}<p>two <b>three</b></p>");
        let html = clean(&document, &Policy::default()).html;
        assert!(html.contains("<p>one</p>"), "{what}");
        assert!(html.ends_with("<p>two <b>three</b></p>"), "{what}");
    }
}

/// Seconds each in a debug build, a minute or more if a step looks through
/// all that came before it.
#[test]
fn a_long_document_takes_time_in_step_with_its_length() {
    let many = |n: usize, tag: &dyn Fn(usize) -> String| (0..n).map(tag).collect::<String>();
    let tag = |n| format!("<p {}>", many(n, &|n| format!("a{n} ")));
    for (what, document) in [
        ("body", many(40_000, &|n| format!("<body a{n}>"))),
        ("html", many(40_000, &|n| format!("<html a{n}>"))),
        ("one tag", tag(250_000)),
        (
            "a tag after deep blocks",
            "<div>".repeat(2_100) + &tag(250_000),
        ),
        ("two tags", tag(120_000) + &tag(120_000)),
        ("rules", {
            let rules = "*{}".repeat(30_000);
            format!("<style>{rules}</style>{}", "<i></i>".repeat(10_000))
        }),
    ] {
        let start = std::time::Instant::now();
        clean(&document, &Policy::default());
        let took = start.elapsed();
        assert!(took.as_secs() < 20, "{what}: {took:?}");
    }
}
