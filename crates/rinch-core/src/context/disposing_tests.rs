use super::*;

/// While a document is disposed its code reads it as the dispatching
/// document, but what it makes for later records none; once the guard
/// drops, both are as before.
#[test]
fn a_disposing_document_is_read_but_not_recorded() {
    let _outer = push_dispatching_doc(3);
    {
        let _disposing = push_disposing_doc(9);
        assert_eq!(current_dispatching_doc(), Some(9));
        assert_eq!(CallbackFrame::current().doc(), None);
        // An effect of another document run inside the disposal records
        // its own.
        let _other = push_dispatching_doc(4);
        assert_eq!(CallbackFrame::current().doc(), Some(4));
    }
    assert_eq!(current_dispatching_doc(), Some(3));
    assert_eq!(CallbackFrame::current().doc(), Some(3));
}
