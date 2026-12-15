//! HTML integer attributes (#1164): `start`, `colspan`, `rowspan`.

use super::*;

/// The first `ordered_list`'s `start` after importing `<ol start="{v}">`.
fn imported_ol_start(v: &str) -> Option<i64> {
    let html = format!("<ol start=\"{v}\"><li><p>x</p></li></ol>");
    let slice = slice_from_html(&s(), &html).unwrap();
    slice.content.child(0).attrs().get_int("start")
}

/// `(colspan, rowspan)` of the first cell after importing a one-row table
/// whose first cell carries `attrs`.
fn imported_first_cell_spans(attrs: &str) -> (i64, i64) {
    let html = format!("<table><tr><td {attrs}><p>a</p></td></tr></table>");
    let slice = slice_from_html(&s(), &html).unwrap();
    let cell = slice.content.child(0).child(0).child(0);
    (
        cell.attrs().get_int("colspan").unwrap(),
        cell.attrs().get_int("rowspan").unwrap(),
    )
}

/// `<ol start>` is read by HTML's rules for parsing integers, as Chrome
/// 153's `ol.start` reads it — not by `str::parse`, which refused a leading
/// space or trailing junk and accepted values past `i32`.
#[test]
fn ol_start_is_read_by_the_html_integer_rules() {
    let rows: &[(&str, i64)] = &[
        (" 3", 3),
        ("3abc", 3),
        ("2.5", 2),
        ("+4", 4),
        ("-2", -2),
        ("7", 7),
        // Errors read as the default, 1.
        ("abc", 1),
        ("", 1),
        ("99999999999", 1),
        ("2147483648", 1),
    ];
    for &(v, want) in rows {
        assert_eq!(imported_ol_start(v), Some(want), "start={v:?}");
    }
}

/// `colspan` is Chrome 153's `td.colSpan`: HTML's non-negative integer,
/// clamped to 1..=1000; an overflow is the maximum, an error or a negative
/// value is the default 1.
#[test]
fn colspan_is_read_and_clamped_as_chrome_reads_it() {
    let rows: &[(&str, i64)] = &[
        ("3abc", 3),
        (" 2", 2),
        ("4.9", 4),
        ("0", 1),
        ("-3", 1),
        ("abc", 1),
        ("1000", 1000),
        ("1001", 1000),
        ("99999999999", 1000),
        ("99999999999999999999999", 1000),
    ];
    for &(v, want) in rows {
        let attrs = format!("colspan=\"{v}\"");
        assert_eq!(imported_first_cell_spans(&attrs).0, want, "colspan={v:?}");
    }
}

/// `rowspan` is Chrome 153's `td.rowSpan` (clamped to 0..=65534, an
/// overflow the maximum), cut to the rows left in the cell's row group,
/// which is the span Chrome 153 lays out (#1176). Seven rows here, so a
/// value past them is 7. (`0` is covered by the section tests below: the
/// model has no "to the end" value, so it is resolved at import.)
#[test]
fn rowspan_is_read_as_chrome_reads_it_and_cut_to_its_row_group() {
    let rows: &[(&str, i64)] = &[
        ("3abc", 3),
        (" 2", 2),
        ("-3", 1),
        ("abc", 1),
        ("6", 6),
        ("7", 7),
        ("8", 7),
        ("65534", 7),
        ("99999999999", 7),
    ];
    for &(v, want) in rows {
        let html = format!(
            "<table><tr><td rowspan=\"{v}\"><p>a</p></td></tr>{}</table>",
            "<tr><td><p>b</p></td></tr>".repeat(6)
        );
        assert_eq!(imported_rowspans(&html)[0][0], want, "rowspan={v:?}");
    }
}

/// A rowspan does not reach past the end of its row group: Chrome 153
/// cuts it there (measured: a `rowspan="3"` cell in a one-row `<tbody>`
/// leaves the next `<tbody>`'s first cell in column 0). The import writes
/// the cut span, so the model grid is the one Chrome drew (#1176).
#[test]
fn a_rowspan_is_cut_at_the_end_of_its_row_group() {
    let html = "<table><tbody>\
                <tr><td rowspan=\"3\"><p>a</p></td><td><p>b</p></td></tr>\
                </tbody><tbody>\
                <tr><td><p>c</p></td><td><p>d</p></td></tr>\
                </tbody></table>";
    assert_eq!(imported_rowspans(html), vec![vec![1, 1], vec![1, 1]]);
    let html = "<table>\
                <tr><td rowspan=\"5\"><p>a</p></td><td rowspan=\"2\"><p>b</p></td></tr>\
                <tr><td><p>c</p></td></tr>\
                <tr><td><p>d</p></td><td><p>e</p></td></tr>\
                </table>";
    assert_eq!(
        imported_rowspans(html),
        vec![vec![3, 2], vec![1], vec![1, 1]]
    );
}

/// Every cell's `colspan`, row by row, of the first table in `html`.
fn imported_colspans(html: &str) -> Vec<Vec<i64>> {
    let slice = slice_from_html(&s(), html).unwrap();
    let table = slice.content.child(0);
    (0..table.child_count())
        .map(|r| {
            let row = table.child(r);
            (0..row.child_count())
                .map(|c| row.child(c).attrs().get_int("colspan").unwrap())
                .collect()
        })
        .collect()
}

/// A pasted row is as wide as its spans add up to, as Chrome lays it out
/// (it draws a row of 3001 columns): a colspan is cut only at Chrome's
/// 1000, and a rowspan only at the end of its row group (#1244). The
/// paste used to cut a row at 1000 columns, counting the columns carried
/// into it from above, which a load did not.
#[test]
fn a_pasted_rows_spans_are_kept_past_1000_columns() {
    let html = "<table><tr><td colspan=\"600\"><p>a</p></td>\
                <td colspan=\"600\"><p>b</p></td><td colspan=\"7\"><p>c</p></td></tr></table>";
    assert_eq!(imported_colspans(html), vec![vec![600, 600, 7]]);
    // Columns carried down by a rowspan do not shorten the row below.
    let html = "<table><tr><td colspan=\"700\" rowspan=\"2\"><p>a</p></td></tr>\
                <tr><td colspan=\"500\"><p>b</p></td></tr>\
                <tr><td colspan=\"500\"><p>c</p></td></tr></table>";
    assert_eq!(
        imported_colspans(html),
        vec![vec![700], vec![500], vec![500]]
    );
    // A cell beside 1000 carried columns keeps its spans.
    let html = "<table>\
                <tr><td colspan=\"1000\" rowspan=\"3\"><p>a</p></td>\
                <td rowspan=\"3\"><p>b</p></td></tr>\
                <tr><td colspan=\"4\" rowspan=\"2\"><p>c</p></td></tr>\
                <tr><td><p>d</p></td></tr></table>";
    assert_eq!(
        imported_colspans(html),
        vec![vec![1000, 1], vec![4], vec![1]]
    );
    assert_eq!(imported_rowspans(html), vec![vec![3, 3], vec![2], vec![1]]);
}

/// Every cell's `rowspan`, row by row, of the first table in `html`.
fn imported_rowspans(html: &str) -> Vec<Vec<i64>> {
    let slice = slice_from_html(&s(), html).unwrap();
    let table = slice.content.child(0);
    (0..table.child_count())
        .map(|r| {
            let row = table.child(r);
            (0..row.child_count())
                .map(|c| row.child(c).attrs().get_int("rowspan").unwrap())
                .collect()
        })
        .collect()
}

/// `rowspan="0"` spans to the end of the cell's row group, which is what
/// Chrome 153 lays out. The model has no such value (a span is at least
/// 1), so the import writes the number of rows left in the group — two
/// explicit `<tbody>`s here, so the first cell spans its own three rows
/// and not the table's four.
#[test]
fn rowspan_zero_spans_to_the_end_of_its_row_group() {
    let html = "<table><tbody>\
                <tr><td rowspan=\"0\"><p>a</p></td><td><p>b</p></td></tr>\
                <tr><td><p>c</p></td></tr>\
                <tr><td><p>d</p></td></tr>\
                </tbody><tbody>\
                <tr><td><p>e</p></td></tr>\
                </tbody></table>";
    assert_eq!(
        imported_rowspans(html),
        vec![vec![3, 1], vec![1], vec![1], vec![1]]
    );
}

/// Bare rows written before an explicit `<tbody>` are their own group, and
/// keep their place: the group is closed where the wrapper opens.
#[test]
fn bare_rows_before_a_tbody_are_a_group_of_their_own() {
    let html = "<table>\
                <tr><td rowspan=\"0\"><p>a</p></td></tr>\
                <tr><td><p>b</p></td></tr>\
                <tbody><tr><td><p>c</p></td></tr></tbody>\
                </table>";
    assert_eq!(imported_rowspans(html), vec![vec![2], vec![1], vec![1]]);
    assert_eq!(
        reserialize_via_slice(&s(), html),
        "<table><tr><td rowspan=\"2\"><p>a</p></td></tr>\
         <tr><td><p>b</p></td></tr><tr><td><p>c</p></td></tr></table>"
    );
}

/// A run of bare `<tr>`s is one row group (the HTML parser wraps it in an
/// implicit `<tbody>`), and one that follows an explicit group starts a new
/// one. A `rowspan="0"` in a group's last row spans that row alone.
#[test]
fn rowspan_zero_in_bare_rows_and_a_groups_last_row() {
    let html = "<table><thead>\
                <tr><th rowspan=\"0\"><p>h</p></th></tr>\
                </thead>\
                <tr><td rowspan=\"0\"><p>a</p></td></tr>\
                <tr><td><p>b</p></td></tr>\
                <tr><td><p>c</p></td><td rowspan=\"0\"><p>d</p></td></tr>\
                </table>";
    assert_eq!(
        imported_rowspans(html),
        vec![vec![1], vec![3], vec![1], vec![1, 1]]
    );
}
