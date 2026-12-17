//! Counting `font-size-adjust` used-size searches in the frame they were
//! made in (#3781, #3835).

use crate::dom_impl::RinchDocument;

impl RinchDocument {
    /// Add the `font-size-adjust` used sizes searched for since the last
    /// call, by the document's layout context and its font-metrics provider,
    /// to the current frame (`perf::Counter::SizeAdjustSearches`). Layout
    /// calls it when it ends, and the app at each frame's end, so a search
    /// made between (a field's text shaped for a click, a restyle outside
    /// layout) is counted in the frame it was made in (#3835).
    pub fn count_size_adjust_searches(&mut self) {
        use crate::perf::Counter;
        self.tree
            .perf
            .count_size_adjust_searches(&mut self.layout_cx);
        self.tree.perf.add(
            Counter::SizeAdjustSearches,
            self.device_params.font_metrics.take_size_adjust_searches(),
        );
    }
}
