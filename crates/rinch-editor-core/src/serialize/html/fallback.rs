//! The export fallback: the markup an app gives for a node the writer has no
//! HTML for ([`set_html_fallback`]).

use super::*;

type HtmlFallbackFn = Rc<dyn Fn(&Node) -> Option<String>>;

thread_local! {
    /// The registered fallbacks, oldest first; the last one answers.
    static HTML_FALLBACKS: RefCell<Vec<(u64, HtmlFallbackFn)>> = const { RefCell::new(Vec::new()) };
    static NEXT_FALLBACK: Cell<u64> = const { Cell::new(0) };
}

/// Give exported HTML markup for an `embed`: `fallback` is asked about every
/// block atom the writer writes as `<div data-pm-type="…">` (the starter kit's
/// `embed`), and what it answers is written **inside** that element — a static
/// table for a sheet, an `<img>` of a canvas — so another application shows
/// something where the app drew a node view. `None` leaves the element empty.
///
/// It is asked about every inline atom that keeps app data attributes too (the
/// starter kit's `image`), for an image an app draws with a node view (node
/// views C). An `<img>` cannot hold children, so an image it answers `Some`
/// for is written as `<span data-pm-type="image" …>markup</span>` **in place
/// of** the `<img>`, carrying the same attributes (`src`, `alt`, `title`,
/// `width`, its data attributes): another application shows the app's markup
/// where the editor showed its component, and rinch reads the span back as the
/// same image. An image it answers `None` for is the plain `<img>`. That markup
/// must be phrasing content (valid inside a `<span>`: text, `<b>`, `<img>`, a
/// `<span>`): a block in it (`<div>`, `<table>`, `<p>`) would make the reader
/// split the paragraph around it.
///
/// It applies to [`node_to_html`] and to the clipboard copy-out
/// ([`slice_to_html`]); the element still carries the atom and its data
/// attributes, and rinch's reader ignores what is inside it, so a copy pasted
/// back into an editor, or exported HTML loaded again, is the same embed. (A
/// browser's copy of a page showing the export carries no [`CLIPBOARD_MARK`],
/// so pasted into an editor it is the fallback's content, not an embed.)
/// Markdown writes the bare element. The markup is written as given, not
/// escaped, and is the app's to make safe. It must be markup that is valid
/// inside a `<div>`: well-formed (an unclosed `<div>` in it would take the
/// element's end tag), and no bare table or list parts — a `<li>`, `<td>` or
/// `<tr>` not inside its own `<ul>`/`<table>` — since in an embed inside a list
/// item or a table cell the reader's implied end tags close the *outer* item
/// or cell there, and the markup reads back as a new item, cell or row. A
/// whole `<table>…</table>` or `<ul>…</ul>` is fine.
///
/// Per thread. The returned guard unregisters it when dropped (`mem::forget`
/// it to keep it for the thread's life). Registrations stack: while a later
/// one lives it answers, and dropping it brings the earlier one back; dropping
/// an earlier one never removes a later one. The callback runs with nothing
/// borrowed, so it may itself export HTML.
pub fn set_html_fallback(
    fallback: impl Fn(&Node) -> Option<String> + 'static,
) -> HtmlFallbackGuard {
    let token = NEXT_FALLBACK.with(|n| {
        let t = n.get();
        n.set(t + 1);
        t
    });
    HTML_FALLBACKS.with(|f| f.borrow_mut().push((token, Rc::new(fallback))));
    HtmlFallbackGuard {
        token,
        _not_send: PhantomData,
    }
}

/// Unregisters a [`set_html_fallback`] callback when dropped.
#[must_use = "dropping the guard unregisters the fallback at once"]
pub struct HtmlFallbackGuard {
    pub(in crate::serialize::html) token: u64,
    /// The registry is per thread.
    pub(in crate::serialize::html) _not_send: PhantomData<*const ()>,
}

impl std::fmt::Debug for HtmlFallbackGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HtmlFallbackGuard")
            .field("token", &self.token)
            .finish()
    }
}

impl Drop for HtmlFallbackGuard {
    fn drop(&mut self) {
        // `try_with`: a guard kept in a thread local can drop after the registry.
        // The entry is taken out under the borrow and dropped after it: the
        // callback may own another registration's guard, whose own drop needs
        // the registry (dropped inside `retain`, it found it borrowed and its
        // registration stayed for good).
        let gone = HTML_FALLBACKS
            .try_with(|f| {
                let mut f = f.try_borrow_mut().ok()?;
                let i = f.iter().position(|(t, _)| *t == self.token)?;
                Some(f.remove(i))
            })
            .ok()
            .flatten();
        drop(gone);
    }
}

/// The current fallback's markup for `node`, called with the registry not
/// borrowed.
pub(in crate::serialize::html) fn html_fallback_for(node: &Node) -> Option<String> {
    let fallback = HTML_FALLBACKS
        .try_with(|f| f.borrow().last().map(|(_, cb)| cb.clone()))
        .ok()??;
    fallback(node)
}
