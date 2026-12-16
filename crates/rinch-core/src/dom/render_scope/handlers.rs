//! Registering a render's event handlers.

use super::*;

impl RenderScope {
    /// Register a click event handler and return a handler ID.
    ///
    /// The handler will be invoked when the element with the corresponding
    /// `data-rid` attribute is clicked.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let handler_id = scope.register_handler(|| {
    ///     println!("Button clicked!");
    /// });
    /// element.set_attribute("data-rid", &handler_id.to_string());
    /// ```
    #[doc(hidden)]
    pub fn register_handler<F: Fn() + 'static>(
        &mut self,
        callback: F,
    ) -> crate::events::EventHandlerId {
        crate::events::register_handler(std::rc::Rc::new(callback))
    }

    /// Register an input event handler and return a handler ID.
    ///
    /// The handler will be invoked when the element with the corresponding
    /// `data-oninput` attribute receives input, passing the new value.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let handler_id = scope.register_input_handler(|value| {
    ///     println!("Input value: {}", value);
    /// });
    /// element.set_attribute("data-oninput", &handler_id.to_string());
    /// ```
    #[doc(hidden)]
    pub fn register_input_handler<F: Fn(String) + 'static>(
        &mut self,
        callback: F,
    ) -> crate::events::EventHandlerId {
        crate::events::register_input_handler(crate::events::InputCallback::new(callback))
    }

    /// Register a file-drop event handler and return its ID.
    ///
    /// The handler receives the list of file paths dropped from the OS.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let handler_id = scope.register_file_drop_handler(|paths| {
    ///     println!("Dropped files: {:?}", paths);
    /// });
    /// element.set_attribute("data-onfiledrop", &handler_id.to_string());
    /// ```
    #[doc(hidden)]
    pub fn register_file_drop_handler<F: Fn(Vec<std::path::PathBuf>) + 'static>(
        &mut self,
        callback: F,
    ) -> crate::events::EventHandlerId {
        crate::events::register_file_drop_handler(crate::events::FileDropCallback::new(callback))
    }

    /// Register an `ondropfiles` handler (issue #1771) and return its id: the
    /// files dropped from the OS onto an element carrying `data-ondropfiles`,
    /// as [`LocalFile`](crate::file::LocalFile)s. While it runs,
    /// [`get_click_context`](crate::events::get_click_context) holds the drop
    /// point and that element's box, on the desktop and on the web (#1822).
    #[doc(hidden)]
    pub fn register_files_drop_handler<F: Fn(Vec<crate::file::LocalFile>) + 'static>(
        &mut self,
        callback: F,
    ) -> crate::events::EventHandlerId {
        crate::events::register_files_drop_handler(callback)
    }

    /// Register a scroll event handler and return its ID.
    ///
    /// The handler receives a [`ScrollEvent`](crate::events::ScrollEvent)
    /// carrying the container's offset on both axes.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let handler_id = scope.register_scroll_handler(|ev| {
    ///     println!("Scrolled to: {}, {}", ev.scroll_top, ev.scroll_left);
    /// });
    /// element.set_attribute("data-onscroll", &handler_id.to_string());
    /// ```
    #[doc(hidden)]
    pub fn register_scroll_handler<F: Fn(crate::events::ScrollEvent) + 'static>(
        &mut self,
        callback: F,
    ) -> crate::events::EventHandlerId {
        crate::events::register_scroll_handler(crate::events::ScrollCallback::new(callback))
    }

    /// Register an `onscrollsnapchange` or `onscrollsnapchanging` handler
    /// (issue #3694) and return its ID, for the element's
    /// `data-onscrollsnapchange` / `data-onscrollsnapchanging` attribute. The
    /// handler receives the [`SnapEvent`](crate::events::SnapEvent).
    #[doc(hidden)]
    pub fn register_snap_handler<F: Fn(crate::events::SnapEvent) + 'static>(
        &mut self,
        callback: F,
    ) -> crate::events::EventHandlerId {
        crate::events::register_snap_handler(crate::events::SnapCallback::new(callback))
    }

    /// Register an element key handler (`onkeydown` / `onkeyup`, issue
    /// #1678) and return its ID. The callback answers whether it consumed the
    /// key — see [`KeyCallback`](crate::events::KeyCallback).
    ///
    /// ```ignore
    /// let id = scope.register_key_handler(|k| k.key == "Enter" && !k.shift);
    /// element.set_attribute("data-onkeydown", &id.to_string());
    /// ```
    #[doc(hidden)]
    pub fn register_key_handler<F: Fn(&crate::events::KeyEventData) -> bool + 'static>(
        &mut self,
        callback: F,
    ) -> crate::events::EventHandlerId {
        crate::events::register_key_handler(crate::events::KeyCallback::new(callback))
    }

    /// Register an element wheel handler (`onwheel`) and return its ID. The
    /// callback answers whether it consumed the wheel — see
    /// [`WheelCallback`](crate::events::WheelCallback).
    ///
    /// ```ignore
    /// let id = scope.register_wheel_handler(|w| w.modifiers.ctrl);
    /// element.set_attribute("data-onwheel", &id.to_string());
    /// ```
    #[doc(hidden)]
    pub fn register_wheel_handler<F: Fn(&crate::events::WheelEvent) -> bool + 'static>(
        &mut self,
        callback: F,
    ) -> crate::events::EventHandlerId {
        crate::events::register_wheel_handler(crate::events::WheelCallback::new(callback))
    }
}
