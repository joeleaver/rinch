use super::*;

fn run(svg: &str) -> Result<String, String> {
    let doc = Document::parse(svg).unwrap();
    sanitize(&doc)
}

#[test]
fn path_data_counts_real_vertices() {
    // `.1.1.1…` is many numbers, `h`/`v` one each.
    let (_, n) = path_data(&format!("M0 0{}", "l.1.1".repeat(100)));
    assert_eq!(n, 101);
    let (_, n) = path_data("M0 0h1v1h1v1z");
    assert_eq!(n, 6);
}

#[test]
fn a_duplicate_id_resolves_to_the_first_of_the_kind_wanted() {
    let out = run(r##"<svg xmlns="http://www.w3.org/2000/svg"><path id="a"/><linearGradient id="a"><stop/></linearGradient><linearGradient id="a"><stop/></linearGradient><mask id="b"/><rect fill="url(#a)" mask="url(#a)" stroke="url(#b)"/></svg>"##).unwrap();
    // The fill reaches the first gradient `a` (i2), not the path or the
    // second gradient; no `a` is a mask, so the mask is dropped; `b` is
    // a mask, not a paint server: the stroke is none.
    assert!(out.contains("fill=\"url(#i2)\""), "{out}");
    assert!(!out.contains("mask=\"url"), "{out}");
    assert!(out.contains("stroke=\"none\""), "{out}");
    // Every id in the output is distinct.
    let ids: Vec<&str> = out
        .match_indices(" id=\"")
        .map(|(i, _)| &out[i..i + 8])
        .collect();
    let unique: HashSet<&&str> = ids.iter().collect();
    assert_eq!(ids.len(), unique.len(), "{out}");
}

#[test]
fn ignored_subtrees_are_left_out_and_their_ids_resolve_to_nothing() {
    let out = run(r##"<svg xmlns="http://www.w3.org/2000/svg"><image><filter id="f"><feTurbulence/></filter></image><rect filter="url(#f)"/></svg>"##).unwrap();
    assert!(!out.contains("filter"), "{out}");
    assert!(!out.contains("image"), "{out}");
}

#[test]
fn css_is_inlined_by_specificity_and_order() {
    let out = run(r##"<svg xmlns="http://www.w3.org/2000/svg"><style>rect { fill: red } .a { fill: blue } #b { stroke: green }</style><rect class="a" id="b" fill="yellow"/></svg>"##).unwrap();
    assert!(out.contains("fill=\"#0000ff\""), "{out}");
    assert!(out.contains("stroke=\"#008000\""), "{out}");
    assert!(!out.contains("style"), "{out}");
}
