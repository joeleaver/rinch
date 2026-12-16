use super::*;

#[test]
fn a_documents_focused_surface_is_its_own() {
    {
        let _a = rinch_core::push_dispatching_doc(21);
        set_focused_surface(Some(1001));
        assert_eq!(focused_surface_id(), Some(1001));
    }
    {
        let _b = rinch_core::push_dispatching_doc(22);
        assert_eq!(
            focused_surface_id(),
            None,
            "the other document's is not its own"
        );
        set_focused_surface(Some(1002));
    }
    {
        let _a = rinch_core::push_dispatching_doc(21);
        assert_eq!(
            focused_surface_id(),
            Some(1001),
            "kept while the other focused one"
        );
        set_focused_surface(None);
        assert_eq!(focused_surface_id(), None);
    }
    let _b = rinch_core::push_dispatching_doc(22);
    assert_eq!(focused_surface_id(), Some(1002));
    set_focused_surface(None);
}

/// Focus set from outside any document (the web, an embed host) is seen
/// by a document that has none of its own.
#[test]
fn focus_from_outside_any_document_is_everyones() {
    set_focused_surface(Some(1003));
    {
        let _doc = rinch_core::push_dispatching_doc(23);
        assert_eq!(focused_surface_id(), Some(1003));
    }
    set_focused_surface(None);
    assert_eq!(focused_surface_id(), None);
}
