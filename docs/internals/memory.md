# Memory while drawing

Read this page when your task touches: how much memory rinch holds and why,
the memory probe (`examples/mem-probe`), caches that must stay bounded, or a
report that "rinch uses a lot of memory".

## Measuring: `examples/mem-probe`

The probe opens one window on a scene, lets it settle (8 ticks), then takes
the scene's steps one a tick (250 ms) and prints a JSON line a step:

- `heap_kb` / `heap_peak_kb`: live heap and its high-water mark during the
  step, from a counting `#[global_allocator]` around glibc's (`alloc.rs`).
  The peak is reset after every sample, so a step's peak is what that step's
  frames needed at once (to within one block: a `realloc` is counted as
  freeing the old block before taking the new one). Under `dhat-heap` the
  peak is never reset: it is the run's.
- `malloc_used_kb` / `malloc_free_kb` / `malloc_mmap_kb`: glibc's
  `mallinfo2` (in use, kept free, mmapped chunks).
- `rss_kb` / `hwm_kb` / `rss_anon_kb` / `rss_file_kb` / `rss_shmem_kb`:
  `/proc/self/status`; `hwm_kb` is reset after each sample (`clear_refs` 5).
  Shmem is where softbuffer's Wayland buffers show.
- `gpu_mapped_kb`: resident mappings of `/dev/dri` (on a discrete GPU this
  stays near 0: VRAM is not RSS, and the probe cannot see it).
- `atlas_kb` / `atlas_masks` / `atlas_runs`: the thread's glyph-mask atlas
  (accounted bytes, masks, runs), which both painters draw text from.
- An `after` line a tick after the last step's (work a step finishes a frame
  late, such as a resize's present, shows there), then a last `trim` line: RSS `malloc_trim(0)` gave back, i.e. what was only
  glibc's retained free memory.

```text
cargo build --release -p mem-probe
examples/mem-probe/run.sh OUTDIR [SCENE...]     # both renderers, isolated headless KWin (4K output)
python3 -I examples/mem-probe/summary.py OUTDIR/*.jsonl
```

Scenes (`scenes.rs`): `text` (3000 paragraphs, ~210k words, five font
styles, scrolled a screen a step), `markup` (the same paragraphs, each
holding a link, bold and emphasis, as an article or a mail does, scrolled the
same way), `images` (120 registered 480x320 RGBA
pictures, half translucent, scrolled), `editor` (the rich-text editor with a
4000-block document, scrolled), `zoo` (ui-zoo's sections but the media ones,
one a step), `resize` (the text page through 1280x800 … 3840x2160 … 800x600),
`gallery` (12 new 640x480 PNG files a step, the previous page's gone from the
document), `notes` (a notes app going from note to note: a new `Editor` on a
new 200-block document each step, in place of the last). `MEM_PROBE_ROUNDS=N`
runs `zoo` N times over, to tell growth from a cache filling.

**The GPU renderer, all day:** `mem-probe --scene monitor` is a system
monitor's window (20 SVG graphs and their labels updated each step, a step a
second, `--period 20` to fill it fast) sampled with VRAM, GTT, wgpu's
allocations, RSS by mapping and glibc's arenas; `bo-trace/` attributes VRAM to
the calls that made it. Both, and what they measured, are on
`memory-gpu.md`.

**Per node:** `target/release/mem-probe --nodes ROWS` needs no window: it
builds a list document headless and prints `size_of::<Node>()` and the heap
a node takes (see "Memory per node" below).

**Shaped text by why it is unseen:** `target/release/mem-probe
--text-residency text|markup|zoo [--scrolls N]` needs no window either: it
mounts the scene in `rinch::testing::TestApp` (1280x800), settles it, and
sorts every IFC root into `visible`, `scrolled_away`, `overflow_clipped`,
`outside_window`, `display_none` or `detached`, printing the heap with
eviction and with every root shaped again, then each category's Parley and
other `InlineLayout` bytes (`residency.rs`; see "Shaped text out of view"
below).

**A freed tree:** `target/release/mem-probe --high-water ROWS` needs no
window: it builds ROWS rows of `li > span > text` in a scrolling list, lays
out and paints them, swaps the list for an empty one and does it again, then
a third time with a node created while the rows live (a status line) that
keeps their slots from being dropped. It prints the peak heap, what the heap
keeps after each free (`retained_kb`, `retained_again_kb`,
`retained_pinned_kb`) and the slab's slot bound after each (see "A freed tree
gives its node storage back" below). Under `dhat-heap` it stops right after
the first free, so dhat's end is the retained state.

**A clipping container:** `target/release/mem-probe --overflow
none|auto|hidden|clip [--rows N]` needs no window: it mounts rinchmon's
overview in `rinch::testing::TestApp` (1180x1060, the software painter): a
40px header above a grid of 10 keyed cards holding N keyed rows in all (300 by
default), the grid given `overflow-y` of that value (none: no `overflow`). It
changes every row's figure 12 times and prints the live heap after and the
highest peak of a step (see "A scroller's clip holds no mask" below).

**Churn:** `examples/mem-probe/dhat-diff.py FEW.json MANY.json` compares two
dhat runs that differ only in `MEM_PROBE_ROUNDS` and lists the sites whose
live bytes at the end grew with the rounds: what views already torn down
left behind.

**Attribution:** build with `--features dhat-heap` (and
`CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`, best in a second build dir:
`cargo-alt`) and run in a directory of its own; it writes `dhat-heap.json`.
`examples/mem-probe/dhat-top.py dhat-heap.json` groups the bytes live at the
heap's peak and at the end by what was allocated and the first rinch frame.

## What it measured (2026-12-02, main `82cf28c12`, AMD discrete GPU, release)

MiB. "settled" is after the first frames; peaks are the highest of any step;
"end" after the last step.

| run | settled heap | settled RSS | peak heap | peak RSS | end heap | end RSS |
|---|---|---|---|---|---|---|
| text, software | 133.6 | 160.9 | 133.6 | 165.3 | 133.6 | 165.0 |
| text, GPU | 133.3 | 227.5 | 134.8 | 231.1 | 134.4 | 231.0 |
| editor, software | 110.1 | 128.9 | 111.5 | 138.6 | 110.3 | 138.1 |
| editor, GPU | 108.6 | 199.2 | 110.3 | 203.2 | 109.1 | 202.8 |
| images, software | 79.7 | 119.6 | 109.5 | 157.3 | 109.5 | 157.3 |
| images, GPU | 76.2 | 185.0 | 76.2 | 187.5 | 76.2 | 187.5 |
| zoo, software | 9.8 | 60.3 | 38.3 | 97.1 | 30.9 | 97.1 |
| zoo, GPU | 7.6 | 129.7 | 32.9 | 167.7 | 25.7 | 167.7 |
| resize, software | 133.6 | 162.9 | 175.7 | 247.1 | 134.8 | 219.5 |
| resize, GPU | 133.3 | 232.2 | 142.3 | 255.2 | 141.8 | 255.2 |
| gallery, software | 25.3 | 66.9 | 396.6 | 445.6 | 391.5 | 445.6 |
| gallery, GPU | 22.6 | 132.8 | 391.3 | 505.4 | 388.9 | 505.4 |
| notes, software | 18.5 | 57.2 | 18.9 | 66.1 | 18.8 | 66.1 |
| notes, GPU | 17.0 | 132.4 | 17.7 | 136.3 | 17.4 | 136.3 |

The `images` scene's app holds its own 120 pictures (70.3 MiB of the heap):
they are registered with `register_rgba`, which rinch shares without a copy.

### Drawing itself is not where the memory goes

Scrolling the text page moves the heap's high-water mark 0.5 MiB above
steady state; a frame allocates and frees little. The painters' caches are
bounded (the glyph-mask atlas at 32 MiB accounted, kept rasters at 48 MiB per
document, SVG rasters and minified images at 64 MiB each, the software
painter's mask/layer pools trimmed to the last 8 frames' need, the masks clip-sized since #3314). What is large
is what a document keeps, and three things nothing bounds.

### Who holds it

**The document, per node and per character** (text page, dhat at the end,
134 MiB):

| owner | MiB | why |
|---|---|---|
| Parley's shaped text, per paragraph (`ShapedCluster` 24.8, `Glyph` 19.8, `Character` 14.9, `Style` 6.4, runs, font instances) | ~70 | every IFC keeps its `parley::Layout` with the shaping data (clusters, glyphs, the per-character input) so it can break lines again without shaping; about 50 bytes a character |
| the node slab (`NodeSlab`, one `Vec<slab::Entry<Node>>`) | 24.6 | `size_of::<Node>()` is 3152 bytes, every node, text nodes included (`ComputedStyle` 1648 of them inline; a 496-byte `parley::Layout` for single-line inputs inline in every node); the slab grows by doubling |
| Taffy's node slotmap (`Slot<NodeData>`) | 12.0 | Taffy's per-node `Style` (592 bytes), cache and layouts |
| Stylo (`ComputedValues`, style structs, declaration blocks) | ~6 | shared between nodes with the same style |
| `InlineLayout`, IFC bookkeeping, text ranges | ~5 | |
| the software painter's pixmap | 3.9 | the window's size, 4 bytes a pixel |

**The editor** (4000 blocks, dhat at the peak, 111.5 MiB) is mostly nodes:
the node slab 49.3 MiB and Taffy's slotmap 24.0 MiB, 66% of the heap; Parley
is small there (the editor virtualises off-screen blocks, `editor.md`), Stylo
about 7 MiB, the view's `ViewDesc`s 1.6 MiB. Both slabs grow by doubling, so
up to half of each is capacity no node uses. **ui-zoo** peaks at 34 MiB, a
third of it the Virtual List section's own 8 MiB of items. **images**: the
premultiplied copies are 31.6 MiB (`premultiply_rgba`), the app's own
pictures 70.3 MiB.

**What nothing bounds**, the three findings that grow without limit or stay
after they are needed:

1. **Decoded pictures a document no longer uses** (`gallery`: +14.7 MiB a
   page, 25 → 391 MiB after 25 pages, both renderers). A document's
   `ImageCache` (`image_cache.rs`) drops an entry only when the document is
   torn down; nodes hold no picture, paint looks it up by source, so nothing
   tells the cache that the last `<img>` naming a source is gone. An image
   viewer, a mail client showing HTML mail, a thumbnail grid keep every
   picture they ever showed, decoded. (The GPU's copy in Vello's image atlas
   is VRAM, not measured here.)
2. **Presentation buffers after a shrink** (`resize`, software: shmem 45 MiB
   at 4K stays 45 MiB back at 800x600; RSS ends 57 MiB above where it began).
   softbuffer's Wayland backend grows each of its two shm pools to the next
   power of two of the largest size it was configured at and never shrinks
   them; rinch kept the `softbuffer::Surface` for the window's life (only the
   idle trim, #2843, dropped it). Maximise and restore once on a 4K screen
   and the window keeps a 4K pair. On the same step the heap peaked 14 MiB
   above steady state: `TinySkiaPainter::resize` allocated the new pixmap
   while the old one was alive.
3. **Premultiplied copies of translucent pictures** (`images`, software: heap
   +30 MiB as the page scrolls, never given back). `DecodedImage::premultiplied`
   keeps a premultiplied copy for as long as the picture is cached, beside
   the straight-alpha pixels: translucent pictures cost twice on the software
   painter. Bounded by the image cache's own lifetime, so finding 1 is what
   makes it unbounded.

### Text inside an IFC has no Taffy node (2026-12-03)

Every text node used to get a Taffy leaf at creation, and the IFC pass only
detached it: a slotmap slot (304 bytes in rinch's build after #3165), its `NodeContext::Text`
and a second copy of the text in its `TextMeasure`, for text Taffy never lays
out. Now a text node is born without one and gets a leaf only where Taffy
places it, a flex or grid item's own text; hidden text has none either (#3175)
(`crates/rinch-dom/src/text_leaf.rs`; the mechanism is in
`layout-and-style-invalidation.md`, "Text inside an IFC has no Taffy node").

Taffy nodes, read from the probe's document after its first layout:

| scene | before | after | text nodes |
|---|---|---|---|
| text | 6,004 | 3,004 | 3,000, none with a leaf |
| editor | 10,407 | 5,287 | 5,121, one with a leaf |

Heap and RSS, MiB (release, AMD discrete GPU, develop `62e89627e` against the
same with this change; "settled" after the first frames, "end" after the last
step):

| run | settled heap | end heap | settled RSS | end RSS |
|---|---|---|---|---|
| text, software | 37.2 → 33.7 | 37.7 → 34.1 | 116.6 → 114.8 | 120.0 → 119.2 |
| text, GPU | 36.7 → 33.2 | 38.0 → 34.4 | 189.3 → 184.2 | 193.2 → 187.4 |
| editor, software | 54.0 → 47.8 | 54.6 → 48.4 | 99.6 → 94.2 | 105.3 → 99.6 |
| editor, GPU | 52.2 → 46.0 | 53.2 → 47.0 | 167.3 → 161.9 | 172.5 → 166.9 |

About 1.2 KB a text node on both pages (3.5 MiB for 3,000, 6.2 MiB for
5,121): the slot, the context, the text's copy, and the slotmap's doubling
(the editor's 10,407 nodes sat in 16,384 slots; 5,287 fit in 8,192). The
heap here is far below the 2026-12-02 table's because #3165 (Taffy's node),
#3166 (shared `ComputedStyle`) and #3167 (off-screen text eviction) landed in
between.

### Taffy shares equal styles (2026-12-07)

After #3165 each element whose style was not Taffy's default still held its
own boxed `taffy::Style` (592 bytes, 608 with the box's header), and a list, a tree or a page of paragraphs
repeats a handful of styles over thousands of elements. The taffy fork now
keeps the styles a tree's nodes hold in one table, each once behind an `Rc`,
and a node given a style equal to one held shares it (fork PR #29;
`dependencies.md`, "Taffy Fork", item 35). Nothing in rinch changed but the
rev, and no layout moves.

Heap, release, counting allocator (develop `d4d1051d7` against the same with
the new rev). `style_rows_probe` (the rows below) and `mem-probe --nodes 1000`:

| | before | after |
|---|---|---|
| 1,000 tree rows | 17,190 KiB | 14,303 KiB (−2,887) |
| 5,000 tree rows | 76,860 KiB | 62,411 KiB (−14,449) |
| list probe, bytes a node laid out | 3,703 | 3,243 |

The scenes, MiB (AMD discrete GPU):

| run | settled heap | end heap | settled RSS | end RSS |
|---|---|---|---|---|
| text, software | 26.2 → 24.6 | 26.6 → 24.9 | 108.8 → 106.0 | 113.2 → 110.3 |
| text, GPU | 25.7 → 24.0 | 26.9 → 25.2 | 179.2 → 179.6 | 183.5 → 182.9 |
| editor, software | 37.8 → 34.8 | 38.3 → 35.3 | 81.4 → 77.4 | 90.8 → 86.8 |
| editor, GPU | 36.0 → 33.0 | 36.8 → 33.8 | 152.5 → 152.9 | 159.0 → 156.8 |
| notes, software | 11.0 → 10.7 | 11.1 → 10.8 | 56.5 → 55.5 | 65.0 → 63.9 |
| notes, GPU | 9.2 → 9.0 | 9.4 → 9.2 | 128.5 → 131.5 | 131.6 → 134.4 |

About 580 bytes an element: almost the whole box, as a row holds a handful
of distinct styles. RSS moves within its run-to-run noise (a second run of
the fork's final head gave the same heap to 0.1 MiB, and RSS up to 17 MiB
apart from the first).
What Taffy still holds per node is its slotmap slot (`NodeData`, 296 bytes
in rinch's build, a 304-byte slot: two 76-byte `Layout`s and the 128-byte
`Cache`; 224 and 232 since the rounded `Layout` is computed when read, below)
with the slotmap's doubling, the children and parent slotmaps, and
the node contexts; measured below in "What Taffy holds per node".

### What Taffy holds per node (2026-12-07, develop `a56c03bb`)

dhat at the peak of `mem-probe --nodes 5000` (release, `--features
dhat-heap`): 45,000 DOM nodes, **35,004 Taffy nodes** (the probe's
`taffy_nodes`, `layout_boxes` since stage 4 of the port; inline text has none), grouped by the type allocated:

| Structure | MB | Bytes a Taffy node |
|---|---|---|
| node slotmap: 69,632 slots of 304 bytes (`NodeData`: two `Layout`s, the `Cache`, the style pointer) | 21.17 | 605 |
| `NodeContext` map (a hashed sparse secondary map) | 5.28 → **2.16** | 151 → **62** |
| children slotmap (69,632 × 32) | 2.23 | 64 |
| the caches' measure entries (out of line) | 1.68 | 48 |
| parents slotmap (69,632 × 24) | 1.67 | 48 |
| rinch's `taffy_map` (`NodeId` → `RawNodeId`) | 1.11 → **0** (removed) | 32 → **0** |
| child lists' heap | 0.55 | 16 |
| shared styles (fifteen distinct) | 0.01 | 0 |
| **total** | **33.69 → 29.46** | **962 → 842** (749 → 655 a DOM node) |

**Slim contexts, no `taffy_map`** (the bold figures above, same probe and
build after the change). `NodeContext` was 144 bytes in every bucket, sized by
`Text`'s `TextMeasure`, which copied the text and its inherited typography
from the node. It is now **16 bytes** (pinned by `node_context_is_16_bytes`):
every variant names its DOM node (`Text(id)`, `Element(id)`,
`InlineRoot(id)`), and the rare `Image`, `FormControl` and `Replaced`
measures are boxed. A text leaf's measure reads the text and the parent's
computed style live (`TextMeasure::of`), so the sync passes that copied them
are gone, and with them the stale-copy bugs (#625, #678). Every DOM-backed
Taffy node now carries a context, so the map holds about one entry per Taffy
node (65,536 buckets of 32 bytes), and the reverse lookup `taffy_map` did is
`NodeTree::dom_node_of`: the context's node, checked against that node's own
box (since stage 4, by the box's id), which also answers `None` for an IFC measure leaf. The probe:
**laid out 3,264 → 3,171 bytes a DOM node, built 2,277 → 2,272**
(`mem-probe --nodes 5000`, release). On top of the rounded layout computed
when read (below), the same change takes 3,152 → **3,059** laid out and
2,165 → 2,161 built; with both, Taffy and its maps are about 24.4 MB, 698
bytes a Taffy node.

The three slotmaps had 69,632 slots for 35,004 nodes: the count is just past
a doubling (34,816), so half the slots were empty, the worst case; the
average is a quarter. The sizes are rinch's build (`content_size` off), not
the fork's defaults. What dropping `TaffyTree` would save is worked out from
this table in `docs/design/taffy-own-storage.md`.

### The rounded layout is computed when read (2026-12-07, develop `b00d7ba83`)

A slot held two `Layout`s: the unrounded one, and the rounded one Taffy's
`round_layout` wrote after every compute. The rounded one is a pure function
of the unrounded one and the parent's *rounding origin* (its unrounded
position summed from the root the compute started at), so the fork now keeps
that origin, two floats, and `TaffyTree::layout` computes the rounded layout
from the two when it is read, by value (fork PR joeleaver/taffy-fork#30;
`docs/internals/dependencies.md`, "Taffy Fork" item 36). Every read is the
layout the stored one was, a detached node's included, so rinch's readers
see what they saw (all of them read between computes: a measure closure cannot
borrow the tree that is computing). `NodeData` is 224 bytes in
rinch's build, a 232-byte slot.

| `mem-probe --nodes 5000` | before | after |
|---|---|---|
| node slotmap (69,632 slots), dhat | 21.17 MB (304 bytes a slot) | 16.15 MB (232) |
| all three slotmaps, dhat (`slotmap::basic::Slot`) | 23.9 MiB | 19.1 MiB |
| Taffy and rinch's maps in all | 33.69 MB, 962 bytes a Taffy node | 28.68 MB, 819 |
| built, bytes a DOM node | 2,277 | 2,165 |
| laid out, bytes a DOM node | 3,264 | 3,152 (−112) |

The other rows of the table above did not move (dhat: contexts 5.03 MiB,
measure entries 1.60, `taffy_map` 1.06). Taffy is now 637 bytes of a DOM
node's 3,152 (20%). The slotmap is allocated as nodes are made, before
layout, which is why "built" falls by the same amount.

### The layout tree beside Taffy (2026-12-07, stage 1 of the port)

Stage 1 of `docs/design/taffy-own-storage.md` keeps rinch's own layout tree
beside Taffy's (`crates/rinch-dom/src/node/layout_tree/`): one 64-byte entry
for every node slot (since stage 3 the slot holds an 8-byte pointer to a
280-byte boxed entry, below; the box's Taffy
node, its layout parent, its layout children as a `Vec`, and its
`NodeContext`, which moved out of Taffy), `None` for a slot with no box, plus
each box's child list on the heap. Taffy's context per node shrinks from the
16-byte `NodeContext` to the 8-byte box id. It is storage added on purpose:
stage 4 removes Taffy's slotmaps, which this pays back.

| `mem-probe` rows, release | DOM nodes | laid out, bytes a DOM node: before → after |
|---|---|---|
| 1,000 | 9,000 | 3,116 → 3,236 (+120) |
| 5,000 | 45,000 | 3,059 → 3,153 (+94) |
| 50,000 | 450,000 | 2,707 → 2,784 (+77) |

Before is develop `97cc270e`; layout is unchanged.

### Layout state in the layout tree (2026-12-08, stage 3 of the port)

Stage 3 lays out over rinch's own tree (`layout_tree/view.rs`), so each box
now keeps its Taffy `Cache`, its unrounded `Layout` and its parent's rounding
origin (`BoxLayoutState`, 216 bytes, pinned by `a_layout_state_is_216_bytes`;
`layout_tree/results.rs`) in its own entry. The entry is boxed: a slot is an
8-byte pointer (`a_slot_entry_is_8_bytes`), so a slot with no box pays only
that, and a box is 280 bytes (`a_box_is_280_bytes`: 64 of links and context,
which stage 4 keeps at 64 by trading the Taffy id for the stored style, plus
the state). The way back from a Taffy id to its box is
a dense `Vec` indexed by the Taffy slot (8 bytes a Taffy slot), and Taffy's
nodes carry no context any more. Taffy's own slotmap still holds a cache and
layouts for every node it stores, unused now, so layout state is held twice
until stage 4 drops `TaffyTree` (304 bytes a Taffy node, plus the slotmap's
doubling).

| `mem-probe` rows, release | DOM nodes | laid out, bytes a DOM node: before → after |
|---|---|---|
| 1,000 | 9,000 | 3,243 → 3,347 (+104) |
| 5,000 | 45,000 | 3,154 → 3,269 (+115) |
| 50,000 | 450,000 | 2,784 → 2,920 (+136) |

Before is develop `26fa1329`; layout and every perf counter are unchanged. The
first version of stage 3 kept the state in a dense table beside 72-byte slots
and measured +211, +327 and +261 here.

### No `TaffyTree` (2026-12-08, stage 4 of the port, part 1)

Stage 4 removes `TaffyTree` from rinch-dom. The layout tree holds each box's
style (an 8-byte `StoredStyle`: equal styles shared through a `StyleTable`,
the default style held as none, as the fork's fix 5b did), and a box's Taffy
id is its own id, so Taffy's slotmap (its styles, its unused cache and layouts,
its parent and child lists, the slotmap's doubling) and the 8-byte way back
from a Taffy id are gone. A box stays 280 bytes: the stored style takes the
place of the Taffy id. The layout state is held once.

| `mem-probe` rows, release | DOM nodes | built, bytes a DOM node | laid out, bytes a DOM node: before → after |
|---|---|---|---|
| 1,000 | 9,000 | 1,895 → 1,598 | 2,797 → 2,500 (−297) |
| 5,000 | 45,000 | 2,064 → 1,594 | 2,967 → 2,498 (−469) |
| 50,000 | 450,000 | 1,918 → 1,541 | 2,816 → 2,439 (−377) |

Before is develop `a135d6d01`; layout and every perf counter are unchanged.
The 5,000-row probe gains the most because Taffy's slotmap had just doubled
there. `Node::taffy_id` (16 bytes a node) was part 2, below.

### No Taffy ids beside the layout tree (2026-12-08, stage 4 of the port, part 2)

Part 2 deletes the last Taffy ids rinch kept beside its own tree. A node's box
is named by the node's id, so `Node::taffy_id` (an `Option<taffy::NodeId>`,
16 bytes, always the node's own id since part 1) is gone: whether a node has
a box is whether the layout tree holds it (`LayoutTree::taffy_of_node`).
`IfcState::ifc_measure_leaves`, a map from each IFC root to its measure leaf,
is gone too: the leaf is named by its root, and the layout tree's leaf table
says which roots have one. `size_of::<Node>()` is 672 bytes in a release build
(688 before), 680 in a debug one (696), pinned by `node_stays_small`.

| `mem-probe` rows, release | DOM nodes | built, bytes a DOM node | laid out, bytes a DOM node: before → after |
|---|---|---|---|
| 1,000 | 9,000 | 1,598 → 1,582 | 2,500 → 2,484 (−16) |
| 5,000 | 45,000 | 1,594 → 1,578 | 2,498 → 2,482 (−16) |
| 50,000 | 450,000 | 1,541 → 1,525 | 2,439 → 2,423 (−16) |

Before is develop `f6e3d31f6`; layout and every perf counter are unchanged.
The whole saving is the field: 16 bytes in every node.

**The port in all** (`docs/design/taffy-own-storage.md`, stages 1 to 4),
laid out, bytes a DOM node, from develop before stage 1 (`97cc270e`) to after
part 2: 3,116 → 2,484 at 1,000 rows (−632), 3,059 → 2,482 at 5,000 (−577),
2,707 → 2,423 at 50,000 (−284). Stages 1 and 3 added storage on purpose
(+77 to +136 a stage), which stage 4 paid back with Taffy's slotmap and its
doubling.

### Building and tearing down views (churn)

Apps that live for days (a mail client, a notes app) build and drop views all
day, so what a dropped view leaves behind matters more than any one page.
Measured:

- **Swapping editors does not grow** (`notes`: 24 editors, each with its own
  200-block document, one replacing the last; the heap stays within 0.5 MiB
  of where it settled, both renderers).
- **ui-zoo's sections, six times over** (`zoo`, `MEM_PROBE_ROUNDS=6`): the
  heap ends 1.4 MiB a round higher on the software path (30 → 37 MiB) and
  2.7 MiB on the GPU path (25 → 40 MiB). `dhat-diff.py` between 2 and 6
  rounds names two owners:
  - **The glyph atlas** (software +3.1 MiB, mostly LCD masks, with swash's
    outlines; GPU +3.8 MiB): identical rounds kept rasterising masks the
    atlas did not hold. The cause was font identity, not sizes: see "The
    glyph atlas" below (fixed).
  - **A RenderSurface's last frame, GPU only** (+1 MiB a round, the frame
    `RenderSurfaceWriter::submit_frame` copied): the GPU path keeps each
    unmounted surface's frame alive. A leak; fix in progress.

### The glyph atlas (fix 8, measured 2026-12-03)

mem-probe samples the thread's atlas each step (`atlas_kb`, its accounted
bytes; `atlas_masks`; `atlas_runs`, one per font file, size, hinting,
synthesis and LCD mode). On `develop` `b66739fba`, KiB:

| scene | software | GPU | runs |
|---|---|---|---|
| text (3000 paragraphs, five styles), end | 257 | 433 | 6 |
| editor (4000 blocks), end | 246 | 422 | 7 |
| zoo, settled | 196 | 322 | 12 |
| zoo, one round | 1,572 | 2,495 | 106 / 102 |
| zoo, six rounds, before the fix | 6,076 | 9,877 | 489 / 481 |
| zoo, six rounds, after | 1,274 | 2,099 | 64 |

(The GPU path holds each mask twice, the coverage and its RGBA copy for
Vello: 5 bytes a pixel grey, 7 for LCD.)

**Why identical rounds needed new masks.** parley prunes a font context's
source cache every time it starts a layout (`SourceCache::prune(128, ..)` in
each builder): a font file no layout asked for in the last 128 builds leaves
it. The next layout that needs the file loads it again, as a new `Blob` with
a new id, and the atlas keys runs by `Blob::id`. So every face a zoo section
used and the next sections did not was a new font to the atlas when it came
back: about 85 new runs and 0.9 MiB (software) / 1.5 MiB (GPU) of masks a
round, growing toward `MAX_RUNS` (512) and the budget. The runs all printed
the same sizes; the font ids were new (after two rounds, 191 runs over 46
font ids; after the fix, 64 runs in all). Sizes were not the cause: two runs of all 106 had a
fractional size (15.6 and 14.41, from a `scale()` transition).

**The fix** (`fonts::shared_source_cache`): every font context is built over
one process-wide fontique source cache in shared mode, which keeps a weak
reference to each blob it loaded and hands a file back as that same blob
while anything still holds it; and each atlas run holds its font file's blob
(`Run::_font`), so a face the atlas has masks for keeps its id after every
layout that used it was dropped. Six zoo rounds now end where one did
(runs flat at 64 from round 2), and the heap at the end falls from 33.7 to
27.4 MiB (software) and 30.8 to 20.8 MiB (GPU): the atlas's 4.8 / 7.8 MiB,
and what else was keyed by blob id (swash's scaler cache, `font_keys`,
`color_faces`, `SizeChurn`). It also gives each face one blob across font
contexts: the document's, the hit-test context and a second window's no
longer load their own copies under ids of their own. A file nothing holds
any more is still unmapped by the prune. Pinned by
`crates/rinch-dom/tests/it/text_and_fonts/glyph_atlas_font_reload_tests.rs` and
the `fonts` and `glyph_atlas` unit tests on the shared cache and the run's
blob.

**The budget stays 32 MiB.** Keyed by the right identity, the atlas holds
what the app's text needs, a few hundred KiB for a document and about 2 MiB
for all of ui-zoo, an order of magnitude under the budget, so a smaller
budget would change nothing in these scenes. What does fill it is many
distinct glyphs and sizes: a CJK screen at 2x is about 40 MB of masks on its
own (the protected frames keep it whatever the budget), and each zoom level
is a new set of runs. There a smaller budget means rasterising again on
scroll and zoom, for at most 32 MiB saved. No trim when idle and no size
quantisation either: neither has a measurement behind it. One thing to
watch: the software painter has no `SizeChurn` (only the Vello painter draws
animating sizes as outlines), so a long `scale()` or `font-size` animation
on the software path keeps a run per frame's size until the budget evicts
it.

### In the field (2026-12-02, read from `/proc`, nothing attached)

- **Postrinch** after 8 hours: 310 MiB resident plus 265 MiB swapped, a
  high-water mark of 802 MiB, 70 threads, several 64 MiB glibc arenas (one
  per thread that allocated). It shows mail pictures as `data:` URLs, so the
  image cache's keys are whole base64 payloads, kept with the decoded
  pictures for the window's life (finding 1 above; its fix, PR #3159, drops them).
- **Pimble** after 2 days 8 hours: 464 MiB resident plus 707 MiB swapped, a
  high-water mark of 1.42 GiB, 87 threads, almost all of it anonymous memory.

Neither app's footprint is explained by one document's size (the largest
scene here holds 134 MiB); what these apps do all day is replace views and
show new pictures, which is where the unbounded findings below grow.

**The GPU renderer** costs about 70 MiB more RSS than the software one on
every scene, and none of it is rinch's heap (the heap is the same within
2 MiB): about 53 MiB is file-backed (Mesa's radeonsi, LLVM and the other
driver libraries, shared with every other GL/Vulkan process) and about 17 MiB
anonymous driver state. glibc reports 33–43 MiB free in its arenas on the GPU
path (Vello's shader setup on its init threads), but `malloc_trim` gives back
only 1–4 MiB: it is not resident. VRAM (surfaces, Vello's buffers and image
atlas) is outside RSS and outside this probe.

**glibc** does not hold much on the software path: free memory in its arenas
stays under 10 MiB and `malloc_trim` returns under 8 MiB in every scene.

## Shaped text out of view (2026-12-03, develop `62e89627e`, release)

An IFC root's Parley layout is dropped once paint has not drawn it for three
frames that would have, and shaped again when something reads it
(`docs/internals/layout-and-style-invalidation.md`, "Text out of view").
#3167 did this for roots of plain text; #3172 extends it to roots holding
inline elements (links, `<b>`, `<em>`, plain spans). Roots with an atomic
inline, an element's horizontal padding, border or margin, a background,
`vertical-align` or a relative element are still kept.

Settled heap in MiB, software / GPU, `run.sh OUT text markup editor notes zoo`
(develop before #3172, then with it, same machine, same run):

| scene | before | with #3172 | saved |
|---|---|---|---|
| `markup` (3000 marked-up paragraphs) | 133.1 / 132.8 | 96.3 / 96.1 | 36.8 / 36.7 |
| `text` (3000 plain paragraphs, #3167 already evicts them) | 37.3 / 36.7 | 37.3 / 36.7 | 0 |
| `editor` (4000 blocks) | 54.0 / 52.2 | 53.9 / 52.1 | 0.1 |
| `notes` | 12.5 / 10.8 | 12.2 / 10.5 | 0.3 |
| `zoo` | 9.0 / 6.8 | 9.0 / 6.8 | 0 (end heap 24.2 / 17.5 → 24.2 / 17.0) |

- **Where it pays:** long pages of marked-up text (articles, mail, docs).
  The marked-up page held 96 MiB more than the plain one before; the layouts
  of its paragraphs out of view were 37 MiB of that.
- **Where it does not:** ui-zoo's sections are short. At the probe's 4K
  output the most text roots a section mounts at once is 112, nearly all on
  screen (31 more keep an ellipsis). In the editor scene one block in 25 holds
  markup; the rest are plain paragraphs #3167 already evicts (633 of its 669
  roots were evicted at the end).
- **RSS** does not fall with the heap at once: glibc keeps the freed blocks
  (`malloc_trim` gave back 24 MiB on `markup`).

### By why the text is unseen (2026-12-08, develop `9593a90d9`, release)

`mem-probe --text-residency` (headless, 1280x800) sorts every IFC root by why
its text is unseen and counts what it holds. Live heap in KiB as the scene
settled (eviction run) and with every root shaped again and settled. The
second still includes the frozen `FontContext` copy eviction keeps (a clone
measures 5.0 KiB on `text`, 5.7 on `markup`), which a document that never
evicted would not hold. Then each category's bytes with every root
shaped:

```text
cargo build --release -p mem-probe
target/release/mem-probe --text-residency text   [--scrolls 24]
target/release/mem-probe --text-residency markup [--scrolls 24]
target/release/mem-probe --text-residency zoo
```

| scene | roots | evicted | heap | all shaped | saved |
|---|---|---|---|---|---|
| `text` | 3000 | 2984 | 22225.7 | 57951.8 | 35726.1 |
| `text`, scrolled 24 x 700 px | 3000 | 2967 | 22667.8 | 57954.3 | 35286.5 |
| `markup` | 3000 | 2984 | 51523.2 | 89070.7 | 37547.5 |
| `markup`, scrolled 24 x 700 px | 3000 | 2967 | 52066.9 | 89138.8 | 37071.9 |
| `zoo`, 18 sections summed | 577 | 286 | | | 2359.9 |

| scene | category | roots | Parley KiB | rest of `InlineLayout` KiB |
|---|---|---|---|---|
| `text` | visible | 15 | 132.2 | 26.2 |
| `text` | scrolled_away | 2985 | 36194.5 | 5625.9 |
| `markup` | visible | 15 | 140.0 | 35.2 |
| `markup` | scrolled_away | 2985 | 37998.2 | 7658.3 |
| `zoo` (summed) | visible | 230 | 510.3 | 372.4 |
| `zoo` (summed) | scrolled_away | 347 | 786.2 | 555.5 |

- **Every unseen root in these scenes is `scrolled_away`**; none is
  `overflow_clipped`, `outside_window`, `display_none` or `detached`. (The
  probe tests border boxes against clipping ancestors and does not know
  hoisted boxes; these scenes have none.) The scroller's eviction covers what
  there is to evict here.
- **What eviction cannot drop:** the rest of an `InlineLayout` (the text, the
  child positions, the spans) stays, 5.5 MiB on `text` and 7.5 MiB on
  `markup` for the roots out of view, a sixth to a fifth of their Parley
  bytes. An evicted root also keeps a line summary until it is restored and
  settled: measuring before settling counted 635 KiB more Parley bytes for
  `text`'s 2984 evicted roots (36829.5 KiB), about 218 bytes a root.
- **Restores are exact:** shaping every evicted root again gave 0
  `TextRestoreMismatches` in every scene, and every run settled.
- **ui-zoo** gains little: its largest saving is the `Tree` section, 100 of
  113 roots evicted, 328.5 KiB.

## Memory per node (2026-12-07, develop `3cc647ba4`, release)

`mem-probe --nodes ROWS` builds, headless, a list of `ROWS` rows shaped like
an app's tree or list (`li > div > span(text) + svg(path) + input`, with
classes, inline styles, a per-row `data-rid` and a Tabler-style icon whose ten
attributes and path data repeat on every row: nine nodes a row), resolves
style and layout once and prints one JSON line (`examples/mem-probe/src/nodes.rs`).
"built" is the heap the rows took before any style or layout, "laid out" after
the first; both per node, from the counting allocator, deterministic for one
build.

| 5000 rows (45,000 nodes) | `size_of::<Node>()` | built, bytes a node | laid out, bytes a node |
|---|---|---|---|
| before | 808 | 4,063 | 5,050 |
| attributes interned (#9) | 776 | 3,768 | 4,755 |
| cold fields, second round (#3b) | 688 | 3,640 | 4,627 |

dhat at the peak of that run, after #9: the node slab 48.5 MiB (a
`Vec` of 65,536 slots for 45,000 nodes: it doubles, so up to half is capacity
no node uses), Taffy's slotmap 23.9 MiB and its `Style`s 19.8 MiB, Stylo's
style structs (`Border` 13.6, `Position` 8.9, `Box` 7.3, `ComputedValues` 8.3
MiB), shaped text. The attributes are no longer on the list.

**Attributes** (#9, `crates/rinch-dom/src/node/attributes.rs`). They were a
`HashMap<String, String>`: 48 bytes in the node, a table allocated for the
first insert with room for three, and two heap strings per attribute; 295
bytes a node on this document (13.3 MiB of 45,000 nodes; Pimble measured
18.3 MiB from `write_attribute`). They are now `Attributes`, a
`Box<[(LocalName, Atom)]>` sized exactly, in insertion order:

- names are `web_atoms::LocalName`s, static atoms for every HTML and SVG
  attribute name, which is the atom Stylo's `attr_matches` and
  `each_attr_name` work in: the first compares words (`get_by_local_name`),
  the second hands out the stored names instead of interning each per call;
- values are `style::Atom`s: up to seven bytes inside the atom (`"16"`,
  `"none"`, a handler id), longer ones once in string_cache's process-wide
  set, reference-counted, so a thousand rows share one class list and a
  thousand icons one copy of their path data;
- a lookup by `&str` compares the names in turn, cheaper than hashing for
  the one to ten attributes an element carries.

The field is private to the `node` module; `Node::attributes()` reads it and
`Node::write_attribute` / `Node::erase_attribute` are its only writers, so
the interned `id` and the text-selection mark they keep in step cannot drift
any more (the debug asserts that guarded them are gone). Pinned by the
`node::attributes` unit tests and
`tests/it/style_and_selectors/attribute_storage_tests.rs` (selectors after a
replace, a remove and a re-add; SVG name case; shared values).

**Cold fields, second round** (#3b). Three groups left the node, 88 bytes
of it: the dead `computed_style_str` (24, removed), the `transition` and
`animation` spec lists (48 → one 8-byte `Option<Box<MotionSpecs>>`), and
an out-of-flow box's hoisting host and static anchor (24, into the
existing `RareLayout` box). 128 bytes a node on the probe, more than the
88 the node lost, because the slab's 65,536 slots for 45,000 nodes all
shrink: 5.8 MiB of 45,000 nodes. The list and the field-by-field reasoning,
including why `painted` stays inline: `layout-and-style-invalidation.md`,
"Memory per node".

## Repeated rows: shared Stylo styles (2026-12-07)

A heap profile of a notes app's 1,041-row tree (about 40k elements, 448 MiB
live) had 54 MiB in Stylo's `Cascade::apply_one_longhand` and 11 MiB in
`apply_declarations`, reached from `resolve_styles_recursive`: every element
of every row got its own `ComputedValues` and its own copies of the structs
its rules write (font, box, padding, …), although the rows are identical.
Two causes: rinch's own style walk never runs Stylo's style sharing cache,
and each inline `style` was a declaration block of its own, so equal inline
styles still made one rule node per element. Now equal inline style text
parses to one block, and elements with equal cascade inputs (rule node,
parent style, tag) share one `ComputedValues`
(`layout-and-style-invalidation.md`, "Shared Stylo styles").

`cargo run --release -p rinch-dom --example style_rows_probe -- 1000`: 1,000
rows of `li.row > div.row-inner[style] > (span, span, span.label[style] >
text)`, the inner `div`'s `padding-left` from four indent levels; heap from a
counting allocator, before the rows are built to after their first style and
layout pass (develop `3cc647ba4`, then with this change):

| | before | after |
|---|---|---|
| elements with a Stylo style | 5,004 | 5,004 |
| distinct `ComputedValues` | 5,004 | 21 |
| distinct style structs | 21,044 | 122 |
| their shallow bytes | 6,844 KiB | 33 KiB |
| heap the 1,000 rows cost | 27,148 KiB | 19,164 KiB |

About 8 KB a row, from about 27 KB. The rest is mostly the node slab,
Taffy's nodes and text. The same profile's `taffy::tree::stored_style`
(13.3 + 8.7 MiB) is Taffy's per-node boxed `Style`, which identical rows
also hold one each of; fix 5b shares them ("Taffy shares equal styles":
these rows cost 17,190 → 14,303 KiB on develop `d4d1051d7`).

## A freed tree gives its node storage back (#3231, 2026-12-08)

Until #3231 a document kept the memory of the most nodes it ever held. The
`NodeSlab` was a `slab::Slab<Node>`: a vacant entry is as large as a `Node`
(688 bytes) and the slab never shrank, nor did the slot-indexed side tables
(the hit cache's, the scrollbar memo's). Building 50,400 nodes and freeing
them left ~55 MiB that the next build reused but nothing else could.

`NodeSlab` (`crates/rinch-dom/src/node_slab.rs`) now keeps three rules:

- **A slot holds a pointer.** Storage is `Vec<Option<Box<Node>>>`: a live
  node is one allocation, a vacant slot 8 bytes.
- **The lowest free slot is reused first** (`node_slab/free_slots.rs`, a
  two-level bitset). New nodes fill holes from the bottom, so the live ones
  gather low and the top empties.
- **Vacant slots at the end are dropped.** Freeing the last slot pops every
  trailing vacant slot and gives capacity back once under a quarter is used
  (`shrink`, to twice the length). Each dropped slot's generation is kept
  (four bytes a slot, up to the highest slot ever freed), so a regrown slot
  goes on from its own generation and a stale handle into it stays stale
  until that slot's generation wraps, as for any slot. A single floor for
  all dropped slots does not work: generations wrap at 21 bits, so no number
  is past all of them, and a floor held at the largest stuck at
  `MAX_GENERATION`, where a recycled last slot got back the id it had just
  freed.

The side tables follow the slab: `HitCache::fit_to(slot_bound)` runs at the
end of `remove_subtree` (not on the cache's own clear: shrinking there cost
4% on `pointer_move_warm`), and the scrollbar memo's `deep_slots` drops its
trailing vacant entries. `NodeTree::node_storage_bytes()` sums the three
(a diagnostic; it leaves out Taffy and `LayoutBoxes`), and
`tests/it/dom_lifecycle/high_water_tests.rs` holds it to its bound.

Measured with `mem-probe --high-water` (release, KiB; "pinned" keeps a node
above the rows, so no tail can be dropped):

| 5,600 rows (50,400 nodes) | peak | kept after free | after a 2nd round | pinned |
|---|---|---|---|---|
| before (develop `26fa13291`) | 157,575 | 90,641 | 96,785 | 104,980 |
| boxed slots only | 147,920 | 36,885 | 43,029 | 51,422 |
| tail trimming only | 157,575 | 35,586 | 41,730 | 94,938 |
| both (landed) | 147,920 | 35,547 | 41,691 | 50,858 |

The slot bound goes 50,404 → 4 after the free (65,536 throughout before).
The kept generations add 4 bytes for each slot up to the highest ever freed (197 KiB for these
50,404; the table above was measured before they were kept, so add that).
A pinned vacant slot costs 20 bytes (the pointer, its generation, its bit,
the vectors' growth slack). Callgrind over the 106 benchmarks: median 0,
worst +0.64% (`card_grid_count_edit`), best −2.03% (`branch_hide`, which frees
and refills); `in_relative_split_inline` needed an `#[inline]`, as boxed
slots tipped the inliner and cost `pointer_move_warm` 4% without it. The
benches bump-allocate, so they understate the `Box`'s malloc.

**What the 35 MiB left is:** dhat at the end names Taffy's slotmap (19.1 MiB
of `slotmap::basic::Slot`) and `LayoutBoxes` (1.6 MiB of `LayoutBoxId`);
nothing of the node slab. Those two keep their high-water size the same way
and are left to the Taffy port (stages 3 and 4), which replaces both.

## Postrinch (2026-12-08, mail client, release, jemalloc profile)

A copy of Postrinch built with jemalloc's heap profiler, on a seeded store
of 20,049 threads (48,309 messages, a 1.6 GB store, pictures served from
localhost) and none of anyone's real mail. A driver in an isolated KWin
session settles for two minutes, then opens 200 threads, presses "Show
more" until the list shows 2,300 threads, switches between 30 views and
between the Mail, Calendar and Social modes ten times, opens 200 threads
more, and idles. The numbers are jemalloc's `allocated`; RSS meant nothing
on that host, which was swapping heavily. Each build had the same seed,
driver and marks.

| mark | before | thumbnails | rinch `01d6512a` | windowed list |
|---|---|---|---|---|
| settled | 54.6 | 43.9 | 43.5 | 43.6 |
| 200 threads opened | 150.3 | 82.3 | 79.9 | 41.0 |
| 2,300 threads listed | 620.0 | 369.4 | 365.8 | 51.9 |
| 30 view switches | 282.1 | 246.8 | 251.9 | 105.0 |
| idle, at the end | 282.5 | 246.4 | 252.0 | 106.1 |

MiB. *before*: rinch `f20c83a`, before the fixes for Pimble. *thumbnails*:
rinch `b5eb89f3`, with those fixes, and Postrinch's attachment cards given a
thumbnail at their drawn size instead of the whole file (postrinch#182).
*rinch `01d6512a`*: rinch main with stage 1 of the Taffy port
(postrinch#183). *windowed list*: Postrinch builds only the thread-list
rows near the view (postrinch#184).

By owner, at the end (sampled profile, MiB):

| owner | before | windowed list | what it is |
|---|---|---|---|
| `rinch_dom` itself (node slab, layout boxes, deep slots) | 142.0 | 12.9 | the node storage, kept at the size of the 2,300-row list long after the list got short (below) |
| decoded pictures (`image`) | 69.0 | 61.4 | attachment thumbnails at full size before #182; now the open mail's photos at full size (below) |
| Taffy | 35.0 | 0.9 | its slotmap, kept at its high-water size like the node slab |
| `rinch_core` | 7.1 | 1.1 | |
| Stylo | 4.0 | 4.2 | |
| rhypedb (the store) | 3.5 | 3.5 | |
| Parley | 1.6 | 1.6 | |
| sampled total | 271.0 | 94.7 | |

What Postrinch adds to what Pimble taught:

- **Node storage keeps its high-water size.** After the 620 MiB peak, the
  list got short again and Postrinch's rows were freed, but the heap stayed
  at 250–280 MiB: on rinch `01d6512a`, 84 MiB was `NodeSlab::insert`, 18
  MiB Taffy's `new_leaf_with_context`, 7 MiB `LayoutBoxes` and 8.7 MiB
  `deep_slots`. A vacant `slab` slot costs a whole `Node`, and none of
  these ever shrink, so one long list costs memory for the window's life
  (#3231). Building only the rows near the view keeps the peak from
  happening; #3231 is about every app that builds a big view once.
- **Pictures are kept at their file's size, not their drawn size.** Of the
  95 MiB sampled at the end, 48 MiB is the open mail's photos (inline `cid:`
  parts given to rinch as `data:` URLs) and 12 MiB web pictures. A
  1600×1200 photo drawn 776 px wide holds 7.3 MiB instead of about 1.7
  (#3234, since fixed: see "Pictures at their drawn size" below). #3159
  already lets go of the pictures no node shows.
- **An app's list is the biggest lever.** Postrinch's list grew by 100 rows
  a "Show more" and kept every row: the 2,100 rows that "Show more"
  added cost 286 MiB at the peak (366 − 80 on rinch `01d6512a`).
  Windowing it (fixed-height rows, built from an index near the scroll
  position) took the peak from 366 to 52 MiB and the end from 252 to
  106 MiB.
- **Scroll events include layout's clamp.** rinch sends `onscroll` for a
  programmatic scroll and for the clamp when content gets shorter, after
  the frame's layout and before the effects that layout set off. An app
  that keeps its reader's place while it drops rows (Postrinch's Social
  stream, postrinch#181) must not take the clamp for the person's scroll.
- **The startup peak is the app's own.** Startup reaches 480 MB RSS
  before settling: about 320 MB is the mapped store, and the heap peaks at
  about 112 MiB in the store's scans for the views and message counts,
  none of it rinch's.

## Pictures at their drawn size (#3234, 2026-12-09, develop `72595a148`, release)

A document's image cache held each picture at its file's size however small
it was drawn: the mipmap level paint drew from (#2456) sat beside the full
pixels. Now the cache takes that level in their place at the next layout and
decodes the file again if the picture is drawn larger (`platform.md`,
"Pictures are kept at the size they are drawn at"). `mem-probe --scene photos`
is a mail-like page: 20 avatars (512×512 PNG files at 40 px) and six photos in
a 776 px column, 1600×1200 and 4032×3024, from files and from `data:` URLs,
scrolled through in 24 steps. MiB, AMD discrete GPU, `run.sh` in its isolated
KWin:

| run | settled heap | settled RSS | peak heap | peak RSS | end heap | end RSS |
|---|---|---|---|---|---|---|
| photos, Vello, before | 160.1 | 295.0 | 179.6 | 311.3 | 171.6 | 311.3 |
| photos, Vello, after | 89.2 | 221.3 | 98.4 | 226.7 | 29.3 | 169.1 |
| photos, software, before | 162.5 | 214.2 | 182.0 | 239.7 | 173.0 | 237.3 |
| photos, software, after | 91.6 | 127.5 | 100.8 | 146.1 | 30.7 | 84.7 |
| gallery, Vello, before | 22.5 | 146.3 | 138.0 | 300.8 | 107.2 | 275.6 |
| gallery, Vello, after | 8.4 | 146.1 | 63.9 | 213.1 | 37.1 | 213.1 |
| gallery, software, before | 25.1 | 67.4 | 140.6 | 197.5 | 109.9 | 195.5 |
| gallery, software, after | 11.1 | 54.0 | 66.1 | 117.4 | 39.7 | 106.7 |

"Settled" is read before every picture has been drawn and fitted, so it falls
less than the end. The peak still holds each picture at its file's size for
the frames between its decode and the layout after its first draw: a picture
is decoded whole and reduced after, not decoded at the drawn size (a decoder
that scales while it decodes would take that too).

## Pictures no node uses, within a budget (2026-12-09)

After #3234 a picture is held at its drawn size, but one no node used any more
stayed until the cache had grown by its floor (32 MiB or 64 entries) since the
last sweep: a notes app going from note to note with a few photos each, or an
app showing a page of pictures and then sitting idle, kept the last pages'
pictures as long as nothing else loaded (Pimble: 154 MB of agents' journal
screenshots, before #3234, in an app that had moved on from them). Nodes
letting go of a picture (discarded, a `src` rewritten or removed, a style that
stops naming a `url()`) now bring on a sweep once the pictures let go of could
put the unused ones over `UNUSED_BUDGET_BYTES` (16 MiB), and that sweep drops
the least recently let go of first until the rest fit (`platform.md`,
"Letting go, within a budget"). The bound on bytes no node uses is now the
budget plus `RELEASE_FLOOR_BYTES` (4 MiB), not twice what the document uses.
While pictures that are let go of are still shown elsewhere (rows of a list
sharing one), the floor backs off to at most 64 MiB, so those let-gos stop
bringing on sweeps that free nothing.

## The GPU renderer in an app open all day (2026-12-10)

`memory-gpu.md` holds the measurements of the `monitor` scene and what they
answer: what the GPU start's ~86 MB more RSS is (65 MB shared driver
libraries, LLVM among them because RADV links it; 12–16 MB of shader-compile
arenas, #3289), why VRAM grows from 60 to 89 MiB (Vello's buffers to the
scene's high-water mark, and RADV command streams from a compute pass per
dispatch, fixed by one pass: 89 → 75 MiB), why the software renderer
settles lower than it starts, and the release of the pages only the start
touched (#3295: GPU start 137 → 46 MB RSS).

**A known cost: naga IR for the life of the process (#3368).** About 2 MB
of a GPU app's live heap is Vello's shaders' naga IR and validation info
(`Module` arenas from the build-time IR, and `ModuleInfo`'s per-expression
`ExpressionInfo`): 2.05 MB of rinchmon's 25.3 MB peak. wgpu-hal's Vulkan
backend turns on `Workarounds::SEPARATE_ENTRY_POINTS` for every device, so
each shader module is kept as `ShaderModule::Intermediate` (the module and
its info) and compiled to SPIR-V only when a pipeline is built. Each wgpu-core
pipeline holds an `Arc` to its module, so the IR lives as long as Vello's
pipelines. wgpu 31.0.1 is the same, and Metal and DX12 keep the IR too.
Vello alone cannot free it. The fix waits for the next wgpu fork rinch
carries: in wgpu-hal, compile a module with one entry point and no overrides
(every Vello shader) to SPIR-V when it is created. That is route A on #3368.
A fork for this alone was ruled out (2026-12-14), because downstream apps
that name `wgpu` directly would get a second copy of its types. Vello writing
SPIR-V itself and passing it through unsafely was rejected: it means unsafe
passthrough shaders, and a copy of wgpu's device-specific naga options with
more conservative bounds checks (`Restrict` where RADV gets `Unchecked`), so
slower GPU frames.

## Allocations on a steady frame (#3316, #3309, 2026-12-11)

Not memory held but memory churned: a frame that changes a dashboard's
figures allocates, and frees again, several thousand times. It costs time in
the allocator and fragments the heap of an app open all day.

**Pinned:** `crates/rinch/tests/steady_frame_allocs_3316.rs`, a monitor-shaped
scene (12 cards of 5 text values, a 60-point SVG graph and a meter each, all
changed each frame, 1180x1060, software paint, bundled Inter). Ten steady
frames' allocations are exact there (about 10,420 each since #3527; debug build), and the
live heap they leave does not grow. A change that lowers them updates the
numbers in the PR. `crates/rinch-core/tests/virtual_list_allocs_3309.rs` pins
a `virtual_list` update whose visible keys did not change at **0**
allocations (1 for the closure form, its own `Vec`).

| | before | after |
|---|---|---|
| the pinned scene, allocations a frame (debug) | 16,494 | ~10,420 |
| rinchmon overview, allocations a round (release, 300 rounds after 400 of warm-up) | 41,751 | 31,330 |
| `virtual_list` update, same keys | a key string per row, fresh maps and vectors, the item `Vec` cloned | 0 |

What went, largest first:

- **Glyphs at whole-pixel offsets** (−26% of the scene): tiny-skia's
  `draw_pixmap` with a translate-only transform still builds a path and fills
  it (about five allocations a glyph). `glyph_blit::draw_placed` passes a
  whole-pixel offset as the integer position with an identity transform,
  which takes tiny-skia's rectangle fill; same pixels (pinned byte for byte by
  `whole_pixel_blit_3316_tests`).
- **Signal writes:** `set`/`set_if_changed` boxed the new value and `notify`
  collected the subscribers into a fresh `Vec`. The value now replaces the
  old one in its box, and the snapshot comes from a small per-thread pool.
- **Text paint buffers:** a `PaintLine`'s glyphs and `draw_text`'s per-run
  stretch buffers come from per-thread pools (`paint/text/reuse.rs`, at most
  8 buffers of at most 4096 elements each).
- **Layout read-back and the IFC walk** copied each node's child list; they
  read it in place now.
- **`virtual_list`:** keys are `Hash + Eq + Clone` (no `ToString`), the items
  are read by borrow (`ListItems`: a `Signal<Vec<T>>` directly, or the old
  closure), and the window's maps and vectors are kept between updates; an
  update with the same window and keys writes nothing.
- **The text-write check (#3313) and the `RINCH_PERF` line**, on the re-land
  over #3345: the check copied each written text's child list
  (`holds_only_text`), built a list of answers per text, and grew its leaf,
  answer and measured-root lists from empty every frame; in this scene every
  value changes width, so all sixty writes are checked and then laid out
  anyway, and that was 131 allocations a frame. The lists are read in place
  or kept between resolves (`ChangedLeaves`), with room for at most
  `KEPT_ROOM` (256) entries each, so a burst of writes does not keep its
  room. `PerfCounters::end_frame` built
  the frame's `[PERF]` line every frame and printed it only with `RINCH_PERF`
  set; it builds it only to print it now. 11,114 → 10,972.

**What is left** (the scene, per frame): about 7,000 allocations are
shaping. Each value's text is shaped several times a frame, because Taffy
measures a flex item's text more than once (#3313, its own PR), and each
parley build allocates about 14 times inside the parley fork (the shaper's
scratch, `shrink_shaped_to_fit` reallocating what it just built, the
analysis). Then per build about five of rinch's own (the `IfcText` ops, the
text ranges, the child positions, the font family string). Full repaints of
the window are #3312/#3314's. The SVG path re-parse and the cascade of the
changed attributes are a few hundred.

**`rsx!` reactive bindings (#3275).** An `attr: {|| expr}`, a reactive text
child, a `style:` / `class:` binding and a style shorthand used to render
their value with `ToString::to_string` on every run: a fresh `String`, grown
several times for a long value (a 100-point polyline's `points` reallocated
eight times) and dropped at the end of the run, whatever the closure returned.
The generated effect now formats it into one scratch buffer per thread
(`rinch_core::dom::with_formatted`; `Display` with the default formatter, the
text `to_string` gave), lent to the write and taken back, cleared rather than
freed. Per thread and not per binding: a buffer kept by each effect would hold
a second copy of every binding's text beside the node's, as large as the
longest value it ever rendered. The scratch keeps at most 64 KiB; a longer
value gets a buffer of its own, freed after the write. A binding that runs
while the scratch is lent out (a `Display` impl or a write that flushes
effects) formats into a fresh `String`. The macro skips no unchanged write: the
backends already make an identical attribute or text write a no-op against
what the node holds, and a skip against what the binding last wrote would
stop re-asserting a value another author changed. Pinned in
`crates/rinch/tests/rsx_binding_allocs_3275.rs`, one run of each binding
with unchanged text: attribute 8 → 0 (a `&'static str` 1 → 0), text child
8 → 0, `style:` 12 → 11, shorthand 13 → 11, component `class:` 16 → 14.

**Unchanged runs below the macro (#3389).** What was left was in the writes
themselves, each re-deriving an attribute only to find it unchanged. Now each
asks the node first, through `DomContent::with_attribute` (the value lent, not
copied; `NodeHandle::with_attribute`):

- `StyleProp::apply` keeps the text it last wrote beside the declarations it
  was given, and returns when it is given the same declarations and the node
  still holds that text. Over another author's later write it composes again,
  as before.
- `set_styles` (a shorthand, `set_style`) returns before the merge when the
  attribute is in the serialiser's own form
  (`rinch_core::dom::canonical_declarations`), no property repeats or is
  `!important`, and each written property is already there with that value
  and nothing later covers it (`dom_impl/style_no_op.rs`). Otherwise it
  merges as before; that test is sufficient, not exact.
- a `class:` binding and a component's `class:` swap their list in one step,
  `NodeHandle::replace_classes`: the result of removing the old tokens and
  adding the new ones, built in two scratch buffers per thread and written
  once, or not at all when the node already holds it.
- a re-rendering component's root bindings (`SiteCall::Binding`) lend their
  text to the write through a sink rather than returning a `String`.

Each skip compares with what the node holds, never with what the binding last
wrote, so a value another author changed is still re-asserted. Pinned in the
same test, one unchanged run each: `style:` 11 → 0, shorthand 11 → 0, `class:`
0, component `class:` 12 → 0, a component's merged `style:` 35 → 0, and a
re-rendering root's attribute 1 → 0, `style:` 31 → 0, `class:` 14 → 0 and
shorthand 21 → 0.

**A changed attribute value (#3389).** `Attributes` interned every value, so
each changed value longer than seven bytes went through string_cache's
process-wide set: a lock, a hash, a new entry allocated, the old one freed.
Now only an attribute's first value, and any value of up to seven bytes
(stored inside the atom), is interned; a longer replacing value moves to a
`String` of the attribute's own, which each later change overwrites in place
(`node/attr_value.rs`). That costs the enum's tag: a pair grows from 16 to 24
bytes. Measured before choosing it (release `mem-probe`):

| | 16-byte pairs (atoms) | 24-byte pairs |
|---|---|---|
| `--nodes 5000`, built heap a node | 1582 B | 1600 B (+1.1%) |
| `--nodes 5000`, laid out a node | 2500 B | 2518 B (+0.7%) |
| `--text-residency zoo`, 18 scenes' heap | 186,096.8 kB | 186,243.2 kB (+0.08%) |
| allocations, 100 changed writes of 14–20 bytes | 304 | 104 |

The other 104 were the write path's, the same for a value that fits in the
atom: `note_attribute_change` copied the element's tag on each write to release
its borrow before marking. Since #3461 it decides the element-specific restyle
under a shared borrow (`attribute_invalidation::tag_attribute_mark`, an
`AttributeMark`) and marks afterwards, so 100 changed writes make 4
allocations, amortized growth (1000 make 7). Pinned in
`crates/rinch-dom/tests/attribute_write_allocs_3389_tests.rs`, on a `<div>`
and on a canvas's `width`, which goes through the element-specific match. The
values a document is built with are shared as before; an owned buffer gives its
memory back when it holds more than four times its value (and over 256 bytes),
and a cloned element interns it again. The steady-frame scene
(`crates/rinch/tests/steady_frame_allocs_3316.rs`), whose path data and meter
styles change every frame, went from 10,972 to 10,924 allocations a frame, and
to 10,900 with #3461.

An `<input>`'s `value` write still allocated per write after that (#3492):
`has_text_selection` and the type sanitizing (`input_value`) each matched
`type` on a lowercased copy, and a text field's caret-to-end check copied the
old value to compare it with the new one after the write. `type` is now
matched in place (`eq_ignore_ascii_case`), and the check runs before the
write, comparing the old value in place with the new one sanitized from the
written text (`form_control::control_value_with`). 100 changed writes went
from 104 (checkbox), 404 (text) and 103 (submit) to 4, 4 and 3, pinned in the
same test.

**A changed write on a styled node (#3527).** On a node that is laid out and
matched by the author's sheets, a changed write still cost the restyle's
bookkeeping. Per 100 changed writes (`crates/rinch/tests/changed_write_allocs_3527.rs`,
debug): text 200 → 0, `aria-label` 501 → 1, polyline `points` 600 → 0, rect
`width` 1503 → 303, path `d` 2300 → 500, `style:` 2300 → 602.

- A text write built a new `String` for the content; `TextData::set_content`
  overwrites the old one in place (a buffer over twice the text and 32 bytes
  is replaced, so a long text once written does not keep its room).
- Each write's dirty mark went into the document's dirty-node set, which the
  shell then took (`take_dirty_nodes`) and dropped, so the next frame's first
  mark allocated a new one. The shell clears it in place now
  (`RinchDocument::clear_dirty_nodes`; it shrinks a set over 1024 slots that
  is eight times larger than it was used). The restyle-root list
  (`resolve.rs`) and the snapshot list (`process_snapshots`) are kept the same
  way.
- An attribute write on a styled element took an invalidation snapshot, a
  copy of every attribute of the element, whatever the attribute. Now
  `snapshot_attribute_change` takes it only for `class`, `id`, an attribute
  that decides a state bit (`stylo_impl::STATE_ATTRIBUTES`, which
  `element_state` reads) or one some rule names
  (`Stylist::any_applicable_rule_data` + `might_have_attribute_dependency`, as
  Gecko's `MightHaveAttributeDependency`). A sheet added before the flush is
  covered by sheet invalidation, which restyles what it matches.
- An SVG presentation attribute's hints were parsed to declarations,
  serialized to CSS text, and that text parsed again by `DeclarationBlocks`.
  For SVG content the block is built from the attributes
  (`svg_hints::hints_block`) and kept in a second table, `hints`, keyed by the
  attributes' own text (`write_hints_key`: `name=len:value;` per attribute);
  both tables share the release budgets. A path's `d` is parsed with
  `SVGPathData::parse_bytes`, no `path("…")` string first. `<svg>` itself and
  the HTML hints still go through text: they mix in the legacy and
  replaced-element hints.
- `style:` (`StyleProp::apply`) copied the attribute out to compare it with
  what it last wrote, split the new value into new strings and copied the
  value once more. It compares in place (`with_attribute`), overwrites its
  declaration list in place when the value is in the serializer's form with
  no property repeated, and reuses its copy of the value.

What is left is needed. A changed value is a new declaration block: its
declarations, the `Arc` the rule tree and style sharing key on by pointer, and
its key in the table, three allocations. A block is shared and never changed
in place, so it cannot be reused. A path's data adds Stylo's parse (the command
list and the shared slice it ends in), and the `style:` row Stylo's colour
parse (the keyword lowercased, the colour value) and the attribute's text. The
steady-frame scene went from 10,900 to 10,423 allocations a frame.

**The rinchmon saw-tooth is not this.** Its live heap still rose by
300–450 kB a round for a few rounds and dropped back, on the main thread and
in many small frees, and the scene above shows none. It was the replaced
chart path data of #3343's release, let go every 256 KiB of new block text
(#3351): see "A budget that follows the caches".

## Component sheets on demand (#3315, 2026-12-11, develop `6c3fd6a6f`, release)

The theme used to be one text: the custom properties, the base styles and
every component's CSS (59 sheets), parsed and kept by every document whatever
it mounted. heaptrack on rinchmon put the parsed component CSS at 1.59 MB and
a copy of its source (kept for the reduced-motion re-parse) at 250 KB more.
Now a document parses a component sheet only when an element first carries
one of its classes (`docs/internals/platform.md`, "Component sheets on
demand"), keeps no copy of a component sheet's source, and the theme's slot
holds the head without the component text.

`target/release/mem-probe --theme-sheets small|zoo --install whole|on-demand`
measures it headless: it sets the theme whole (one text, what every document
did before) or as a head and sheets, mounts the scene in `TestApp`, settles
it, and prints the heap grown since before the theme was set. One process an
arm; two runs of each agreed to the KB.

| scene | whole | on demand | saved | sheets installed |
|---|---|---|---|---|
| `small` (a monitor-like window: title, text, cards, progress bars, badges) | 7,718 KB | 5,972 KB | **1,746 KB** (23%) | 7 of 59 |
| `zoo` (every ui-zoo section but the media ones, in one document) | 35,821 KB | 35,102 KB | 719 KB | 49 of 59 |

The zoo uses most sheets and still saves the unused ten and the two copies
of the whole text (the slot's and the re-parse list's).

## Replaced declaration blocks, within a budget (#3343, 2026-12-11, develop `7354dc1fa`, release)

#3319 made SVG's geometry real properties: `d="…"` on a `<path>` is a
presentational hint, parsed by Stylo into a declaration block holding the
path's commands. An app that redraws charts every sample (rinchmon: a dozen
`<svg>`s, each with `<path>`s of a few hundred points rewritten every sample)
makes a new hint block per path per sample. The replaced blocks were let go
only by counts: `NodeTree::declaration_blocks` pruned them at 256 blocks and
then each time it doubled, but a block stayed while a dead rule node named it
(Stylo's rule tree frees those once 300 are free) or while a cascade-sharing
style's rules named that node (pruned at 256 styles, then at each doubling).
Counted, not weighed: heaptrack at the peak put 10.4 MiB in parsed path
commands under `DeclarationBlocks::get_or_parse` and 0.8 MiB more in the
blocks and their text.

Now the map counts the CSS text it has parsed since the last release, and
once that passes `DeclarationBlocks::RELEASE_BUDGET` (256 KiB) the frame's end
(`style_resolution/unused_styles.rs`) prunes the cascade-sharing cache, runs
the rule tree's GC and prunes the map, in that order, each freeing the next
one's referents. Below the budget nothing changes (`maybe_gc` as before), so
an app with small inline styles never pays for it.

rinchmon's `heap_budget` test (a counting allocator, the real window in
`TestApp`, a 20 ms sampler, the live heap's high-water mark over 100 measured
rounds; rinchmon at `d258234`, rinch patched in by path):

| rinch | live heap peak |
|---|---|
| `88509ef38` (#3311, the parent of #3319's merge) | 17.54, 17.56, 17.56 MiB |
| `b2f7089d8` (#3319) | 28.88, 27.21, 29.89 MiB |
| `7354dc1fa` (develop) | 24.29, 26.86, 26.89 MiB |
| develop with the release | **17.36, 17.53, 17.81 MiB** |

`unused_styles_tests.rs` pins it: 36 paths of 300 points get a new `d` for 60
frames, and the map's text stays under the live paths' text plus the budget
(1.74 MB without the release, 1.0 MB without the cascade-sharing prune, 1.7 MB
without the GC). Pruning the computed-style sharing cache too measured no
lower (it keeps at most four styles per fingerprint), so the release leaves it
alone.

### A budget that follows the caches (#3351, 2026-12-11, release)

The fixed 256 KiB was the rinchmon saw-tooth that #3316's work left
unexplained (#3351). rinchmon's charts parse about 96 KB of `d` a sample,
against some 450 cascade-sharing styles and 190–250 blocks, so a release came
every third sample, and the live heap rose by a sample's parsed paths
(~600 kB) twice and dropped back. Releasing on every frame that parsed a block
flattened it (60 rounds after 400 of warm-up: range 1,646 kB → 30 and 37 kB),
and measured that one release costs 60–170 µs there, most of it the
cascade-sharing prune and the frees it would make anyway.

A release costs a pass over the two caches, so the budget is now
`DeclarationBlocks::release_budget`: 64 bytes of new block text per entry the
two caches kept at the last release, at least 4 KiB (`RELEASE_FLOOR`) and at
most the old 256 KiB (`RELEASE_BUDGET`). Parsing 64 bytes of CSS costs far
more than checking an entry, so the scan stays a small part of the parsing
that pays for it. A chart that parses much more than its caches hold
releases every sample; a `style:` animation rewriting a few dozen bytes a
frame releases once its text passes the budget; a document with very large
caches keeps the old bound. The budget is set at each release from what it
kept, not read from the caches as they fill: the replaced blocks waiting in
them would raise it, and blocks under 64 bytes would raise it faster than
they are parsed, putting the release off until the count prunes held them
down.

A release records the hashes of the texts it let go (up to 4,096, then it
starts again), and parsing one of them again counts against the fixed
256 KiB budget, not the scaled one. Against the scaled one, values that
alternate thrash: the release lets the value not shown go, it is parsed
again when it comes back, and that parse pays for the next release, which
lets the other value go. That was a parse and a release every frame: #3316's
steady-frame scene (a dozen cards alternating between two states) allocated
244 more times a frame. Not counted at all, a loop of many large values (a
recorded chart replayed) never released after its first lap, and only the
counts bounded its bytes, as in #3343. Against the fixed budget it releases
no more often than before #3351, with its bytes bounded.

The fixed budget bounds new and reparsed text **together** (#3366): a release
is due once new text passes the scaled budget, or new and reparsed text
together pass 256 KiB. Each kind against its own bound let mixed traffic, half
a chart's paths replaying a recorded loop while the other half draw new data,
parse up to twice the fixed budget between releases. In a document whose
caches put the scaled budget at its cap, that test
(`mixed_new_and_replayed_path_data_shares_one_budget`) held up to 553,851 bytes
of path text with separate bounds and holds at most 381,312 with the sum,
under its 491,620 bound (256 KiB, two frames of 113,586 bytes and the hints'
overhead). Wherever only one kind is parsed between two releases (alternating
values, or a replay past its first lap, are only reparsed text), the sum is
that kind's count and releases come exactly as before; new text alone passes
the scaled budget first, which is at most 256 KiB.

rinchmon's window (`TestApp`, a counting allocator, a 20 ms sampler, the live
heap at each round's end, 300 rounds after 400 of warm-up; rinchmon at
`63005d8`, rinch by path):

| rinch | rounds at 18.5–18.6 MB | at 19.1–20.2 MB |
|---|---|---|
| develop `f3822aee5` | 86 | 202 |
| with the scaled budget | 298, 300 | 0, 0 |

Runs with and without it also have a few rounds about 1.6 MB *below* the
rest (16.7–17.3 MB; up to 26 of the 300, most of them in the first 16 after
warm-up). That is
something else, the same with and without this change, and it lets go, not
grows.

`unused_styles_tests.rs` pins it. The 36 paths' map holds exactly their 36
blocks and the `<svg>`s' shared style after every frame (with the fixed
budget it held 37, 73, 109 by turns). Paths cycling through two or three
series parse nothing once each series has come back (counted against the
scaled budget, the series not drawn is parsed every frame), and a replayed
loop of eight frames holds at most 256 KiB of text beyond two frames' (not
counted, 597 kB by frame 11). A `style` rewritten each frame is released on
the first frame its text passes the budget the path data's release set
(4,928 bytes), not before (a release every frame fails at its first frame)
and not later (a budget read from the filling caches fails at frame 179). A
release given 1,000 kept styles sets a 64,000-byte budget.

## Clip masks the size of their clips (#3314, 2026-12-11)

The software painter's clip masks used to be surface-sized (tiny-skia took a
mask only at the pixmap's size), and its mask pool was bounded by count: the
most masks open at once in the last 8 frames, each a whole surface, at most 8.
On the tiny-skia fork (`dependencies.md` "tiny-skia Fork") a mask has an
origin, and each is now allocated at its clip's device bounds within the
enclosing mask's (`paint-and-damage.md`, "The software painter's caches").

**The pool is bounded by bytes.** It holds byte buffers, trimmed at each
frame's end to the most mask bytes (buffer capacity) open at once in the last
8 frames, keeping its largest buffers that fit and none larger than any one
mask in those frames needed, and never more than 8 surfaces' worth
(`stats::mask_pool_cap_bytes`). A buffer's capacity is the
mask's size rounded up to a power of two, at least 4 KiB, at most the surface.

Measured at 1180x1060 (1,250,800 bytes a surface mask) on the damage oracle's
document, three clips deep (`skia_painter_damage_oracle_tests`): the pool held
3 surface masks, **3,752,400 bytes**, after a full frame. Now it
holds **135,168 bytes** after the full frame, and settles at **8,192 bytes** (two
buffers) about nine frames into repainting a small damage rect.
The bound before was 10.0 MB (8 surfaces); the hard cap is the same, but it
is reached only by eight surface-sized clips open at once.

## A scroller's clip holds no mask (#3660, 2026-12-16)

rinchmon found that `overflow-y: auto` on its overview (a grid of cards
holding a few hundred keyed rows, under a header) added about 1.3 MiB to the
heap's peak, even with nothing to scroll. The cause was the scroller's clip
mask: an A8 byte of coverage for every pixel of the scroller, 1180 x 1020,
about 1.2 MB, all 255, allocated and filled for every frame that painted
inside it and pooled between frames. It was not elided: the grid does not
cover the window (the header is above it), and the walk that proves a clip
cuts nothing gives up past 512 boxes, which a few hundred rows exceed.

A clip that is a rect with whole-pixel device edges is now a **full mask**
(the tiny-skia fork's `Mask::new_full_at`, `dependencies.md` "tiny-skia
Fork"): coverage 255 over its rect, 0 outside, and no bytes. Nested in another
such clip it is their intersection, and inside the fully covered part of a mask
of bytes it is itself; a one-rect damage clip is one too. Every rect clip of a
document at an integral scale is one, so a partial frame's damage clip and the
scrollers and `overflow: hidden` boxes it crosses fill, multiply and pool
nothing (`paint-and-damage.md`, "The software painter's caches").

`mem-probe --overflow MODE --rows N`, release, in KiB (peak: the highest of 12
steps that change every row; live: after them):

| mode | rows | live before | peak before | live after | peak after |
|---|---|---|---|---|---|
| none | 300 | 10,427 | 10,450 | 10,394 | 10,418 |
| auto | 300 | 10,427 | 11,632 | 10,395 | 10,418 |
| hidden | 300 | 10,427 | 11,632 | 10,395 | 10,418 |
| clip | 300 | 10,257 | 11,462 | 10,225 | 10,248 |
| none | 3,000 | not recorded | 49,320 | 44,456 | 49,256 |
| auto | 3,000 | not recorded | 50,451 | 44,456 | 49,256 |

So a scroller costs the same as no scroller: the step was about 1,180 KiB at
any row count, and is now 0. The live heap after settling did not move (the
pool trimmed the buffer between bursts); the peak is what the issue measured.
`rinch::testing`'s `scroller_clip_memory_3660_tests` pins it by counter: on
the overview, fitting and overflowing, `auto`, `hidden` and `clip`, a frame
that changes every row pushes the scroller's clip and fills no mask pixel
(`clip_mask_px` 0, 142,020 and 207,665 before) and allocates no mask buffer.

**Any shape, any right-angle turn (#3737).** The test was on the shape and the
transform: a `Rect`, under a transform with no rotation terms. A `RoundedRect`
with no radius, a `BezPath` tracing four corners, and a rect turned by a right
angle all cover exactly the same whole pixels, and `rotate()`'s sine and cosine
are never exactly 0, so a `rotate(180deg)` or `rotate(90deg)` scroller still
filled its area. The test is now on the path tiny-skia rasterises: transformed,
it must be one contour visiting the four corners of its bounds along their
sides, every corner on whole pixels (`skia_painter/exact_rect.rs`). Under a mask
of bytes, the rect is a full mask when the part of it the enclosing mask lets
through (within its bounds) lies in its fully covered rect, not only when all
of it does. `mem-probe --overflow auto --transform CSS`, release, KiB live /
peak (`none` is 10,227 / 10,250 under each transform):

| transform | before | after |
|---|---|---|
| `rotate(180deg)` | 10,429 / 11,634 | 10,397 / 10,420 |
| `rotate(90deg)` | 10,429 / 11,634 | 10,397 / 10,420 |
| `scaleX(-1)` (no rotation terms; already full) | 10,397 / 10,420 | 10,397 / 10,420 |

`scroller_clip_memory_3660_tests` pins the turned and flipped scrollers by
counter, and `skia_painter::full_mask_shapes_tests` the shapes, the turns and
the nesting, each against reference mode's pixels.

## Fixes, ranked by memory saved against risk

| # | fix | saves | risk | status |
|---|---|---|---|---|
| 1 | the image cache lets go of pictures no node uses | unbounded → one page's pictures (gallery: ~360 MiB after 25 pages) | medium: must keep pictures of detached-but-alive and hidden nodes, and in-flight reloads | PR (see below) |
| 2 | a softbuffer surface shrunk far below its high-water size is made again; the painter frees its old pixmap before allocating the new | ~45 MiB shmem after a 4K maximise/restore; 14 MiB transient heap on a big resize | low | PR |
| 3 | `Node`'s cold fields out of line | ~16% of the slab and more (3152 bytes a node today; the slab is 44% of the editor's heap) | low (internal fields only) | PR |
| 3b | second round of cold fields: `computed_style_str` removed, transition/animation specs and the out-of-flow hoisting host and static anchor boxed (see "Memory per node") | 88 bytes in `Node` (776 → 688), 128 bytes a node on the list probe | low (internal fields; three public fields became accessors, and the public `computed_style_str` was removed) | PR |
| 4 | share `ComputedStyle` between nodes with the same style (copy on write) | up to 1648 bytes a node (~10 MiB on the text page) | high: changes `Node::computed_style`'s public type; transitions write it in place | needs the owner's decision |
| 5 | Parley keeps less per character (shaped clusters, glyphs, the `Character` input, style tables: ~70 MiB, ~50 bytes a character, on the text page) | a large share of a text page | medium: in the parley fork; line breaking, hit testing and paint must not change | in progress |
| 5b | Taffy holds less per node: nodes of equal style share one `Style` (592 bytes) (see "Taffy shares equal styles"). Left: the 304-byte slot (two `Layout`s, the `Cache`), the slotmap's doubling, the contexts: 962 bytes a Taffy node in all (see "What Taffy holds per node"); `TaffyTree` is dropped by stage 4 of `docs/design/taffy-own-storage.md` (see "No `TaffyTree`": 297–469 bytes a DOM node laid out) | ~580 bytes an element: 1,000 tree rows 17,190 → 14,303 KiB; editor heap 37.8 → 34.8 MiB, text page 26.2 → 24.6 | medium: in the taffy fork; layout must not change | merged (styles shared, now in rinch's layout tree); `TaffyTree` dropped (stage 4, PR #3237), no Taffy ids kept beside it (stage 4 part 2, PR #3239) |
| 5c | no Taffy node for text inside an inline formatting context | 3.5 MiB text page, 6.2 MiB editor (half of each document's Taffy nodes) | medium: layout must not change; tree checks F and G hold it | merged (#3174) |
| 5d | Taffy computes the rounded `Layout` when read, from the unrounded one and an 8-byte rounding origin (see "The rounded layout is computed when read") | 72 bytes a Taffy slot (304 → 232): 112 bytes a node on the list probe (3,264 → 3,152) | low: in the taffy fork; the read is the stored layout's arithmetic, held to a frozen copy of it | PR |
| 5e | Taffy's node contexts are 16 bytes and name their DOM node; `taffy_map` removed (see "What Taffy holds per node") | 4.2 MB on the 5,000-row probe: 93 bytes a DOM node laid out (3,264 → 3,171; 3,152 → 3,059 after 5d) | low: layout unchanged; text styles read live instead of copied | PR |
| 6 | bound the premultiplied copies (an LRU over drawn pictures) | translucent pictures' bytes beyond a budget | medium | after 1; small once 1 lands |
| 7 | the GPU path lets go of an unmounted RenderSurface's last frame | ~1 MiB per surface ever mounted (a frame's bytes) | low | PR |
| 8 | the glyph atlas: one source cache for every font context, and runs hold their font files, so a reloaded face keeps its id (see "The glyph atlas"); budget unchanged | zoo churn: atlas 6.1 → 1.3 MiB (software), 9.9 → 2.1 MiB (GPU) after six rounds; heap 6 / 10 MiB | low | PR |
| 9 | attributes as interned (name, value) atom pairs in an exact boxed slice (see "Memory per node") | 295 bytes a node on the list probe (13.3 MiB of 45,000 nodes) | low: one representation, writes only through the node | PR |
| 10 | identical elements share one Stylo `ComputedValues` (equal inline styles parse to one block; equal cascade inputs share the result; see "Repeated rows") | 1,000 tree rows: 27.1 → 19.2 MiB heap, 5,004 → 21 `ComputedValues` | medium: every cascade input must be in the key or clear the map; tests cover classes, inline styles, `:hover`, `:nth-child`, tags, viewport and font-metric units, stylesheet and root font size changes | PR |
| 11 | a freed tree gives its node storage back: boxed slots, lowest-free reuse, trailing vacant slots dropped, side tables fitted to the slab (see "A freed tree gives its node storage back") | 50,400 nodes freed: 90.6 → 35.5 MiB kept (all of the slab's 55 MiB); peak 157.6 → 147.9 MiB | low: kept generations (4 bytes a slot up to the highest ever freed) keep stale handles stale; Taffy and `LayoutBoxes` not covered | PR |
| 11b | Taffy's slotmap and `LayoutBoxes` give back capacity when most of their slots are vacant, as 11 does for the node slab (see "Postrinch": 18 + 7 MiB there) | what is left after 11: 20.7 MiB of 50,400 nodes freed on `mem-probe --high-water` | medium: layout must not change | Taffy port stages 3 and 4 |
| 12 | decode a picture at the largest size it is drawn, not its file's size (see "Postrinch") | Postrinch: 48 MiB of photos in one open mail; 7.3 → ~1.7 MiB for a 1600×1200 photo drawn 776 px wide | medium: decode again when drawn larger; HiDPI scale; the cache key must include the size | done (#3234): the cache takes the minified level paint drew from; photos scene 172 → 30 MiB at the end |
| 12b | the image cache holds the pictures no node uses to a budget, dropping the least recently let go of first (see "Pictures no node uses, within a budget") | what a view showed, after it is gone: up to ~2x the pictures in use plus the 32 MiB floor → at most 16 + 4 MiB (16 + the raised floor, at most 64, while shared pictures are let go of and still shown) | low: the sweep's own rules (pinned, in flight, used by any slab node) are unchanged; only its trigger and an LRU cut over idle entries are new | #3261 |
| 12c | an app that knows a view has gone asks for every unused picture to go now (`rinch::image::release_unused_images`) | the budget 12b keeps (16 MiB, more under the release floor) after a view is left for one with no pictures | low: the same sweep, without its grace period and budget | #3273 |
| 13 | a component's sheet is parsed when an element first carries one of its classes, not with the theme (see "Component sheets on demand") | 1,746 KB on a small app (7 of 59 sheets in use); 719 KB with ui-zoo's 49 | low: a test parses every sheet and holds its trigger classes to its selectors; cascade order and theme switches compared node by node against the whole sheet | #3315 |
| 14 | replaced declaration blocks, the dead rule nodes and cascade-sharing styles that hold them are let go once enough new block text has been parsed: 64 bytes per entry kept at the last release, within 4–256 KiB since #3351 (see "Replaced declaration blocks, within a budget") | rinchmon (charts whose `d` changes every sample): peak 24.3–26.9 → 17.4–17.8 MiB | low: only frees what no element holds; below the budget nothing changes | #3343 |
| 15 | free Vello's shader naga IR once the pipelines are built (see "The GPU renderer in an app open all day") | ~2 MB of a GPU app's live heap (2.05 MB of rinchmon's 25.3 MB peak) | low in itself, but needs a wgpu fork (wgpu-hal) | waits on the next wgpu fork (#3368, route A) |
| 16 | a whole-pixel rect clip is a full mask that holds no bytes (see "A scroller's clip holds no mask"), whatever shape traced it and under right-angle turns (#3737) | a scroller's or damage clip's area in bytes, a frame: rinchmon's overview peak 11,632 → 10,418 KiB; turned by 90° or 180°, 11,634 → 10,420 KiB | low: needs the tiny-skia fork's full masks; pixels pinned against reference mode by the clip differential and the oracles | #3660, #3737 |
