//! [`NodeTree`], the document's node storage, and every piece of per-document
//! state it carries.

mod a11y_changes;
mod animations;
mod atomic;
mod blocks;
mod counts;
mod damage;
mod declaration_blocks;
mod ifc;
mod images;
mod interaction;
mod invalidation;
mod out_of_flow;
mod paint_features;
mod scroll;

pub use a11y_changes::A11yChanges;
pub use animations::Animations;
pub use atomic::AtomicInlineCaches;
pub use blocks::BlockStructure;
pub use counts::ElementCounts;
pub use damage::PaintDamage;
pub(crate) use declaration_blocks::DeclarationBlocks;
pub use ifc::IfcState;
pub use images::PendingImages;
pub use interaction::Interaction;
pub use invalidation::Invalidation;
pub use out_of_flow::OutOfFlowState;
pub use paint_features::PaintFeatures;
pub use scroll::{RootScrollStyle, ScrollState, SnapEventKind, SnapEventRecord, SnapRecord};

use std::collections::HashMap;
use std::sync::Arc;

use rinch_core::image::ImageLoader;
use servo_arc::Arc as ServoArc;
use style::properties::PropertyDeclarationBlock;
use style::shared_lock::{Locked, SharedRwLock};

use crate::image_cache::ImageCache;

use super::RawNodeId;

/// The node tree, stored in a slab for stable IDs.
///
/// The nodes, the Taffy tree and the state most passes share are fields of
/// their own; the rest of the per-document state is grouped by responsibility
/// into one field per concern ([`Self::invalidation`], [`Self::damage`],
/// [`Self::ifc`], [`Self::animations`], …), each type defined in its own
/// `node/tree/` module.
pub struct NodeTree {
    /// All nodes, indexed by RawNodeId.
    pub nodes: crate::node_slab::NodeSlab,
    /// The root document node ID.
    pub root_id: RawNodeId,
    /// The html element node ID.
    pub html_id: RawNodeId,
    /// The body element node ID.
    pub body_id: RawNodeId,
    /// Parsed hint blocks many elements share, by their CSS text: what
    /// `legacy_hints::cell_hints_css` maps onto cells, and the `direction` a
    /// `dir=auto` element resolves to (#2272).
    pub cell_hints: std::sync::Mutex<HashMap<String, ServoArc<Locked<PropertyDeclarationBlock>>>>,
    /// One parsed block per distinct inline `style` and presentational-hint
    /// text, so equal inline styles make one rule node (`DeclarationBlocks`).
    pub(crate) declaration_blocks: DeclarationBlocks,
    /// Stylo styles shared between elements whose cascades had the same
    /// inputs (`style_resolution::cascade_sharing`).
    pub(crate) cascade_sharing: crate::style_resolution::CascadeSharingCache,
    /// Whether no loaded `:has()` that Stylo's bloom filter could reject
    /// looks among siblings, so that the filter may be used
    /// (`RinchNode::add_element_unique_hashes`). Refreshed after every
    /// stylist flush.
    pub(crate) has_filter_allowed: bool,
    /// Whether the cascade has met an element in the `dir=auto` state (#2272).
    /// Sticky. Until it has, a text or child-list change looks for no
    /// `dir=auto` ancestor to restyle (`RinchDocument::note_dir_auto_content`).
    pub dir_auto_seen: std::sync::atomic::AtomicBool,
    /// The layout tree: Taffy's, and rinch's own beside it, edited
    /// together (`LayoutTree`, `docs/design/taffy-own-storage.md` stage 1).
    pub taffy: super::LayoutTree,
    /// Viewport dimensions for resolving vh/vw CSS units.
    pub viewport: crate::layout::Viewport,
    /// Shared lock for Stylo CSS engine.
    pub guard: SharedRwLock,
    /// Cache of loaded and decoded images.
    pub image_cache: ImageCache,
    /// Image loader for fetching image data (file, network, etc.).
    pub image_loader: Option<Arc<dyn ImageLoader>>,
    /// How many times `run_taffy_compute` has run over this tree.
    ///
    /// Instrumentation, not state: `resolve_layout`'s `!layout_dirty` early
    /// return is a **behaviour** — a paint-only restyle must not pay for a
    /// compute — and nothing observable distinguishes "took the cheap path" from
    /// "recomputed and got the same answer". This counter is what lets a fixture
    /// pin the cheap path (issue #678, whose repair widens what sets
    /// `layout_dirty` and so could have swallowed it). One `u64` increment per
    /// compute.
    ///
    /// Kept beside [`perf`](Self::perf)'s `taffy_root_computes`, which counts
    /// the same thing per frame; this one is never reset.
    pub taffy_computes: u64,
    /// How many times `resolve_layout` has taken its `ifc_dirty` branch — the
    /// structural pass (`sync_display_contents`, IFC setup, anonymous boxes,
    /// atomic-inline sizing) over the whole document.
    ///
    /// Instrumentation, like [`Self::taffy_computes`]: a restyle that changes
    /// no structure must not pay for this pass, and nothing else observable
    /// says whether it ran.
    ///
    /// Twin of [`perf`](Self::perf)'s `ifc_setup_passes`, which counts the
    /// same pass per frame; this one is never reset.
    pub ifc_setup_passes: u64,
    /// Per-frame performance counters (see [`crate::perf`]). Instrumentation,
    /// not state: nothing reads them to decide anything.
    pub perf: crate::perf::PerfCounters,
    /// Moved by `RinchDocument::note_fonts_registered` whenever faces are
    /// registered on the document's `font_cx` after it was laid out. A text
    /// control's cached font metrics are keyed on it (#1177).
    pub font_generation: u64,
    /// Which IFC roots keep their shaped lines (`crate::text_residency`).
    pub text_residency: crate::text_residency::TextResidency,
    /// The hit tester's memo (subtree extents, stacking sequences), valid
    /// until something bumps its generation. See [`crate::hit_cache`].
    pub hit_cache: crate::hit_cache::HitCache,
    /// Moved by a transition or animation tick that writes a `transform`, or
    /// moves a background or border colour across alpha 0 (#2741): what a
    /// window's input region depends on that the hit cache's generation does
    /// not see (it keys only whether a transform is `none`, and no colour).
    /// Kept apart so a pointer move keeps its memo through such a tick; read
    /// only by a window whose `InputRegion` is `Painted` or `Marked`.
    pub region_generation: u64,
    /// The device pixels per CSS px this document is painted at — the
    /// display scale, set with the Stylo device pixel ratio
    /// (`RinchDocument::set_device_pixel_ratio`). A scroll offset is kept on
    /// this grid ([`Self::snap_scroll_offset`], #1543), so scrolled content
    /// moves by whole device pixels.
    pub device_scale: f64,
    /// Scale factor for text rendering (1.0 on desktop, >1.0 on HiDPI/mobile).
    /// Applied to Parley font sizes so glyphs rasterize at physical pixel resolution.
    pub text_scale: f32,
    /// What style, layout and restyle work the next frame owes: the dirty sets, the
    /// walk flags and the epochs that stamp a layout.
    pub invalidation: Invalidation,
    /// What the next paint must redraw, and the paint-side caches whose entries
    /// it ages: paint-dirty nodes, removed rects, scrollbars, raster and tile caches.
    pub damage: PaintDamage,
    /// Flags that say a document has used a paint feature, so the painter can skip
    /// a pass no node needs.
    pub paint_features: PaintFeatures,
    /// The document's preferred colour scheme, for what paint colours itself
    /// (a native control).
    pub(crate) prefers_dark: bool,
    /// Inline formatting context bookkeeping: which IFC roots exist, which are
    /// dirty, their measure leaves and caches, and the text-layout stamps.
    pub ifc: IfcState,
    /// Sizes and layouts cached for atomic inlines (inline-blocks and the like):
    /// containing-block widths and heights, min-content sizes, leaf layouts and
    /// line baselines.
    pub atomic: AtomicInlineCaches,
    /// Block-level structure the layout passes track: floats, tables, line clamps,
    /// anonymous and split boxes, and outside list markers.
    pub blocks: BlockStructure,
    /// Absolutely positioned boxes: which are placed, which overflow, their static
    /// positions, and the passes still owed to them.
    pub out_of_flow: OutOfFlowState,
    /// Scrolling requests and locks: smooth scrolls, scroll-into-view and
    /// fraction requests, clamps, and the `lock_scroll` roots.
    pub scroll: ScrollState,
    /// Which nodes the user is interacting with: hover, focus, the keyboard editor,
    /// `:active`, and form-control selection state.
    pub interaction: Interaction,
    /// Running CSS transitions and animations, and the nodes they restyle.
    pub animations: Animations,
    /// Image work queued for the host: background URLs to load and `<img>` errors
    /// to report.
    pub images: PendingImages,
    /// Counts of elements and attributes that let a whole-document pass be skipped
    /// when none exist.
    pub counts: ElementCounts,
    /// What changed for an accessibility tree since it last looked (#2737):
    /// `None` (and free) until assistive technology activates the window.
    /// See [`A11yChanges`].
    pub a11y_changes: Option<Box<A11yChanges>>,
    /// How many times a Taffy attachment has had to be repaired since this
    /// tree was created (#477): an insertion index clamped into range, or an
    /// insert Taffy refused. Monotonic, never reset.
    ///
    /// A non-zero value means the DOM and the Taffy tree disagreed about a
    /// shape one of them had already accepted, which is never benign — the
    /// affected node is attached in the wrong place. Every increment is also
    /// `tracing::warn!`-logged with both node ids; this counter exists so a
    /// test or a devtools surface can assert on the *absence* of divergence
    /// without scraping logs.
    ///
    /// **In shipped code this is provably zero**, not hopefully zero:
    /// `compute_taffy_child_index` returns an in-range index by construction,
    /// and the clamp makes `insert_child_at_index` total (`taffy 0.14.0`, like
    /// 0.12.2, can only fail it with `ChildIndexOutOfBounds`). So a non-zero value is not a
    /// tolerable condition to be handled — it is evidence that a regression of
    /// the #477 class has been reintroduced.
    ///
    /// **Monotonic, never reset.** It answers *"has this tree ever diverged"*,
    /// not *"did it diverge this frame"* — a per-frame question would need a
    /// snapshot-and-compare at the call site, which nothing needs yet.
    ///
    /// See `crate::RinchDocument::attach_taffy_child_at`.
    //
    // Note for a future field: `NodeTree` and its field groups are `pub` with
    // all-`pub` fields and are not `#[non_exhaustive]`, so adding one is
    // strictly breaking for any downstream struct literal. Nothing in-tree
    // constructs them that way (`NodeTree::new` and each group's `new` are the
    // constructors), which is why this was acceptable. A field that belongs
    // to one responsibility goes in that group's module, not here.
    pub taffy_attach_faults: usize,
}

impl Default for NodeTree {
    fn default() -> Self {
        Self::new()
    }
}
