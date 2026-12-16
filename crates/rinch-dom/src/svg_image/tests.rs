use super::bytes::guarded;
use super::*;

#[test]
fn sniffing_finds_the_svg_root_after_a_prolog() {
    assert!(sniff_svg(b"<svg xmlns='http://www.w3.org/2000/svg'/>"));
    assert!(sniff_svg(
        b"\xEF\xBB\xBF  <?xml version='1.0'?>\n<!-- c -->\n<!DOCTYPE svg>\n<svg>"
    ));
    assert!(sniff_svg(b"<svg:svg xmlns:svg='x'>"));
    assert!(!sniff_svg(b"<svgx>"));
    assert!(!sniff_svg(b"<html><svg>"));
    assert!(!sniff_svg(b"\x89PNG\r\n"));
    assert!(!sniff_svg(b"<!-- never closed"));
}

#[test]
fn a_panic_fails_the_image_not_the_app() {
    let r: Result<(), String> = guarded("SVG parsing", || panic!("boom"));
    assert_eq!(r, Err("SVG parsing panicked: boom".to_string()));
}

#[test]
fn the_prescan_counts_depth_across_comments_and_quotes() {
    let nest = |n: usize| format!("{}{}", "<g a='>'><!-- <g> -->".repeat(n), "</g>".repeat(n));
    assert!(prescan(nest(MAX_DEPTH).as_bytes()).is_ok());
    assert!(prescan(nest(MAX_DEPTH + 1).as_bytes()).is_err());
    assert!(prescan(b"<g/><g/><g></g>").is_ok());
}

#[test]
fn a_source_names_svg_by_extension_or_media_type() {
    assert!(source_says_svg("icons/a.svg"));
    assert!(source_says_svg("https://x/a.SVG?v=2#frag"));
    assert!(source_says_svg("data:image/svg+xml;base64,AAAA"));
    assert!(source_says_svg("data:IMAGE/SVG+XML,%3Csvg"));
    assert!(!source_says_svg("a.svgz"));
    assert!(!source_says_svg("data:image/png;base64,AAAA"));
    assert!(!source_says_svg("svg"));
}
