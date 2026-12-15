//! One remembered hit-test answer (#908).

/// One remembered hit-test answer: the document and the hit cache generation
/// it was computed at, the point asked about, and the answer (#908).
#[derive(Clone, Copy, Debug)]
pub(crate) struct HitMemo {
    pub(super) doc_key: u64,
    pub(super) generation: u64,
    pub(super) x: u32,
    pub(super) y: u32,
    pub(super) hit: Option<u64>,
    /// Where the event's click and drag walks start there
    /// (`hit_testing::event_target_at` of `hit`, else `hit`), once something
    /// asked: `None` until then (#2648, #2647). The element the event
    /// targets (`RinchApp::shared_target`) is read from it.
    pub(super) target: Option<Option<u64>>,
}
