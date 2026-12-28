//! A file manager for one drag: the source's side of XDND over x11rb.

use std::path::Path;

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, PropMode,
    SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// Drag `file` to the middle of the window titled `title` and drop it once the
/// window accepts it. Returns when the window has said it is finished.
pub fn drop_file(x: &RustConnection, root: u32, title: &str, file: &Path) {
    let atom = |name: &str| {
        let atom = x.intern_atom(false, name.as_bytes()).unwrap();
        atom.reply().unwrap().atom
    };
    let titled = |window: &u32| {
        let name = x.get_property(false, *window, AtomEnum::WM_NAME, AtomEnum::ANY, 0, 64);
        name.unwrap()
            .reply()
            .is_ok_and(|name| name.value == title.as_bytes())
    };
    let windows = x.query_tree(root).unwrap().reply().unwrap().children;
    let target = windows.into_iter().find(titled).expect("the window");
    let size = x.get_geometry(target).unwrap().reply().unwrap();
    let (cx, cy) = (size.width as i16 / 2, size.height as i16 / 2);
    let at = x.translate_coordinates(target, root, cx, cy).unwrap();
    let at = at.reply().unwrap();

    let source = x.generate_id().unwrap();
    let (class, visual) = (WindowClass::INPUT_ONLY, x11rb::COPY_FROM_PARENT);
    let none = CreateWindowAux::new();
    x.create_window(0, source, root, 0, 0, 1, 1, 0, class, visual, &none)
        .unwrap();
    let selection = atom("XdndSelection");
    x.set_selection_owner(source, selection, x11rb::CURRENT_TIME)
        .unwrap();
    let uri_list = atom("text/uri-list");
    let copy = atom("XdndActionCopy");
    let send = |kind: &str, data: [u32; 4]| {
        let [a, b, c, d] = data;
        let message = ClientMessageEvent::new(32, target, atom(kind), [source, a, b, c, d]);
        x.send_event(false, target, EventMask::NO_EVENT, message)
            .unwrap();
    };
    let position = (at.dst_x as u32) << 16 | at.dst_y as u32;
    let (status, finished) = (atom("XdndStatus"), atom("XdndFinished"));

    send("XdndEnter", [5 << 24, uri_list, 0, 0]);
    send("XdndPosition", [0, position, x11rb::CURRENT_TIME, copy]);
    // Both at once, so that nothing answers the first before the second.
    x.flush().unwrap();
    let mut dropped = false;
    loop {
        match x.wait_for_event().unwrap() {
            Event::SelectionRequest(asked) => {
                let uris = format!("file://{}\r\n", file.display());
                let (window, property) = (asked.requestor, asked.property);
                x.change_property8(
                    PropMode::REPLACE,
                    window,
                    property,
                    uri_list,
                    uris.as_bytes(),
                )
                .unwrap();
                let answer = SelectionNotifyEvent {
                    response_type: SELECTION_NOTIFY_EVENT,
                    sequence: 0,
                    time: asked.time,
                    requestor: window,
                    selection,
                    target: asked.target,
                    property,
                };
                x.send_event(false, window, EventMask::NO_EVENT, answer)
                    .unwrap();
                x.flush().unwrap();
            }
            Event::ClientMessage(message) if message.type_ == status && !dropped => {
                // The pointer rests: a refusal here is the last word.
                let accepted = message.data.as_data32()[1] & 1 == 1;
                assert!(accepted, "the first position is refused");
                dropped = true;
                send("XdndDrop", [0, x11rb::CURRENT_TIME, 0, 0]);
                x.flush().unwrap();
            }
            Event::ClientMessage(message) if message.type_ == finished => return,
            _ => {}
        }
    }
}
