//! Files dropped from outside the page on an `ondropfiles` element (#1771).

use super::*;

/// Whether a drag carries files from outside the page (`types` holds
/// `"Files"`).
pub(crate) fn drag_carries_files(event: &web_sys::DragEvent) -> bool {
    event.data_transfer().is_some_and(|dt| {
        let types = dt.types();
        (0..types.length()).any(|i| types.get(i).as_string().as_deref() == Some("Files"))
    })
}

/// The element a drag event is over (its target, or a text node's parent).
fn drag_target_element(event: &web_sys::DragEvent) -> Option<web_sys::Element> {
    let target = event.target()?.dyn_into::<web_sys::Node>().ok()?;
    match target.dyn_ref::<web_sys::Element>() {
        Some(el) => Some(el.clone()),
        None => target.parent_element(),
    }
}

/// Every file a drop carries, in order. Read while the event is dispatched,
/// the only time a `DataTransfer` can be; the `File`s stay readable after.
pub(crate) fn dropped_files(dt: &web_sys::DataTransfer) -> Vec<web_sys::File> {
    dt.files()
        .map(|list| (0..list.length()).filter_map(|i| list.get(i)).collect())
        .unwrap_or_default()
}

/// Hand `files`, dropped by `event`, to the `ondropfiles` handler nearest the
/// drop target (issue #1771), with the click context desktop gives a drop
/// handler. `false` when no live handler is there.
pub(crate) fn dispatch_dropped_files(
    event: &web_sys::DragEvent,
    files: Vec<web_sys::File>,
) -> bool {
    let Some((handler_el, Some(id))) =
        drag_target_element(event).and_then(|el| nearest_drop_zone(&el))
    else {
        return false;
    };
    set_click_context_for(
        &handler_el,
        Some((event.client_x() as f32, event.client_y() as f32)),
        events::TextHitInfo::default(),
        events::MouseButton::Left,
        modifiers_from_event(event),
    );
    // `rinch::file`'s browser half exists only on wasm32; a host build of
    // this crate (a workspace check) has no browser files to convert.
    #[cfg(target_arch = "wasm32")]
    let files = files.into_iter().map(rinch::file::from_web_file).collect();
    #[cfg(not(target_arch = "wasm32"))]
    let files = {
        drop(files);
        Vec::new()
    };
    events::dispatch_files_drop_event(id, files)
}

/// `dragover` / `drop` of files from outside the page over a file-drop zone
/// (issue #1771). Bubble phase, after the editor's capture listeners:
/// a drop an editor already handled (it prevented the default, and handed the
/// files it did not take to [`dispatch_dropped_files`] itself) is left alone.
/// Over a handler both events are prevented — `dragover`, or the browser never
/// delivers the drop; `drop`, or it opens the file in place of the page.
pub(super) fn install_file_drop(browser_doc: &web_sys::Document) {
    let over = Closure::wrap(Box::new(move |event: web_sys::DragEvent| {
        if event.default_prevented() || !drag_carries_files(&event) {
            return;
        }
        // Over a paths-only (`onfiledrop`) zone the drop is prevented too,
        // with nothing to take it: it is the nearest zone, as on desktop, and
        // the browser must not open the file in place of the page.
        if let Some((_, files)) = drag_target_element(&event).and_then(|el| nearest_drop_zone(&el))
        {
            event.prevent_default();
            if let Some(dt) = event.data_transfer() {
                dt.set_drop_effect(if files.is_some() { "copy" } else { "none" });
            }
        }
    }) as Box<dyn FnMut(_)>);
    browser_doc
        .add_event_listener_with_callback("dragover", over.as_ref().unchecked_ref())
        .unwrap();
    over.forget();
    let drop = Closure::wrap(Box::new(move |event: web_sys::DragEvent| {
        if event.default_prevented() || !drag_carries_files(&event) {
            return;
        }
        if drag_target_element(&event)
            .and_then(|el| nearest_drop_zone(&el))
            .is_none()
        {
            return;
        }
        event.prevent_default();
        let files = event
            .data_transfer()
            .map(|dt| dropped_files(&dt))
            .unwrap_or_default();
        let _root = crate::mark_event_root(&event);
        dispatch_dropped_files(&event, files);
    }) as Box<dyn FnMut(_)>);
    browser_doc
        .add_event_listener_with_callback("drop", drop.as_ref().unchecked_ref())
        .unwrap();
    drop.forget();
}
