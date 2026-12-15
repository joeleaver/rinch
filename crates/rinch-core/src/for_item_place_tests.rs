//! Which copy the search picks for each kind of place (issue #3127).

use std::cell::Cell;

use super::{Copied, Owned, Through, Value};

#[derive(Clone, Copy, PartialEq, Debug)]
struct Pos {
    x: i32,
}

#[derive(PartialEq, Debug)]
struct Tag(u64);

struct Counter {
    hits: Cell<u32>,
    tag: Tag,
}

#[derive(Clone)]
struct Chip {
    id: u64,
    name: String,
    pos: Pos,
    counter: &'static Counter,
}

/// The search as the macro emits it, for `$root.<path>`: the leaf projection,
/// then each proper prefix (shortest first) with the rest of the path.
macro_rules! search {
    ($root:ident, $leaf:expr $(, $prefix:expr => $rest:expr)*) => {{
        #[allow(unused_imports)]
        use super::{PickCopy as _, PickOther as _};
        let __s = super::start(&$root, $leaf);
        let __s = (&&super::leaf(__s)).pick();
        $(let __s = (&&super::prefix(__s, $prefix, $rest)).pick();)*
        super::Finish::finish(__s)
    }};
}

fn counter() -> &'static Counter {
    Box::leak(Box::new(Counter {
        hits: Cell::new(0),
        tag: Tag(7),
    }))
}

fn chip() -> Chip {
    Chip {
        id: 3,
        name: "three".into(),
        pos: Pos { x: 1 },
        counter: counter(),
    }
}

#[test]
fn a_copy_place_is_copied() {
    let chip = chip();
    let id: Copied<u64> = search!(chip, |p| &p.id, |p| p => |v| &v.id);
    assert_eq!(*id, 3);
    let x: Copied<i32> = search!(chip, |p| &p.pos.x, |p| p => |v| &v.pos.x, |p| &p.pos => |v| &v.x);
    // `Copy`, so the `Clone::clone` each site takes is this copy.
    let mut mine = x;
    *mine += 1;
    assert_eq!((*x, *mine), (1, 2), "each copy is its own");
}

/// A place read through a `&'static` reference keeps reading through it: a
/// write to its `Cell` is seen by every copy, and a field that is not `Clone`
/// needs nothing of it.
#[test]
fn a_place_behind_a_copy_prefix_is_read_through_it() {
    let chip = chip();
    let hits = search!(chip, |p| &p.counter.hits,
        |p| p => |v| &v.counter.hits,
        |p| &p.counter => |v| &v.hits);
    let other = hits; // `Copy`: a copy of the reference
    other.set(5);
    assert_eq!((hits.get(), chip.counter.hits.get()), (5, 5));
    let tag = search!(chip, |p| &p.counter.tag,
        |p| p => |v| &v.counter.tag,
        |p| &p.counter => |v| &v.tag);
    assert!(*tag == Tag(7));
    fn through<Pk, L, R>(_: &Through<Pk, L, R>) {}
    through(&tag);
}

/// A reference item is itself the `Copy` prefix.
#[test]
fn a_reference_item_is_the_prefix() {
    let row: &'static Counter = counter();
    let hits = search!(row, |p| &p.hits, |p| p => |v| &v.hits);
    hits.set(9);
    assert_eq!(row.hits.get(), 9);
}

#[test]
fn a_place_with_nothing_copy_on_its_path_is_cloned() {
    let chip = chip();
    let name: Owned<String> = search!(chip, |p| &p.name, |p| p => |v| &v.name);
    let mut mine = Clone::clone(&name);
    mine.push('!');
    assert_eq!((name.as_str(), mine.as_str()), ("three", "three!"));
}

#[test]
fn a_whole_binding_gives_its_value() {
    let chip = chip();
    let whole: Owned<Chip> = search!(chip, |p| p);
    assert_eq!(Value::value(whole).name, "three");
    let pos = Pos { x: 4 };
    let whole: Copied<Pos> = search!(pos, |p| p);
    assert_eq!(Value::value(whole), Pos { x: 4 });
}
