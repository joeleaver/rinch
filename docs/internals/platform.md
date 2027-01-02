# Images, debug/MCP, dialogs, clipboard, tray, notifications, hotkeys, theme, audio DSP

Read this page when your task touches: image loading, DevTools, rinch-debug, clipboard, system tray, notifications, global hotkeys, theme system, `rinch-av`'s DSP output (`open_dsp_output`, `rinch-dsp`).

Moved verbatim from `CLAUDE.md` on 2026-10-22 (the index there points here). New mechanism notes for this area go on this page, not in `CLAUDE.md`. A code comment that cites a `CLAUDE.md` section by name means a section now on one of these pages: `grep -rn '<name>' docs/internals/`.

### Image Support

Images render on **both** desktop backends — GPU (Vello, an image-brush `scene.fill`) and software (tiny-skia, `draw_pixmap`) — via `<img>` elements and `background-image: url(...)` CSS. Remote/file images load asynchronously on background threads; `data:` URIs (e.g. base64 PNG) are decoded synchronously and inserted straight into the cache, for `<img>` (`request_image_load_for_node`) and `background-image` (`request_background_image_loads`) alike, never offered to a loader (`decode_data_url_in_place`, #2100). **On wasm32** (rinch-dom painted into an embed's canvas, or a WASI guest — not rinch-web, where the browser loads `<img>`) `request_image_load` only **queues** the load (`QUEUED_LOADS`), because it is reached inside the document's borrow (`NodeHandle::set_attribute`, `resolve_layout`) and a loader is app code that may write a signal whose effect writes the DOM (`RefCell already borrowed`, review of #2107). The host runs the queue with no document borrowed, `image_cache::run_queued_loads()`: loader (under `untracked_handler`) and decode on the UI thread, the answer pushed onto the same `PENDING_IMAGES` queue a native load thread uses, so the drain, the dirty flags, `reload_image` and its retries are shared code. `RinchContext::new` runs it after the mount and `update` before its layout and again after it (a background is requested by the cascade inside layout), laying out once more when anything ran, so a scheme answer lands in the frame that asked. `has_pending` counts the queued loads the document waits for (since #2757 a load may be another document's, shared), so a load requested from an event handler opens the frame gate. A host driving a `RinchDocument` itself on wasm32 must call `run_queued_loads` (a no-op on native). Before #2100 it was a no-op there: no scheme loader was asked and no background loaded. No `http(s)` on wasm32 (the default loader reads files) and no async decode: the cost is the frame's. Pins: `crates/rinch-dom/tests/it/paint_and_effects/background_data_url_2100_tests.rs` (native), `crates/rinch/tests/it/embed_web_images_2100.rs` (wasm, `--features embed`).

**Architecture:**
```
rinch-core:  ImageLoader trait + ImageLoadResult enum + app scheme registry + register_rgba registry (no deps)
rinch-dom:   ImageCache + FileImageLoader + decode pipeline (image crate)
rinch:       NetworkImageLoader (rinch-http, gated behind image-network feature)
```

**Key files:**
- `crates/rinch-core/src/image.rs` — `ImageLoader` trait, `ImageLoadResult` enum
- `crates/rinch-dom/src/image_cache/` — `ImageCache` (`cache.rs`), `DecodedImage` (`mod.rs`), `FileImageLoader` and the decoders (`decode.rs`), the shared store (`shared_store.rs`), async load and purge (`loads.rs`), reloads and `LIVE_DOCUMENTS` (`reloads.rs`), letting go of unused pictures (`retention.rs`)
- `crates/rinch-dom/src/paint/image.rs` — `paint_image()` with object-fit support: all five of `fill`/`contain`/`cover`/`none`/`scale-down` (`ObjectFitValue`, `computed_style/values.rs`)
- `crates/rinch/src/image_loader.rs` — `NetworkImageLoader` (feature-gated)

**How it works:**
1. `set_attribute("src", ...)` on `<img>` or `BackgroundValue::Image` during style resolution triggers a load
2. `ImageCache` checks if already cached; if not, spawns a background thread via `request_image_load()` (on wasm32: runs it in place, above)
3. The load (`load_and_decode`) calls `ImageLoader::load()` then decodes with the `image` crate to RGBA8
4. Results go to a static `Mutex<Vec<PendingImage>>` queue
5. `drain_pending_images()` at the start of layout picks up decoded images, updates Taffy intrinsic dims
6. `paint_image()` renders via `Painter::draw_image` with proper affine transforms. Vello samples an image at each pixel's centre, as tiny-skia does (#1027), so `VelloPainter::draw_image` and `fill_repeating` draw it with its own transform. (Vello 0.7 sampled from the pixel's top-left **corner** — an image at a whole-pixel origin came out averaged with its neighbours — and rinch moved the image half a device pixel up-left, `vello_painter::centre_sampling`, to compensate; Vello 0.9 moved the sample to the centre, so the shift was dropped for images with the Vello 0.11 upgrade, #1955. Gradients took it until the fork moved them to the centre too, #3564.) Pins: `vello_painter::sampling_tests` (a CPU model of the shader arm) and the `#[ignore]`d `compositor::gpu_alpha_tests::gpu_alpha_vello_draw_image_*` (real GPU)
7. **`image-rendering`** (#2098): `ComputedStyle::image_rendering` (inherited; Stylo's servo build parses `auto`, `crisp-edges`/`-moz-crisp-edges`, `pixelated`, not `smooth`) becomes `painter::ImageSampling` on `PaintImage::sampling`, handed through `image::paint_image` by the `<img>` paint and by `background::paint_layer` (backgrounds and url masks). `Nearest` is Vello `ImageQuality::Low` (`vello_painter::dispatch::image_brush`; `Auto` keeps the brush's default `Medium`, the old brush exactly) and makes a repeating pattern's `RepeatTile::smooth` false. Both keywords are nearest up and down, as Chrome 156 draws them (the spec lets `pixelated` downscale smoothly). **tiny-skia's `draw_image` was already nearest under `auto`** (`PixmapPaint::default()`), unlike Chrome's smooth `auto`. That is unchanged, so in software the keywords change only patterns sampled at a fractional phase. Sampling is a brush or pattern parameter, not image content: Vello's atlas (keyed by blob) needs no key for it, and a rasterised background tile is the same pixels either way (its cache key mixes in `Nearest` only so the two stay apart if `Auto` ever filters; an `auto` layer's key is unchanged). Not read by: `RenderSurface`/`<video>` frames (`paint_frame_data`, `draw_gpu_image`, the split-surface compositor) or `<canvas>`. Rinch paints no SVG `<image>`. Pins: `image_rendering_mask_2098_2099_tests`, `gpu_image_rendering_mask_2098`.
7a. **Minified pictures** (#2456, #2534): `image::paint_image_pixels` hands a decoded raster picture (`decoded` is `Some`, `ImageSampling::Auto`) to `image_minify::minified` with the image-to-device transform. It draws as Chrome 157 does (its image decode cache, cc's `MipMapUtil`, over Skia; its software and GPU rasters give identical bytes). `mip_level(w, h, transform)` is the deepest level whose `level_size` (each side `ceil(side / 2^L)`, at least 1) is still no smaller than the drawn size (`side * column length`, less 1e-6) on **both** axes, so the less reduced axis picks it and exactly 1/2 of an even side is level 1. A level above 0 gets a copy of that size made by `mip_downscale`, which fills it as Skia scales a picture: premultiplied (`SkMulDiv255Round`; an opaque picture skips this and the unpremultiply), Skia's own `SkMipmap` level `floor(log2(1/s))` for `s` the larger of the two scales to the copy size (halving level by level with each side rounded **down**, each output the sum of its 2x2 sources **shifted right by 2 (truncated)**, an odd side filtered 1-2-1 with one more shift, a side of 1 kept), then resampled bilinearly (pixel-centre taps, edges clamped, rounded) to the copy size when the halvings did not land on it exactly; then unpremultiplied into a `DecodedImage`. When every side halves exactly (a 600px side at 1/2, 1/4, 1/8) the bilinear step is skipped. A 599x597 picture drawn at 299x298 is level 1, 300x299, resampled straight from the picture (`s` = 0.5008, no halving), which is how Chrome keeps a 1px line at 123 in one column rather than spreading it. The painter draws the copy the rest of the way (`img_transform * scale(iw / w, ih / h)`) with `ImageSampling::Smooth`, bilinear on both painters (tiny-skia's `FilterQuality::Bilinear`). A level-0 draw scaled below `MINIFY_BELOW` (1.0, less 1e-6) on some axis (`image_minify::smooth`) is drawn from the image itself with `Smooth`, as Chrome samples level 0; the software painter's `Auto` stays nearest only at 1x and above, and `copy_opaque_image` (nearest) is never taken for a `Smooth` draw. Measured against Chrome's screenshots (`rinch/tests/it/image_filter_2534.rs`, mean/max per channel, software and Vello within 0.01): 0.00/0 at 1/2 and 1/8, 0.14/1 at 1/3, 1.09/23 at 0.37, 1.16/18 at 0.6x0.3, 0.73/17 at 0.9x0.2, 0.62/11 at 1x0.3, 1.36/26 at 0.76x, and for odd sides (599x597 drawn at 299x298, 250x249, 200x199, 180x179; 599x401 at 150x100) 1.25/20, 1.16/19, 0.81/14, 1.40/22, 0.63/10. What remains is bilinear phase. History: #2456's first design box-filtered to the drawn scale rounded up to a quarter octave and drew it the rest of the way (9.92/99 at 1/3, 16.98/196 at 0.6x0.3: softer than Chrome, #2534). #2534's first version halved odd sides down with 1-2-1 to `floor`-sized levels, which is right only when every side halves exactly: 13.1-13.5 mean at the odd cases (#2629 review). A 0.75 cutoff left 0.75x-1x nearest on software (11.55/191 at 0.76x). A box filter to the drawn size (6.4/90 at 1/3), Mitchell (7.1/71) and Lanczos-3 (6.7/77), fitted offline, were no better: Chrome does not resample static pictures with a cubic. Per-axis levels were 8.6 at 0.6x0.3; Chrome picks one level for both. Why minify at all: the software painter samples an `<img>` nearest (#2110) and Vello bilinearly with no mipmaps, so a 1px line between two samples was dropped (software at 0.6x lost 8 of 20 lines; Vello at 0.4x 4 of 20). A zoom across an octave makes one copy (a `scale(0.30 → 0.49)` transition: 1). The copies sit in a thread-local cache modelled on the SVG rasters' (keyed `(DecodedImage::id, w, h)`, `MINIFY_BUDGET_BYTES` 64 MB at 8 B/px, LRU never evicting one drawn this frame, `MINIFY_IDLE_FRAMES` 60, `begin_frame` beside `svg_image::begin_frame` in `paint_document`); each copy is a `DecodedImage`, so it keeps its own premultiplied form and its own Vello blob (one atlas image while cached). A frame filters at most `MAX_MINIFY_WORK_PER_FRAME` (16M) source pixels into new copies; past that the full image is drawn that frame and `image_minify::refusals()` moves. An image over the whole budget by itself (#2747) was refused on every frame, so `has_deferred_minify` never cleared and the app repainted forever, unfiltered; its copy is now made across frames by `advance_job` (a `Job` per copy key in the cache, holding only the levels it made, the source rows read from the image each call): each frame makes as many rows of the level in progress as the budget left affords, at least one when the frame has made nothing else, so it always progresses even at a budget of 0. The passes are `mip_downscale`'s own: each halving a band of rows through `halve` (2 source rows a row, plus the third of a 1-2-1 across an odd height), the straight source premultiplied band by band (`premultiply_rgba`, opaque bands left alone), or, when no halving does that (level 1 of an odd side), a premultiply pass of its own, which keeps nothing while the rows are opaque (the source is borrowed at the end, as `mip_downscale` borrows it; a 4097² opaque picture used to hold a 67 MB copy) and, at the first translucent band, copies the opaque rows before it and premultiplies from there; then `finish` (bilinear and unpremultiply) in the frame the last row is made. The result is byte for byte `mip_downscale`'s. A job shares the frame's budget with every other copy: it is forced a row only on a frame that has made nothing else. Job buffers are not charged to `MINIFY_BUDGET_BYTES`; they hold no more than the one-shot path allocates. A job not drawn for `JOB_IDLE_FRAMES` (4) painted frames is dropped. A 4200x4200 image at 100px takes two frames. Pins: `image_minify`'s `a_picture_over_the_whole_budget_is_made_across_frames` (byte identity, odd sides, translucent, a budget of 0), `a_job_makes_no_row_on_a_frame_another_image_spent`, `an_opaque_source_is_borrowed_not_copied` and `an_abandoned_job_is_let_go`, and `rinch-dom/tests/it/images_and_svg/image_minify_2747_tests.rs` (4200x4200 in a 100px `<img>`: idle within 4 frames, drawn as the level is). The `<img>` arm and the element's `paint_background` call compare it around their draw (`paint::defer_if_refused`) and push the node onto `PaintDamage::minify_deferred` (a `RefCell`: paint holds the tree shared); `NodeTree::drain_deferred_minify` marks those nodes paint-dirty, called by `App::resolve_and_repaint` before `take_dirty_nodes` and by `resolve_layout` beside `drain_pending_images` (for hosts that call only that); `has_deferred_minify` is folded into `App::has_dirty_nodes`/`has_pending_layout` and the resolve short-circuit, so an idle screen still gets the frame. So three 3000x2000 pictures at 0.1x are filtered over two frames, not left aliased until an unrelated repaint. `background::pattern_source` does not keep a tile rasterised while `refusals()` moved: before, the unfiltered tile stayed in `background_tiles` for good. Not minified: SVG files (rasterised at the drawn size already), live frames (`paint_image_data`/`paint_frame_data`: no `decoded`), `pixelated`/`crisp-edges`. A repeating `url()` tile (`background::pattern_source`, both builds) samples the mipmap level in place of the image when its tile scale has one (#1753); the tile is already sampled bilinearly under `auto`. No Vello fork change: the copy is made on the CPU for both painters. Pins: `rinch/tests/it/image_filter_2534.rs` (error against Chrome's screenshots in 13 cases, odd sides and one-axis draws included, software, and Vello `--ignored`), `image_minify`'s `idle_copies_are_let_go`, `rinch-dom/tests/it/images_and_svg/image_minify_2456_tests.rs` (per-line darkness against Chrome's, ink conserved and each line within 16 of Chrome's at 0.6x, pixelated stays nearest, one copy per level, the same image resized within and across levels, a picture over budget filtered on the next frame, a tile drawn over budget not cached), `image_minify`'s `the_work_budget_is_per_frame`, `rinch/tests/it/gpu_image_minify_2456.rs`, and `image_minify`'s unit tests.
8. **Where an `<img>` draws its picture** (#2311): in its **content box**, as a browser draws a replaced element's content. The `<img>` arm of `paint_node_unmasked` fits the picture (`object-fit`, centred: `object-position` is not read, so its initial `50% 50%` is what both painters draw) into the border box less the border and padding layout resolved (`paint::content_box_insets_in`, Taffy's `padding`/`border`, so a percentage padding counts; review of #2311), so the padding shows the element's background and the border is drawn around the picture. A `border-radius` rounds the background and the border (`border_radii`, as on any box) and clips the picture to the content edge's curve (`BorderRadii::inner`), as `RenderSurface` frames and host textures already were (#1768, #2082). Before, the picture was fitted into the border box, covered the padding (the border was drawn over it), and the arm passed `BorderRadii::ZERO`, so a rounded `<img>` was square. The #2309 placeholder is drawn in the same content box under the same curved clip, so a rounded `<img>` whose load failed keeps its silver ring inside the curve. **Its box decorations are drawn as any box's (#2335)**, in the element arm's order: the outer `box-shadow`, every background layer (`background::paint_background`, so a gradient or url `background-image` too), the inset shadow, the picture, the border, then the `outline`. Before, the arm drew only a colour background, so an `<img>` had no shadow, outline or background image on either painter. Damage needed nothing: an `<img>`'s ink outsets are any element's (`own_ink_outsets`). Pinned in `rinch-dom/tests/it/paint_decorations_2396_tests.rs` and `rinch/tests/it/gpu_paint_decorations_2396.rs` (Chrome's pixels; the damage of a shadow and outline added and removed). The content box's pins: `rinch-dom/tests/it/images_and_svg/img_content_box_2311_tests.rs` and `rinch/tests/it/gpu_img_content_box_2311.rs`, both against Chrome 156's pixels (uneven padding, a border, `fill`/`contain`/`cover`/`none`, a 20px radius).

**The `error` event of an `<img>`** (#2202, #2203; rsx `onerror`, the
`data-onerror` attribute). rinch-dom queues each `<img>` whose picture failed
in `PendingImages::pending_img_errors` (one entry per element per drain, pruned
when a node is freed): `drain_pending_images` queues every `<img>` naming a
newly failed source, and `request_image_load_for_node` queues one whose `src`
names a source already `Failed` (another element's earlier load, or a
malformed `data:` URL just decoded in place, which never reaches
`newly_failed`). An empty `src` (`src=""`, attribute present) is queued
as it is written and accepted by the drain filter, since Chrome fires `error`
for it; a missing `src` never reaches `request_image_load_for_node`. Desktop
`onerror` is `<img>`-only; rinch-web's listener runs any target's
`data-onerror`, so a failing `<video>`/`<source>` reaches it there. `RinchDocument::drain_img_errors` hands them over, keeping
only elements that still name a source that `shows_failure` (a `src`
rewritten to a good picture since is dropped). The shell fires their handlers
in `after_layout`, after `dispatch_scroll_clamp_events`, with no document
borrow (`RinchApp::dispatch_img_error_events`), so a handler's DOM writes (a
fallback picture, an `Avatar`'s initials) are laid out by the bounds settle
pass in the same frame; the resolve short-circuit stays open while the queue
is not empty. A reload of a source showing a picture that fails keeps the
picture and fires nothing, as `drain_pending` lists it nowhere. rinch-web
listens for the browser's `error` in the capture phase (it does not bubble)
and runs the target's `data-onerror`. An app scheme answered "not yet" gives
the browser no `src`, so no `error`: `images.rs` fires `onerror` itself from
a microtask (`announce_failed` / `fire_failed`) on the first ask, for an
element given a source already "not yet", and for a reload that leaves an
element with nothing to show. The queue's dedup (an unknown `register_rgba`
name reaches it twice in a frame) and the drain's `shows_failure` filter (a
`src` rewritten to a good picture before the drain) are pinned there too.
Pins: `rinch/src/app/tests/img_error_2202_tests.rs`,
`rinch-web/tests/it/document/img_onerror_2202.rs`, and the components' markup in
`rinch-components/tests/it/media_props_2202.rs`.

**Placeholders for an `<img>` with no picture** (#2309, Joe's rules;
`crates/rinch-dom/src/img_placeholder.rs`, painted by
`paint/img_placeholder.rs` for both painters). "No picture" is no `src`
(absent, empty or blank) or a source the cache holds as `Failed`, or one
being reloaded after a failure (`ImageCache::shows_failure`, the
`retrying_failed` set that `begin_reload` fills and the drain empties, so a
reload keeps the placeholder up until its answer instead of blanking it); a
first load in flight is not one. `img_placeholder::placeholder` answers
`None` when every declared size is a length of at most 1px (a tracking
pixel), `Box` when the box has both dimensions without its picture (computed
`width` and `height` non-`auto`, or one with a ratio, the #684 hint), else
`Inline` with alt text, else `None`; and `None` everywhere under
`--rinch-img-placeholder: none` (custom property, inherited, read off the
Stylo primary style like `paint/tooltip.rs`'s). **Box**: no layout change;
paint draws nothing when the content box is under `min_box` on either axis
(`MIN_BOX_NO_SRC` 3px with no `src`, `MIN_BOX_FAILED` 18px with one: Chrome
156, measured on a grid of `WxH` images, `.scratch/chrome/m4` of the PR —
held-back spacers and dividers draw nothing), else fills
`--rinch-img-placeholder-background` (default none) and an even-odd ring of
`--rinch-img-placeholder-border-width` (default 1px; an absolute length,
`em` or `0`, through `replaced::svg_length`) in
`--rinch-img-placeholder-border-color` (default `silver`, `currentcolor`
allowed) on the **content box**'s edge, then the alt text wrapped at the box
less border and 1px of padding, clipped to the inside of the ring (Chrome
156's alt container: `border: 1px solid silver; padding: 1px; box-sizing:
border-box; overflow: hidden`, in the content box). **Inline**: an
inline-block of the alt text, as Chrome's alt container is: the measure
(`replaced::measure_image` → `img_placeholder::measure_inline_alt`, both
measure arms) takes a declared width (found by asking `replaced::measure`
with two natural widths: one it ignores is decided by the style or Taffy),
else shrink-to-fit (`min(max-content, max(min-content, available))`), and a
declared height, else its lines' at that width, never under
`MIN_INLINE_HEIGHT` (16px: Chrome 156's alt container holds its 16x16
icon, so a mail cell's `line-height: 0`, `line-height: 10px` or
`font-size: 0` leaves a 16px box; its text is laid out from the top and
clipped, so at `line-height: 0` only the glyphs' lower half shows, Chrome's
rows 0..8 — `tests/it/images_and_svg/img_placeholder_mail_2313_tests.rs`; an empty or invalid
`height` attribute maps nothing, as HTML says, so `width=40 height=""` in a
`font-size: 0` cell is a 40x16 box with no visible text, Chrome's too); `ifc::atomic_inline_baseline`
returns its last line's baseline. So `width=600 alt=Banner style="width:
100%; height: auto"` in a 150px column is 150 by one line, and a long alt
text in an 80px column 80 wide, wrapped, on a line of its own after text
(all Chrome 156's sizes). Its text is `ImageMeasure::alt`
(`AltText`): shaped once on one line in `build_parley_layout`, with its min-
and max-content widths and line metrics, keyed by the text, every
typography input and `NodeTree::font_generation`; measure and paint only
re-break a clone (`AltText::broken`), so no paint shapes it. Its line box,
not the font's content area (which can be taller than `line-height` and
pushed the line's baseline down a pixel), is what it adds to a line.  A change
of kind alone (the escape hatch toggled on a box) is repainted by the restyle
that made it. It is written by
`RinchDocument::sync_img_placeholder`, called from the cascade (for every
restyled node, after `sync_replaced_measure`), `note_fonts_registered`,
`set_attribute` / `remove_attribute` of `src` and `alt` (neither need
restyle), and `drain_pending_images` for each source
`ImageCache::take_newly_failed` names (which also marks each such `<img>`
paint-dirty). A changed context seeds the IFC, marks the atomic inline dirty
and sets `layout_dirty`. The sync also drops a natural size the cache holds
no picture for (the `src` removed, emptied, switched to a failed source or to
one still loading; before, the old picture's size stayed); and the
cached-`src` path of `request_image_load_for_node` seeds the IFC and sets
`layout_dirty` (before, a cached picture written over an inline image at an
unchanged viewport never re-laid it out). Hit-testing and the cursor are the
image's (the box is the element's). Selection copy writes an `<img>` as
nothing, alt or not (`text_selection_copy::is_picture`), which is Chrome
156's `getSelection().toString()`. Measured in Chrome 156 (standards mode,
`.scratch` pages of the PR): the ring is Chrome's box for a sized image
**without** alt (`#c0c0c0` at the content edge, white padding, from 18px its
icon from 2px in); a sized image **with** alt is inline alt text there (100x50
attributes, `alt="Hello world"`: a 95x20 inline box, the 16px icon and the
text), whether `src` is missing or failed — so drawing the box with the alt
text is Joe's rule, Chrome's quirks-mode rendering. Not Chrome's (the guide's
list): no broken-image icon anywhere, the box for a sized image with alt, and
a failed image with no alt and one or no dimension drawing nothing at its
declared size (Chrome: a 16x16 box holding the broken-image icon; Joe's rule
3). A box under the minimum that has alt text is `Inline` with its size
dropped from its Taffy style (`img_placeholder::ignores_size`, read by
`taffy_style_from_computed`; `Node::img_size_ignored` records what the style
was last given, so `sync_img_placeholder` rebuilds it when a failure or a
picture arrives), as Chrome shows a failed 16x16 `alt="Facebook"` icon. The web backend
is the browser's `<img>`. Pins: `rinch-dom/tests/it/img_placeholder_2309_tests.rs`
(software, 1x and 2x, a partial repaint after a `src` arrives, the review of
#2313's thresholds, one-dimension and wrapping cases) and
`rinch/tests/it/gpu_img_placeholder_2309.rs`.

**Decoded pixels** (#2740). `ImageLoadResult::Decoded { width, height, rgba: Arc<[u8]> }` is a loader's answer that skips the decode: `load_and_decode` hands it to `image_cache::decoded_rgba_image`, which runs `rinch_core::image::check_rgba` (width and height not 0, `w * h * 4` in `u64` within `MAX_DECODED_IMAGE_BYTES`, checked before the length so an oversized claim is refused for what it claims, then the length exact) and wraps the `Arc` in `DecodedImage::new_shared`. The answer then goes through `queue_answer`/`drain_pending` like any decode. **Straight alpha** is the only public form, the form `DecodedImage::data` has always held; the software painter's `premultiplied()` makes its one copy only for a picture with a non-opaque pixel. **No copies:** `DecodedImage::data` is an `ImagePixels` (`Arc<dyn AsRef<[u8]> + Send + Sync>`, `Deref<Target = [u8]>`), so a `Vec` from rinch's own decoder is wrapped without a copy and an app's `Arc<[u8]>` is kept as the same allocation; `DecodedImage::blob` gives Vello `peniko::Blob::new` over that same `Arc` (before #2740 it cloned the `Vec` into the blob: one copy per GPU-painted image, now none). **The limit** is the encoded path's: `decode_raster` spells the `image` crate's default `Limits` with `max_alloc = MAX_DECODED_IMAGE_BYTES` (512 MiB, the crate's own default, so encoded behaviour is unchanged) and `load_from_memory`'s format guess; there is no dimension limit on either path. **The registry:** `register_rgba(name, w, h, rgba)` checks, stores under `name` in `rinch-core`'s `RGBA_IMAGES` (`RwLock<HashMap>`, process-wide like the scheme loaders, so any thread may register), and calls `reload_image(rgba_src(name))`; `image_scheme_loader` falls back to the built-in `RGBA_LOADER` for the `rinch-image` scheme (`RGBA_SCHEME`) when no app loader took it over, and that loader answers `Decoded` with a clone of the `Arc`. An update is an ordinary reload (the old picture stays until the new one lands, reloads coalesce). **A first request is resolved in place** (#2857): `image_cache::resolve_registered(src, doc_loader)` asks `rinch_core::image::registered_rgba_answer(src)`, which answers only for a `rinch-image` source when no app loader took the scheme over, and runs `RGBA_LOADER` on the calling thread (no app code, so it is safe inside the document's borrow, on wasm32 too). The answer goes through the shared store as a load's would (#2757: a live picture another document holds under the name is that one; one made here is kept as `Ready`; a load of the name in flight, a reload, keeps its slot), and `ImageCache::take_resolved` puts it in the cache, a failure recorded `Failed` and pushed to `newly_failed` so the next drain (which comes before this frame's layout for an `<img>` written by an effect) gives the `<img>` its placeholder. `request_image_load_for_node` (an `<img src>`) and `request_background_image_loads` (a `background-image` the cascade produced, after this layout's drain) call it before `take_shared`, so an element moved from one registered name to another draws the new picture in the frame that applies the change; before, the name went through `request_image_load` and the load thread like a file, and that frame painted no picture (one frame per change, measured in deskrinch's wallpaper). Registering a name again is an ordinary reload: `begin_reload` and the load thread, the old picture kept until the answer lands. Unregistering one starts no load (#3026, below). Pins: `rinch-dom/tests/it/registered_rgba_same_frame_2857_tests.rs` (a background and an `<img>` moved between registered names, an unknown name failing in the frame, an app's own scheme loader still asked on its thread, two documents on one thread each drawing their own in the frame and holding one decoded picture), `rinch/tests/it/gpu_registered_rgba_same_frame_2857.rs` (Vello, `--ignored`, in `test-gpu`). **The GPU uploads one image per source name, not per buffer**: Vello keys its image atlas by `peniko::Blob::id`, and `DecodedImage::blob` makes one blob per `DecodedImage`, which is one per source and loader (shared between documents by the store); two names over one `Arc` are two `DecodedImage`s, so two uploads of the same pixels. An app that wants several elements to share a picture shares the name. **rinch-web** has no load thread: `set_img_src` queues an unremembered source to a microtask (`resolve_pending`), which runs before the browser can render, so no frame falls between; what remains is the browser decoding the `data:` URL `rgba_data_url` made, which is the browser's. **Unregistering** calls `reload_image` too, and starts no load (#3026): a document whose queued reload (or whose discarded in-flight answer, `take_retries`) is for a source `rinch_core::image::is_unregistered_rgba(src)` (built-in scheme, not taken over, name absent now) lets the picture go in that drain (`take_picture_away` → `ImageCache::take_away`). A source a node still names is recorded `Failed`, as an unknown name is, and pushed to `newly_failed`, so `drain_pending_images` runs `sync_img_placeholder` (whose `stale` arm drops the natural size) and, for such a source only, marks its `background-image`/`mask-image` users paint-dirty (any other failure had no picture to remove, so that scan is skipped there and no perf baseline moves); a source no node names loses its entry. With a load out, the reload only marks it, as any reload does, and the source is taken away when that answer lands. A name registered again before the drain is an ordinary reload (the old picture stays until the new one lands). Nothing about an unregistered name is warned: `log_failure` says it at `debug`, so a `rinch-image` name never registered is quiet too; every other failed load warns. **rinch-web:** `images::ask` turns `Decoded` into a PNG `data:` URL through a canvas (`rgba_data_url`: `ImageData` + `putImageData` + `toDataURL`, synchronous; the canvas premultiplies, so a colour under a tiny alpha may round), remembered as not owned (nothing to revoke); `reload` for an unregistered `rinch-image` source removes every named element's browser `src` (alt text or nothing) instead of keeping the old picture. Pins: `rinch-core` `image::tests` (`check_rgba`, the registry, `Arc::ptr_eq`), `rinch-dom/tests/it/decoded_rgba_2740_tests.rs` (software pixels incl. a half-alpha texel, the cache holding the app's pointer, a loader's `Decoded`, a wrong length failing, the limit, an update from another thread repainting and relaying out, unregistering drawing no picture and repainting a background, a late registration), `rinch/tests/it/gpu_decoded_rgba_2740.rs` (Vello, `--ignored`), `rinch-web/tests/it/document/image_sources.rs` `registered_rgba_pixels_show_and_unregistering_takes_them_away` (browser pixels through a canvas).

**EXIF orientation** (#2785). `decode_raster` turns the decoded pixels the way the file's EXIF orientation says (`image_metadata::orient`, the `image` crate's `apply_orientation`), so the `DecodedImage` rinch keeps is the upright picture: its `width`/`height` are the oriented size (swapped for 5 to 8), layout's natural size follows, and paint draws it with no transform of its own. The orientation is read from the encoded bytes by `image_metadata::exif_orientation`, Chrome's rule (EXIF before the image data): a JPEG's first `APP1` `Exif\0\0` segment whose IFD0 has tag `0x0112` as one `SHORT` in `1..=8`, walking marker segments up to `SOS`; a PNG's `eXIf` chunk only before the first `IDAT` (an optional `Exif\0\0` prefix tolerated); never WebP (its `EXIF` chunk follows the image data; Chrome and Firefox ignore it, although `image`'s WebP decoder reports it) or GIF. The scan reads only segment/chunk headers, so a file with no EXIF costs that walk, and orientation 1 changes nothing. The decode is shared by every document (#2757), so the turn happens once per decode. **`image-orientation` is not implemented**: Stylo 0.22 declares it `engine = "gecko"`, so the servo build does not parse `none`, and the orientation is always applied (#2802). Decoded pixels an app hands over (`ImageLoadResult::Decoded`, `register_rgba`) have no EXIF and are never turned. rinch-web: the browser decodes `<img>` and applies its own `image-orientation`. Pins: `rinch-dom/tests/it/images_and_svg/image_orientation_2785_tests.rs` (orientations 1 to 8 in JPEG and PNG, block positions worked out from the EXIF definition; `eXIf` after `IDAT` and WebP `EXIF` ignored; the laid-out `<img>` size) and `image_metadata`'s unit tests (both byte orders, out-of-range and wrong-type tags, truncated files).

**Colour profiles** (#2779, `crates/rinch-dom/src/image_color.rs`, feature `color-management`, `dep:moxcms`, on in rinch-dom's default and turned on by `rinch`'s `windowing`/`android`/`embed`, which take rinch-dom without defaults). `decode_raster` takes the decoder from `ImageReader::into_decoder` (then `Limits::reserve(total_bytes)` and `DynamicImage::from_decoder`: what `ImageReader::decode` does) so it can read the profile: PNG `iCCP` and WebP `ICCP` through `ImageDecoder::icc_profile` (already parsed with the header), JPEG through `image_color::jpeg_icc_profile` (the `APP2` `ICC_PROFILE\0` segments joined in sequence order, over `image_metadata::jpeg_segments`, the walk the EXIF scan uses; the `image` JPEG decoder's own `icc_profile` parses the headers a second time). `image_color::to_srgb(icc)` parses the profile with moxcms and builds a `ToSrgb` to `ColorProfile::new_srgb()` (default `TransformOptions`), keeping it in `TRANSFORMS` by a hash of the profile bytes (32 entries, emptied when full). An RGB profile's transform is RGBA→RGBA; a grey profile's (#2807) is GrayAlpha→RGBA, the step that also expands the grey picture to colour (moxcms's gray→RGB path: the grey curve to linear, then sRGB's curve, so R=G=B). The 8-bit transform is built with the `ToSrgb`; the 16-bit one (`create_transform_16bit`, 65536-entry tables) lazily, in a `OnceLock`, when the first 16-bit picture with that profile is decoded. A profile that does not parse, is neither RGB nor grey (CMYK: the decoder's own RGB is kept), or whose 8-bit transform moves no probe colour by more than 1 (RGB: each channel of 0/64/128/192/255; grey: every level, which must come out as that grey in R, G and B) is cached as `None`, so an sRGB-tagged picture pays a hash and no pass over its pixels. Otherwise `image_color::convert(t, img)` takes the oriented `DynamicImage` and returns the RGBA8: with an RGB profile, a picture decoded at 16 bits or in float (`Rgb16`/`Rgba16`/`Rgb32F`/`Rgba32F`) goes through the 16-bit transform a row at a time (each row widened to RGBA16 in scratch, transformed, then rounded to 8 bits once, `(v*255+32767)/65535`), and an 8-bit one is taken with `into_rgba8` and converted in place a row at a time; with a grey profile, a `Luma8`/`LumaA8`/`Luma16`/`LumaA16` picture's grey+alpha goes through the 8- or 16-bit GrayAlpha transform the same way, and a colour picture is left as decoded. Before #2807 every tagged picture was reduced to RGBA8 first and only RGB profiles were applied: a 16-bit P3 gradient came out non-monotonic (two roundings around an 8-bit transform) and a linear-grey picture's 16 drew as 16, not 71. Chrome 158 (headless, software) rounds a 16-bit PNG to 8 bits before its transform too (it is not monotonic on the #2807 gradient, worst 1.6 from the float reference against rinch's 0.52), so rinch differs from Chrome there by up to 2 codes on that gradient (mean 0.28); grey profiles match Chrome within 1. A row whose transform fails is written unconverted. `image_color::set_color_management(false)` (re-exported as `rinch::image::set_color_management`) turns it off for the process; pixels handed over decoded are never converted. Cost (release, this host, best of 7, `measure_the_cost_of_converting_a_large_picture`): a 3840x2160 PNG decodes in 23.3 ms untagged and 44.1 ms tagged Display P3, so the conversion adds 20.8 ms (about 2.5 ns a pixel), once per decode, and off the UI thread for a native file or network load. Two kinds of load decode on the UI thread, so the conversion adds its cost to that frame: a `data:` URL (decoded in place, `decode_data_url_in_place`, #2100) and every load in the wasm32 embed build (`run_queued_loads`). rinch-web: the browser decodes and colour-manages `<img>`. Pins: `rinch-dom/tests/it/image_icc_2807_tests.rs` (16-bit P3 gradient within 1 of a float reference and monotonic; 16-bit RGBA alpha; linear-grey 8-bit and gamma-2.2 / dark-linear 16-bit grey against their curves; sRGB-grey and untagged grey unchanged; an `#[ignore]`d fixture writer for the Chrome comparison), `rinch-dom/tests/it/image_icc_2779_tests.rs` (a Display P3 PNG, WebP and JPEG against sRGB values worked out from the published primaries; sRGB-tagged and untagged files byte-identical to the `image` crate's plain decode; the switch; an `#[ignore]`d cost measurement) and `image_color`'s unit tests.

**SVG files as images** (#2111, `crates/rinch-dom/src/svg_image.rs` and `svg_image/`). An SVG *file* — an
`<img>`'s, a background's or mask's `url()`, an app scheme's bytes — decodes to a
`DecodedImage` with no pixels (`data` empty) and a `VectorImage` (`DecodedImage::vector`):
the usvg tree, the root's `viewBox`/`preserveAspectRatio`, its `NaturalSize`, and a raster
cache. It is recognised by content (`svg_image::sniff_svg`: the first element after a BOM,
XML declaration, comments and doctype is `svg`), so a scheme's `blob:x` holding SVG bytes
is one; a source that says SVG (`.svg`, `data:image/svg+xml`) and is not raster is parsed
as SVG too, so its error says why (`decode_image_bytes_for`). The parse runs where a raster
decode runs (the load thread natively, the #2100 queue on wasm32, in place for `data:`).
**Rasterising is per drawn size, at paint**: `image::paint_vector_image` places the image's
`concrete()` box by `object-fit` (`fit_image`), takes the device size that box covers under
the full transform (`VectorImage::raster_for`: the box's sides scaled by the transform's
column lengths, so the DPI scale, a CSS `transform` and `background-size` all count) and
draws the raster made for it (`VectorImage::raster`) with
`img_transform * scale(iw / dw, ih / dh)`, so its pixels are the device's (copied, not
resampled, on a whole-pixel origin). The raster is `ceil(dw)` x `ceil(dh)` with the drawing
mapped onto exactly `dw` x `dh` (a fraction of the last column is transparent), keyed by the
drawn size in 1/64 px, in one cache per painting thread (`RASTERS`, thread-local) of at
most `RASTER_BUDGET_BYTES` (64 MB, charged at 8 bytes a pixel) for all SVG images together:
a new raster evicts the least recently used ones, never one the frame being painted has used
(`svg_image::begin_frame`, from `paint_document`; the frame's own working set may stay over
the budget), and a raster no frame has used for `RASTER_IDLE_FRAMES` (60) painted frames is
let go. Before the review of #2125 it was 4 rasters per image, so five sizes of one SVG on
screen re-rasterised every paint. Each raster is at most `MAX_RASTER_PX` (4M px, counted
after rounding up; a larger draw is rasterised smaller and scaled up). Each
raster is a `DecodedImage`, so it has one Vello blob (the atlas keeps it) and one
premultiplied copy, like any image. The background paths reach it through `draw_tile` →
`paint_image` (the software pattern raster draws the tile through a transform of its device
size, so the tile is rasterised at that size; the tile cache's key already has the size). A
build without the software painter (`embed`) hands the pattern a raster of `ceil` of the
tile's device size (`pattern_source`), its drawing stretched by under a pixel. The drawing
is mapped into the drawn box by the root's `viewBox` and `preserveAspectRatio`
(`view_box_transform` applied after undoing usvg's own mapping into its `tree.size()`); a
file without a `viewBox` is stretched. Chrome 156 does both (an `<img>` 40x40 of a 16x8
`viewBox` icon is a centred 40x20 picture; without the `viewBox`, 40x40). **Sizing**: an
`<img>`'s context is `NodeContext::Image(Box<ImageMeasure>)`, whose `natural: Option<NaturalSize>` is `None`
while loading or failed; `replaced::image_natural_size` runs `replaced::default_sized`,
the table an `<svg>` element uses (`width=30` alone 30x150, a `viewBox` alone fills the
containing block's width, nothing 300x150), with the natural ratio both attributes', else
the `viewBox`'s. Natural lengths are absolute ones only (`em` is 16px; `%` and `ex` are
none). A background's `auto` size is css-images-3's default sizing against the
positioning area (`background::vector_size`; a ratio alone is `contain`). `concrete()` (the
`object-fit` box and `DecodedImage::width/height`) is the natural size with a ratio alone
contained in 300x150, Chrome's `naturalWidth`. **The boundary**: no script; nothing outside
the file is read (both of usvg's `<image>` resolvers answer `None`, so no `<image>` draws,
`data:` included; `resources_dir` is unset); usvg's `text` feature is off, so `<text>` is not
drawn (no font database). **Cost**: parsing is off the UI thread natively, but each new
drawn size is rasterised on the UI thread inside the paint that needs it. Measured with
`svg_images_2111_tests::svg_raster_cost_probe` (release, a loaded host): a 16px icon 16–33 µs;
1200x800 of 2,000 small opaque paths 31 ms (72 ms at 2400x1600); 2,000 half-transparent paths
each spanning the canvas 0.65 s (1.8 s). Moving that onto the native load threads would
need a request per size and a frame drawn without the picture (or with a stale raster)
meanwhile; not done. A size that keeps changing (a window resize under `background-size:
cover`, a transform animated in scale) rasterises at each new size. **The profile, enforced by rebuilding the file** (`svg_sanitize.rs`). Three reviews of
#2125 broke a cost estimate; Joe chose an allowlist; a fourth broke the allowlist checker,
because it read roxmltree's tree while usvg read the same text its own way (usvg's parser
recurses into an `<image>`'s children and indexes their ids; its `url()` links take the
**last** element with an id and its `<use>` map the first; a path tokeniser that split on
anything but digits and `.` read `.1.1.1…` as one number). So usvg no longer reads the file:
`svg_sanitize::sanitize` builds a new document from roxmltree's reading and usvg parses that
text. Every check runs on the document usvg reads.
- **Elements**: `KEPT` and, under a `filter`, `FILTERS` (and `feMergeNode` under `feMerge`).
  `DROPPED` (`text`, `image`, `foreignObject`, `style`, `title`, `desc`, `metadata`), other
  namespaces and names not in `USVG_ELEMENTS` are left out **with their children**, so
  nothing inside them can be referenced. Any other `USVG_ELEMENTS` name refuses the file.
  Counts as before: `MAX_GRADIENT_STOPS` (64), `MAX_FILTER_PRIMITIVES` (6),
  `MAX_MERGE_NODES` (8), `MAX_SELECTORS` (1,024).
- **Ids and references**: each id maps to the emitted elements carrying it in document order;
  a reference (`Want`: paint server, gradient, clip path, mask, filter, marker, drawable for
  `<use>`) resolves to the **first of the kind it wants** (Chrome 156 takes the first element;
  a file reusing an id for a path and its gradient means the gradient). Unresolved: dropped (a
  paint takes its fallback or `none`). Chrome 156 measured: a dangling `clip-path`, `mask` or
  `filter` draws the element as if none; a duplicate gradient id is the first. usvg on the raw
  file hides an element with a dangling clip path and takes the last duplicate, so these files
  now draw as Chrome draws them. The output renames every referenced element `i<n>`; no two
  elements share an id. `href` is kept on `<use>` and gradients only.
- **CSS is inlined**, not re-serialized (chosen because it also removes usvg's CSS parse and
  match, which issue 1 of round 3 lived in): rules (the round-3 selector forms) are matched
  against the original tree (`selector_matches`, at most `MAX_MATCH_STEPS` = 20M steps) and
  applied by `(origin, !important, specificity, order)` between the presentation attributes
  and `style=""`; the result is written as attributes. No `<style>` or `class` reaches usvg.
- **Values** are re-emitted from their parse: path data through svgtypes'
  `SimplifyingPathParser` (absolute M/L/C/Q/Z; arcs become curves, as usvg makes them; the
  segment count is the vertex count markers are charged on), points, transforms (`matrix`),
  lengths, colours (`#rrggbb` or `rgba`), paints, number lists, exact numbers (shortest
  round-trip, no exponent); keywords and filter result names from a safe character set. Only
  attributes in no namespace are read (an editor's `sodipodi:cx` is not `cx`). Properties and
  attributes outside `property_kind`/`attribute_kind` are dropped.
- **Counts on the rebuilt document** (`expansion`): `<use>` copies its target, a marker counts
  its content times the vertices below the element it is set on (inherited markers are charged
  where set); clip paths, masks, patterns, filters and gradients are shared (usvg keeps one
  copy). Depth at most `MAX_DEPTH` (128), elements at most `MAX_NODES` (100,000). One level:
  nothing a clip path, mask, pattern or marker draws (following `<use>`) uses another. Still in
  place: the strict doctype grammar, the entity bound, the post-build `Tally`, the tile, layer
  and raster caps, the work budget, `catch_unwind`.
- **The work budget, recalibrated** (fifth review of #2125): `MAX_RASTER_WORK` is **2e8** units of
  one translucent solid pixel (about 2 ns, release; measured as user + sys CPU with
  `/usr/bin/time -v` around `svg_image_limits_2111_tests::svg_work_probe`): 2.46e8 of
  translucent full-canvas rects at 2400x1600 took 0.50 s, so a file at the cap takes about
  0.4 s. It was 1e9 (about 2.2 s). A gradient fill or stroke is charged area x
  `gradient_factor` (linear 1.2, radial 2.5, plus 0.9 x log2(stops)): measured over
  2400x1600, linear 2, 8 and 64 stops cost 2.2x, 4.0x and 6.5x a translucent solid pixel,
  radial 3.5x, 3.8x and 7.9x; before, they were charged as solid, and 64 stops ran 6.5x over
  (8 s for 256 rects at the old cap). Filter costs in the same unit (`filter_cost`): box blur
  40, IIR blur 180, drop shadow 60 (200 over an IIR blur), the rest 20. The estimate stays
  conservative: of a 1,469-file corpus sample at 1024px, the 9 refused take 0.08 to 0.55 s
  when drawn anyway (`RINCH_SVG_UNBUDGETED`); at 48px all 11,840 drawable files draw, the
  slowest raster 6 ms. Pins: `gradient_fills_are_charged_by_their_stops`,
  `the_raster_budget_is_about_half_a_second`.
- **Rendering unchanged for good files**: `svg_corpus_probe` renders each corpus file both ways
  (usvg on the original, usvg on the rebuilt text, 48x48): 10,867 of 10,882 drawn files are
  pixel-identical, 1 within 2 levels, 3 within AA noise (max 16 on at most 4 channels), and 11
  differ where the original had dangling references (10 Breeze colour icons, an Oxygen cursor)
  or a duplicate gradient id (a Breeze weather icon), now drawn as Chrome draws them. The
  real-file pass rate is unchanged: 11,840 of 11,843 (99.97%).
- Pins: `svg_image_limits_2111_tests.rs` (the inputs of all four reviews refused or defused
  before the work they spent their time in: a decode refusal reaches no usvg parse, a raster
  refusal no resvg draw, counted by the `#[doc(hidden)]` `svg_image::usvg_parses()` and
  `resvg_renders()`, not timed, since a wall-clock bound failed under load (#2420);
  references dropped and resolved; the profile's refusals; real-world shapes)
  and `svg_sanitize::tests` (vertex counting, duplicate ids, ignored subtrees, CSS cascade).

Parsing and rasterising run under `catch_unwind` (`guarded`;
a raster that panicked marks the image broken). Native load threads have an 8 MB stack.
`roxmltree` is 0.21.2 (0.21.1 recursed per level in release). Percent-encoded `data:` URLs decode since #2111
(`decode_data_uri`; only base64 did, so `data:image/svg+xml,%3Csvg…` failed). Known gaps,
pinned in `svg_images_2111_tests.rs`: layout rounds to whole pixels (`width="10.5"` is 11),
and an **inline** `<img>` with a ratio alone is 300 wide where Chrome fills its containing
block (the inline `<svg>` gap, `SVG_FILL_WIDTH`). Pins: `rinch-dom/tests/it/svg_images_2111_tests.rs`
(Chrome 156 pixels at 1x and 2x, sizes, failure, data URLs, the raster cache, the boundary),
its GPU twin `rinch/tests/it/gpu_svg_images_2111.rs`, and
`background_tiling_embed_tests::an_svg_background_and_img_are_drawn_without_the_software_painter`.

**Background layers** (#468, `crates/rinch-dom/src/paint/background/`: layers in `mod.rs`, tile geometry in `geometry.rs`, the repeating pattern in `pattern.rs`, the tile cache in `tile_cache.rs`):
**every** layer of `background-image` (#1142) is sized, positioned and tiled by
its entry of `background-size`/`-position`/`-repeat`/`-origin`, a shorter list
repeating to the image count (css-backgrounds-3 §2.2), over a painting area that
is the border box (`background-clip: text` aside, #2719, `paint-and-damage.md`
"Text stroke and `background-clip: text`"; every other `background-clip` is
painted as `border-box`), painted from the last
listed to the first over `background-color`. The first layer is
`ComputedStyle::background` plus `background_size`/`_position_x`/`_y`/
`_repeat_x`/`_y`/`_origin` (with the colour under it in `background_underlay`);
the layers below it are `ComputedStyle::background_layers` (top to bottom, empty
for one image, a `none` layer left out). A transition or animation of
`background-position` moves the **first** layer only; the others snap to their
new values. Before #1142 every list was read at its first entry, so
`ColorSwatch`'s four-layer checkerboard drew one layer. **`background-blend-mode`**
(#2221): `ComputedStyle::background_blend_mode` (the first layer) and
`BackgroundLayer::blend` (the others), each taken at the layer's index in the
`background-image` list (`from_stylo::background_blend_from_stylo`), so a `none`
layer left out does not shift the entries of the layers after it. All sixteen
keywords. When any entry is not `normal`, `background::paint_background` opens an
isolated layer (`Painter::push_isolated_layer`) over the shape's bounding box,
fills the colour into it, and paints each blending layer inside a
`BlendMode::Mix(MixMode)` layer (Vello `peniko::Mix`, tiny-skia's blend mode of
the same name, composited on the layer's pop; never elided at opacity 1), so a
layer blends with the layers and colour under it and never with what is behind
the element (compositing-1 §8.1). A background whose entries are all `normal` opens
nothing, so it costs one scan of its layers. Both painters blend sRGB-encoded
values, as Chrome does; against Chrome 156 they are within one 8-bit step, either
way, for every mode. A `Mix` layer sets the Vello painter's `reads_backdrop`,
and the split compositor already treats a non-`normal` layer outside an isolated
one as a group effect. `mix-blend-mode` and `isolation` are not read. Pins:
`background_blend_2221_tests`, `gpu_background_blend_2221`,
`background_blend_damage_2221_tests` (partial frames), and rinch-web's
`background_blend_2221` (the browser blends itself). **Gradients**
(`paint/gradient.rs`, #1798): a stop's position is a `LengthPercentageValue`
resolved against the gradient line at paint (a length was read as a hundredth
of the line until #1798, so `31px` was `31%`), fixed up by css-images-3 §3.5.3
(missing ends are 0%/100%, a position before an earlier one moves up to it,
unpositioned stops are spaced between their neighbours); the peniko gradient
spans the first stop to the last, `Extend::Repeat` for `repeating-*`. A radial
gradient keeps its ending shape (`circle <length>`, two radii, the four extent
keywords) and centre; an ellipse is a circle of radius `rx` drawn under a
vertical scale of `ry / rx` (the shape to fill is mapped through the inverse),
and its stops are laid out from radius 0 because tiny-skia has no start
radius (a repeating gradient's period rotated to begin there). tiny-skia
interpolates unpremultiplied, so `skia_painter::premultiplied_ramp` rewrites
the stops into the premultiplied ramp CSS (and Vello) draws: a transparent stop
takes its neighbour's colour, other alpha changes get 8 premultiplied samples.
**Conic gradients** (#2719): `BackgroundValue::ConicGradient` carries the
`from` angle, the `at` centre and the stops, each stop's angle or percentage
as a share of a turn (`Percent`), so `resolve_stops` places them along a
"line" 360 long, in degrees. The brush is a peniko sweep about the origin under
`translate(centre) * rotate(from - 90°)` (a sweep starts at +x, a conic
gradient straight up; the sweep's seam is then the `from` direction). A plain
one is laid over the whole turn, `0..360`, with its end colours written in and
stops outside the turn cut at its edges, so the sweep never pads; a repeating
one spans its period (first stop to last, `Extend::Repeat`), and a period
under 0.05° is its stops' average colour (Vello draws a sweep under 1/32768
turn transparent). tiny-skia 0.12 has a native `SweepGradient`, but it adds its
scale-and-bias step only when **both** differ from the identity (Skia's test is
`||`), so a sweep starting at 0° and ending short of 360° (a repeating
gradient whose first stop is at 0°) was drawn over the whole turn:
`skia_painter::sweep_span_degrees` moves the sweep where that would happen:
a sweep from 0° has **both** ends moved back by 0.001°, so its period stays
exact and the whole gradient turns by 0.001° (moving only the start made each
period 0.001° too long, and a 1° period was 0.35° late by the seam; review of
#2719, pinned by `a_repeating_conic_gradient_keeps_its_period_to_the_seam`),
and a sweep a full turn long from elsewhere has its end moved on by 0.001°
(its one period is seen once, so nothing builds up; box 16 of the scene). Neither painter antialiases across a hard stop, as Chrome's Skia does
not. Vello reads a sweep from its 512-texel ramp, where a hard stop used to snap to
the ramp's steps, about 0.7° apart. Since #3613 (joeleaver/vello-fork#29;
`app-and-windows.md`, "Hard stops where they are") the ramp marks each hard
stop's place, so a value-driven gauge moves smoothly on both painters. Two
hard stops less than a step apart can still lose the band between them on the
GPU. A repeating gradient's ramp spans one period, so its steps are a 512th
of the period. Pins: `conic_gradient_2719_tests` and `gpu_conic_gradient_2719` share one
scene and Chrome 157's samples (`tests/support/conic_gradient_2719.rs`);
rinch-web's `conic_gradient_2719` checks the declaration reaches the browser.
Not read: interpolation hints, `in <colorspace>`, and a corner direction's
dependence on the box's aspect ratio (`to top right` is 45°). **`mask-image`**
(#1798, #2099): `ComputedStyle::mask_image` is a `Vec<BackgroundLayer>`, one entry per
gradient or `url()` layer, each with its own `mask-size`/`-position`/`-repeat`/`-origin`
entry (`from_stylo::mask_image_from_stylo`; Stylo's servo build has these longhands
behind `layout.unimplemented`, which rinch turns on. An earlier note here called them
gecko-only, which was wrong). `mask-origin` defaults to `border-box`. `mask-mode`,
`mask-clip`, `mask-composite` and `mask-type` are not read: every layer is an alpha mask,
clipped to the border box, added. `paint::paint_node` wraps a masked box: a clip to its
border box, an isolated layer holding `paint_node_unmasked`, then a
`BlendMode::DestinationIn` layer (tiny-skia `DestinationIn`, Vello
`Compose::DestIn`) into which each mask layer is painted. A gradient at its initial
geometry (`background::covers_border_box`) is filled over the border box exactly as
#1798 drew it. Any other layer, every `url()` included, goes through
`background::paint_mask_layer`, which is the background's own `paint_layer` (covering
tile, repeating pattern, tile by tile) with the element's `image-rendering`. Chrome 156
samples a mask image by it too. A `url()` is loaded as a background url is
(`ComputedStyle::paint_image_urls` feeds `note_background_image` and
`drain_pending_images`). So its decode pushes the masked node paint-dirty, and an
unloaded or failed image draws nothing into the mask, which hides the box
(css-masking-1 §7.1, as Chrome does). An SVG file is a mask image like any other since
#2111 (below; it hid the box before). A `data:` url is decoded in place, as a
background's is (#2100; `image_rendering_mask_2098_2099_tests::a_data_url_mask_image_loads`). A
masked box is a stacking context, so its hoisted descendants paint inside the
layer. The software painter composites a `DestinationIn` layer over everything
its parent layer holds, not only what the mask drew, so an empty or
all-transparent mask hides the content as Vello does. Hit testing clips a
masked box's subtree to its border box (`hit_test_node`), as Chrome 155 does;
the mask's alpha is not consulted inside it (nor by Chrome). The background
tile cache is keyed by the tile's own size as well as its raster size: stop
positions are lengths in the tile's space. Pins:
`rinch-dom/tests/it/gradient_mask_1798_tests.rs` (Chrome 155 pixels),
`rinch-dom/tests/it/image_rendering_mask_2098_2099_tests.rs` and its GPU twin
`rinch/tests/it/gpu_image_rendering_mask_2098.rs` (Chrome 156 pixels, url masks),
`hit_testing::tests::clip::a_masked_boxs_overflow_is_not_hit_outside_its_border_box`,
`rinch-visual-test`'s `css_export` gradient test. Not Chrome's: a mask on a
non-atomic `display: inline` element (a `<span>`): its text is drawn by its
inline formatting context's root and is not masked, and its own `0x0` box
masks away everything it paints itself, positioned descendants included —
Chrome masks the span's fragments and shows a positioned descendant that lies
inside them.
Not Chrome's: a
gradient pixel whose centre lies exactly on a hard stop can take the colour
after the stop where Chrome takes the one before (#1740). `space`/`round` paint as `repeat`. **No layer is ever dropped**
(#1143's second review): a layer whose one tile covers the box is one fill (a
gradient) or one clipped image draw (`cover`), never rasterised; any other
layer that repeats on either axis is **one**
`Painter::fill_repeating`. **A raster `url()` tile is the image's own pixels**
(#1753, `background::image_tile_texels`): the pattern's transform scales the image
to the tile, so each device pixel takes one bilinear sample of it, as Chrome's
does (a 10x10 red/blue image at `10px 10px`, DPR 1.5, reads `(207,0,47)`,
`(127,0,127)`, `(31,0,223)` at pixels 0, 7, 14 in Chrome 155; rasterised at the
device size nearest and sampled again it read red, blue, blue). **On the device
grid** — whole device pixels a tile, its origin on a device pixel — every pixel of
the fill samples the image at one of the tile's own `dw x dh` points, so the cached
tile is instead a raster of those samples (one period of the bilinear pattern, drawn
by `TinySkiaPainter::fill_repeating`) and the fill is nearest: the same pixels at the
old cost (the #2528 review measured the bilinear fill of every pixel at about 5x on a
HiDPI window; benches `full_paint::tiled_url_background{,_fraction}`). Drawn below
0.75x it is the #2456 box-filtered copy (`image_minify::minified` with the
image-to-device scale), as Chrome draws from a mipmap. Any other tile (a gradient,
an SVG file) is rasterised by a `TinySkiaPainter` at the
device size it covers (`ceil`; the tile is laid out in CSS space under `scale(w/tw, h/th)` so an angled
gradient keeps its slope under `scaleX`/skew; then a scaling pattern transform, bilinear when
that is not exact; a `scale()`d box rasterises bigger), cached **per document**
(`PaintDamage::background_tiles`, freed with it) by
image (gradient angle + resolved stops, or url + `DecodedImage::id()` — never a
data pointer, which the allocator reuses — or, for a url tile, the id of the image
or minified copy it samples, premultiplied) + raster size (`background_tile_rasters` / `background_tile_cache_hits`).
The cache holds at most 32 MB: a tile that would pass it evicts the least recently
used tiles, never one the frame being painted has used, and is otherwise kept for that frame only
(a per-frame overflow map, also ≤ 32 MB, so the frame's other boxes hit it) (#1156:
it was cleared whole, so a working set just over 32 MB rasterised every tile every
frame), and each `paint_document` forgets the tiles no frame has used for
`TILE_CACHE_IDLE_FRAMES` (60) painted frames (#1157: it was a thread-local never
released; an idle window paints no frame and keeps what it holds until it paints;
`NodeTree::background_tile_cache_bytes`). Pins: `background_tile_cache_eviction_1156_tests.rs`.
The tile is
filled as a tiny-skia `Pattern` or a Vello `Extend::Repeat` image brush from the
same pixels, and clipped to the one-tile strip on an axis that does not repeat.
**An axis that does not repeat clamps**: the source gets one copy of its edge texels
on each side of that axis (`pad_edges`; the transform offsets by one texel), so the
bilinear sample at the strip's edge reads the edge texel where the wrapping pattern
would blend in the far edge (Chrome clamps: `repeat-x` of a top-red/bottom-blue
image reads red on the first device row and blue on the last at DPR 1.5).
A build without the software painter (`embed`) has no rasteriser, and a `url()`
layer needs none (#1158): `background::pattern_source` hands the decoded image
(or its minified copy, or a padded copy) itself to `fill_repeating` (`RepeatTile::premultiplied: false`, straight alpha
as `draw_image` hands Vello an `<img>`; its transform scales the image to the
tile), one `Extend::Repeat` brush however many tiles (80,100 image draws for a
3x2 image over 800x600 before). It is not cached: unpadded it is the image's own
shared blob (`DecodedImage::blob`); a padded copy is made per paint. On a GPU it
draws what the tile-by-tile path drew, pixel for pixel, natural size, scaled and
fractionally placed (the `#[ignore]`d `gpu::*` probes of
`background_tiling_embed_tests.rs`, `-- --ignored`, run with
`--no-default-features`). Only a repeating gradient in such a build, a
`no-repeat` tile, or a tile over 4M device px goes tile by tile, over the **visible** tiles only
(`visible_paint_rect`), uncapped. Tiles are laid out from the border box
**rounded to a whole pixel of its own (pre-transform, scaled) space**, as Chrome
snaps the box, so a box at `left: 10.5px` draws crisp tiles from pixel 11; only
`background-position` and a transform keep a fraction. **In software a
repeating axis keeps that sub-pixel position** (#1151): the pattern's origin
keeps its fraction and is sampled bilinearly, so the edge pixel blends as Chrome
155 blends it (a red/blue tile at `0.5px` reads `(128,0,128)` there) and a
`background-position` animation moves smoothly. tiny-skia samples a pattern
whose map is a pure translation nearest, fractional or not, so
`TinySkiaPainter::fill_repeating` adds one ulp of scale to keep it bilinear.
That costs about 2.7x per pixel of a fractionally placed repeating fill (a
full 1200x800 window, DPR 1: 3.8 → 10–12 ms per paint). **The GPU keeps the
fraction too** (#1755): Vello's bilinear arm (`fine.wgsl`, `CMD_IMAGE`) applied
`Extend::Repeat` to the sample point and clamped after the half-texel offset, so
the pixel on a boundary between two tiles read one tile's edge texel (#1661: 101–192
of ~250 pixels off a wrapping reference on RADV) and a fractional phase pulsed the
stripe width (4.5–5.5px for a 10px tile, ±9% brightness), which is why
`VelloPainter::fill_repeating` used to place such a tile on whole device pixels. The
fork (joeleaver/vello-fork#11) applies the extend mode to each of the four taps'
texel indices (`extend_texel`: clamp, wrap, mirror; Pad reads what it read), so the
seam blends like any other edge. Pins: `rinch/tests/it/gpu_background_tiles_1661.rs`
(Chrome's pixels for scaled url tiles on both painters; a 0→1px animation in 1/16px
steps at DPR 1 and 1.5 matching the software painter within 2 levels, CI's
`test-gpu`), `vello_painter`'s shader model (`shader_sample`, now wrapping). An axis that does **not**
repeat rounds a fractional `background-position` to a device pixel, as Chrome
does, in device space under a plain translation (`DeviceSnap`; snapping in shape
space seamed under a fractional translate); rinch also rounds a fractional
translate there, where Chrome blends (a known gap). So does the tile-by-tile
path on every axis, to keep its tiles from seaming (`embed`, a tile over 4M px).
The common case — one
tile covering the box — is one fill and no clip, as before. `background-position-x`/`-y` are
`TransitionProperty`s (paint-only: `affects_layout` is `false`), and
`transition: background-position` expands to both. An image's `auto` size is
its intrinsic size now; it used to be stretched over the border box.

**A block `<img>` is its natural width, and keeps its ratio** (#788, #1150).
It is `item_is_replaced` in Taffy, so a block container does not stretch it
(CSS 2.1 §10.3.4: `img { display: block }` is 40 wide for a 40x30 image, and
`margin: 0 auto` centres it), and its measure is `replaced::measure`, the
canvas's (#1173): a lone style `width` or `height`, or a `min-*`/`max-*` clamp,
gives the other dimension through the image's ratio, inline, block and as a
flex item. So the `Image` component (`width: 100%; height: auto`) under a block
parent is now as tall as its ratio says, where it kept the natural height. A
flex container still stretches an `<img>` (Chrome does too); a grid container
does not, as in Chrome: a replaced grid item's `normal` alignment is `start` in
both axes (Taffy's `Style::normal_aligns_as_start`, set for the elements of
`replaced::measures_aspect_ratio`, not for a text control, which still
stretches; #1280, #2700). A failed `<img>`, or one with no `src` and `alt`
text, is an ordinary box to Chrome and stretches; one still loading sits at
the start, 0x0 (`replaced::normal_aligns_as_start`, refreshed by
`sync_img_placeholder` when a load lands). The clamps hold where Taffy sizes the box without
asking for its own size (a flex item's content size, an absolutely positioned
box): the measure applies `min-*`/`max-*` with the ratio in Taffy's
`ContentSize` mode too, so a `max-width: 100%` picture in a column or
absolutely positioned is as tall as its clamped width says (it kept its
natural height), and a replaced flex item is measured with its row's definite
width as its percentage basis (fork item 31), so its automatic minimum size is
its min-content size clamped by its `max-width` and its percentage padding
counts (`tests/it/images_and_svg/replaced_items_flex_grid_abs_2700_tests.rs`, Chrome 157). **The
`width`/`height` attributes of `<img>`, `<video>` and `<iframe>` are
presentational hints** (#684): each maps to the property of its name, read by
HTML's rules for parsing dimension values
(`rinch_core::dom::parse_html_dimension`: `"100"`, `"100px"` and `"100abc"` are
100px, `"50%"` a percentage, `".5"`, `"+1"` and `"50*"` errors — Chrome 153's
answers), as a declaration block on `Node::presentational_hints` that
`synthesize_presentational_hints_for_legacy_attributes` hands Stylo at
`CascadeLevel::PresHints`: below every author rule (a `*` rule, a layered
one, `width: auto`) and above the UA sheet's normal rules; `revert` drops the
hint and `revert-layer` keeps it. A write or removal of
either attribute on one of the three rebuilds the block
(`RinchDocument::sync_presentational_hints`) and restyles that element alone
(`note_attribute_change`); any other attribute on them, and `width`/`height`
on any other element, still cascades nothing. On an `<img>` and a `<video>`
the pair also maps to `aspect-ratio: auto w / h` when both are lengths above
zero (`replaced::attribute_ratio`), written into the same hint block, so an
author `aspect-ratio` replaces it (#1286: `aspect-ratio: auto; width: 200px;
height: auto` on an unloaded hinted image is 200x0, as in Chrome). It is the
ratio of an image with no natural size (not loaded, or failed) —
`<img width=100 height=50 style="width: 200px; height: auto">` is 200x100
before the image arrives — and a loaded image's own ratio replaces it. A
`<canvas>`'s two attributes stay its bitmap size, read as integers (#1173).
**An `<svg>` is a replaced element too** (#1797, `replaced::svg_context`): its
`width`/`height` are presentation attributes, mapped into the same hint block
but read as a CSS `<length-percentage>` with a bare number in pixels
(`replaced::svg_length`: `"14"`, `"14PX"`, `"2em"`, `"1e1"`, `"50%"`; not
`"14 px"`); and it has a `NodeContext::Replaced` measure whose natural size
is the attributes that are absolute lengths (`em` against its own font
size; a negative one is 0) and whose natural ratio is theirs when both are,
else the `viewBox`'s. A missing dimension comes through the ratio, else from
300x150; with neither and a ratio it fills its parent's width
(`replaced::SVG_FILL_WIDTH`). It is hollow (`ignores_inner_display`): its
children are its drawing, detached from Taffy, never CSS content. A
`viewBox` write restyles it. Before, an `<svg width="14" height="14">` with
no CSS size was 0x0. Not Chrome's (pinned in
`tests/it/images_and_svg/svg_size_attributes_1797_tests.rs`): an **inline** `<svg>` with a
ratio and no natural size is 300 wide where Chrome fills its containing
block (a block-level one fills it); an invalid attribute (`"abc"`) counts as
absent, where Chrome lays an `<svg>` with an invalid `width` out at its
containing block's width.
**CSS `aspect-ratio`** (#1286) is `ComputedStyle::aspect_ratio`
(`AspectRatioValue { auto, ratio }`, a degenerate ratio is `auto`): a
non-replaced box hands it to Taffy's `Style::aspect_ratio` (block, flex,
grid, an atomic inline's root compute, absolute boxes); an `<img>`,
`<canvas>`, `<video>` and `<iframe>` do not (`replaced::measures_aspect_ratio`,
cleared in `taffy_style_from_computed`) — their measure context carries the
computed value (`ImageMeasure::aspect`, `ReplacedMeasure::aspect`,
kept by `replaced::sync_replaced_measure` on each cascade, which owes a layout
when it moves) and `replaced::measure` takes `AspectRatioValue::used_ratio`:
a `<ratio>` without `auto` replaces the natural ratio, `auto <ratio>` is used
only when there is none, and a `<ratio>` without `auto` relates the
`box-sizing` box's sizes (read since #1278; before that every box was a
border box), any other the content box's. An internal table box (a
cell, a row, a row group — `TablePart::is_internal`; not the table or a
caption) takes no ratio, as in Chrome 155. `aspect-ratio` does not
transition (Chrome interpolates it) and an `@keyframes` stop of it is
ignored. Taffy's handling of the ratio follows css-sizing-4 since fork item 24
(`dependencies.md` "Taffy Fork"): a `min-*`/`max-*` goes through the ratio
only into an `auto` axis (#1561); the ratio's height is a floor under the
content's height unless the box is a scroll container or declares a
`min-height` (#1562), and a flex item's min-content main size is at least its
definite cross size through the ratio; a shrink-to-fit box whose width came
from its content takes its height from that width (#1570); and a flex item
takes its cross size from its main size after flexing (#1571). Pins: the same
test file. Not Chrome's (pinned there, `known_differences_from_chrome`):
Taffy applies a non-replaced box's `auto <ratio>`
to its `box-sizing` box too, where Chrome uses the content box (visible only
on a `border-box` box with padding or a border; a `content-box` one, the
initial value, matches since #1278); the content floor is applied to a
height only, and in a column flex container not to an item's main size. Also not
Chrome's: an image with no picture (no `src`, or failed) and a non-empty `alt`
keeps its attributes' 100x50 and draws a placeholder box in it (#2309, above)
where Chrome 156 lays out the alt text inline (both attributes ignored), and a failed one with no `alt`
and one attribute is 100x0, or with none 0x0, drawing nothing, where Chrome
draws a 16x16 box holding its broken-image icon (Joe's rule 3); an out-of-flow image with an `auto`
dimension fills its containing block (#1432, older than the hints); a `<video>` with a mapped ratio and both dimensions `auto` is 300
wide where Chrome stretches it to its container. Pins:
`crates/rinch-dom/tests/it/forms_and_tables/presentational_size_hints_tests.rs`.

The other legacy attributes (`bgcolor`, `align`, `valign`, `hspace`,
`vspace`, `border`, `cellspacing`, `cellpadding`, `<font>`'s, `<hr size>`, a
table's and a cell's `width`/`height`, …) map to CSS in
`crates/rinch-dom/src/legacy_hints.rs`. Their values are read as Chrome 156
reads them, by the HTML Standard's parsers:
- `cellspacing`, `hspace` and `vspace` by the rules for parsing dimension
  values (`"10px"` is 10, `"1e1"` is 1; `cellspacing` drops a percentage, the
  spaces keep it);
- a table's and an image's `border` as a non-negative integer, Chrome's
  `u32`: an error (or a number past `u32::MAX`) is 1px on a table (an empty
  `border` too) and none on an image;
- `cellpadding` and `<hr size>` by Chrome's lenient `ToInt`, an `i32` that
  also skips a leading vertical tab: an error, an overflow or a negative
  number is a padding of 0 (an empty `cellpadding` maps nothing); an `<hr
  size>` of 1 or less drops the bottom border, a larger one is the height
  less the two borders;
- `<font size>` by the rules for parsing a legacy font size (`"4px"` is 4,
  `"+1abc"` is 4);
- an `<img>`'s `align` by Blink's keywords (#2475): `bottom` is
  `vertical-align: baseline`, `absbottom` `bottom`, `top` `top`, `texttop`
  `text-top`, `middle`/`center`/`absmiddle`/`abscenter` `middle`, `left`/
  `right` a float; and its `valign`, which no standard maps but Chrome
  does, as the `vertical-align` keyword it names (`bottom`, `top`, …; any
  other value nothing). Blink's `middle` and `center` are
  `-webkit-baseline-middle`, the box's middle on the baseline, which rinch
  lays out as `middle`: 1px off for a 30px picture in a 20px line. Pins:
  `crates/rinch-dom/tests/it/inline_formatting/inline_block_baseline_2475_tests.rs`.

`border-spacing`, from the attribute or CSS, is laid out as Chrome keeps it:
a `short` of **device** pixels converted by Blink's
`RoundForImpreciseConversion` (0.01 added, the fraction cut off, 0 past
32767; `table_layout::whole_device_spacing`, from the document's
`device_scale`). So `10.9px` spaces by 10 at 1x and 10.5 at 2x, `9.99px` by
10 at 1x, and `40000px` not at all. Before, every attribute was a plain
number parse, so a mail's `cellspacing="10px"` got the 2px default
(Postrinch mail 020, 16px short). Pins:
`crates/rinch-dom/tests/it/forms_and_tables/legacy_attribute_values_tests.rs`. Still different:
an inline image's `hspace`, like any atomic inline's horizontal margin, does
not move it in its line (#1405).

**App-installed schemes and retry:** `App::image_scheme("myapp-blob", loader)` (or
`rinch::image::register_image_scheme`, the same registry without a builder) makes
`loader` the answer for every source with that URL scheme, process-wide; everything
else still goes to the document's own loader (`request_image_load` asks
`rinch_core::image::image_scheme_loader(src)` first, on the requesting thread since
#2757, `effective_loader`: the answer is keyed by that loader). A loader
returns **encoded** bytes (`ImageLoadResult::Loaded`) and runs on a thread spawned for
that load, so it may block; a closure `Fn(&str) -> ImageLoadResult + Send + Sync` is
one. **A failed load is cached by source** (`ImageState::Failed`) and never retried on
its own: `rinch::image::reload_image(src)` (any thread; `RinchDocument::reload_image`
for a host holding the document) queues the source for every live document whose
cache holds it, counted by `image_cache::has_pending` so idle hosts wake, and
`drain_pending_images` restarts it. Each `ImageCache` records the sources it comes to
hold under its document's key in `LIVE_DOCUMENTS` (`ImageCache::put`, every entry is
made there; a sweep that drops an entry removes it, `forget_held`), so a document that never named the source is not woken (#1493: it was laid
out and asked for a redraw per reload, for nothing — the `paused_animation_frames_tests`
flake, another test's reload landing between two idle frames). The queue is per
document, each with the set of what it holds, so a call costs one lookup per live
document holding the source however many sources a document has not drained (#1473: it
scanned the whole queue; `tests/it/reload_queue_cost_1473_tests.rs` pins the count,
`image_cache::reload_queue_steps`). A document that never lays out still keeps one
entry per distinct source reloaded, until it drains or drops.
A failed source goes back to loading, a decoded one keeps its pixels until the new
answer lands (and if that fails), and one whose load is in flight has that answer
dropped and is asked for once more (`ImageCache::begin_reload` / `take_retries`), so a
"not yet" already on its way cannot beat the reload. "In flight" covers a **reload**
too: a failed source being reloaded is `Loading`, and a decoded one is listed in
`ImageCache::reloading` (its entry stays `Decoded`, so the picture stays up), so a
second reload during the first starts no load of its own; the first's answer is
dropped and one load follows it. Two parallel loads of one source would land in
either order and the older answer could win. **Every load pushes exactly one answer**:
`request_image_load` catches a panic in the loader or the decode (native, unwinding
builds) and pushes it as a failure (`image loader panicked: …`); a load that pushed nothing would leave its
source in flight for the life of the document, which a reload only waits on. The key
is the source as spelled (`reload_image("x:a")` does not reach `X:a`). `data` cannot
be registered (`register_image_scheme` panics), so no app loader is offered a `data:`
URL, and since #2100 neither is the document's own loader (a background `data:` URL
used to reach it, and an undecodable `<img>` one, #1464; an undecodable one is now
cached as failed). `rinch_core::image::scheme_of(src)` is the parser
(named apart from `App::image_scheme`, which registers).
`crates/rinch-dom/tests/it/image_scheme_reload_tests.rs` and `review_1429_tests.rs` are
the pins, and `crates/rinch/src/app/tests/review_1429_pimble_tests.rs` drives the whole
late-blob flow through a `RinchApp` with software frames.

**Decodes are shared between documents** (#2757). Each document keeps its own
`ImageCache` (state, reload marks, `LIVE_DOCUMENTS` sources), but its `Decoded` entry
is an `Arc<DecodedImage>` taken from a process-wide store, `image_cache::SHARED_IMAGES`:
`by_src: HashMap<String, Vec<Slot>>`, one `Slot` per loader that answered the source,
the loader identified by its `Arc`'s address (`std::ptr::addr_eq`; the slot holds a
clone so the address cannot be reused while it exists). A `data:` URL is not shared:
it is still decoded in place per document (sharing it made a per-image counter in
`svg_images_2111_tests` count another test's rasters of the same URL).
A slot is `Ready(Weak<DecodedImage>)` or `Loading { flight, waiters }`.
`request_image_load` resolves the loader (`effective_loader`) and asks
`request_shared`: a live `Ready` picture is queued at once as the answer; a `Loading`
slot gets the document added to its waiters (**in-flight dedup**); otherwise a load
numbered `flight` starts (`LOADS_STARTED`, `loads_started()`). `finish_load` keeps a
success as `Ready` (a failure is not kept: a later request asks again, as before the
store) and queues the one answer for every waiter through `queue_answer`. The
document side takes a live picture before it marks anything loading:
`request_image_load_for_node` and `request_background_image_loads` call
`ImageCache::take_shared(src, loader)`, which **marks the source loading before it asks
the store** and puts a live picture in place (on a miss the source stays loading and
the caller starts the load). The order matters: the mark notes the source in
`LIVE_DOCUMENTS`, so a `reload_image` from another thread that lands after the lookup
queues a reload for this document, which its next drain applies to the picture just
taken; looked up first, such a reload found no holder and the old picture was kept for
good (review of #2760, pinned by
`a_reload_between_the_lookup_and_the_take_still_reaches_the_document`). Since the documents share the `DecodedImage`, they
share what is keyed on it: the software painter's premultiplied copy, the GPU blob
(#2744's `ImagePixels`, so Vello's blob is the same buffer, the minified level's
too), and the mipmap level (`image_minify`'s cache keys on `DecodedImage::id`; it is
thread-local, and every window paints on the main thread, so one level and one
`MINIFY_BUDGET_BYTES` serve the process). **Freeing:** the store holds only `Weak`s,
so the last document to drop (or to replace the entry on a reload) frees the
pixels; dead slots are dropped at the next request for the source and in
`purge_pending`, which also removes the document from every waiter list.
`RinchDocument::drop` clears its cache before the purge, so a picture only it held is
dead by then and its slot (and the loader the slot holds) goes with it. **The load
holds nothing once its answer can be reached** (#3836): `finish_load` takes the
load's loader by value and, under the store's lock, gives the picture's `Arc` to the
last answer it queues (`hand_out`: the others get clones; with no waiter, or only
dropped documents, it is dropped there) and drops its loader there while the slot
holds the same one (else after the lock, as it may be the last and run app code).
Lock order: the store, then `LIVE_DOCUMENTS`, then `PENDING_IMAGES`; nothing takes
the store's while holding the other two. An answer is reached only behind that lock,
so when every document has let go of a picture it is freed at that moment, not when a
load thread gets round to returning: before, `finish_load` cloned the answer into the
queue and the thread kept its own until it returned, so a document that drained the
answer, let go of it and swept could still find it alive (the `Weak` checks in
`image_cache_unused_budget_tests`, `image_cache_release_now_tests`,
`image_decode_size_3234_tests` and `shared_images_2757_tests` failed whenever that
thread was preempted there; a 200 ms sleep at the end of `finish_load` failed 11 of
them every run, and none after). Pin: `image_cache::tests::a_finished_load_holds_nothing_once_its_answer_is_queued`.

**Letting go of unused pictures** (`image_cache/retention.rs`). Nodes do not hold
their pictures (paint looks them up by source), so before this an entry stayed for
the document's life: `examples/mem-probe`'s `gallery` scene (each step replaces the
page with 12 new 640x480 PNG `<img>`s) grew the heap 14.7 MB a page, 25 MB to 391 MB
over 25 pages, on both renderers. Now `NodeTree::release_unused_images`, called by
`resolve_layout_inner` right after `request_background_image_loads`, sweeps: it marks
every source a **live slab node** uses (`sources_used_by`: the `src` attribute and
`ComputedStyle::paint_image_urls`, the background layers' and `mask-image`'s
`url()`s; attached or not, so a node taken out with `remove` and kept, or a
`display: none` one, keeps its picture), and `ImageCache::sweep` drops every entry
not marked now **nor at the sweep before**, `Decoded` and `Failed` alike, `data:`
URLs too. The first sweep to find an entry unused sets its `Entry::idle` and keeps
it (a grace period of one sweep: a view an `if` toggles away and back does not
reload). Never dropped: a **pinned** entry (put by the app through the public
`insert_decoded`/`insert_shared`: no loader may answer its source, so dropped it
would come back as a broken image; the document's own in-place decodes, a `data:`
URL and a resolved `register_rgba` picture, go through the crate-private
`insert_reloadable` and are not pinned), a `Loading` entry, a source in
`reloading`, `retrying_failed`, `retries` or `newly_failed` (an answer is owed to
it or its placeholder and `error` event are still to come; dropped, its answer would
land as a fresh entry and a failure would skip `onerror`). It runs only when
`Retention::due`: the cache has grown since the last sweep by more than
`T = max(SWEEP_FLOOR_ENTRIES (64), 2 x the entries that sweep needed)` (used, in
flight or pinned, not idle) or by more than `max(SWEEP_FLOOR_BYTES (32 MiB), 2 x
their bytes)`. Only a new entry moves either, so a frame that loads nothing pays
one comparison, and each walk is paid for by at least the floor in new entries or
bytes. A sweep keeps the `N` it needs plus the idle entries (at most `T + N`), so
the cache holds at most `2T + 3N`. Growth is measured from what was needed, not
from what was kept: measured from the kept count, idle entries included, each sweep
could keep more than the last, without bound.
`ImageCache` keeps `decoded_bytes` up to date in `put`/`clear` (`Retention::note_*`).
After the drop (the document's `Arc`s are gone), `forget_held` removes the sources
from the document's `LIVE_DOCUMENTS` set and `bury_released` drops the store's dead
slots for them, so neither grows per page. A source used again loads again: an
`<img src>` write asks (a `data:` URL is decoded again from its key), and the
cascade notes a `url()` it does not find in the cache (`note_background_image`).
**Letting go, within a budget.** Growth alone left what a view had shown decoded
until the cache grew by the floor again: an app moving from note to note under 32 MiB
of new pictures a note, or one that shows a page of photos and then sits idle, kept the
last pages' pictures. So nodes letting go of a source also count: a node freed from the
slab (`free_subtree`), an element's `src` rewritten or removed (`set_attribute` /
`remove_attribute`, `NodeTree::note_src_replaced`), and a cascade that gives a node a
style no longer naming a `url()` its old one painted (`note_style_images_replaced`,
`taffy_sync`). Each calls `ImageCache::note_released`, which stamps the entry's
`released_at` from a per-cache clock and, the first time the source is let go of since
the last sweep, adds the bytes the cache holds for it to `released_bytes` (a pinned
entry counts nothing). `Retention::due` is also true once `released_bytes` reaches the
release floor (`RELEASE_FLOOR_BYTES`, 4 MiB, at first) **and** `idle_bytes +
released_bytes > UNUSED_BUDGET_BYTES` (16 MiB), where `idle_bytes` is what the last
sweep kept unused. The sweep marks and drops as above, then, if the idle entries it
keeps hold more than the budget, drops them in `(released_at, src)` order (the least
recently let go of first, the same order on every run) until the rest fit. So the
decoded bytes no node uses stay within the budget plus the floor, whatever the cache's
growth, and each such sweep is paid for by at least the floor in released bytes: small
pictures scrolled in and out (a list of avatars) sweep once per 4 MiB of them, not each
frame. A view small enough to fit the budget keeps the one-sweep grace period; a picture
over the budget on its own is dropped at the first sweep after it is let go of.

A let-go is an estimate, since the node letting go may not be the source's last user:
rows of a list sharing a picture, scrolled out and in, let go of it every frame while it
stays shown. Counting a source once per interval keeps one shared picture from adding
up, and the sweep judges what the let-gos bought (`Retention::judge_released`): when
under half of the bytes let go of turn out unused, the floor doubles, up to
`RELEASE_FLOOR_MAX_BYTES` (64 MiB); a sweep where they mostly were unused puts it back
to 4 MiB. Shared pictures let go of and shown again, frame after frame, cost a few
sweeps and then none. Releases through a path that does not note them (a pseudo-element's
or anonymous box's style) are still found unused by the next sweep, by either trigger.
`ImageCache::idle_bytes()` reads what is kept unused. Pins:
`rinch-dom/tests/it/images_and_svg/image_cache_unused_budget_tests.rs` (note to note,
the order of letting go, a `src` rewritten and removed, a background `url()` changed,
no sweep for small pictures, a picture still shown kept whenever it was let go of, rows
sharing pictures that stop sweeping).

Mark and sweep was chosen over per-source reference
counts, which every `src` write, style swap, discard and re-insert would have to keep
exact; the sweep reads what paint reads. Counted by `image_cache_sweeps` and
`image_cache_evictions` (0 on every baseline frame). Pins:
`rinch-dom/tests/it/images_and_svg/image_cache_retention_tests.rs`. Slots are
always dropped after the store's lock is released (`bury_dead`): a slot holds a
loader, app code. On wasm32 the purge also drops a queued load nobody waits for any
more, with its slot. **Reload:**
`image_cache::reload_image` calls `forget_shared(src)` first: the source's slots go,
and a `Loading` slot's waiters move to `superseded[flight]`, so that load still
answers them (each cache discards an answer predating its reload, as before) but
nobody joins it and its answer is not kept. The documents' own reloads
(`drain_pending_images` → `reload_image_here`) then share one fresh load.
`RinchDocument::reload_image` (a host's per-document call) forgets the shared
picture too and reloads that document alone; the others keep what they hold.
`register_rgba` updates go through `reload_image`, so they reach every document and
share one answer. **Loader identity:** the built-in loaders are one instance each
(`image_cache::default_file_loader()`, the `image-network` `NETWORK_LOADER` static in
`App`), so documents share file and network pictures; scheme loaders are
process-wide by construction (they get only `src`, so cannot answer per document); a
loader an app sets on one document shares with no other. **Wasm32:** `QUEUED_LOADS`
holds `(flight, src, loader)` and `has_pending` asks the store whether the document
waits for any flight. Not shared: the filter/backdrop raster cache (#2728, per node,
so per document by design) and the background tile cache (`background_tiles`, per
document). Measured (`tests/shared_images_memory_2757_tests.rs`, a counting global
allocator, two documents with a 3840x2160 PNG as a 1280x720 cover background,
software paint): 79.10 MiB of live heap for the picture before, 39.55 MiB after (one
31.64 MiB decode + one 7.91 MiB level). Pins: `tests/it/shared_images_2757_tests.rs`
(one decode and one `Arc` for two documents, in-flight dedup, one mip level, freed
with the last document, a reload and a `register_rgba` update reaching both with one
load, per-document loaders not shared, a per-document reload),
and `review_1429_tests.rs`'s `holds_a_reload_reaches_two_documents_and_they_share_one_load`.

**When the app asks** (`rinch::image::release_unused_images`, from
`rinch_core::image`, which calls each backend's releaser, installed with
`add_image_releaser` beside the reloader). On the desktop
(`image_cache/release_now.rs`) it puts every `LIVE_DOCUMENTS` key in
`RELEASE_REQUESTED` and wakes the UI thread; `has_pending` answers `true` for a
document with a request, so the frame gate comes round, and
`NodeTree::release_unused_images` takes the request at the next layout (after the
cascade, as for any sweep) and sweeps with `everything_unused`: no grace period, no
budget, every entry no slab node uses dropped, the never-dropped ones (pinned, in
flight, reloading, retried, newly failed) kept. `RinchDocument::release_unused_images`
asks for one document. `purge_pending` drops a dropped document's request. In the
browser (`rinch-web/src/images.rs`, `release_unused`) the browser holds the decoded
pixels and evicts them itself; what rinch holds is the answer per source, so the
answers for sources no recorded `<img>` names are forgotten and the object URLs rinch
made from a loader's bytes revoked (a resolver's own URL is only forgotten), from a
microtask: an app calls it in the handler that replaces the view, whose batch rebuilds the
DOM only when it returns. A copy of a rinch `<img>` (a drag image, HTML put on the
clipboard) keeps the object URL, which goes dead once revoked. Pins:
`rinch-dom/tests/it/images_and_svg/image_cache_release_now_tests.rs`,
`rinch-web/tests/it/document/image_sources.rs`
(`releasing_unused_images_revokes_the_object_urls_no_element_shows`). The integration
tests use the one-document call: the process-wide one would sweep every other test's
document in the program, and the exact baselines pin `image_cache_sweeps` at 0.

**Pictures are kept at the size they are drawn at** (#3234, `image_cache/draw_size.rs`,
`dom_impl/image_sizes.rs`). A `DecodedImage` carries its file's size (`file_size`, what
`natural()` and a background's `auto` size read, so no box ever moves), the mipmap
`level` of the file its pixels are (0: the file's own), and `reducible` (pixels rinch
decoded from a file it can be given again: `DecodedImage::from_file` in `decode_raster`;
never an app's `register_rgba`/`Decoded`/`insert_decoded` pixels, nor SVG). Paint places
a raster picture by its file's size and draws the pixels held scaled to it
(`paint_image_pixels`' natural size); `paint_image` answers the file-to-device transform
it drew under, and every draw site (`<img>`, a background tile drawn one by one, a
pattern's `image_tile_texels`) passes it to `ImageCache::note_draw` with the draw's
sampling: the `mip_level` of the file that draw needs (`pixelated`/`crisp-edges`: 0, as
they sample the file's own pixels). A draw at the level held notes nothing; several draws
note the smallest level. `has_deferred_minify` answers `true` while anything is noted, so
an idle host still runs the layout, whose `drain_pending_images` first runs
`fit_pictures_to_draws`: for each noted source, **drawn smaller** than held, the entry
takes `image_minify::cached_copy` of that level (the minified copy paint drew from, made
by `minified` as `DecodedImage::reduced_from` the picture, so it *is* that level of the
file: nothing is made or copied, the draw is byte for byte the same, and the file's
pixels are freed with their last holder; no copy cached yet, as when the frame's budget
refused it, and the next draw notes it again); **drawn larger**, the file is decoded
again (`begin_regrow`: the source goes in `reloading` too, so the level held stays on
screen and a failure keeps it; a `data:` URL in place, else `request_image_load_at`
through the loader with the level needed, whose answer `drain_pending` lists in
`regrown`, not `newly_decoded`: its users repaint, nothing re-lays out). Either way the
`<img>` and `background-image`/`mask-image` users repaint (`repaint_picture_users`). Each
entry keeps a **floor**, the smallest level a regrow was for, and is never reduced past
it again, so a picture drawn at two sizes by turns is decoded again once, not at each
turn. **The shared store** (#2757) keeps the levels documents took (`Slot::levels`,
`note_reduced`; not for `data:` URLs, which have no slot): `request_shared` answers a
request at `max_level` with the primary if alive, else the lowest live level no smaller
than needed, else starts a load (a `Ready` slot holding only smaller levels becomes
`Loading` again, the levels kept). Documents drawing one picture at one size take one
copy, as `image_minify` keys copies by the picture's identity and size. **Full size
for whoever needs the original pixels:** an app has the file (its loader answered it,
or the `data:` URL is the file); an app's own pixels are never reduced. Counters:
`image_reductions`, `image_regrows`. Measured with `examples/mem-probe --scene photos`
(20 avatars and 6 photos up to 4032x3024 in a 776px column; see `memory.md`): the heap
at the end 171.6 → 29.3 MiB (Vello), 173.0 → 30.7 MiB (software). Pins:
`rinch-dom/tests/it/images_and_svg/image_decode_size_3234_tests.rs` (the level held and
the same pixels, the file freed, a regrow and its pixels, the floor, HiDPI, `pixelated`,
an app's pixels, a background tile, a loaded picture regrown through its loader and its
level shared between documents with no load).

**The same two calls on the web** (`crates/rinch-web/src/images.rs`). The browser loads
`<img>` itself, so `WebDocument::set_attribute` routes an `<img>`'s `src` through
`images::set_img_src`: a source whose scheme the app answers for is kept in
`data-rinch-src` (`LOGICAL_SRC_ATTR`; `get_attribute("src")` answers it) and the
browser's `src` gets what it resolved to, or is **removed** while the answer is "not
yet". **The app is never asked inside a DOM write** (`set_attribute` runs under the
`NodeHandle`'s `RefCell` borrow, and a resolver that wrote a signal panicked
`RefCell already borrowed`): an element given a source with no remembered answer shows
nothing until a microtask (`images::resolve_pending`, once per source) asks, and
`mount_tree` runs it before `mount_into` returns. Two ways to answer:
`rinch::image::register_image_scheme` unchanged (the loader is called on the one thread; its bytes become an object URL rinch owns and
revokes when a reload replaces it), or `rinch_web::register_image_url_scheme(scheme,
Fn(&str) -> Option<String>)` (browser only, may capture `Rc`s, answers a URL the app
owns; wins over a loader for the same scheme). Answers are remembered by source,
"not yet" included (`images::NOT_YET`): only a reload asks again, as desktop caches a
miss. Without it a resolver whose signal write re-created its `<img>` was asked again
from a fresh microtask for ever and the page froze (round-2 review, W7). A panicking
loader or resolver aborts the wasm app (no unwinding); only native unwinding builds
catch it.
`rinch::image::reload_image` is `rinch_core::image::reload_image`, which calls each
backend's reloader (`add_image_reloader`: rinch-dom's on its first document, rinch-web's
on its first `WebDocument`); on the web it asks the app again and re-points every
`<img>` **rinch was given** the source for, attached or not (`images::ELEMENTS`, filled by
`set_img_src`, pruned when the `src` changes or goes and by `forget_recursive` /
`WebDocument`'s drop, so a captured element in a hidden branch comes back with the new
picture and a page `<img>` outside every root is never touched; one rendered before the
scheme was registered is recorded too), leaving a picture on screen alone when the
answer is still "not yet". A reload of a source no element was given asks nothing and
forgets the answer (a rinch-made object URL is revoked); a "not yet" reload forgets an
app-owned URL and remembers "not yet", which is how an app that revoked one stops
rinch handing it out. `<img>`
markup set with `set_inner_html` goes through `set_img_src` too. The
editor's model is never read back from the DOM, so an `image` node's `src` stays the
app's URL. `background-image` is not resolved on the web.
`crates/rinch-web/tests/it/document/image_sources.rs`, `review_1435.rs` and `review_1435_reentry.rs`
(Chrome 153) are the pins.

**Network loading:** Enable `features = ["image-network"]` for HTTP(S) URL support. It goes through `rinch_http::fetch_blocking`, **not** a private `ureq` call, so image loads share the app's one HTTP agent — its cookie jar, proxy and TLS config (`image-network = ["dep:rinch-http"]`). `rinch-http` has no size limit of its own (#3885), so the loader sets one: `MAX_IMAGE_MB`, 100 MB after HTTP decompression, past which the image fails with an error that says so.

**Circular avatars:** a clipping ancestor with `border-radius` clips to a
`RoundedRect` rather than a plain rect, which is what crops an `<img>` to a
circle. The shape comes from `paint::clip_shape` — see **Overflow clipping**
under Rendering Backends for the predicate and its deviations.

### DevTools Panel

Press F12 to toggle the DevTools panel which shows:
- **Performance**: FPS, frame time, and render time
- **Elements**: DOM tree inspection
- **Styles**: Computed styles for selected elements

**Inspect mode has no key** (#3062). The toolbar's Inspect button turns it on
and off (`DevToolsStore::toggle_inspect_mode`, which drops the hovered node on
the way off, so its highlight goes); while it is on, the main window's pointer
moves set `hovered_node_id` (the outline) and a left click selects the node
under it, opens the Elements tab and ends it (`rinch_runtime/window_events.rs`, the
`PointerButton` arm). It used to be Alt+I as well, answered in the key fallback
with `AppAction::ToggleInspectMode`; that beat text input in a focused field in
a debug build (on macOS Option+I is the circumflex dead key), and rinch claims
no app-level shortcuts of its own, so the key and the action are gone. The
debug/MCP server has no inspect mode of its own: `query_selector`, `get_node` and
`dom_tree` answer what the outline shows. F12 is the one app-level shortcut rinch keeps, and
only in a debug build by default.

**The key can be turned off** (#2689). F12 is answered in
`RinchApp::handle_unclaimed_key_fallback`, after menu shortcuts, element key
handlers, a registered node's `on_key` and the app-wide listeners, and only
under the `windowing` feature. It is gated on
`RinchApp::devtools_enabled()` (`app/devtools_keys.rs`): the app's own
setting (`RinchApp::set_devtools`, defaulting to the thread's
`set_devtools_default`, which `App::devtools` sets in `App::run` before any
window's app exists, so the DevTools window's and every `Window`'s app take it
too), overridden by `RINCH_DEVTOOLS=on|off`. The variable is read once per
thread and cached (`ENV_OVERRIDE`, which tests set with
`set_env_override_for_test` instead of touching the shared process
environment), and resolved at each key, so a runtime `set_devtools(false)` by
an embed host still loses to it. Off, the `if` is skipped and the key
continues down the fallback (`match key`). The only way the DevTools window opens is
`AppAction::ToggleDevTools` from that fallback (there is no programmatic open),
so the gate covers it; a DevTools window already open when the keys are turned
off stays open until its close button. `RinchContext::set_devtools` forwards
to the app's. **The default is on in a debug build and off in a release build**
(`DEVTOOLS_DEFAULT = cfg!(debug_assertions)`; the owner's decision on #2689,
2026-11-15): `App`'s field and the thread default both start from it, so an
embedded `RinchContext` in a release build has the key off too unless its
host calls `set_devtools(true)`.

**The DevTools window is one of the runtime's windows** (#2416 stage 3a). It is
a `ShellWindow` (`RinchRuntime::devtools`), and its events take the main
window's path, `RinchRuntime::window_event_for(WindowRole, …)`, with the
role picking the window: pointer moves coalesced and flushed, presses,
wheels, keys (the menu chords too), text and IME, focus and blur, cursor
changes, file drops, `AboutToWait` (transitions, glides, layout), caret
blink and `title` tooltip deadlines, and IME syncing. What only the main
window does is gated on `WindowRole::Main`: the pointer lock and raw
motion, the published geometry, DevTools' own inspect mode (a click or a
move over the *main* window), the layer surface's close, hide and show, and
AccessKit. Its paint stays its own (`paint_devtools`: a full scene or
pixels, no layers, render surfaces or frame timing). An `AppAction::Exit`
from a window's app is that window's close: the main window's ends the
loop, DevTools' closes DevTools. A close (that one, F12, its close button)
is deferred to the end of the handler that asked for it
(`settle_devtools_close`), so no handler finds its window gone. Before,
DevTools had its own event path, which handled pointer moves, presses,
releases, wheels, resizes and scale changes, closed on F12 and its close
button, and dropped everything else: no keys, no text input, no IME, no
focus, no `AboutToWait` (a `devtools_turn` stood in for its glides), and
of the app's actions only `RequestRedraw`.

**What is per window, and what is not yet** (#2416 stage 3b). The code of a
window's document reaches that window, and its facts describe it; code
outside any document (`main`, a worker thread, a menu or tray callback)
reaches the main window:
- **Window controls.** Every native event carries the document whose code
  sent it (`NativeEventQueue`, `current_dispatching_doc`), and
  `RinchRuntime::role_for_doc` gives it to that document's window. DevTools
  takes minimize, maximize, close, click-through, position and size, title,
  move and resize; layer surfaces and outputs stay the main window's.
- **Window facts** (`rinch::window`): above, "Window facts on every target".
- **Published geometry and surface kind** (`window_geometry::PUBLISHED`,
  `layer_shell::SURFACE_KIND`), by `WindowOf` (`None` the main window,
  `Some(doc)` another), each `ShellWindow` publishing under its
  `facts_key`. The `current_window_*` getters read the current code's
  window (`window_geometry::current_window`). In `rinch`'s own unit tests
  `PUBLISHED` is a thread-local, one store per test thread (#2767): every
  runtime a test builds publishes its main window as `None`, and a test
  that drags a layer surface or hides a window wrote that entry under
  another test's reads. `published_test_guard` only clears the thread's
  store now. Integration tests build the crate without `cfg(test)` and get
  the process-wide store.
- **Title.** `set_window_title` stores the title with the document that set
  it, and `ApplyWindowTitle` takes it into that document's window
  (`RinchRuntime::title_owner`).
- **The focused render surface** (`render_surface::FOCUSED_SURFACE`), per
  document; one focused from outside any document (the web, an embed host)
  is seen by a document with none of its own.
- **The pointer-lock host** (`pointer_lock::HOST`), per window
  (`set_pointer_lock_host_for`); a lock goes through the host of the window
  whose code asked, moves when another window asks, and the window holding
  it is the one whose pointer moves are held and whose raw motion arrives
  (`motion_role`).

**Render surfaces, per window** (#2416 stage 3c). The registries stay one
per thread (a surface's id is unique in the process), and each window's
paint takes from them only its own surfaces:
- **Which are a window's.** `RinchApp::window_surface_ids`: the
  `RenderSurface` components laid out in its document, and the named
  viewports (video, `GameViewport`, `create_render_surface_with_name`) whose
  `data-viewport` node is in its document. `ShellWindow::paint` and
  `paint_gpu` hand those ids to every step: the per-frame render callbacks
  (`invoke_window_render_callbacks`), the GPU readback, and each collector
  (inline pixels, GPU frames, shared frames, texture sources, viewport
  frames), which take an `ids` slice and leave every other surface's frame
  fresh for its own window's paint.
- **A surface that leaves a window** has its inline size forgotten by that
  window alone (`RinchApp::laid_out_surfaces`, the last paint's set): one
  window's paint no longer zeroes the sizes of another window's surfaces.
- **A surface's wake** (a submitted frame, `request_frame`, a continuous
  surface's next frame) redraws the window whose last paint showed it
  (`note_window_surfaces`, one redraw callback per window). A hidden window
  has no callback and is woken by nothing; a surface no window has shown
  yet, or whose window closed (`forget_window_surfaces`), wakes the main
  window.

**A viewport name names one surface in the process.** Names are not per
window: a window's named viewports are the surfaces whose name has a
`data-viewport` node in its document, and the layout size and position are
kept by name, so two surfaces of one name in two windows would each be
laid out, driven and collected by both windows. Nothing checks this (as
nothing checks two of one name in one window): a window's video player or
`GameViewport` takes a name no other surface in the process has.

### Debug & MCP Server (optional)

Enable with `features = ["debug"]` to expose your app's DOM, screenshots, and input injection to external tools via TCP IPC. The server starts only when asked for, and only the user running the app can drive it (#2481, below).

**Architecture:**

```
Claude (stdio) → rinch-mcp-server → TCP:port → rinch-debug (in app) → rinch runtime
```

Two crates work together:

| Crate | Type | Purpose |
|-------|------|---------|
| `rinch-debug` | Library | TCP IPC server embedded in the app, on a random localhost port, started when asked for |
| `rinch-mcp-server` | Binary | Standalone MCP server that Claude talks to, discovers and connects to running apps |

**Enabling in your app:**

```toml
# Cargo.toml
[dependencies]
rinch = { workspace = true, features = ["debug"] }
```

**Off until turned on** (#2481). With the feature compiled in, the shell starts the server only when `RINCH_DEBUG` is set and not `0`, or when the app called `App::debug_interface(true)`; `RINCH_DEBUG=0` keeps it off even then (`entry.rs` `debug_interface_wanted`, pinned by `debug_interface_2481_tests`). It used to start unless `RINCH_DEBUG=0`, so every app built with the feature was reachable from the moment it started. `launch_app` sets `RINCH_DEBUG=1`; an app started by hand needs it (or the builder call). An embedder still starts it explicitly with `RinchContext::attach_debug`. Force a specific port with `RINCH_DEBUG_PORT=9100`. The server logs at `warn` when it comes on, naming its port and discovery file.

**Same user only** (#2481). Any local user, and any sandbox sharing the host's network, can connect to a loopback port, so the port is not the gate; a per-session token is:

- `DebugServer::start` makes 32 random bytes (`getrandom`), hex, and writes them as `token` into `~/.rinch/debug/{pid}.json`. The directory is created 0700 and tightened to 0700 if an older rinch left it 0755; a directory that is a symbolic link or belongs to another uid is an error, and the server does not start (`discovery::create_private_dir`). The file is created 0600 (`OpenOptions::mode`, so it is never open to others) as `{pid}.json.tmp` and renamed into place, so a client never reads half of it (the MCP server deletes a file it cannot parse).
- The handshake carries `token`. A missing or wrong one (compared in constant time) is answered with `{"error": …}` naming the cause (an MCP server from before #2481 sends none) and the connection is closed before any command; the refusal is logged at `warn` with the peer address. Pinned by `rinch-debug/tests/same_user_only_2481.rs` (modes, no token, a wrong token, a command sent on the refused connection runs nothing, the right one) and, through the MCP server's own discovery copy and client, `rinch-mcp-server` `client::token_handshake_2481_tests` (a child process with a `HOME` of its own).
- **Discovery directory** (#2516): `discovery_dir()` is `<home>/.rinch/debug` with `home` from an **absolute** `HOME` or `USERPROFILE`, and `None` otherwise (the server then does not start; clients find nothing); it never falls back to the current directory. `create_private_dir(root, dir)` checks the home directory (ours, not world-writable) and every component below it (a real directory, ours, tightened to 0700). The MCP server's own copy of `discovery_dir` follows the same rule. Pinned by `rinch-debug/tests/no_home_2516.rs` and `discovery::tests`.
- **Before the token** (#2515): the listener thread only accepts; each connection gets a thread. The handshake frame is read under a 4 KiB cap (`MAX_HANDSHAKE_FRAME`, checked on the declared length before any allocation) and a 2 s deadline for the whole frame (`Deadlined`), at most 16 peers mid-handshake at once. Only after the token matches does the client wait for the single serving slot and the cap rise to 64 MiB. A silent peer, a 64 MiB declaration and a wrong token therefore each cost one short-lived thread and neither delay a good client nor allocate; pinned by `rinch-debug/tests/preauth_2515.rs` (counting global allocator).
- Clients: `rinch-mcp-server` reads `token` from the file (absent for an app from before #2481: it connects without, and `list_apps` shows such an app's `access` as "any local user"); `rinch-visual-test`'s `RinchCapture::connect` and `html_compare` (whose probe turns the interface on with `debug_interface(true)` and is started with `RINCH_DEBUG=1`; `wait_for_port` reads the token for `connect_with_token`); `scripts/renderer-compare.py`; the ignored `debug_event_latency` test. **The installed MCP binary must be re-installed** (`cargo install --path crates/rinch-mcp-server`) to reach an app built on this rinch.
- Not done: the Unix-socket transport and peer-credential check the issue proposed (a 0600 socket would also take the interface off the network stack), a run-time `enable`/`disable` API, and Windows ACLs on the file (by default only its user, SYSTEM and administrators can read a profile directory).

**MCP configuration** (`.mcp.json`):

For fastest startup, point to the pre-built binary:

```json
{
  "mcpServers": {
    "rinch": {
      "command": "/path/to/rinch/target/debug/rinch-mcp-server",
      "args": [],
      "cwd": "/path/to/rinch"
    }
  }
}
```

Build first with `cargo build -p rinch-mcp-server`. Using `cargo run` instead works but is slower to start.

**MCP tools available:**

| Tool | Description |
|------|-------------|
| `list_apps` | List all running rinch apps with debug enabled |
| `connect` | Connect to a specific app by name or PID |
| `screenshot` | Capture a PNG screenshot (returns as inline MCP image, directly viewable). On the GPU renderer it reads the texture the window is presented from (`desktop::presented_texture`): the composited one while compositor layers are up, else the UI texture. It used to read the composited texture whenever one had ever been made, so after a `GameViewport` or named surface unmounted every screenshot showed its last frame while the window itself was right (#1799) |
| `dom_tree` | Get the DOM tree as JSON with layout bounds (depth 3 by default — `max_depth` goes deeper, `root_id` scopes to a subtree, `verbose: true` adds each node's computed styles) |
| `query_selector` | Query `<body>` and the nodes under it by any CSS selector (`rinch_dom::testing::query_selector`, Stylo-matched since #1796); a string that is not valid CSS (`[data-rid=5]`) is read as one tag, `.class`, `[attr]` or `[attr=value]` |
| `get_node` | Get detailed info for a specific node by ID (includes computed styles, display mode) |
| `get_computed_styles` | Get computed CSS styles for a specific DOM node |
| `get_text_content` | Get text content within a node subtree |
| `click` | Simulate a mouse click at (x, y) coordinates. Optional `modifiers` (the `key_press` names, e.g. `["ctrl"]`, `["shift"]`, `["meta"]`) are held for the click: a `ModifiersChanged` before the press, another after the release restoring what was held — the only way to drive Ctrl/Cmd+click (following an editor link), Shift+click or Alt+click. Absent: whatever the app already holds |
| `type_text` | Simulate keyboard text input |
| `wait_frame` | Wait for the next render frame |
| `close_app` | Close the connected app gracefully |
| `right_click` | Simulate a right-click at (x, y) |
| `mouse_down` / `mouse_move` / `mouse_up` | The pointer primitives. **This trio is the only way to drive a drag** — `click` cannot, so any test of the DnD suite or a scrollbar thumb needs these. `mouse_down`'s `modifiers` stay held (through moves: a Shift- or Alt-drag) until the next `mouse_up`, which restores the state from before that press after its release; `mouse_up` takes its own `modifiers` for the release |
| `scroll` | Scroll a container at (x, y). `unit` is `"pixel"` (default, and what a request without the field means): a pixel `MouseWheel`, which lands at once. `"line"` (#2303): a `MouseWheelLines` notch (delta 1 = one notch, positive = down), the event a real mouse wheel makes, so it glides over ~200 ms (#2290) and a client waits (`wait_frame`, a short pause) before a screenshot or an offset read. The app builds the event itself rather than through `wheel_platform_event`, since `debug` does not imply `windowing`. The unit enum is mirrored in `rinch-mcp-server`'s client; the MCP binary needs `cargo install --path crates/rinch-mcp-server` after a change |
| `drop_files` | Drop files on the window at (x, y), logical px (#1806): what the shell makes of an OS drop, through `handle_event` — one `FileHoverEnter` per path at the point (what the shell sends once a drag's URI list is read, #1962; the moment of path-less hover before it is not reproduced), then one `FileDropped`. So `data-onfiledragenter`/`-leave`, an editor's drop caret and picture claim, and `data-onfiledrop` (paths) / `data-ondropfiles` (`LocalFile`s) under the point run as for a real drop, with the point in `get_click_context()`. Paths go over verbatim, unchecked: a missing one reaches `data-onfiledrop` and is left out of `data-ondropfiles`, as a file deleted between a drop and its read is. An empty list is an error. Desktop only: rinch-web has no debug server (turning paths into `File`s there is not done) |
| `key_press` | Press and release a single key (with modifiers) — one physical keystroke, as distinct from `type_text`'s literal text. Issue #485: now sends a matching `KeyUp` after the `KeyDown`, so a release-aware app (a document-level interceptor, a registered node's `on_key`) sees both halves, not just the press |
| `key_down` / `key_up` | The keyboard primitives, mirroring `mouse_down`/`mouse_up` (issue #485) — **the only way to hold a key** across other commands ("is W still held", a chord that ends on release, a drag armed by a key), which `key_press`'s single press+release cannot drive. `key_up`'s `key` (and modifiers) should match the `key_down` it releases so the press and release pair up by the same string a real keystroke's would |
| `get_caret_position` | A caret point (`x`, `y`) for a `byte_offset`, in logical px in the same frame as `absolute` (#421). For an `<input>`/`<textarea>` it is the top of the caret paint draws (`form_control::painted_caret_rect`: password bullets, centring, a single-line field's horizontal scroll, #1721, a textarea's vertical one, #827); for other text it is the top of the caret the editor overlays draw (`RinchDocument::text_caret_window_rect`, in the content box). Both tools ask those painter-matched helpers and keep no geometry of their own (#1136) |
| `get_glyph_bounds` | The box of the **one** glyph cluster at a given `byte_offset` in a text node — not every glyph; logical px in the same frame as `absolute` (#421), over the layout the text is painted with (`RinchApp::input_glyph_rect` for a field, `RinchDocument::text_glyph_window_rect` otherwise; #1136) |
| `disconnect` | Disconnect from the app without closing it |
| `launch_app` | Launch a rinch app via `cargo run -p <package>`, wait for debug registration, auto-connect |
| `perf_stats` | The app's per-frame performance counters (cascades, Parley shapes, IFC setup passes, Taffy computes, full repaints by reason, repainted px, hit tests, effect runs, phase times) as `last_frame` / `current_frame` / `total` JSON, the same for every open window under `windows` (#2657), and the work of no window under `pass` (#2798); `reset: true` zeroes them after reading. Use it, not DevTools, to measure an interaction |

**Performance counters** (`rinch_dom::perf`, re-exported as `rinch::perf`). Every
`NodeTree` carries `perf: PerfCounters`: always-compiled `u64` counters bumped by
style, layout, text, paint and hit testing, rolled over per frame by
`RinchApp::end_perf_frame` (desktop: after each redraw of **every** window —
the main one in `RinchRuntime::paint`, another in `ShellWindow::paint_window`,
#2657 — and after each preparation; Android: after each present attempt;
embed: at each `update`). **Per window** (#2657): `PerfCounters::set_label`
names a document (`window <id>`, given by `crate::window_perf::register` to
every window but the main one, whose lines keep the bare `[PERF] frame N:`),
and `count_frame` prints `[PERF] <label> frame|prepared N:`. `window_perf`
keeps a thread-local list of each window's document (`Weak`), its id, title,
app id and output, filled when the window is mounted (`register_perf`: the
main window's in `create_window`, another's in `open_pending_window`) and
emptied at its close (`window_perf::closed`, which prints `[PERF] window <id>
closed`); `rinch::perf::windows()` and `perf_stats`' `windows` read it. A
windowless root (handle 0) is not listed. DevTools is not listed and ends no
frames. The idle trim's lines (#2852) are printed by `window_perf::trimmed`
and `window_perf::untrimmed`. Each takes the `RinchApp` and builds its line
(with `RinchApp::perf_label`) only under `RINCH_PERF`.
`RinchRuntime::proxy_wake_up` prints `trimmed` when
`SoftbufferRenderer::service_idle_trim` returns true. `paint_software_at`,
after the present and before `end_perf_frame` prints the frame, prints
`trimmed` when `take_trimmed` says this redraw trimmed: a redraw that presents
nothing serves the trim inside `IdleTrimmed::present_frame`. It then prints
`untrimmed` when `take_untrimmed` says this present made the surface again
after a trim. Both flags are one-shot flags on `Presenter`
(`trim_unreported`, `untrimmed`), so a trim is reported once wherever it ran. `TestApp` keeps the same `IdleTrimmed` presentation for its shown
window (a stand-in surface that keeps its contents, on the virtual clock),
so `testing/idle_trim_perf_2852_tests.rs` pins the lines through
`window_perf::capture`, a test-only thread-local copy of what is printed.
Whether a window will trim (#2917) is printed by `window_perf::idle_trim`
where `paint_software_at` makes the window's `SoftbufferRenderer` (its first
present, and again after a hide drops it), from
`SoftbufferRenderer::idle_period`: the `Presenter`'s period, already `None`
for a surface that does not keep its contents, so the line is the policy the
trim actually follows rather than `WindowProps::idle_trim`'s. It is not on the
`opened` line because that is printed at `register_perf`, before the OS
window, its surface kind and its renderer exist (and the main window has no
`opened` line). A GPU window makes no `SoftbufferRenderer` and prints none.
**Reactive counters per document** (#2798). `rinch_core::reactive` keeps the
thread's totals (`reactive_counters`, which `batch` also reads to tell whether
it wrote) and, in the doc-keyed registry `DOC_COUNTERS`, each counted
document's: `count_effect_run(inner.doc)` charges the document the effect's
frame re-enters, `count_signal_notify` the ambient document
(`context::current_doc_raw`: the dispatching one, an effect's, a timer's
recorded frame, the disposing one). A document is counted from
`count_doc_reactive_work`, which `RinchApp::mount_component` calls before the
component is built unless `counts_own_perf` is off (the windowless root and
DevTools, which end no frames); work under no counted document is
`unattributed_reactive_counters`. `forget_doc` drops a document's entry.
`ReRender`s follow the same split in `rinch`: `count_doc_rerender` charges the
sender's document when this thread counts it (`DOC_RERENDERS`), anything else
bumps the process-wide `RERENDER_EVENTS_QUEUED`. `end_perf_frame` folds the
document's own deltas, and, when `counted_doc_count() <= 1`, the unattributed
delta too, through one thread-local cursor (`UNATTRIBUTED_SEEN`,
`take_unattributed_perf`) shared with `window_perf::end_pass`, which the
desktop shell calls at the end of `about_to_wait_inner` and which takes that
delta when two or more documents are counted, printing `[PERF] pass N` when it
is non-zero. One cursor means each unit is counted once, whichever takes it,
as the number of windows changes. `RinchApp::new` advances the cursor when no
document is counted yet, so a lone app's first frame starts at its creation,
as before. Pinned by `shell/rinch_runtime/perf_attribution_2798_tests.rs`.

`RINCH_PERF=1` prints one line per frame (the env var is read once), `perf_stats`
serves them over MCP, and `RinchApp::last_frame_perf` / `doc.tree.perf.frame()`
serve tests. **Prove a perf fix with a counter, not a timing**:
`crates/rinch-dom/tests/it/perf_counter_baselines/` asserts every counter of the
frame **exactly** per scenario (hover with/without a `display: contents`
wrapper, append, remove, resize, text edit, transform tick), so an increment
that stops counting fails too; a fix updates the numbers it moves, and that
edit is its proof.
The cost side (instruction counts in CI) is under **Performance regressions**
below.
Guide: `docs/src/guide/performance.md`.

**Discovery mechanism:** Each debug-enabled app writes `~/.rinch/debug/{pid}.json` containing its port, app name, and PID. The MCP server scans this directory to find running apps and auto-connects when only one is running.

**IPC protocol:** Length-prefixed JSON over TCP on localhost. 4-byte big-endian length prefix followed by JSON payload. Handshake exchanges protocol version on connect. **The app's debug server takes one client at a time**: while the MCP server (or any client) is connected, a second connection's handshake times out. A script driving the wire protocol directly must run with the MCP disconnected (`disconnect`), and the MCP reconnects with `connect` afterwards.

**Key source files:**
- `crates/rinch-debug/src/server.rs` - TCP listener (blocking I/O, no tokio dependency)
- `crates/rinch-debug/src/protocol.rs` - Wire protocol types and framing
- `crates/rinch-mcp-server/src/mcp_server.rs` - the MCP server and its connection tools; `mcp_server/` holds the other tools (`inspect.rs`, `input.rs`, `launch.rs`) and their parameters (`params.rs`)
- `crates/rinch/src/app/debug_commands.rs` - `execute_debug_command()`, the debug-command dispatch, and the document queries; `shell/rinch_runtime/debug.rs` only calls it. The input commands it routes are in `debug_pointer.rs` (click, mouse, scroll, file drop) and `debug_keyboard.rs` (type_text, keys, IME), the caret and glyph queries in `debug_text_geometry.rs`

### The test harness and synthesized keys (`testing`, #2553)

`rinch::testing::TestApp` (`crates/rinch/src/testing.rs` and `testing/`: the event loop in `event_loop.rs`, input in `input.rs`; feature `testing`, desktop only) is a `RinchApp` with no window, driven the way `RinchRuntime` drives one: every input is the `PlatformEvent` the winit arm makes, handed to `handle_event` with the **physical** window size and the scale (as `dispatch_event` does), followed by one turn — `drain_main_callbacks`, `run_deferred_work`, `AboutToWait`, and `paint_software`'s steps (`drain_polls`, `resolve_and_repaint` if pending, `build_pixels`, `end_perf_frame`) when the turn was asked for a frame. Mount follows `create_window`: `set_device_pixel_ratio` before `mount_component` at the logical size, then `WindowFocus(true)`. A press first sends a `MouseMove` to its point unless the cursor is there, because the shell presses at `cursor_pos`, which its flushed move set.

Since #2742 the builder takes `WindowProps` (`window_props`): the app is made by the shell's `content_window::app_for_window` and carries the props; a hidden window is mounted but not painted (a turn paints only while `visible`) and not focused; a non-activating one is not focused. The app publishes its window state (`set_publishes_window_state(true)`, as `RinchRuntime::with_app` does for the main window), and the mount first publishes `focused: false`, since the thread's facts outlive the previous test on that thread. The window's requests: `send_native_event_for` (`shell/rinch_runtime/wake.rs`) hands each event to `testing::capture_native_event` first (`cfg(all(feature = "testing", feature = "windowing"))`), which gives it to a live `TestApp` on the calling thread (the one whose document sent it, else the newest) instead of the process-wide queue, so parallel tests do not see each other's. The harness serves them after each input (`serve_window_requests`, in rounds, re-entry guarded): mapped to `WindowRequest` and recorded; show, hide, prepare, focus and size applied; an `InjectedPlatformEvent` dispatched. Timers: `rinch_core::timer::virtual_time` is a thread-local clock (installs nest, the last uninstall cancels what is waiting); while one is installed `schedule` queues on it and `set_interval` computes deadlines from its `now`. `TestApp` installs it at the mount and uninstalls on drop; each turn first fires the timers due at the clock's time and armed before the turn, and `advance_time` takes them in (deadline, arming order), moving the clock to each deadline and running a turn after each. Since #2842 rinch's own timed behaviour reads `rinch_core::timer::now()` as well, so the virtual clock drives it: transitions and animations (`RinchDocument::animation_now_ms`), multi-click, the `title` tooltip, drag auto-scroll, the editor's caret blink and history clock, `<select>`/`Select` type-ahead, timed polls and the graph canvas's wheel gesture (see `docs/internals/state-and-threading.md` "UI timing on `now()`"). Touch and long-press timing, WM and OS drag waits, host wake scheduling and perf timings stay on the wall clock.

Keys by W3C name live in `app/key_names.rs`, shared by the debug interface (`key_press`/`key_down`/`key_up`) and the harness: `RinchApp::dispatch_named_key_down` checks the menu shortcuts first (the winit `KeyboardInput` arm's order, #533) and then dispatches the `KeyDown`. A change to how a named key becomes an event is made there once.

The crate's tests reach the harness through a dev-dependency of `rinch` on itself (`default-features = false, features = ["testing"]`), so `tests/it/testing_harness.rs` runs under a plain `cargo test -p rinch` and the `--no-default-features` jobs gain no `windowing`. What the harness does not do (timers, the process-wide main queue, render surfaces): `docs/src/guide/testing.md#limits`.

### File Dialogs (optional)

Enable with `features = ["file-dialogs"]`. The cross-platform picker that
hands back `LocalFile`s on the web and iOS too is `rinch::file::FilePicker` (#1771);
its mechanism is under **File Drop** in `pointer-drag-tooltips.md`.

```rust
use rinch::dialogs::{open_file, save_file, pick_folder, message};

// Open file
if let Some(path) = open_file().add_filter("Text", &["txt"]).pick_file() { }

// Save file
if let Some(path) = save_file().set_file_name("doc.txt").save() { }

// Pick folder
if let Some(path) = pick_folder().pick() { }

// Message dialog
message("Success!").set_title("Info").show();
```

### Clipboard (optional)

Enable with `features = ["clipboard"]`:

```rust
use rinch::clipboard::{copy_text, paste_text, has_text};

copy_text("Hello").unwrap();
if has_text() {
    let text = paste_text().unwrap();
}
```

**Reading is slow and may block (#149).** A read is a request to whichever app owns
the clipboard; on X11 arboard waits up to **4s** for a hung owner, and the browser
can't be read synchronously at all. Every read comes in three shapes on every
platform: `paste_text()` (blocks, unbounded), `paste_text_timeout(Duration)` (blocks,
`Err(ClipboardError::TimedOut)` after that), `paste_text_async(cb)` (never blocks).
Same three for `paste_html`/`paste_image`. `paste_rich`/`paste_rich_async` resolve
`text/html` → bitmap → `text/plain` in **one** read (→ `RichPaste`), so a rich paste
never stacks three worst-case waits. `paste_rich_with_text*` answer the same plus the
`text/plain` offered beside an html answer, still one read (the editor's Ctrl+V uses it
so its paste hook sees both flavours). `copy_text_async`/`copy_html_async` queue a write
without waiting and drop its result; `copy_text_then`/`copy_html_then` (#1780) queue it
and call back with it — on the web, the settled `navigator.clipboard.write(Text)`
promise (rejection → `AccessFailed("<name>: <message>")`, no `navigator.clipboard` →
`NotAvailable` synchronously). The web's synchronous `copy_text`/`copy_html` still
answer `Ok` for the in-app buffer whatever the browser does. Web tests reach a
deterministic refusal through the doc-hidden `__set_clipboard_source` (the clipboard
of an `<iframe allow="clipboard-write 'none'">` in Chrome; in Firefox, which ignores
that policy, the same frame detached, whose write rejects with `InvalidStateError`); the
html copy falls back to `writeText(alt)` when its `ClipboardItem` write cannot be made or
is refused; every write promise is awaited, so a refused fire-and-forget copy is not an
uncaught rejection; the accepted write needs a user
activation in headless Chrome, so it is a trusted click from `real_keys.mjs`
(`rinch-web/tests/clipboard_copy_then.rs`, run by `run_real_keys.sh`).

On native all of them are served by **one clipboard worker thread** owning the
`arboard::Clipboard` (`crates/rinch-clipboard/src/native/worker.rs`). That's what makes the
timeout useful: giving up doesn't cancel the request, so an abandoned read finishes on
the worker rather than wedging later callers behind a held lock. The worker talks to a
private `Backend` trait, so the queue/timeout/probe logic is unit-tested against a fake
clipboard with no display.

**Async callbacks are `Send` and do NOT run on the UI thread** (native: the worker;
web: the browser thread). Marshal before touching UI state — `Signal::send` for a
`Send` payload, or `park_main_callback` + `run_on_main_thread` + `resume_main_callback`
for a `!Send` continuation (an `EditorHandle`, an `Rc`). A *blocking* call made from
inside an async callback is reported as an error rather than deadlocking.

**Web (#150):** `paste_text()` answers from a buffer that rinch-web fills from the
document's `paste` ClipboardEvent — the only synchronous channel to content copied in
another app or tab — so a web app can paste from outside itself.
`paste_text_async` additionally tries `navigator.clipboard.readText()`. Because the
browser's `paste` event arrives *after* the keydown, web paste logic should hang off
`rinch_core::set_paste_interceptor(|data: &PasteEventData| -> bool)` (dispatched
**after** the buffers are filled, so `paste_text()` works inside it) rather than off an
intercepted Ctrl+V, which is still `prevent_default()`ed. One slot per document plus a
thread-global fallback, like `set_keyboard_interceptor` (#340/#478); desktop never
dispatches it (no OS paste event).

**Android: a long press on a text field shows the platform's floating toolbar**
(issue #813) — `ActionMode.TYPE_FLOATING`, started by `RinchActivity` on the
window's decor view (the 1x1 `RinchInputView` cannot host one: the framework
hides the toolbar unless the content rect intersects the originating view).
The shell sets `TextContextMenuPresentation::Shell`, so the runtime prepares
the caret and selection and hands back `AppAction::ShowTextContextMenu`; the
shell selects the word under the finger (`RinchApp::select_word_at_caret`, a
press inside a selection keeps it), shows the items `text_edit_state()` allows,
and performs a tapped item through `perform_text_edit` — the chord's own code.
Item taps, `RinchInputConnection.performContextMenuAction` and every dismissal
arrive through one queue in `rinch_android::text_action`, and
`ToolbarMirror` there is the loop's belief about the toolbar, with a count of
the finishes it asked for so a late report for a finished mode cannot take
down the one that replaced it. Two things that were silently wrong before and
are worth knowing: **a still finger never fired the long press** on an idle
loop, because K37's looper sleep has no deadline and nothing woke it
(`TouchGesture::long_press_due` now feeds `poll_timeout`); and **the `android`
feature now implies `clipboard`** — without it `handle_paste` has nothing to
read, so a hardware Ctrl+V inserted nothing and an IME's
`performContextMenuAction(paste)` returned `true` having pasted nothing (the
toolbar hides its Paste). Paste is also hidden while `hasPrimaryClip()` is
false, which reads no clip and raises no clipboard-access notice (measured),
and is asked **once per long press**, not per refresh: it is a binder round
trip (0.56 ms median, 10.7 ms p99 on the emulator) and the refresh runs every
turn the toolbar is up. **An item that finishes the toolbar is finished on
the Java side before it is reported** (PR #819 review, F1): both calls queue
an event and wake the loop, and reported first, a lone `Perform` turn
re-prepared a toolbar the loop believed was up and the UI thread started a
fresh one — an orphan whose items acted on nothing. **And a refresh never
starts a toolbar** (final review, N1): a refresh posted *before* the tap
reaches the UI thread after the item finished the mode, so
`ToolbarMirror::request` answers `Start | Update | Nothing`, the per-turn
refresh (run only while the mirror is shown) is always an `Update`, and
`showTextActionMode`'s `start` flag returns rather than starting a mode for
one — measured 11 of 11 orphans under an anchor moving every frame before
it. **A `Perform` carries its
source**, because Cut / Copy / Paste end the toolbar from either one (as in an
`EditText`, measured) but only a toolbar item has already finished it:
`ToolbarMirror::performing` takes the mirror down uncounted for a toolbar item
and asks for a counted finish for an IME request — treating the IME's like the
item's left an orphan no tap could take down, measured. Measured on an API 34
emulator with one Gboard build: its clipboard chip and clipboard panel both
paste as `commitText`, and its Text Editing panel's Paste and Select all
arrive as `performContextMenuAction` (its Cut and Copy stay disabled over a
rinch selection, which the input connection does not report to the IME).
The toolbar floats over the selection itself: `TextEditState.anchor` is the
selection's rect (a 1px caret rect when collapsed), scaled to physical px. The
rich-text `Editor` is
`windowing`-only and is not part of an Android build (#818).

**The built-in editor's Ctrl+V is asynchronous** — see the `anchor_selection` row in the
`EditorHandle` table. **So is the plain `<input>`/`<textarea>` paste** (#328), and the
chord, the context menu's Paste and Android's toolbar (`perform_text_edit`) all share it:
`RinchApp::handle_paste` starts `paste_text_async` and returns, answering whether a read
started (a read-only field starts none, as a read-only editor does). Its completion needs
`&mut RinchApp` (`handle_input_edit_command`), which no main-thread callback has, so it
rides the app's **deferred-work inbox** (`app/deferred_work.rs`): an `AppWorkSender`
(cheap, `Send`, holds the inbox weakly — work for a dropped app is dropped with its
captures) pushes a `Send` closure taking `&mut RinchApp` from any thread and wakes the host
with an empty `run_on_main_thread`; `RinchApp::run_deferred_work` runs the inbox in send
order and answers how many ran. **Every host calls it right after
`drain_main_callbacks`** — desktop's `proxy_wake_up` (main app and DevTools), the Android
loop, `RinchContext::update` — and repaints when it answers non-zero; a host that drives a
`RinchApp` itself and never calls it gets no plain-control paste. The completion
(`complete_input_paste`) lands in the field's **current** selection if the same field still
holds the keyboard in the same focus gesture — `RinchApp::focus_epoch`, bumped by every
`set_focus_target` transition (not by the two unmounted-editor self-heals, which clear only an
`Editor` target), so away-and-back also drops it — and is dropped otherwise, the
browser's rule. The rest is the ordinary edit path's: a field gone read-only refuses it, a
disabled one loses the keyboard (#315), a value written meanwhile is adopted first (#238),
paste plus its `oninput` rewrite is one undo step (#288), and a composition started during
the read keeps going after the pasted text. On Android the read answers inline, so the
paste lands later in the same loop iteration. Pins: `app/tests/input_paste_async_tests.rs`,
`rinch/tests/main_thread/embed_input_paste.rs` (the embed host step). Desktop's and Android's host
calls have no fixture.

**A single-line field folds the line breaks of what is inserted into it** (#824): every
`InsertText`/`Paste` that reaches `handle_input_edit_command` (a paste, an IME commit, a
key's text) for a field that is not a `<textarea>` goes through
`RinchApp::insertable_text` → `rinch_editable::single_line_insert`, Chrome 155's rule for
text inserted into an `<input>` (measured with `execCommand('insertText')`, which runs the
same insertion filter a paste does): line breaks at the end are dropped, every other
`\r\n`, `\r` or `\n` is one space (`"a\nb"` → `"a b"`, `"a\n"` → `"a"`). What folds to
nothing still replaces a selection and is no edit at a caret. Android's soft keyboard folds a
whole committed text before `apply_ime_action` splits it into one key per character. A
`<textarea>` keeps its line breaks. Pins: `app/tests/single_line_insert_824_tests.rs`, the
`#824` section of `app/tests/input_paste_async_tests.rs`.

**A programmatic `<input>` value is sanitized, not folded** (#1554): an `<input>`'s value
is its `value` attribute run through HTML's value sanitization for its type
(`rinch_dom::form_control::input_value`, reached through `form_control::control_value`,
which paint, focus, the adoption of a programmatic write, the `onchange` payload,
`live_value` and `:placeholder-shown` all read). Chrome 155's rule: the Text state (no
`type`, `text`, an unknown type), `search`, `tel` and `password` **strip** every `\r` and
`\n` (`"p\nq\r\nr"` → `"pqr"`); `url` and `email` strip them and trim ASCII whitespace,
a `multiple` email per address. `number`, the date/time family, `color` and `range` have
rules of their own that are not applied (their value is answered as written); `hidden`,
`checkbox`, `radio`, `file` and the buttons have none. The **attribute keeps what was
written**, as in a browser: `sync_input_cursor_to_dom` writes the engine text into
`value` only when the attribute does not already read as it, so focusing a field holding
`"a\nb"` leaves the attribute alone and the first edit that changes the text writes it
(`"abX"`). A `value_fn` binding writing `"a\nb"` sees `live_value` `"ab"` and writes the
same attribute again, which is an identical write and changes nothing. Pins:
`rinch-dom/tests/it/forms_and_tables/input_value_sanitization_1554_tests.rs` (Chrome 155's table),
`app/tests/input_value_sanitization_1554_tests.rs` (nothing painted below the box).

### System Tray (optional)

Enable with `features = ["system-tray"]`. Uses the same unified `Menu`/`MenuItem` types as native menus:

```rust
use rinch::prelude::*;
use rinch::tray::TrayIconBuilder;
use rinch::menu::{Menu, MenuItem};

let menu = Menu::new()
    .item(MenuItem::new("Show").on_click(show_current_window))
    .separator()
    .item(MenuItem::new("Quit").on_click(close_current_window));

let tray = TrayIconBuilder::new()
    .with_tooltip("My App")
    .with_icon_png(include_bytes!("../assets/icon.png"))?
    .with_menu(menu)
    .build()?;
```

**Backends.** Linux and the BSDs (FreeBSD, DragonFly, NetBSD, OpenBSD)
show the tray as a StatusNotifierItem over D-Bus through ksni, the
availability check included (#3716 brought the BSDs to it; KDE, Xfce,
LXQt and waybar run the same hosts there). Their code is under the
`freedesktop` cfg alias (`crates/rinch/build.rs`), not
`target_os = "linux"`, so a tray cfg cannot leave a BSD out. "Linux" in the
bullets below means both. Windows and macOS use `tray-icon`, which is not built
on Linux or the BSDs. A BSD build is cross-checked in CI (`check-freebsd`, with
`system-tray`); nothing runs it there, so a BSD host's SNI behaviour is
unproven beyond being the code Linux runs.

**Key features:**
- `with_icon_png(data)` — Load tray icon from PNG bytes (use `include_bytes!`)
- `with_icon_rgba(rgba, w, h)` — Load from raw RGBA pixel data
- `with_icon_path(path)` — Load from a PNG file path
- **Push-based events** — Menu callbacks fire via `MenuEvent::set_event_handler` on the main thread. No polling thread, no wasted CPU.
- **Left-click** — runs `TrayIconBuilder::on_activate(cb)` if given, else
  `show_current_window` (the old hard-wired behaviour, kept as the default;
  #1520). The callback is registered in the menu registry under a
  `tray-activate-{n}` id, so it obeys #183's owner rule; ksni's `activate` and
  the global `tray-icon` click handler (which maps the clicked tray's id to its
  activate id, `ACTIVATE_IDS`) both dispatch it on the main thread.
- **A click's xdg-activation token reaches its callback** (#3115). A Wayland
  host sends `ProvideXdgActivationToken`; ksni (0.3.7+) answers
  `ksni::current_xdg_activation_token()` inside `Tray::activate` or a menu
  item's closure. `tray/token.rs` `click_token` reads it there and
  `run_activate` / `ksni_dispatch` carry it to the main thread, where the
  callback runs inside `input_token::with_input_token` (a thread-local scope,
  restored on unwind). Inside it `show_current_window` / `WindowHandle::show`
  send `FocusWindow(Some(t))` instead of `ShowWindow` (`windows::show_request`)
  and `focus_current_window` / `WindowHandle::focus` send `FocusWindow(Some(t))`,
  so the existing activation path (above in `app-and-windows.md` "Focus")
  raises a covered window; `input_activation_token()` is public (re-exported by
  `windows` and `notification`). KDE sends `Activate` first and the token a few
  ms later; ksni gives a token arriving within its 20 ms grace period to the
  running event, later ones to the next event (100 ms max age). So on Wayland
  `click_token` polls for up to `TOKEN_WAIT` (20 ms)
  inside `tokio::task::block_in_place`. That is why ksni runs on its async API
  on `tray/runtime.rs`'s multi-thread runtime (`KsniService` = handle +
  runtime; `ksni` without its `blocking` feature, `tokio/rt-multi-thread`):
  on ksni's blocking API (a static current-thread runtime) the waiting click
  held the only thread, and without `block_in_place` even a multi-thread
  runtime answered the token's call only after the wait (measured: 20 ms after
  the click, with two or four workers), as the call sat in the blocked
  worker's queue. Pinned by `tray::tests::token` (a child that is its own host
  on a private bus: token before the click, 5 ms after it for the icon and a
  menu item, and none; it fails without the wait or `block_in_place`).
  "On Wayland" is the backend the shell's event loop runs on, recorded by
  `can_create_surfaces` (`tray::set_event_loop_on_wayland`, #3626), not the
  session's `WAYLAND_DISPLAY`: an app on XWayland (`App::prefer_x11`) does not
  wait. Only with no rinch event loop (an app embedding rinch in its own) does
  `token_wait` fall back to the session (`WAYLAND_DISPLAY` or `WAYLAND_SOCKET`
  named, winit's default). A host that never sends a token (GNOME's
  AppIndicator extension) cannot be told from KDE's late one until the wait
  ends, so a Wayland click there still waits 20 ms. The child in
  `tray::tests::token` records Wayland with no Wayland variable set, so it
  fails if the recorded backend is ignored; `token_wait`'s table is
  `a_click_waits_for_a_token_only_on_a_wayland_event_loop_3626`.
- **Linux `Title` is stable** (#1536): `with_title(..)`, else the tray id; `set_tooltip` changes only `ToolTip` (Plasma sorts by Title). `tray-icon` has no title concept, so Windows/macOS ignore `with_title`.
- **Runtime changes** (#1520): `TrayIcon::set_icon(&TrayIconImage)` (decode
  once, swap cheaply; `set_icon_png`/`set_icon_rgba` too), `set_tooltip`,
  `set_menu(Option<Menu>)`, all `&self` and **never blocking the caller**. On
  Linux they go through `KsniUpdater`, a `rinch-tray-update` thread that applies
  a **coalesced** `KsniPending` (newest icon/tooltip/menu, latest state per
  check key) with `Handle::update`, which blocks — that thread, never the
  caller's — until the service emits; a hung watcher holds one pending set, not
  a queue. Elsewhere `tray-icon`'s setters run on the event thread (next
  bullet). `set_menu`
  releases the old menu's `MenuRegistration` (callbacks and watchers) at once,
  as a rebuilt bar does.
- **On Windows and macOS the tray lives on the event thread** (#3893, stage
  E3). `tray/host.rs` keeps it in a thread-local table there; `TrayIcon` holds
  a `HostedTray`: the key, the menu (a `NativeMenu`, see `menus.md`) and the
  menu's `MenuRegistration`. What crosses is data: a `TrayPlan`, an image, a
  string, a menu's key. `build`, `set_icon`, `set_tooltip` and the drop wait for
  the event thread (the first three have an error to return; the drop so the
  icon is gone before its callbacks are); `set_menu` is posted. With one thread
  all run in place. The menu is kept before the swap, not after: app code a
  Shell call lets in may set the menu again, and the callbacks kept must be
  those of the menu shown last (before E3 they were the other's, and the menu on
  show was dead). A replaced menu that is open stays on screen until the OS
  closes it, its items dead. `tray/native.rs` is `tray-icon` itself behind the
  `NativeTray` trait; `tray/host/tests.rs` runs the host on Linux with a
  stand-in. **`tray/native.rs` is compiled and linted in CI and has never run.**
- **Tray-only apps**: `WindowProps::visible: false` (#1520; the field was
  ignored before). `create_window` makes the window with `with_visible(false)`
  and no renderer, mounts the root, then `hide_window`s it — no frame is
  presented (X11: created unmapped, destroyed). `can_create_surfaces` creates a
  window only while no document is mounted, so the root is never mounted twice;
  `show_current_window` re-creates the OS window over the same document.
  `examples/tray-only`. **On macOS `visible: false` still leaves a Dock icon**:
  pair it with `App::activation_policy(ActivationPolicy::Accessory)` (#1528,
  `shell/activation.rs`, handed to winit's
  `EventLoopBuilderExtMacOS::with_activation_policy` when the event loop is
  built). Unset (the default) leaves it to winit: `Regular` unbundled, the
  `Info.plist`'s `LSUIElement` in a bundle. A no-op on Windows and Linux.
  `visible: false` does not imply `Accessory`, deliberately.
- **The item id is the app's own** (#1529): ksni's `Tray::id` was the constant
  `"rinch-app"` for every app, so a panel that keys per-item settings on the
  `Id` treated all rinch apps as one. It is now `tray_item_id`:
  `TrayIconBuilder::with_id(..)`, else the `WindowProps::app_id` the running
  app declared (`rinch_runtime::declared_app_id`, recorded when the event loop
  starts — so only for a tray built after `App::run` began), else the
  executable's file name via `resolved_app_id`, the Wayland `app_id`'s
  derivation. An app declaring an `app_id` and building its tray in `main`
  passes the same string to `with_id`. `with_id` is unused off Linux: Windows
  keys a notification icon by executable + `uID` (tray-icon sets no GUID) and
  macOS a status item by the app, and tray-icon's `TrayIconId` is an
  in-process counter, so neither had the shared-constant problem. Pin:
  `tray::tests::item::the_tray_item_id_is_the_apps_own`.
- **Whether the icon has somewhere to be shown** (#3114): `TrayIcon::available()`
  reads a signal (owned by a `Scope` in the `TrayIcon`, so it outlives the
  component that built it and dies with the tray). On Linux
  `tray::availability::linux` has a `rinch-tray-watch` thread, with a bus
  connection of its own, that follows the owners of `org.kde.StatusNotifierWatcher`
  and `org.kde.StatusNotifierHost-*`, and reads the watcher's
  `RegisteredStatusNotifierItems` (a property `Get`) when its owner changes,
  when it sends any signal (`StatusNotifierItemRegistered`, …), and once more
  when `build()` has spawned ksni. The tray is available only while that list
  names the item (#3119): an entry's bus part (before the first `/`) is the
  item's well-known name (KDE) or the unique name of the connection that owns
  it (GNOME's extension). The well-known name is ksni's
  `org.kde.StatusNotifierItem-<pid>-<n>`; ksni says neither it nor its
  connection, so `Watch::around_spawn` learns it: holding the process-wide
  `SPAWNING` turn (one tray's spawn at a time), it lists this process's item
  names (with owners) on the watch's connection, spawns, lists again, and takes
  the one name gained. The turn is waited for until the build's deadline, not
  for ever, and the spawn gets what is left of `BUILD_WAIT` (#3586): two trays
  built at once on a watcher that never answers used to take 5 s and 10 s.
  The watch thread's own setup is waited for before the turn, so another build
  does not wait it out too. ksni's spawn returns only after `RequestName`'s reply,
  and the daemon answers the later `ListNames` in order, so the name is there;
  no other tray's can be, so no timing matters. None or several gained (another
  ksni service of the process meanwhile, such as a late one from a build that
  gave up, or one the app spawns itself with ksni during the build), or a list
  not answered in time, is no item: logged, and `available()` stays false.
  (A foreign ksni service cannot be told apart from rinch's: ksni says neither
  the name it takes nor its connection, #3586.) (Review of #3119 found that learning the name
  from `NameOwnerChanged` swapped two trays' answers on a slow bus.) The item
  losing its name is its service going. Reads are numbered and an older one
  never undoes a newer one. **Not a `Peer.Ping`, and not ksni's `watcher_online`** (#3119):
  GDBus and Qt answer a ping off their main thread, so a watcher that hung just
  after appearing read as available, and ksni calls `watcher_online` before it
  registers. A `Get` is answered from the watcher's main loop, and the list
  says the item was taken. ksni alone is not enough either: on Plasma the
  watcher is kded's and the host plasmashell's, so a panel that died leaves the
  watcher (and the item listed), and `IsStatusNotifierHostRegistered` is always
  true there and on GNOME. A host name is asked for on Plasma only
  (`XDG_CURRENT_DESKTOP`): GNOME's extension owns none. `build()` waits up to
  1 s for its own read, so `available()` is right when it returns. On Windows
  `tray::availability::windows` has a hidden top-level window (a message-only
  one gets no broadcasts) that hears `TaskbarCreated`, looks 500 ms later (a
  `NIM_MODIFY` of the tooltip fails with no icon) and adds the icon again until
  it holds; `tray-icon` adds it once and does not look. Pinned on a private bus
  by `tray::tests::availability` (fake watchers served by the child: one that
  takes items, a hung one that answers only `Ping`, one that never takes the
  item, one that lists by unique name, one that takes only a process's first
  tray) and `availability::linux_tests`; the
  Windows half has no test and has never run on Windows (#3119).
- **Calls into `tray-icon` go one at a time** (#3119, `tray::reentry`, every
  platform but Linux). `tray-icon` holds its icon's `RefCell` borrowed across
  a Shell call, which lets in messages sent to the thread; one that reaches
  app code (winit runs its handler from its window procedure) calling
  `set_tooltip` borrowed it again and panicked. `TrayIcon`'s setters go
  through `reentry::call`: made while another call is under way on the
  thread, it runs right after that one (an error is logged, `Ok` returned).
  If that call panics, the waiting ones run at the start of the thread's next
  call, before it, not after (#3586: after, an older tooltip replaced the
  newer); running them as the panic unwinds would call `tray-icon` from a
  drop, where a second panic aborts. It is the event thread's, like the tray.
  The availability window's look goes through `reentry::try_call` and waits
  for its next tick instead. Pinned by `tray::reentry::tests` on a stand-in
  `RefCell`.
- **Dropping the `TrayIcon` removes the icon, then releases its callbacks** (#377).
  On Linux, ksni's own `Handle` does not stop the service when dropped (its loop
  ignores a closed request channel), so `TrayIcon`'s `Drop` sends ksni's
  `Shutdown` and waits up to `SHUTDOWN_WAIT` (1 s; ~10 ms on a healthy
  session) for a helper thread to report that the D-Bus connection closed. The
  wait runs off the caller's thread because it is a `block_on` (of ksni's
  `Handle::shutdown`, on the tray runtime), which panics inside a tokio runtime, and it is **bounded** because ksni reads the
  request only between D-Bus calls: a watcher that stops answering leaves it in
  a call with no timeout, and an unbounded wait froze the main thread for good
  (review of #1054). The callbacks go only after the close: before #377 the icon
  stayed on the panel for the life of the process, and once #183 released the
  callbacks on drop, every item on it was dead. **On a timeout the callbacks
  are kept, not released** — parked in the thread-local `PARKED` list and
  released by the next tray build or drop on the thread once the helper reports
  or disconnects — because an icon that may still be shown should keep working
  items; the cost is their memory meanwhile. Pinned by
  `tray::tests::shutdown::dropping_the_tray_shuts_the_service_down_before_releasing_the_callbacks`,
  `a_shutdown_that_outlasts_the_bound_keeps_the_callbacks_until_it_closes`, and
  two `#[ignore]`d live ones: `live_a_dropped_tray_leaves_the_status_notifier_watcher`
  (session bus) and `live_dropping_a_tray_under_a_hung_watcher_is_bounded`
  (private bus running `crates/rinch/tests/fixtures/hung_sni_watcher.py`).
  **`build()` is bounded too** (#1057): ksni's `spawn()` `block_on`s a setup
  ending in `RegisterStatusNotifierItem`, also untimed, so a hung watcher held
  `build()` — the app's startup — forever. It now runs through `run_bounded`
  and gives up after `BUILD_WAIT` (5 s) with `TrayError::CreateFailed` (no new
  variant then; #2474 has since added one and made the enum `#[non_exhaustive]`).
  **No watcher at all is not an error** (#2474): `build_ksni` spawns with ksni's
  `assume_sni_available(builder.wait_for_host)`, default `true`. ksni then
  routes the `ServiceUnknown` from `RegisterStatusNotifierItem` to
  `Tray::watcher_offline` (rinch's logs at `info` and returns `true`: keep the
  service), skips its `IsStatusNotifierHostRegistered` check (`WontShow`), and
  registers on the watcher name's `NameOwnerChanged`. It used to spawn with
  ksni's default `false`, so an app started before its panel, or in an isolated
  session, got `CreateFailed(ServiceUnknown)` and ui-zoo-desktop panicked on its
  `expect`. `wait_for_host(false)` keeps the old spawn and maps `WontShow` and
  the `ServiceUnknown` to `TrayError::NoHost`. Pinned on a private `dbus-daemon` by
  child processes (ksni reads `DBUS_SESSION_BUS_ADDRESS`):
  `a_tray_builds_without_a_watcher_and_registers_when_one_appears` (the late
  watcher is a zbus `StatusNotifierWatcher` the child serves itself, so the
  half needs only the daemon and always runs; until #3418 it was
  `hung_sni_watcher.py`, skipped and passing without python3-gi) and
  `without_waiting_a_missing_host_is_no_host`.
  A setup that finishes after the give-up goes to `on_late`, which shuts the
  late service down, because the callbacks were released with the error
  (`spawn_bounded`). Each timed-out build leaves its setup thread and D-Bus
  connection waiting on the hung watcher (the setup cannot be cancelled), so an
  app must not retry `build()` in a tight loop.
  Pinned by `a_bounded_run_*`,
  `a_tray_service_that_arrives_after_the_build_gave_up_is_shut_down`, and the `#[ignore]`d
  `live_building_a_tray_under_a_hung_watcher_is_bounded` (fixture run with
  `--hang-first`).
- **`TrayIcon` is `!Send`/`!Sync`** on every platform, deliberately: its
  `MenuRegistration` holds `Rc`s because release must run on the thread whose
  thread-local `MENU_CALLBACKS` holds the entries. On Linux it was `Send` until
  #183, so a `static OnceLock<TrayIcon>` stopped compiling there. Keep it in a
  local of `main` or a `thread_local!`.
- **A disabled item registers no callback** on either path: `Planned::item`
  returns early, and the ksni conversion mints no `ksni-{N}` id for one.

**Minimize-to-tray pattern:** Combine system tray with `on_close_requested` + `hide_current_window()`:

```rust
let window_props = WindowProps {
    on_close_requested: Some(Arc::new(|| {
        hide_current_window();
        false // Don't exit, just hide
    })),
    ..Default::default()
};
```

### Notifications (optional)

Enable with `features = ["notifications"]` (off by default, no windowing needed; issue #1522). `rinch::notification::Notification::new(title).body(..).icon_png(..).on_click(..).on_dismiss(|DismissReason| ..).on_error(|&NotificationError| ..).show() -> Result<NotificationHandle, NotificationError>`. Backends, thin and on crates already in Cargo.lock (no package added): Linux and the BSDs (the `freedesktop` cfg alias; the BSDs since #3723) `org.freedesktop.Notifications` over zbus in a current-thread tokio runtime on a worker thread (`notification/backend/freedesktop.rs`, worker in `backend/linux.rs`; the #1521 reasoning for tokio), or in a Flatpak the xdg-desktop-portal `Notification` interface (`backend/portal.rs`, #3373, below), Windows WinRT toasts on a worker thread (`windows` 0.62), macOS `UNUserNotificationCenter` through raw `objc2` messages + `block2` (needs an `.app` bundle: unbundled, `show` is `Err(Unsupported)`). On wasm32 the browser backend (`backend/web.rs`, #3372, below). rinch's `tokio` is declared in a Linux-and-BSD target table only (`crates/rinch/Cargo.toml`, #3395), since a feature's `dep:tokio` cannot be limited to a target: no feature builds tokio for rinch on macOS, Windows, Android or the browser (`tests/it/tokio_targets_3395.rs`). `show()` does no IPC on the calling thread; what only the platform can refuse (no server, permission, a failed toast) arrives through `on_error` on the main thread, else a `tracing::warn!`. Callbacks follow the #183 owner rule (owner captured when each `on_*` is called), are delivered through `dispatch_main_callback` into a thread-local registry keyed by rinch's id, and a click ends the notification (no `on_dismiss` after it). Identity: `set_app_id` > the window's `app_id` (Linux: `shell::rinch_runtime::current_app_id`) > the executable's name (no `.exe`); Linux sends it as the `desktop-entry` hint and writes no file, Windows uses it as the AUMID and registers `HKCU\Software\Classes\AppUserModelId\<id>` (`DisplayName` only, never over an existing key; `set_register_app(false)` opts out; no Start-menu shortcut; no COM activator, so a toast clicked after exit does nothing). Linux mappings are keyed by (server unique name, id): a server restart ends the old ones (`on_dismiss(Unknown)`) and a reused id never reaches them. **Restart order (#3635):** the backend reads the interface's signals and the name's `NameOwnerChanged` (`DBusProxy::receive_name_owner_changed_with_args`) on **one** task, the two zbus streams joined with `ordered_stream::join` on their `Sequence` (the connection's receive position, as zbus's own signal streams do), so a server's last click is handled before its departure and a restarted server's first signals after it. They used to be two tasks, and a restarted server's first signal could be handled before the old server's "no owner" change, which then dropped it. The `Notify` reply is read on the command loop, a second actor, so `freedesktop_ids::Ids` makes a departure end only what the departed **unique name** issued (`Ids::owner_left(old, at)`; unique names are never reused): its mappings whose `Notify` reply came before `at`, and its tokens. A reply recorded after its server's departure was handled is answered `Dismissed(Unknown)` at once (`Ids::insert` checks the remembered departures, at most 16), and early signals stay across a departure (a click read before its reply is recorded is still the click). A `close` that finds the mapping's server no longer owns the name ends that notification only. Positions and unique names hold for one connection to one bus (a restarted `dbus-daemon` numbers both from the start again), so a new connection first ends every notification of the last one and forgets its state (`Ids::reset`). **A dead connection (#3645):** when the connection ends (the bus died), the bus task's joined stream ends after it has handled every message the connection read, and the task then ends what is still mapped itself (`Ids::lost`, `Dismissed(Unknown)`; early signals stay, and a `Notify` reply recorded later is answered `Dismissed(Unknown)` at once), so the app hears of it when the bus dies, not at its next `show`. The command loop never aborts that task: on an `InputOutput` error (`Notify`, `GetCapabilities`, `CloseNotification` or the owner check) it calls `Live::retire`, which shuts the socket (`Connection::close`; Linux still delivers what a shut `AF_UNIX` socket buffered before its end) and awaits the task, so a click the bus delivered before it died is still the click, and a command that finds the task finished (`Live::is_dead`) retires the connection and connects again instead of failing on it. A `close` on a dead connection is not answered `Dismissed(Closed)`: its notification gets the `Dismissed(Unknown)` the bus task gives the rest. Only dropping the backend aborts the task (`Drop for Live`). Pinned by `freedesktop_tests.rs` (the runtime held still while the daemon dies with a click in the socket), `freedesktop_bus/dead_bus.rs` and `review_1535.rs` R4. Pinned by `freedesktop_ids_tests.rs` (the interleavings forced) and `freedesktop_bus/restart_order.rs`. The icon file goes in a private 0700 directory (`$XDG_RUNTIME_DIR`, else the cache dir), opened `create_new`. **Action buttons (#3307):** `Notification::action(id, label, f)` stores an `Owned` callback per button; the backend gets only the labels (`Request::actions`) and reports a press as `Event::Action(index)`, so the app's ids never reach a platform and cannot collide with a reserved name (freedesktop's `default`). Keys: Linux `rinch-action-<i>` in `Notify`'s action list after `default`/`Open` (`freedesktop::notify_actions`, `action_event`); Windows `<toast launch="rinch-body">` and `<action arguments="rinch-action:<i>" activationType="foreground">`, read back from `ToastActivatedEventArgs::Arguments` (`toast_xml::activation_event`), capped at `MAX_TOAST_ACTIONS` = 5 because Windows refuses a toast with more; macOS `UNNotificationAction` `rinch-action-<i>` in a `UNNotificationCategory` named by the length-prefixed labels (`apple_actions::category_id`; no hash, so no collision shows one notification another's buttons). `setNotificationCategories` replaces the whole process-wide set, so macOS reads it (`getNotificationCategoriesWithCompletionHandler`), keeps the categories not prefixed `rinch-category-`, and writes back every category rinch knows. Writes are serialized by `apple_actions::Registry` (a static behind a `Mutex`): one write is in flight at a time, a show whose category is not yet confirmed waits in the registry, and a write is confirmed by a second `getNotificationCategories` (the set call is asynchronous) before the waiting shows are added and the next set, if rinch's categories changed meanwhile, is written. So two racing shows both get their buttons and a later write never drops an earlier category. Rinch keeps at most `MAX_CATEGORIES` = 64, least recently used evicted first, never one a show is waiting on. An action ends the entry like a click. **macOS dismissals (#3374):** the center reports a user's dismissal (`UNNotificationDismissActionIdentifier`) only under a category with `UNNotificationCategoryOptionCustomDismissAction`, so a notification with an `on_dismiss` (`Request::wants_dismiss`) gets one: `apple_actions::category_for(actions, wants_dismiss)` names it (`category_id` puts a `dismiss;` marker before the labels, which no label set can start with, so the dismiss and plain variants of one button set are two categories), and a notification with neither buttons nor `on_dismiss` is added with no category and waits for no write. **A close before the add (#3377):** a macOS request is added only from a completion handler (permission, then the category write), so `close` used to find nothing in the center and the request was added afterwards. `apple_pending::Pending` (a static behind a `Mutex`) holds each id from `show` until its add; `close` takes it out (and `Registry::cancel` drops it from the waiting shows, freeing its category for eviction), and `add_request` adds only an id it can take (`apple_pending::add_unless_closed`): it builds the request and copies the icon with the lock **not** held (#3495: a `close` on the main thread used to wait for that disk copy), skips the build for an id already closed, then takes the lock, checks the id once more, and holds the lock until `addNotificationRequest` is sent (a close that came during the build deletes the copy instead), while `close` sends its `removeDelivered`/`removePending` under the same lock, so a close that finds the id gone is sent after the add (that the center then removes it assumes it handles one process's calls in order, which Apple does not document; the category confirmation assumes the same). `query_capabilities` (`notification/capabilities.rs`): the backend answers a `Reply` from any thread, the answer hops to the main thread through `dispatch_main_callback` (injectable `Hop` in tests) into a thread-local map of `Owned` callbacks, so it follows the #183 rule and is never answered inline; a `Reply` dropped unanswered (a backend that stopped) answers `Err(Platform)`; Linux runs `GetCapabilities` on the worker (connecting if needed), Windows answers `with_actions(Some(5))`, macOS `with_actions(None)`. **The portal (#3373):** `backend/linux.rs` owns the worker thread, its current-thread runtime and the `Cmd` channel (`LinuxBackend`), and picks the loop once, on the worker before the first command is read: `Route::from_env` = `RINCH_NOTIFICATION_BACKEND` (`portal`/`freedesktop`, case-insensitive; anything else warns and is ignored), else `Auto { sandboxed: /.flatpak-info exists }`; `Auto { sandboxed: true }` takes the portal only if its `version` property reads ≥ 1 (`portal::available`), else falls back to the server (a manifest may grant `--talk-name`). Never the portal unsandboxed: a host app has no portal app id. `backend/portal.rs` speaks `org.freedesktop.portal.Notification` at `/org/freedesktop/portal/desktop`: `AddNotification(id, {title, body?, default-action: "default" if wants_click, icon: ("bytes", <png>)?, buttons: [{label, action: rinch-action-<i>}]?})`, `RemoveNotification(id)`, `ActionInvoked(id, action, av)` read by the same `freedesktop::action_event`. No key starts with `app.` (the portal would activate the app's `org.freedesktop.Application` action instead of signalling). Portal ids are app-scoped and outlive the process, so rinch's go out as `rinch-<pid hex>.<start nanos hex>-<id>` (`PortalIds`): another instance's or an earlier run's never parses. A live set (inserted before `AddNotification`, so a press signalled before the reply is not lost) gates every event: a press removes it, `close` removes it, sends `RemoveNotification` and reports `Dismissed(Closed)` itself (the portal has no close signal; reported even if the remove call fails, since nothing more will arrive). Expiry and user dismissal are never reported, so an app-lifetime entry of a notification the user dismissed stays in `CALLBACKS` (as on any server that drops notifications silently), and its id stays in the portal backend's live set (8 bytes each) for the life of the process. The icon file is read back on the worker and sent as bytes (the host cannot read the sandbox's runtime dir). **A refused icon (#3505):** xdg-desktop-portal runs a bytes icon through `xdg-desktop-portal-validate-icon` (PNG/JPEG/SVG, square, a raster edge ≤ 512 px, an SVG edge ≤ 4096 px; from 1.19 also ≤ 4 MiB, the `notification` ruleset) and on failure *drops the key* and shows the notification (`parse_serialized_icon` from 1.19, `maybe_remove_icon` in 1.16–1.18): no error. `portal::validator_objection` reads the PNG header (signature, `IHDR`, width, height, byte length; no decode; an empty `0xN` header counts as dropped) and logs a warning naming the reason, and still sends the icon (the portal is the authority). Only a malformed serialization makes the frontend answer `org.freedesktop.portal.Error.InvalidArgument`, and the desktop's backend behind the portal may refuse too, so an `AddNotification` refused with `portal::INVALID_ARGS` (that or `org.freedesktop.DBus.Error.InvalidArgs`) while an icon was attached is sent once more, same id, without the `icon` key, after a warning; a second refusal is reported as `Failed(Platform)`. Pinned in `freedesktop_bus/portal_icon.rs` (the fake's `Refuse::Icons`/`Refuse::All`). Capabilities: `with_actions(None)` once `version` reads, `NoService` if it does not. No owner tracking: the portal keeps notifications by app id across its own restarts. `freedesktop::call_error(e, absent, missing)` is shared; the portal also counts `UnknownInterface`/`UnknownObject`/`UnknownMethod` as "no portal". Pins: `notification/tests/` (`actions.rs` for the main-thread half and each backend's naming; `apple_registry.rs` and `apple_pending.rs` for the macOS category registry and the close-before-add window, platform-neutral so they run on Linux; the Objective-C calls in `backend/macos.rs` are only compile-checked off a Mac; `freedesktop_bus/` for the Linux backend against a private `dbus-daemon` with a fake server, `freedesktop_bus/actions.rs` for buttons and `GetCapabilities`; `freedesktop_bus/portal.rs` with `portal_fake.rs` for the portal backend and the route choice, a fake portal and server on one private bus). Guide: `docs/src/guide/platform.md#notifications`.

**Activation tokens (#3115):** a click or an action that came with an xdg-activation token reaches the main thread as `Event::Activated { token, event }`; `callbacks::deliver` unwraps it and delivers `event` inside `input_token::with_input_token`, so `on_click` and the action callbacks see `input_activation_token()` and their `show_current_window`/`focus_current_window` activate the window with it (see the tray's bullet above). The freedesktop server sends `ActivationToken(id, token)` just before `ActionInvoked` (spec 1.2), so the backend reads all of the interface's signals from **one** `receive_all_signals` stream (`freedesktop::read_signal`), in the server's order: two streams on two tasks could hand the click over before its token. `click_tokens::ServerTokens` keeps a token by (sender, server id) until its `ActionInvoked` takes it or its `NotificationClosed` drops it, capped at 32 (oldest dropped). It lives in `Ids` beside the id mappings, so `Ids::owner_left` drops the tokens of a server that went along with its notifications (#3626): signals are matched on the sender, so no click could take them. The portal (interface version 2) puts it in `ActionInvoked`'s `av` parameter as a `platform-data` `a{sv}` with `activation-token`, after the target if one was set; `click_tokens::portal_token` takes it from whichever dict holds it. Pinned by `freedesktop_bus/click_tokens.rs` (server and portal) and `tests/actions.rs` `a_click_with_a_token_runs_its_callback_with_the_token_3115`.

**The browser (#3372):** `backend/web.rs` (`WebBackend`, behind `cfg(all(target_arch = "wasm32", target_os = "unknown"))`). No worker thread and no `dispatch_main_callback`: nothing drains that queue on the web, so a backend event calls `notification::deliver` straight from the browser's event, or from a microtask (`web::hop`, a `spawn_local` task, which the executor polls from its microtask queue, never in place) where it must not run inside `show`/`close`; `query_capabilities` hops the same way. `show` checks the API (`notification_api`: a window, `isSecureContext`, a `Notification` global, else `Err(Unsupported)`), then the permission: `denied` delivers `PermissionDenied` later; `default` calls `requestPermission` synchronously (so a click handler's user activation counts) and re-reads `permission` when it settles. Each id is tracked in a thread-local `LIVE` map, `Pending` until shown, so a `close` while asking shows nothing. **Two routes.** Without `set_service_worker` (`notification/service_worker.rs`, a `Mutex<Option<String>>` on every target), a page `new Notification` (`Live::Page`): its `onclick`/`onclose`/`onerror` closures live in the entry and are dropped on retirement (`PageNote::retire` clears them before `close`, so the close is not reported twice); actions are dropped with a warning, since Chrome throws a `TypeError` for page notifications with actions; `onclose` is `Unknown`. With one, `backend/web_worker.rs` registers it once per absolute script URL (reusing a `getRegistrations` entry with that `scriptURL`), waits until its active worker is `activated` (an `activating` one is waited on too), and caches the registration; any failure logs and falls back to the page route. **Registering over another worker (#3522):** a scope holds one worker, so registering a script where a different script already holds the scope replaces that worker. Before registering, `scope_is_free` finds the registration whose `scope` is exactly the script's folder and, if it runs another script, pings its worker (the active one, else the waiting, else the installing); rinch registers only if it answers (an earlier URL of rinch's script, `sw.js?v=1` before `?v=2`, or an app worker that imports it). No answer within `PING_TIMEOUT_MS` (10 s: the message has to start an idle worker, and refusing rinch's own worker would take the buttons away for good) refuses the URL with the reason (cached per script URL in `REFUSED` for the page's life), and the show falls back to the page. Refusing any other script URL outright was tried and rejected: it refuses every update. **The ping** (`web_worker::ping`): the page posts `{rinchPing: 1}` with a `MessageChannel` port; rinch's script answers `{rinchPong: 1, client: event.source.id}` on it; the page waits for a message carrying `rinchPong` (another listener's answer on the port does not count) or the timeout. Once the registration is active, the page pings its active worker once (unless an earlier answer already named the client) and keeps the client id (`CLIENT`); a worker that does not answer gets a warning that it will not report clicks. Each `Live::Worker` keeps the registration that showed it, so `close` takes it down there after `set_service_worker` names another. `showNotification` gets `tag = rinch-<page token>-<id>` (a random 64-bit token per page load, so two tabs, or a reload, never take each other's reports), `data = {rinch: {v: 1, page, id, focus, url, client}}` (`client` only once a ping named it) and the actions truncated to `Notification.maxActions` (read through `Reflect`; absent, as in Firefox, is 0) with action keys `rinch-action-<i>`. `close` finds the tag through `getNotifications` and closes it, then reports `Closed` itself. **The worker** (`assets/rinch-notifications-sw.js`, `SERVICE_WORKER_SCRIPT` by `include_str!`) is stateless and acts only on notifications whose `data.rinch.v` is 1: `notificationclick` closes it, on a body click with `focus` (set when `on_click` is) focuses `clients.get(client)`, falling back to the first window whose `url` equals `url` (a tab that closed or reloaded, or a page whose ping went unanswered) (#3521: a URL names the wrong tab when two share it, and a `pushState` makes it name none; a window's `url` in the worker is its URL at creation in Chrome 159 and its current URL in Firefox 160, measured), and posts `{rinchNotification: 1, page, id, event: "click", action}` to every window (`clients.matchAll({type: "window", includeUncontrolled: true})`, so the page need not be controlled); `notificationclose` posts `event: "close"`. The page's one `message` listener on `navigator.serviceWorker` (plus `startMessages`, missing from web-sys, through `Reflect`) checks the marker, the page token, the id and the action key (`web::action_event`: `""` is the body, `rinch-action-<n>` strict, no `+` or leading zero) and delivers only for an id still `Worker` or `Pending` in `LIVE`, so a forged or stale message does nothing. Icons: `write_icon` returns a `data:image/png;base64,` URL (`window.btoa`), and `IconRef` is `String` on the web (`PathBuf` natively). `capabilities`: `with_actions(Some(maxActions))` once a worker is registered and the browser reports more than 0, else `NO_ACTIONS`. **Tests** (`crates/rinch/tests/notification_web_page_3372.rs`, `notification_web_worker_3372.rs`, helpers in `tests/support/notification_web.rs`, run by test-wasm in Chrome and Firefox): `crates/rinch/webdriver.json` grants the permission (Chrome's `profile.default_content_setting_values.notifications`, Firefox's `permissions.default.desktop-notification`) and keeps notifications off the desktop (`--disable-features=NativeNotifications,SystemNotifications`, `alerts.useSystemBackend: false`); the page program swaps `window.Notification` for a recording subclass to drive clicks, errors and the permission states. The worker program serves `tests/support/notification_test_sw.js`, which `importScripts` the shipped worker and adds commands (`click`, `close`, `post`, `list`, `clear`, and for #3521 `whoami`, `focused` (it replaces `WindowClient.focus` with a recorder) and `last` (`clients.matchAll` lists the asking page last, so an iframe at its URL comes first)) that dispatch synthetic `NotificationEvent`s with a stand-in `waitUntil` (an untrusted event's throws). The runner serves the crate directory, so `/assets/...` and `/tests/support/...` resolve. `notification_web_scope_3522.rs` uses the scope `tests/support/sw-scope/` (`app-sw.js`, an app worker that answers nothing; `rinch-sw.js`, rinch's script under an app's path); its refusal test waits out the 10 s ping (a whole binary shares `WASM_BINDGEN_TEST_TIMEOUT`, default 20 s; CI sets 180). Trap: Chrome's `getNotifications` omits a notification while its `showNotification` is still settling, and the test page cannot see rinch's promise, so `show_in_worker` wraps `ServiceWorkerRegistration.prototype.showNotification` (`watch_worker_shows`) and lists only after the show has settled; without that the first test of a run failed about half the time.

### Global Hotkeys (optional)

Enable with `features = ["global-hotkeys"]` (implies `windowing`, not `desktop`, #2435; off by default, adds no package to `Cargo.lock` — `hotkey::tests::the_backends_add_no_package_to_the_lock`). `rinch::hotkey::register(spec, |ev: &HotkeyEvent| …) -> Result<Hotkey, HotkeyError>` gives **press and release** of a system-wide shortcut on the main thread (one `batch` each, through `rinch_core::dispatch_main_callback`); `Hotkey::rebind`, drop unregisters, and a hotkey registered during a render dies with its component (the #183 menu rule: owner captured at registration, `on_cleanup` unregisters, a dead owner's report is dropped). Shortcut strings read their key through the menu's table (`menu::key_spelling_code`, shared — `every_menu_key_spelling_names_the_same_key_here` pins it) and add sided modifiers (`RightCtrl`), modifier-only bindings (last token a modifier), `Super` distinct from Ctrl, and any W3C `code`. `HotkeyCapture` turns the app's own key events into a shortcut for a settings field. Backends (`crates/rinch/src/hotkey/backend/`): Windows = a `WH_KEYBOARD_LL` hook whose proc only `PostThreadMessageW`s to its own pump thread (`LowLevelHooksTimeout`), plus `RegisterHotKey` to reserve (and swallow) plain chords and report `ERROR_HOTKEY_ALREADY_REGISTERED` as `Conflict`; each key-down first drops keys `GetAsyncKeyState` says are up (`Matcher::key_reconciled`) and a 100 ms poll runs while any key is believed down, so a key-up the hook missed (UIPI) neither strands a binding nor refuses the next chord. macOS = Carbon `RegisterEventHotKey` for plain chords (no permission), a listen-only `CGEventTap` started only for a modifier-only or sided binding (Input Monitoring; `permission()` / `request_permission()`); the tap reconciles modifiers against each event's flag bits and does not feed Caps Lock. Lock keys never count as a held key. X11 and Wayland run on Linux and the BSDs alike (the `freedesktop` cfg alias; the BSDs since #3723). X11 = `XGrabKey` to reserve chords (`BadAccess` → `Conflict`) + XInput2 raw key events for press/release; while our own grab is active the server sends core `KeyPress`/`KeyRelease` instead, which feed the same `Matcher`, with XKB detectable auto-repeat on (else a held chord was ~25 Released/Pressed pairs a second). Wayland = the GlobalShortcuts portal over raw zbus on a private thread inside a current-thread tokio runtime (not `ashpd`, which refuses to build with both its runtime features, and the workspace has one crate on each; zbus builds with both and then needs a tokio runtime, which the runtime gives either way). The app first names itself with `org.freedesktop.host.portal.Registry.Register` (KDE refuses an app with no id; the id needs an installed `.desktop` entry; `hotkey::set_app_id`, default the window's app id). When Register answers "App info not found", rinch writes a `NoDisplay=true` stub to `$XDG_DATA_HOME/applications/<id>.desktop` (`shell::rinch_runtime::ensure_desktop_entry`: skipped if a packaged system or user entry exists, `create_new` so nothing is overwritten; a stub left after a package installs its own entry is removed at start-up, #3412, see `app-and-windows.md` "Window identity on Wayland") and retries for up to 2 s; `hotkey::set_write_desktop_entry(false)` opts out. `system-tray` (ksni) puts zbus in tokio mode in any app with a tray, which is why rfd's portal dialogs run inside a runtime of rinch's own (`dialogs::portal_runtime`, #1526). The user binds in a system dialog, so `register` answers `Binding::Pending` and the outcome arrives as `Binding::SystemChosen`/`Declined` through `on_binding_change`. One session for the backend's life; commands queued in one turn are one BindShortcuts; a portal that will not re-bind gets a new session after everything held is released; a rebind opens ConfigureShortcuts on v2. A rebind bumps the entry's generation, which rides in the backend key (`backend_key`, bits 40+), so a report queued for the old binding is dropped. `HotkeyEvent::chorded` marks a `Released` after another key went down during the hold (toggle apps ignore it). Guide: `docs/src/guide/platform.md#global-hotkeys`. Example: `examples/global-hotkey-demo`.

### Reduced motion (#2209)

Stylo's servo build has no `prefers-reduced-motion` media feature: it is in
Gecko's table only (`stylo/gecko/media_features.rs`; servo's ends at
`prefers-color-scheme`). A query naming it failed to parse and became `not
all`, so the theme's reduced-motion rule never applied on desktop, and
`no-preference` and `not (… reduce)` never matched either. The table is a
static array, so it has no hook.

- **The answer is written into the sheet.** `rinch_dom::reduced_motion::rewrite`
  runs on every author sheet in `parse_author_stylesheet`, after
  `webkit_box::rewrite`. In each `@media` prelude it replaces
  `(prefers-reduced-motion)`, `(… reduce)` and `(… no-preference)` with
  `(min-width: 0px)`, which always matches, or `(scan)`, which servo never
  matches. Any other value is left as the parse error it also is in Chrome.
  Comments and strings are skipped.
- **A change re-parses.** Each sheet whose source names the feature is kept
  with that source (`RinchDocument::motion_sheets`).
  `RinchDocument::set_prefers_reduced_motion` swaps each live one's
  `StylesheetContents` for a re-parse (same `DocumentStyleSheet`, so the
  cascade order is unchanged), forces the author origin dirty, and restyles
  everything the way a DPR change does (`FullRestyleReason::Stylesheet`).
  Entries for sheets that left the document are dropped by
  `forget_dead_motion_sheets`, run there, at the end of `set_theme_css` and at
  the end of `sync_style_element_sheets`: each entry holds its sheet strongly,
  and the theme names the feature by default, so before that every theme
  replacement (and every text change of such a `<style>`) kept one more sheet
  alive until the preference changed. A document with no such sheet pays a
  bool compare.
- **Only `@media` preludes are rewritten.** An `@import`'s media list naming
  the feature is left as Stylo parses it, which has no such feature.
- **The process's preference** is `rinch_dom::reduced_motion::prefers_reduced_motion`,
  an atomic that a new document starts from. `rinch::reduced_motion` sets it
  from the app's override, else the OS's setting
  (`effective_of(override, system)`). Each window's
  `App::reduced_motion_owed` compares its document against it, in both "is
  there anything to do?" predicates. `App::adopt_reduced_motion` applies it at
  the top of `resolve_and_repaint`, before the short-circuit, as system fonts
  are adopted.
- **The OS read** (`rinch::reduced_motion::refresh_from_os`): at `App::run`, and
  on every `WindowEvent::Focused(true)`, since the change is made in another
  window.
  - Linux: KDE's `kdeglobals` when `XDG_CURRENT_DESKTOP` names KDE; otherwise
    `gsettings get org.gnome.desktop.interface enable-animations`, then GTK 3's
    `settings.ini`. Linux reads on a short-lived thread, one at a time.
  - Windows: `SPI_GETCLIENTAREAANIMATION`, inline.
  - macOS: `NSWorkspace.accessibilityDisplayShouldReduceMotion`, inline.

  A change is published through `dispatch_main_callback`, which wakes the loop
  and bumps the signal behind the reactive `rinch::prefers_reduced_motion`.
- **Not here:** rinch-web, where the browser evaluates the query. Smooth wheel
  scrolling does not follow the preference by itself.

Tests: `rinch-dom/tests/it/reduced_motion_2209_tests.rs` (every form with either
preference, a change restyling `load_css`, theme and `<style>` sheets, and the
theme rule's 0.01ms transitions), the rewrite's unit tests,
`rinch/tests/reduced_motion_2209.rs` (the override restyling a running window
and waking the getter; its own binary because the preference is
process-wide), and the parsers' unit tests in `rinch/src/reduced_motion.rs`.

### Colour scheme (#3277)

The preferred colour scheme reaches three places: the Stylo `Device` (which
answers `prefers-color-scheme` and picks `light-dark()`'s arm and the system
colours where an element's `color-scheme` names both schemes or none), the
theme (`ThemeProviderProps::follow_color_scheme`) and the reactive getter
`rinch::color_scheme()`.

- **The state** (`crates/rinch/src/color_scheme.rs`): two process atomics, the
  app's override and the system's scheme, each unset/light/dark;
  `effective_of(override, system)` gives the override, else the system's,
  else light. A change (`set_color_scheme`, `set_system_color_scheme`) stores
  the effective value in `rinch_dom::color_scheme` (the atomic a new
  document's `DeviceParams::default` starts from, and what every window
  compares its document against) and then, through `dispatch_main_callback`,
  bumps the `CHANGED` signal behind the getter and regenerates the theme slot
  if the last `update_theme` props follow the scheme
  (`theme_css::follow_color_scheme`). `set_system_color_scheme_here` does the
  same synchronously, for the main thread at the event loop's start.
- **The window** (`app/color_scheme.rs`): `App::color_scheme_owed` compares
  `RinchDocument::prefers_dark_color_scheme` against the effective scheme, in
  both "anything to do?" predicates; `App::adopt_color_scheme` runs at the top
  of `resolve_and_repaint` beside `adopt_reduced_motion`. It sets the
  document's Device (`set_prefers_dark_color_scheme`: a new Device through
  `set_stylist_viewport`, then a full restyle counted as
  `FullRestyleReason::Theme`; the same scheme again does nothing) and, for an
  owned theme (embed contexts, `TestApp`) whose props follow the scheme
  (`owned_theme_following`, written by `set_owned_theme_props`), regenerates
  it.
- **One restyle per change (#3430).** Under a following theme, owned or the
  slot, a change asks for two whole-document restyles in one frame: the
  Device's, then the regenerated theme's (`recompute_all_styles_full`), both
  for `FullRestyleReason::Theme`. One walk always served both, but each was
  counted. `NodeTree::note_full_restyle` now counts a reason once per owed
  walk (`Invalidation::full_restyles_owed`, cleared when a request finds no
  walk owed), so the frame counts one full restyle. Pinned by
  `app/tests/perf_regression_tests/color_scheme.rs`, which changes the scheme for
  its own thread alone (`color_scheme::this_thread`, `cfg(test)`): the
  process's scheme would restyle the windows of every test beside it.
- **`color-scheme: normal` is light.** Stylo's `is_dark_color_scheme` uses the
  Device's preference when an element names both schemes *or none*, so with
  no rule a dark Device would turn `Canvas` and `light-dark()` dark for every
  page. Chrome keeps `normal` light; the UA sheet's `:root { color-scheme:
  light }` does the same (inherited, so a page's own `color-scheme` wins).
- **The system's scheme** (`start_following_os`, from `App::run` before the
  theme is set up):
  - Linux: `color_scheme::portal`, a thread with a current-thread tokio
    runtime and zbus. It subscribes to the portal's
    `org.freedesktop.portal.Settings.SettingChanged` *before* reading (so no
    change between the two is lost), reads `org.freedesktop.appearance`
    `color-scheme` with `ReadOne` (portal version 2), falling back to `Read`
    (version 1, whose value comes wrapped in one more variant), and maps 1 to
    dark, 2 to light and 0 ("no preference") or anything else to no system
    scheme. `App::run` waits up to 500 ms for that first read so the first
    window opens in the right scheme. No session bus ends the thread at once;
    a bus without the portal service answers the read with an error, which
    counts as no system scheme and releases the start; the thread stays
    subscribed, so a portal that starts later is followed from its first
    `SettingChanged`.
  - macOS, Windows: `ActiveEventLoop::system_theme()` in `can_create_surfaces`,
    before the first window, and `WindowEvent::ThemeChanged` after (rinch sets
    no per-window theme, so a window's theme is the system's). winit's
    Wayland and X11 backends answer `None` and send no such event, hence the
    portal. The portal reader runs on Linux and the BSDs (the `freedesktop`
    cfg, #3723), whose desktops run the same portal.
  - Android: `Configuration::ui_mode_night` at `InitWindow` and on every
    `ConfigChanged`.
  - Web (`color_scheme/web.rs`): `matchMedia("(prefers-color-scheme: dark)")`,
    read on first use and followed through its `change` event. The browser
    evaluates the media query and `light-dark()` itself; this feeds only the
    getter and the theme.
  - Embedding hosts and tests: nothing is read; `set_system_color_scheme` is
    the seam.
- **Theme following is opt-in.** `follow_color_scheme` is off by default, so a
  theme stays as `dark_mode` says; the media query and `light-dark()` follow
  the system by default, as in Chrome.

Tests: `rinch-dom/tests/it/color_scheme_3277_tests.rs` (the media query,
`light-dark()` under each `color-scheme`, system colours, every kind of sheet
restyling, the same scheme again restyling nothing),
`rinch/tests/color_scheme_3277.rs` (the system scheme and the override
reaching a running window, the getter, an owned and the slot theme following;
its own binary, as the scheme is process-wide), the portal reader against a
fake portal on a private bus (`color_scheme/portal/tests.rs`: version 2,
version 1, no portal) and `color_scheme.rs`'s unit tests.

### Theme System (optional)

Enable with `features = ["theme"]` for the theme system inspired by Mantine.

Theme is configured at the runtime level using `ThemeProviderProps`:

```rust
use rinch::prelude::*;
use rinch_core::element::ThemeProviderProps;

#[component]
fn app() -> NodeHandle {
    rsx! {
        div { style: "color: var(--rinch-primary-color);",
            "Uses theme CSS variables"
        }
    }
}

fn main() {
    let theme = ThemeProviderProps {
        primary_color: Some("cyan".into()),
        default_radius: Some("md".into()),
        dark_mode: false,
        ..Default::default()
    };

    App::new(app)
        .title("Themed App")
        .size(800, 600)
        .theme(theme)
        .run();
}
```

ThemeProvider generates CSS variables:
- Colors: `--rinch-color-{name}-{0-9}`, `--rinch-primary-color`
- Spacing: `--rinch-spacing-{xs,sm,md,lg,xl}`
- Radius: `--rinch-radius-{xs,sm,md,lg,xl}`, `--rinch-radius-default`
- Shadows: `--rinch-shadow-{xs,sm,md,lg,xl}`
- Typography: `--rinch-font-size-{xs,sm,md,lg,xl}`, `--rinch-font-family`
- Semantic: `--rinch-color-body`, `--rinch-color-text`, `--rinch-color-dimmed`
- Variant (#2879): `--rinch-color-{name}-light{,-hover,-active,-color,-color-strong,-text}`
  and `--rinch-primary-color-light…`, written per scheme by `push_variant_tokens`
  in `crates/rinch-theme/src/css.rs`; plus `--rinch-color-focus-ring` and
  `--rinch-color-mark`

**A component's tint should be a scheme token, not a palette shade** (#2871, #2879).
`-0`, `-1`, `-2` and `yellow-2` are near-white in both schemes, because the palette
does not flip; a rule that names one paints a pale slab in the dark scheme. The
light scheme's token values are exactly the shades the rules used before, so a move
onto them changes nothing there: `crates/rinch/tests/it/light_variants_dark_scheme_2879.rs`
compares every light-scheme sample with a swatch of the old shade, and checks the
dark scheme's fills are dark, its text reads (4.5:1) and rest, hover and active
stay three colours.

**Text on a filled colour is a contrast token, not `white`** (#2208).
`generate_css_variables` writes `--rinch-color-{name}-contrast` (from shade 6)
and `--rinch-primary-color-contrast` (from the primary shade), each
`rinch_theme::contrast_text` of the hex: black above relative luminance 0.45,
else white. The threshold was picked so the default palette keeps today's
text (white everywhere but yellow and lime, Badge's old `#000`); Chrome's own
midpoint (~0.2) would have flipped blue. A component with a `color` prop writes
`{prefix}-color` and `{prefix}-contrast` inline through
`color_utils::accent_vars` (Button through `style_string`'s
`--rinch-button-color-contrast`), and its rule reads
`var({prefix}-contrast, var(--rinch-primary-color-contrast))`. Alert's yellow
keeps its `yellow-9` text. Each use carries a literal fallback (`var(--rinch-primary-color-contrast, white)`, `black` for Badge's yellow/lime), so a document with the component sheet and no theme paints what it painted before (the `css_hook_760`, `decorative_pseudo_773` and `overlay_animation_audit` shell tests load it that way). Pinned by `crates/rinch/tests/it/filled_contrast_2208.rs`
(yellow primary reads 4.5:1 in both schemes; the default theme still paints
white).

**The component sheet can be layered or left out** (#2208).
`ThemeProviderProps::component_styles` (`rinch_core::ComponentStyles`) reaches
`generate_theme_css_string`, which hands the theme CSS to
`rinch_components::compose_theme_and_component_css`: `Unlayered` concatenates
(the default, unchanged), `Layered` wraps the theme in `@layer rinch-theme` and
the components in `@layer rinch-components` after a `@layer rinch-theme,
rinch-components;` statement, `Off` returns the theme plus
`styles::generate_chrome_styles` (menu bar, borderless window, context menu:
the shell reserves `MENU_BAR_HEIGHT` from the bar's rules). The bare-focus scan
(`rules_have_bare_focus`, `style_resolution/author_sheets.rs`) recurses into every rule
with children (`CssRule::children`), so the theme's `:focus-visible` ring
inside `@layer rinch-theme` still makes nodes focus-sensitive; it used to look
only inside `@media` and `@supports`, and under `Layered` no ring painted. Stylo 0.22's servo
build parses and cascades `@layer` (see `crates/rinch-dom/tests/it/style_and_selectors/style_sheet_order_2694_tests.rs`).
The base styles must be layered with the components: their unlayered
`button, input, select, textarea { color: inherit }` would otherwise outrank
every layered component colour. Pinned by `crates/rinch/tests/it/component_layers_2208.rs`
(layered paints like unlayered; a `button` rule outranks only the layered sheet;
`Off` has no fill).

**The base styles can be left out** (#3191). `ThemeProviderProps::base_styles`
(`rinch_core::BaseStyles`): `Global` (the default) writes the theme as
`generate_theme_css`, the variables then `generate_base_styles`; `Off` writes
`rinch_theme::generate_island_css`: the `:root` block of custom properties
without its one other declaration, `color-scheme`, which goes on
`RINCH_MARKUP_SELECTOR` (`[class^="rinch-"], [class*=" rinch-"]`) instead,
and without the `prefers-reduced-motion` rule `generate_css_variables` writes
after it (it matches `*`). A `color-scheme` on `:root` is the page's: a
light island turned a dark host's form controls, scrollbars and canvas light.
Scoped to rinch's markup, the components' native parts (scrollbars, a field's
caret and selection) still follow the theme's scheme, as their
`--rinch-*` colours do. The same rule names the full-page root
`WebDocument::new` creates, `RINCH_ROOT_SELECTOR` (`[id="rinch-root"]`, an
attribute selector so it stays at (0,1,0) like the class form), so app markup
with no `rinch-` class of its own under a full-page `mount` takes the theme's
scheme (#3195); an island adopted with `mount_into` sets no id on its host,
whose scheme stays the page's. Three base rules the components are designed
against are kept on rinch's markup (#3194): the border-box reset (with
`::before`/`::after`), the focus rules `Theme::focus_ring` asks for, and the
reduced-motion rule when `respect_reduced_motion` is set, each with the
selector `:where(RINCH_MARKUP_SELECTOR)`, so it has the specificity of its
page-wide form (`*` is (0,0,0), `:focus-visible` (0,1,0)) and a component
rule beats it as before. `generate_base_styles` and the island share their
writers (`push_border_box`, `push_focus_rules`, `push_reduced_motion`), the
page-wide form passing `*, *::before, *::after` and an empty focus scope, so
`Global`'s output is byte for byte what it was. The bare-focus scan counts
`:where(…):focus-visible` as bare (its anchor is inside `:where()`), so the
ring restyles on a focus change. It is for an
island in a page with its own stylesheet (`docs/src/guide/wasm.md`, "An island
on a page you did not style"): the theme `<style>` is appended to `<head>` after
the page's sheets, so a base rule replaced the page's rule of the same
specificity (body colour, heading margins, link decoration, colour scheme).
With `Off` the sheet declares nothing on the page: its one page-level rule is
`:root` with custom properties only, and every other rule is rinch-scoped.
Pinned by `crates/rinch/src/theme_css/tests.rs` (every declaration of a rule
that is not rinch-scoped is a `--*` property, under `ComponentStyles::Off`
and `Layered`, both schemes; the scheme rule is rinch-scoped; the border-box,
outline and transition rules are there and scoped). Its reader
(`theme_css/tests/reader.rs`) splits a selector into compounds and
combinators and asks whether the subject is a rinch element or inside one: a
marker under `:not()`/`:has()`, in an `:is()`/`:where()` list with a
page-level argument, or on a sibling (`.rinch-a + p`) scopes nothing; it reads
into every group rule (`@media`, `@supports`, `@layer`, `@container`,
`@scope`, `@starting-style`, `@document`), and a rule inside `@scope (…)` is
judged by its own selector, erring towards flagging (#3195).
Also pinned by `crates/rinch-theme/src/css.rs`'s `island_css_*` tests (the
exact island text; the focus rules follow `focus_ring`),
`crates/rinch/tests/it/base_styles_off_3194.rs` (a `TestApp`: the text
input's field is border-box and the same size under `Off` as under `Global`,
an app `div` with no rinch class stays content-box, and Tab draws the 2px ring
on a `Button`), and `crates/rinch-web/tests/it/document/island_base_styles_3191.rs`
(a dark page's computed root `color-scheme` and `font-size`, `input` scheme
and sizing, body, `h1` and link styles are unchanged by an `Off` island and
changed by a `Global` one; the island's `rinch-` element gets the theme's
scheme; a plain element in `#rinch-body` under `WebDocument::new` gets the
theme's scheme while the page's stays dark).

**Generic font families are repaired on Android** (`crates/rinch-dom/src/fonts/repair.rs`,
issue #322). fontique maps the `monospace` slot to the literal name `"monospace"`,
which `/system/fonts` is not indexed under, so the slot is empty and `<code>`,
`<pre>` and the whole default `font_family_monospace` stack render proportional.
Build font contexts with `rinch_dom::fonts::new_font_context()` — never
`parley::FontContext::new()` — so every context resolves a stack identically;
the document's, the hit-test one, and the input hit-test one must agree glyph for
glyph or a tap lands on the wrong character. The repair fills `monospace`,
`ui-monospace`, `ui-sans-serif` and `ui-serif` only where the platform left them
empty; `ui-rounded` and `fangsong` are deliberately left alone (Android has no
face for either).

**The system fonts are scanned once per process** (#2467). fontique lists every
installed font when a collection with system fonts is created (about 250 M
instructions for 1,328 fonts on one machine), and an app's start-up builds at
least two contexts, the document's and the hit-test one. `new_font_context`
clones one untouched `Collection`, made the first time: a clone shares the
system fonts (fontique keeps them behind an `Arc`) and copies everything else,
so registered fonts, the generic slots and the fallback cache stay per context.
`rinch_dom::fonts::system_font_scans()` counts the scans, and
`app/tests/font_scan_2467_tests.rs` pins one per start-up. The hit-test context
stays a context of its own: it is used while the document is borrowed.

**Refreshing the shared scan** (#2486). `rinch_dom::fonts::refresh_system_fonts`
scans again (blocking; it holds no lock a context build waits on while it
scans), replaces the template, and bumps `system_fonts_generation()`. Live
contexts are **rebuilt, not patched**: fontique cannot swap a collection's
system part, and a rescan gives every system family a new `FamilyId`, so the
generic slots (the #322 repair, `FontDefaults`, a face's claim) must be made
again from the new ids. `RinchApp` records the generation before building its
contexts; `system_fonts_owed()` is in both "anything to do?" predicates
(`has_dirty_nodes`, `has_pending_layout`), and `resolve_and_repaint` starts with
`adopt_refreshed_system_fonts`: `rebuild_font_context` on the hit-test and the
document context (which also clears the thread's `STACK_CACHE` and
`SYSTEM_MATCH_CACHE`), the app's `pending_fonts` registered again on both,
`note_fonts_registered` (font-metric cache from #2439, text controls #1177,
every IFC root and text leaf), a full repaint, and a bypass of the resolve
short-circuit (only `layout_dirty` is set). Triggers: `rinch::font::
refresh_system_fonts()` (scans on a thread, then an empty
`dispatch_main_callback` wakes the loop), and on Linux the watch in
`system_font_watch.rs`, started by `App::run` with `DEFAULT_SYSTEM_FONT_WATCH`
(5 s) unless `watch_system_fonts` was called.

**The watch never makes the start-up scan** (#2774). It used to take its
first paths from `system_font_paths()`, which scans when nothing has: the
watch thread, started by `App::run` before the window, usually got to the
template first and made the process's one scan there (252.6 M instructions in
deskrinch's profile, 43% of its start), while the first document's
`new_font_context` waited on the `TEMPLATE` lock. It was not a second scan
(`system_font_scans()` was 1), but it put the scan on a thread that races the
window's start, so start-up profiles came out at two levels. Now the watch
takes `system_font_paths_once_scanned(1 s)`, which waits on a `Condvar`
(`SCANNED`, notified by every scan) and never scans; between waits it looks
whether it was stopped. The scan stays on the thread that needs the fonts, and
the watch's baseline is that scan's path lists and the inotify arms. A font
installed between the start-up scan and the first arm is seen at the next
change, as before. (Measured with #2773: next paragraph.) Pin: `crates/rinch/tests/system_font_watch_2774.rs` (the
watch started first scans nothing, then sees an install), beside
`system_font_watch_2537.rs`.

**The generic families are resolved after the first frame** (#2552 stage
2, `rinch/src/font_warmup.rs`, `rinch_dom::fonts::warm_generic_families`). A
glyph the first families of a stack lack (a menu's `✓` or `▸`) makes parley's
`select_font` walk the generic list family by family until one has it, and
the first `family(id)` of each is fontique's `family_uncached`, an
`FcFontSort` over every installed font (1–4 ms each). fontique keeps the
answers in the `SystemFonts` behind the scan's `Arc<Mutex>`, so they are
paid once per process, but on the UI thread of whichever document needs
them first: deskrinch's first panel menu took 80–560 ms to show, 121
`FcFontSort` calls (counted with a gdb breakpoint) and nothing else of note.
After the first presented frame of any window (`window_presented`, from the
`RedrawRequested` arm) a `rinch-font-warmup` thread builds a collection as a
document's (the UI thread's `FontDefaults` passed in, so the app's own
`serif`/`sans-serif` head their slots, and the families `standard` names
are looked up too) and asks `family` for every id of the `sans-serif`,
`system-ui`, `serif` and `monospace` lists (249 families on a 578-family
host). Measured with a no-text app (`[PERF] font warm-up: …`, thread CPU
from `CLOCK_THREAD_CPUTIME_ID`): 0.5–1.2 s wall, 250–670 ms of thread CPU,
about 1 MB of RSS kept afterwards (38.6 MB against 37.6 MB with it off). An
app with no text still pays it: its first document makes the scan. A
windowless app presents nothing and never warms up after a first frame (its RSS stayed at
33 MB with or without the warm-up): a notification daemon's first popup pays the walk unless
it shows a window first. The longest single look-up, about the longest a
document waits for the lock meanwhile, was 2–14 ms. It never scans (none yet: it answers 0), and
each lookup takes the lock for itself alone with a 1 ms pause after it: the
lock is not fair, and without the pause the warm-up took it back at once
while a tooltip opened at start-up waited 260 ms (seen on RADV). It runs once
per process; `App::font_warmup(FontWarmup::Off)` turns it off, and
`FontWarmup::AtStart` starts it in `App::run` (`font_warmup::app_started`,
after the font defaults are set) instead, for a windowless app or a hidden
main window: the thread then makes the scan itself when no document has
(`new_font_context`), and its `[PERF]` wall time includes that scan. Pin:
`at_start_the_warm_up_runs_with_no_window_2552`. A
refresh (#2486) gives the families new ids and is not warmed again. Pin:
`rinch-dom/tests/font_warmup_2552.rs`.

**rustix reads the aux vector through libc** (#3016). The warm-up's
`thread_cpu` (only for the `[PERF]` line and its `tracing::debug!` twin) was
the process's first rustix `clock_gettime`, which looks up the vDSO in the aux
vector. rustix 1.x reads that vector with `prctl(PR_GET_AUXV)` unless told
otherwise; Valgrind passes the prctl to the kernel, which answers with the real
process's vector, whose `AT_SYSINFO_EHDR` is the host's vDSO, unmapped in the
guest. So under Callgrind and Memcheck every rinch app died once the warm-up
started: SIGSEGV in `rustix::backend::param::auxv::check_elf_base` on any
thread, or Callgrind's `threads.c:247` signal assertion where a handler caught
it (deskrinch). It was not the warm-up thread as such: `clock_gettime` on the
main thread, or `rustix::param::page_size`, dies the same way, while libc's
`clock_gettime` and `getrusage(RUSAGE_THREAD)` run. rinch's rustix dependency
(`crates/rinch/Cargo.toml`) now has `use-libc-auxv`: glibc's `getauxval`
returns the vector Valgrind built. Features unify, so it covers every rustix
1.x user in the process (calloop, polling, wayland-backend, x11rb). Keep it
when the dependency line is touched. Pin:
`font_warmup::tests::the_warm_up_runs_under_valgrind_3016`, which runs the
at-start pin above under both tools; it skips without valgrind, except in CI's
`test (unit)` shard (`RINCH_REQUIRE_VALGRIND=1`, valgrind installed). An app
measured under Callgrind that wants the warm-up's own work out of its counts
sets `App::font_warmup(FontWarmup::Off)`; the measurement itself no longer
needs turning off. rinch-bench drives `RinchApp` directly, never
`RinchRuntime` or `App::run`, so its benchmarks start no warm-up thread.

What it leaves per document (measured with `perf` and gdb on the popup menu,
release, about 1.5–3 ms of a 4–6 ms software popup): `SystemFonts::fallback`
is not cached across collections (a new collection's `data.fallbacks` starts
empty), so each new document pays an `FcFontMatch` per script it falls back
for, two for the menu; and each document's `SourceCache` maps the files of
the fonts its walk opens (about 20 for the menu) and unmaps them when it
goes. Sharing either across documents would need fontique's shared modes
(which share registered fonts and generic slots too) or a fork change.

**The text settings read on the shared scan** (#2773). On Linux
`rinch::text_rasterization` reads the OS's text settings (antialias, hinting,
hintstyle, rgba, lcdfilter) as fontconfig's match for `sans-serif`. It used to
do that on a `rinch-text-settings` thread started by `set_text_rasterization`,
racing the first frame, and the thread loaded **two** configurations with
their fonts: its own (`FcInitLoadConfigAndFonts`, 46.5 M instructions on Joe's
machine, 45.5 M in deskrinch's profile), and the process's current one, which
`FcDefaultSubstitute` loads on first use to take its defaults from
(fontconfig 2.15 and later, 45.9 M); 102.7 M for the thread in all. It now
asks the configuration the shared scan was made with
(`rinch_dom::fonts::system_render_properties`, parley-fork's
`Collection::system_render_properties`; fontique made it with
`FcInitLoadConfig` and `FcConfigBuildFonts`, which is what
`FcInitLoadConfigAndFonts` does) and default-substitutes with that
configuration too (`FcConfigSetDefaultSubstitute`, found at run time): the
same match on a configuration made the same way from the same files, so the
same answer, for 8.8 M instructions. The fork's `system_family_match` takes the
same default substitution, so it no longer loads the current configuration
either the first time a `FontDefaults` family is looked for among fontconfig's
substitutes. A configuration without its fonts (`FcInitLoadConfig` alone)
cannot give the answer: `FcFontMatch` then matches nothing, and `target="font"`
rules test the matched font (Ubuntu's `20-unhint-small-dejavu-sans.conf` tests
`family` and `pixelsize`; KDE writes its settings as such rules).

There is no thread now. The read is made by the painters' policy source on
the first glyph run (`rinch_dom::paint::text_rasterization::thread_policy`),
after that thread's document has laid its text out over the scan, so the
first frame draws with the OS's settings, nothing is drawn with defaults
first, and nothing races it. Measured (Callgrind to the first softbuffer
present, release, software renderer, headless sway, three runs each, together
with the watch change above): `hello-rinch-dom` 483.8 M -> 390.5 M,
`wayland-wallpaper` (layer shell) 526.0 M -> 432.7 M. Pins:
`text_rasterization::tests::
the_read_on_the_shared_scan_is_the_read_on_a_configuration_of_its_own_2773`
(the old read, kept as `fontconfig_oracle`, against the new one, on the host's
own configuration) and `crates/rinch/tests/text_settings_2773.rs` (a private
configuration whose `target="font"` rule tests the matched family, every
value distinct).

**A late registration** (`RinchApp::register_font_data` / `register_app_font`
after the mount, #2749) calls `note_fonts_registered` on the live document too,
which ends by naming the root in `dirty_nodes`. Before that, nothing was dirty
after it: the desktop loop (`has_dirty_nodes`) did not wake and
`resolve_and_repaint` short-circuited, so the layout the call had invalidated
never ran, the software frame kept its pixels and the GPU frame came back
`Unchanged`, and text already on screen stayed in the old face. The embed
`build_scene` path repaints in full and was not affected. With the frame run,
the re-shaped IFC roots and text leaves name their own damage (a partial frame
covers them); the system-font refresh above repaints in full anyway. Pin:
`crates/rinch/src/app/tests/late_font_2749_tests.rs` (software pixels against a fresh
app, before and after a later partial frame; the GPU frame's rects).

**Which characters draw no ink** (`rinch::font::inkless_chars`, core in
`rinch_dom::ink`, #3148). One registration path: `PendingFont::register_on`
(`crates/rinch/src/font/registry.rs`, moved out of `RinchApp`) puts a face on
every context — each document's, the hit-test one, and the query's. An app's
`pending_fonts` is an `AppFontList`, which also records each face in the
process's `FontRegistry` (`REGISTRY`) and takes them out when it drops, so owned
bytes still die with their app (#2101); the drop also clears the query's cached
context. It records the creating thread's `FontDefaults` (set before any app is
made) per app, and takes them out on drop: a query answers with the defaults of
the most recently made live app, so a dropped app's never answer. The registry
also holds the query's context behind a `Mutex` (parley's `FontContext` is
`Send`): `new_font_context` plus the distinct faces in order, rebuilt when the
faces' generation, the system-font generation or the defaults change. A test
makes its own `FontRegistry` (`AppFontList::new_in`), since every `RinchApp`
any test makes joins the process's. It shapes with `parley_text_family` (stack
finishing, #1204's emoji stack) and reads each glyph through skrifa.

A glyph is inked only if **every painter compiled in that can draw it draws
ink**, and each painter is asked through its own code where it can be
(`rinch_dom::ink::painters`). Every verdict can only take ink away: a glyph a
painter cannot be asked about, or could not rasterise, is inkless, because
the caller (Postrinch's rule field) refuses inkless characters, and a false
"inked" would let hidden text through. Two review rounds of #3150 found a copy of the
painters' source choice that had drifted (COLRv1 under swash, an sbix `dupe`),
and the shared code then showed a third (a byte-aligned CBDT mask, which Vello
skips). **Vello:** the fork's `GlyphSources::get` (COLR, else the bitmap
`glyph_for_size` picks for the run's font size, else the outline) and
`bitmap_image` (`None` where `draw` skips a bitmap), which `DrawGlyphs::draw`
itself calls (joeleaver/vello-fork#15; the fork's `glyph_source::tests` pins
that `draw` follows `get`). **The software painter** (swash, every desktop
build, and the Vello painter's atlas for a face without colour tables, as
`GlyphAtlas::face_has_color` decides): the glyph is rasterised through
`GlyphAtlas::lookup` on a private atlas, the painters' own entry to
`rasterise`, and has ink if every mask has a pixel of ink
(`ink::tests` pins that this matches what `TinySkiaPainter` paints, glyph by
glyph, in every variant). **Ink is a pixel of at least 32/255** (about 1/8
opacity; `ink::painters::MIN_INK_ALPHA`, one constant every check reads: the
software masks' coverage and alpha, the bitmaps Vello decodes, the bound on an
outline's coverage under Vello, and the brush alpha `ink/colr.rs` vouches
for). Until the fourth review of #3150 it was any non-zero alpha, so a glyph
that drew only a trace (a layer at 1/255, an outline a tenth of a pixel wide)
counted as ink. `Looked::Failed` (swash failed, or the COLR painter's `Colr::OverLimit`
past its 1024² pixel cap or 64 MiB byte budget) is "could not judge" and so
inkless. **COLR (v0 and v1)** is never read from the table any more: the
third review of #3150 found the table model ignored transforms, composites
and clip intersection (a `clear` composite, a `PaintScale(0, 0)`, a clip box
missing its clip glyph were all "inked"). A COLR glyph is judged by the
software COLR painter's pixels (#3151, through `lookup`, whether or not
swash draws that face in the build). Vello's COLR drawing departed from the
spec until #3153 (blend modes as source-over, mirrored sweeps, an
untransformed `fill` rectangle). It follows the spec now, and its pixels
are held to Chrome's (#3592), but it is not modelled in general.
`ink/colr.rs` only vouches that Vello inks every pixel the software painter
inks (#3565, whose module docs give the argument), for graphs made of finite
transforms, finite clip boxes, clip glyphs with a drawable outline,
`fill_glyph`s and bare `fill`s whose brush is uniformly visible (every stop
at least 32/255 as Vello resolves the palette, the entry's alpha times the
paint's; a fainter brush could only reach ink together with others, which is
not modelled; a linear gradient with distinct ends, a radial one whose
circles nest, a sweep with finite angles, an invertible brush transform)
or invisible to both, and composites in a mode whose result has ink wherever
its source or backdrop has (`src_over`, `dest_over`, `plus`, every blend
mode), keeps one of them (`src`, `dest`, `src_atop`, `dest_atop`) or clears
both, nested no more than two composites (4 layers, Vello's
`BLEND_STACK_SPLIT`: a blend layer spills in every tile of its bounds, which
for a glyph with no clip box is the whole window) and 8 clips and layers
deep: every COLRv0 glyph and
the usual COLRv1 emoji shapes. `src_in`, `dest_in`, `src_out`, `dest_out`
and `xor` (which multiply or subtract alphas), a deeper graph (Vello's blend stack outgrows its buffer
and the frame is not drawn) or a mixed brush is not
vouched for, and the glyph is inkless; a glyph skrifa cannot paint (a cycle, a
paint that does not read) is no colour glyph to either painter, which both
draw its outline (#3155), so it is judged by its outline; so is every COLR glyph in a build
without `glyph-atlas` (no software painter to ask). **Sizes:** a strike is
taken from just above the next smaller ppem up to its own, so the glyph is
asked at 16px, at every strike ppem either painter reads (and each bitmap's
`ppem_y`, which `glyph_for_size` also compares), above the largest, and, for a
COLR glyph, at 512px (`COLR_CAP_SIZE`: the COLR painter's caps grow with the
size). That covers each painter's choice of source at every size, not how a
source scales between those sizes (a faint, sparse bitmap averaged down can
round to nothing; a COLR graph above 512 device px can pass the caps). Swash
is asked hinted and not at all four sub-pixel buckets for an outline, at the
four buckets only for a COLR glyph (never hinted), and once for a colour
strike's bitmap (drawn from the size alone); no darkening or synthesis, grey
masks. Blank at any of them is blank. Ink on Vello's source: a pixel of the
decoded image of at least that alpha, placed at a finite scale (a strike
claiming 0 ppem is not), and an outline whose box can cover a pixel to that
alpha at the size asked (`min(w, 1) * min(h, 1)` in pixels bounds an
area-coverage rasteriser). The box is an upper bound, not the coverage: an
outline enclosing no area inside a large box passes it. With `glyph-atlas`
swash's mask decides; without it the box is the only outline check and such
a glyph is "inked", a documented limit of builds without the software
painter. **Per character** (`ink/drawn.rs`): a default-ignorable is inkless
(harfrust hides it). The units judged are parley's clusters (a ligature's
clusters together), joined where a hidden ignorable joins them, and their
glyphs exclude the ones standing in for hidden ignorables. Those are found
by shaping the run again with harfrust with `REMOVE_DEFAULT_IGNORABLES`. The
inputs are parley's, read where parley reads them: the run's text with the
rest as context, monotone-characters clusters, the run's face, size and
direction (its bidi level), its style's locale as the language, and a shaper
instance from its synthesis's variation settings; `inkless_chars` sets no
features, `font-variation-settings` or letter spacing, so parley adds none.
The script is parley's segment script, resolved over the whole text, read
with the fork's `Run::script` (Parley Fork item 27, #3157). Before that
harfrust guessed it from the run's own characters, which differs for a run
of characters with no script of their own (parley gives them the script
before them): in a face with lookups under one script, such a run (a digit
and a selector at their own bidi level after Arabic, `Rinch Ink Test
Script`) shaped differently, nothing was set apart and the digit was
reported inkless. The flag
deletes exactly the glyphs harfrust would replace with the space glyph and
nothing else. The same shaping without the flag must equal what parley
drew per unit (glyphs compared as a multiset: parley gathers an RTL unit's
clusters in visual order), and each flagged cluster must be whole unflagged
clusters less only space glyphs; otherwise (a newline parley elides) the
run's units are parley's with nothing set apart, which only judges more
strictly. The checks walk each tiling once (`drawn::Walk`), so a run costs
time linear in its clusters; gathering
each flagged cluster by a search from the run's start was quadratic, and a
100,000-character line took seconds (`setting_apart_is_linear_in_the_clusters`
counts the steps). A unit with no glyph left is inkless. A unit of
one non-ignorable character whose ignorables were all set apart (one glyph
each) is inked if any glyph left has ink. Any other character needs every
glyph left in its unit inked and its own glyph through the face's cmap
(`.notdef` where unmapped). The fifth review found the earlier rule, which
passed over "the space glyph at zero advance" once per default-ignorable
character, unsound: a face whose cmap14 maps `a` + U+FE00 to an empty,
zero-advance space glyph drew nothing for `a` and the rule skipped that
glyph as the selector's (`Rinch Ink Test Vs` pins it, with the GSUB form
`b` + U+200D and a joiner substituted to an inked glyph beside a blanked
base). Left open, and documented: a ligature that draws ink but none for one
of its characters (`ab` drawn as `a` alone), which no table can tell; the
faces are the system's and the app's, so typed text cannot add one. Off the UI thread it sets the
app's defaults on the calling thread for the call (`AdoptedDefaults`) and
restores them, because `finish_stack` and `new_font_context` read the
thread-local ones. Pins:
`crates/rinch-dom/tests/it/text_and_fonts/inkless_chars_3148_tests.rs` (generated
faces, `assets/fonts/ink-test/make_fonts.py`: COLRv0 and COLRv1 glyphs, CBDT
PNG, 0 ppem, and bit- and byte-aligned mask strikes, sbix strikes and a
`dupe`, glyphs at 31/255 and 32/255 and a tiny outline, and a face whose
`ccmp` blanks a base before a mark, and #3157's face whose `ccmp` acts under
the `arab` script only; and #3151's `colr-test` face),
`crates/rinch-dom/src/ink/tests/faint.rs` (each painter's half on both sides
of the threshold), `crates/rinch-dom/src/ink/tests/colr_glyphs.rs`
(each COLR verdict, a refused raster, the 0 ppem strike) and `crates/rinch/src/font/ink/tests.rs`
(an app's face, off thread, gone with the app; the rebuild after a face is
pushed; adopting and restoring defaults; a dropped app's defaults). Not on the
web: the browser's glyphs are not readable.

**The watch (#2537)** is kernel notification, not polling. Its paths are the
scan's own: `rinch_dom::fonts::system_font_paths()` reads fontique's
`Collection::system_font_paths` (parley-fork, `FcConfigGetConfigFiles`,
`FcConfigGetConfigDirs`, `FcConfigGetFontDirs` of the configuration the scan
was made with), so the watch loads no configuration of its own. Before #2537 it
did (`FcInitLoadConfigAndFonts`, 45.3 M instructions five seconds after start)
and then `stat`ed every path every 5 s (wake-ups 0.09 -> 0.33 per second in
deskrinch's idle panel). `system_font_watch/inotify.rs`, through `rustix`
(already in the Linux graph; no `unsafe`):

- inotify (`CREATE | DELETE | MOVED_FROM | MOVED_TO | CLOSE_WRITE`, and
  `DELETE_SELF | MOVE_SELF`) on each existing font directory and included
  configuration directory, and on the directory of each configuration file for
  that file's name only, so an editor's rename-over is seen;
- a missing directory (a configured `~/.local/share/fonts`) through its nearest
  existing parent, for the making of the next path component only;
- fontconfig's `.uuid` in a font directory is no change (a scan writes it);
  a queue overflow, or a watch the kernel dropped (`IGNORED` not of the watch's
  own removal), is one.

The thread sleeps in `poll` on the inotify descriptor and an eventfd that
`set` writes (so `watch_system_fonts(None)` ends it at once). On a change it
waits the interval for more (the debounce), rescans, wakes the loop, and arms
again from the new scan's paths: a new subdirectory, a directory made where
one was missing, or one removed and made again is followed. Re-arming keeps
the descriptor of a directory still wanted, so an event queued during the
rescan is still read. On Linux the interval is that debounce, not a period:
nothing wakes the thread on a timer. Not done: macOS
(`kCTFontManagerRegisteredFontsChangedNotification`) and Windows
(`WM_FONTCHANGE`) notifications; apps call the refresh there.

**Registered font data fills only empty generic slots, by its own class**
(`rinch_dom::fonts::fill_empty_generics` / `classify_face`, #2102). Data that
declares nothing — `RinchApp::register_font_data`, the embed's
`RinchContextConfig::fonts` and `register_font` — used to be *claimed* for
`sans-serif` and `system-ui` (`claim_generic_families`, a prepend), so the face
registered **last** headed the slot: a game's script face took over every
`sans-serif` element. Now each registered family is classified from its own
tables — color tables (`COLR`, `CBDT`, `sbix`, `SVG `) → display (Noto Color
Emoji declares `isFixedPitch` 1 and PANOSE proportion 9); no `A` and no `a` in
the cmap → display (icon and symbol fonts, which declare no class);
`post.isFixedPitch` → monospace; OS/2 IBM class 1–5/7 → serif, 8 → sans,
9/10/12 → display; else PANOSE family 2 (proportion 9 → monospace, serif style
2–10 → serif, else sans), family 3–5 → display; unclassified → sans. The class
names a plain generic and its companions (`FaceClass::generics`: `sans-serif`
with `system-ui` and `ui-sans-serif`, `serif` with `ui-serif`, `monospace`
with `ui-monospace`), and they are filled **only when the plain slot is
empty** (platform map included), each companion only where it is empty too.
A display face fills none. The companion rule matters on a desktop:
fontconfig maps the plain generics and `system-ui` but no `ui-*` one
(fontique `backend/fontconfig.rs`), and the #322 repair runs on Android only,
so filling an empty `ui-monospace` changed the face of the theme's monospace
stack, which starts with `ui-monospace` (review of PR #2122). So on wasm the
first sans text face is `sans-serif` for good, and on a desktop data changes
no generic slot at all (`registering_data_changes_no_generic_slot_on_a_desktop`
compares every `GenericFamily::all()` slot in both contexts).
An explicit claim (`AppFont::sans_serif`, `with_generics`) still prepends. The
pins are in `crates/rinch/src/app/tests/font_tests.rs` (bare no-system-fonts
contexts, plus the desktop shape against the platform's map),
`crates/rinch/tests/main_thread/embed_fonts_2101_2102.rs`, `rinch-dom`'s
`fonts::repair::tests::data_fill` (the emoji fixture, and a symbol face cut from it)
and, in Chrome, `tests/it/embed_web_fonts_2102.rs` (in both CI wasm embed steps);
their text fixtures are Inter with its `name` table and class rewritten
(`crates/rinch/tests/support/font_variants.rs`).

**A font stack is resolved as Chrome resolves it: alternates, then the default
font** (`rinch_dom::fonts::parley_font_family`; #1198, #2250, #2255). **Every**
parley layout rinch builds takes its family from `parley_font_family` (twelve
sites across `rinch-dom` and `rinch`;
`missing_family_fallback_tests::no_source_builds_a_parley_font_family_by_hand`
fails on a new site that builds a `FontFamily::Source` itself). An empty stack
is `sans-serif`. Otherwise:

- **A missing named family is replaced, in place, by its Blink alternate** where
  that is installed (`alternate_family_name`, Blink's `AlternateFamilyName`):
  Helvetica↔Arial, Times↔Times New Roman, Courier→Courier New, and Courier
  New→Courier except on Windows. Not fontconfig's best match: `fc-match
  Helvetica` is Nimbus Sans on the #2250 host (165.77px), and Chrome drew Arial
  (166.53px).
- **…or by fontconfig's substitute, where Chrome accepts it** (#2336;
  `resolve_family`, `system_substitute`, `metric_compatible`). The order is
  Blink's: the name, else the system's acceptable match for the name, else the
  alternate, else the alternate's acceptable match (Blink asks for the alternate
  only when the font manager returns nothing for the name, and on Linux that
  manager is Skia's `SkFontConfigInterfaceDirect`). The query is fontique's
  `Collection::system_family_match` (parley fork): the pattern Skia builds
  (family, `FC_SCALABLE`, the SFNT wrapper, `FcConfigSubstitute` +
  `FcDefaultSubstitute`), its first family after substitution, and the names of
  `FcFontMatch`'s font. A match is accepted (Skia's `isAcceptableMatch`) when
  one of its names is that first family, the name itself, or in the name's
  class of Skia's `kFontEquivMap` (`METRIC_COMPATIBLE`: Arial/Arimo/Liberation
  Sans, Times New Roman/Tinos/Liberation Serif, Courier New/Cousine/Liberation
  Mono, Symbol, the CJK classes, Cambria/Caladea, Calibri/Carlito; a name in
  two classes is judged by its first, as in Skia); `sans`, `serif`,
  `monospace` and the empty name accept anything. Measured in Chrome 156 with
  `CSS.getPlatformFontsForNode` and a private fontconfig hiding msttcorefonts:
  Arial, Arimo and Helvetica → Liberation Sans; Times New Roman, Tinos and
  Times → Liberation Serif; Courier New and Courier → Liberation Mono; MS
  PGothic → Noto Sans CJK JP; a family a rule *prepends* is used, one it
  *appends* is not; Calibri without Carlito, Carlito and Georgia fall through
  (fontconfig matched Noto Sans / Noto Serif). Not followed: Chrome checks only
  fontconfig's top match and, failing `FcFontMatch`, the first SFNT font of
  `FcFontSort`; rinch asks `FcFontMatch` only. And rinch takes an installed
  family as itself without asking fontconfig, so a configuration that replaces
  an *installed* family with a preferred one is followed by Chrome and not by
  rinch. The fork's pattern carries no weight or slant, where Skia adds the
  requested style (`fcpattern_from_skfontstyle`) before matching, so a
  configuration whose top match differs by style can be answered differently.
  And rinch looks the accepted name up in fontique (`family_by_name`, then
  fontique's own style match), where Chrome draws the matched file itself;
  the two differ only where fontique's family for that name holds other
  faces than fontconfig's match. Each name's answer is asked once per
  thread (`memoized`, keyed like the stack cache and cleared with it,
  negative answers included): one `FcFontMatch` is about 0.9 ms with 1,300
  fonts, and before the memo 100 distinct stacks of 10 missing names took
  526–877 ms against 2–3 ms on main (review of #2349). Measured by
  `rinch-bench`'s `font_stack_resolve`. `FontDefaults::system_substitutes`
  (default `true`) turns it off;
  fontique answers on Linux and the BSDs only. Past the first family that
  resolves, a name is checked in the name map alone (`family_id`, which loads
  no faces) and only a missing one is resolved: a character the first family
  lacks reaches it, and Chrome resolves every family the same way.
- **A stack that still resolves to no family** *in that font context* ends in
  the **default font**, appended **by name**: the first family of the thread's
  `FontDefaults::standard` (rinch-core, `'Times New Roman'` by default, `Times`
  on macOS — Chrome's standard font) the context has, a named family (or its
  substitute or alternate) or a generic's first face; else the `sans-serif`
  slot's first face. On a host with Liberation and no Times New Roman that is
  Liberation Serif, as Chrome 156 draws `NoSuchFont2336` there (#2336).
  Chrome drew `font-family: Oswald` in Times New Roman, 501.66px for a
  74-character line where rinch drew 547px (#2255). The default names Times
  **alone**, no `serif` after it: on a host with no Times New Roman Chrome 156
  draws an exhausted stack in fontconfig's "Sans" (DejaVu Sans, 609.94px, on a
  DejaVu-only host, by `CSS.getPlatformFontsForNode`), never its serif setting;
  `'Times New Roman', serif` gave DejaVu Serif, 618px (review of PR #2337). So
  on CI (DejaVu only) an exhausted stack is the `sans-serif` face, as before
  #2255. Why append at all (#1198): parley queries a
  cluster with the Unicode `Emoji` property — the ASCII digits, `#` and `*`
  have it, as keycap bases — against the stack and then the `emoji` generic,
  *ahead of* the script fallback, so in a missing-only stack digits were drawn
  from Noto Color Emoji at 1.245em. One face by name, not a generic: a generic
  expands to the platform's whole list, whose text faces (DejaVu Sans,
  FreeSans) cover emoji and would win them ahead of the `emoji` generic.
  **Accepted consequence:** where the appended face is DejaVu, an emoji in a
  missing-only stack is DejaVu's monochrome glyph, because a named family that
  covers an emoji draws it (below). wasm and an embed whose only faces are sans
  still end in the `sans-serif` face, as before; a context with no face at all
  appends nothing.

A stack that resolves to anything gets no default, so a theme's stack (it ends
in `sans-serif`) is never changed by it. Cached per thread by (first
`sans-serif` face, first `serif` face, stack); `set_font_defaults` clears the
cache. A context with neither generic gets its stack back as written, with no
lookup (two bare contexts would share the key, so it is not cached).
`FontDefaults` is `#[non_exhaustive]` with `with_*` builders, so a later
setting (`monospace`) breaks no caller.

**The `serif` and `sans-serif` slots are headed by Chrome's settings on a
desktop** (`apply_generic_defaults`, from `new_font_context`; not Android or
wasm). `FontDefaults::serif` (Times New Roman; Times on macOS) and
`sans_serif` (Arial; Helvetica) are moved to the head of their slot where the
family is drawn in an installed face (itself, its substitute or its
alternate, as above), the platform's families behind: Liberation Serif and
Liberation Sans on a host with Liberation and no msttcorefonts, Chrome 156's
`serif` and `sans-serif` there. Chrome's
`serif` is its setting, not fontconfig's `serif` (Noto Serif on the #2255
host, 593px against Chrome's 501.66px). A host without the family keeps the
platform's slot, so CI (DejaVu, no Times or Arial) is unchanged. A claim
(`AppFont::serif`) is a prepend made later, so it still goes first.
`FontDefaults` is per thread (`set_font_defaults`); `App::font_defaults` sets it
on the UI thread before the first document, and an embedder calls
`rinch::font::set_font_defaults` before building its context. The pins are
`fonts::stack::tests::finish_stack` and `fonts::substitute::tests::system_substitutes` (bare
contexts with stand-ins registered under the real names and, for the
substitutes, a stand-in for fontconfig's answers, so they are
host-independent), `tests/fontconfig_metric_aliases_2336.rs` (fontconfig on a
private `FONTCONFIG_FILE`: Liberation stand-ins rewritten from the bundled
Inter, the test's own alias rules, a positive control; CI is DejaVu-only, so
nothing there depends on the host) and `app_builder`'s
`font_defaults_reach_the_startup`.

**Faux bold follows Blink's two rules** (parley fork, `FontInfo::synthesis`;
#2343). A static face *registered* with the collection (every face rinch
registers: `AppFont`, `register_font_data`, embed fonts, test fonts), like an
`@font-face` face, is emboldened when the request is ≥ 600 and the face < 600
(`CSSSegmentedFontFace::GetFontData`); a *system* face when the request is more
than 200 over the face (`FontCache::CreateFontPlatformData`, fontique's old rule
for every face). Measured in Chrome 156 by canvas ink at 48px: `@font-face`
faces declared 300/400/500 are emboldened from 600 (not 599) and one declared
600 never; system Liberation Sans Regular from 601, DejaVu Sans ExtraLight from
401, IBM Plex Sans SemiBold from 801. Not followed: Blink's third rule, for a
font chosen by per-character fallback (`MatchFamilyStyleCharacter`) or the
last-resort font: request ≥ 600 and the typeface not bold.
This is the selection side (`Run::synthesis().embolden()`); painting the
embolden is the painters'. Pinned by fontique's tests,
`tests/it/text_and_fonts/faux_bold_threshold_2343.rs` (registered) and the fontconfig test above
(system).

**fontconfig: a font is in every family it lists** (parley fork, #2294).
fontique's fontconfig backend made a font's second `FC_FAMILY` name an alias of
its first, and collected a family only from fonts whose *first* name matched,
so `'Arial Black'` was Arial Regular on a host whose
`/usr/local/share/fonts/a/ariblk.ttf` lists "Arial, Arial Black" (or nothing,
when msttcorefonts' "Arial Black" copy was scanned first). The fork now makes
every listed name a family and collects the fonts that list it at any index.
Pinned by `crates/rinch-dom/tests/fontconfig_second_family_name_2294.rs`, which
runs fontconfig on a private `FONTCONFIG_FILE` holding two rewritten Inter
copies laid out as those two files (Linux/BSD only; it touches no host font).

**An emoji-presentation cluster counts each generic as its primary face**
(`rinch_dom::fonts::TextFamily`, #1204). parley shapes an `Emoji`-property
cluster against the stack and then the `emoji` generic, and a generic expands to
the platform's whole list (about 180 families on a Linux desktop), so DejaVu Sans
or FreeSans won U+1F600 / U+2B1C under `sans-serif` and under the theme's
`DEFAULT_FONT_FAMILY`. Now a cluster whose base has the `Emoji` property and
that holds U+FE0F, or one holding an `Emoji_Presentation` character and no
U+FE0E (icu grapheme clusters, `fonts::emoji_presentation_ranges`), gets a span
whose stack is the computed one with every generic but `emoji` replaced by its
slot's first family, then the `emoji` generic, then the original generics as
coverage (without that tail, 𝄞️ and Thai ก️ drew `.notdef` on this host, and so
did U+2B1C in an embed context whose emoji-capable app face was second in
`sans-serif` — review of #1270). Chrome 153
measured on this host: a generic is one face, a named family keeps its place
(`'DejaVu Sans'` draws U+1F600 in DejaVu), and a named emoji face after the
generic wins (the theme's Segoe UI Emoji). Text-default `Emoji` characters
(digits, `#`, ©, U+2764 alone) keep the stack as written, so #1198 is
untouched. Every ranged builder pushes its families through
`parley_text_family(..).push_to(&mut builder)`
(`emoji_presentation_family_tests::no_source_pushes_a_font_family_by_hand`); the
IFC's tree builder wraps each emoji range of a text op in a span of
`parley_emoji_font_family` (`IfcText::finish`). Every IFC text is shaped in the
root's family. A cluster split across two text nodes (an emoji and its U+FE0F)
is not found. The fixtures use bundled stand-ins, not the host's emoji face.

**`ex`, `ch`, `cap` and `ic` read the first available font** (#2422,
`crates/rinch-dom/src/font_metrics.rs`, whose module doc has the rules). The
Stylo Device's provider used to answer `FontMetrics::default()`, so `ex` and
`ch` were `0.5em` and `cap` was 0. Now the face is fontique's first available
font for the computed `font-family` (through `parley_font_family`, as for the
element's text), weight, width (`font-stretch`, #3687: a family's condensed
face at `75%`, as for the element's text, which `FontSettings` carries the
width to) and style, read at the variation location its text is
shaped at (#3449): fontique's synthesis, then `opsz` = the size in CSS px
(clamped to the axis) under `font-optical-sizing: auto`, then
`font-variation-settings`. rinch's Stylo fork makes those two prioritary
longhands (#3463, `dependencies.md` "Stylo Fork"), so they are applied with
`font-weight`, before any property that can hold a font-relative length, and a
`width: 10ex` on the same element sees them wherever they are declared, as in
Chrome. Stylo 0.22 applied them with the other longhands in declaration order,
so a `width` declared first read the inherited values. x-height
and cap height come from OS/2
`sxHeight`/`sCapHeight`, unrounded; one an `MVAR` moved is whole units, half
up, as FreeType rounds the delta (Chrome 159's `10ex` on the axis test face at
20px is 107.6px, 538 units, where the exact value is 537.5). The ascent, which
`cap` falls back to, is moved by `hasc` whichever ascender the face uses,
rounded the same way (the axis face's `10cap` at 30px is 250.2px, 834 units,
exact 834.375; #3466). skrifa's `Metrics` does both (it reads `MVAR` through
read-fonts' `compute_delta`, which rounds), so rinch adds no rounding;
the axis face's Chrome tests fail if skrifa stops. A table without them (version < 2, or 0;
DejaVu's is version 1) is measured from the top of the `x`/`H` outline hinted
at the used size in device pixels by skrifa's autohinter in light mode
(`MeasuredFace`, memoized per ppem). That is Chrome's FreeType `slight` hinting:
it matched Chrome 157 for Times New Roman, Arial, Georgia, Verdana, Courier New
and DejaVu Sans/Serif/Mono at 11-24px. The unhinted top rounded to a pixel did
not (Times New Roman 16px `10ex`: 70, Chrome 80). `ch`
is the `0` advance and `ic` the `水` advance, `None` when the face
lacks the glyph. **Every unit is read at Chrome's sizes** (#3847, Parley Fork
item 33), with or without a `font-size-adjust`: the heights at the
effective size (the computed size in whole hundredths, truncated in `f32`),
the advances as FreeType's linear advances with the face set at that in whole
1/64 px (`parley::style::freetype_advance`), a missing `0` half an em of the
effective size. Unadjusted, Inter's `10ch` at 10.11px is 63.671875 in Chrome
159, where the hmtx fraction of 10.11px gave 63.78; over 1409 sizes from 10
to 64px (`font_units_chrome_3847_tests.rs`, axis face and
Inter), 12680 of Chrome's 12681 `10ch`/`10ex`/`10cap` widths, from 2101
before. The computed size itself is the specified one, unrounded (#3861, Stylo
Fork item 13); text is drawn at the 1/64 px size (#3860, Parley Fork item 34),
and its line, its caret and a text control's `size`/`cols` width are read at the
effective size (`computed_style::EffectiveFontSize`), as Chrome 159's are
(`font_sizes_chrome_3860_tests.rs`). All of this is in CSS px at every device
pixel ratio, where Chrome rounds in device px. `line-height: normal`, which `lh` and `rlh` read (#3695), is
the face's ascent, descent and line gap at the effective size, each rounded to whole
pixels (Chrome's line, and parley's), `1.2em` before the face is resolved; every other `normal` in rinch reads the same line (`FontMetricsCache::normal_line`, `ComputedStyle::normal_line`, #3731). The provider is `Sync` and cannot borrow the document's
`font_cx`, so it answers from a per-document cache (`DeviceParams::font_metrics`)
of faces (`ResolvedFace`) keyed by family list, weight, width and style.
**`font-size-adjust`** (#3687, `font_metrics/size_adjust.rs`) makes the
provider read the face at the used size the adjustment gives: Chrome 159's
three steps of `factor * size / aspect(previous)` from the computed size, each
reading the aspect at the optical size of the step before (#3782; not the fixed
point, Parley Fork item 30 has the measurements) and at the author's
`font-variation-settings` (#3719: `"wght" 900` under `ch-width 0.5` reads the
675-unit `0`), rounded down to 1/64 px; `em` keeps the computed size. parley
finds that size (`parley::style::FontSizeAdjust::used_size`, Parley Fork items
28, 30 and 32), finding again a font an earlier step made as Chrome's caches
do (#3834). Under the adjustment `ex` and `cap` read the face at the
effective size (whole hundredths), `ch` and `ic` are `FreeType`'s linear
advances at the drawn size (#3833, `font_metrics::scale`): 5286 of 5292 of
Chrome's widths over #3832's matrix. Each face keeps the used sizes it gave (`ResolvedFace::used`, up to
64, the least recently used dropped first, #3781), and so does the document's
layout context for its layouts, since a search reads the face three times;
`size_adjust_searches` counts what neither answered, in the frame the search
was made in: every layout context that shapes text reports its own when its
work ends (`PerfCounters::count_size_adjust_searches`: layout, paint, a text
root shaped again after eviction, and the app's frame end for the hit-test
context and the rest, #3835). The text
is drawn at it too (#3700): `FontSettings` carries the computed value
(`from_stylo::font_features::font_size_adjust`) and every builder pushes it
with the rest (`push_to`, `span_props`, the IFC root), and parley sizes each
font of a run on its own aspect, fallback fonts included, at the same
variations, so the units and the text agree (#3687's table first had the
units ignore them; Chrome 159 re-measured for #3719 does not). A
`line-height: normal` line grows with the used size, a number stays relative
to the computed size, and a flowed span's rect is its font's box at the used
size (`out_of_flow::inline_rect::font_box`, its cache keyed on the
adjustment and the size), as a text control's `size`/`cols` width is counted
in the font at its used size (`form_control::char_metrics`, then read at the
computed size rather than at 16px and scaled). A text control's height at
`line-height: normal` is its font's line at the used size too (#3720, see
`common-issues.md`, "A text control at `line-height: normal`"). `from-font` reads the face
with no adjustment, its own aspect, under an adjusted ancestor too: the Stylo fork queries the
provider with `font-size-adjust: none` for it (#3701, `dependencies.md` "Stylo Fork" item 9),
at the element's own weight, width, style, optical sizing and variations, which the fork
cascades before `font-size-adjust` (#3719, item 10), and divides by the effective size the metric was
read at, so `from-font` changes no size (#3864, item 13). A face that lacks the metric is
sized and measured as Chrome 159 does (#3717, `font_metrics/size_adjust.rs`): no `x`
glyph reads the ascent as the x-height, an `x` with no ink sizes at an aspect of `1`
(its `ex` is half a computed em), `ch` with no `0` is half an em of the effective size (#3847).
The used size is whole 1/64 CSS px at every device pixel ratio.
A variable
face also keeps its metrics per location asked for, keyed on what the
location adds to the face's synthesis (up to 64, the least recently used
dropped first, #3466; `MeasuredFace`'s tops per ppem the same way); those need only the face's bytes, so the provider computes them itself
inside the cascade, with no second pass. A miss is recorded and answered with
Stylo's fallbacks. The two cascade sites (`resolve.rs` for elements,
`pseudo.rs` for `::before`/`::after`) then call `resolve_pending(&mut font_cx)`
and cascade again, so each new font costs one extra cascade, once per document.
A page that uses none of these units never queries the provider. A new cascade
site has to loop the same way, or it keeps the fallbacks until a later cascade
of that font. `note_fonts_registered` drops the cache and restyles the elements
whose style carries Stylo's `DEPENDS_ON_SELF_FONT_METRICS` /
`DEPENDS_ON_INHERITED_FONT_METRICS`, each with its subtree. **Media queries** in
these units read the initial font at `medium` (Stylo's `default_computed_values`,
the `serif` generic), as Chrome's do (18px a line in Chrome 159 on Linux, the
Times New Roman `font: initial` line). No cascade asks for that face when the root
has another font, so `RinchDocument::resolve_media_font` resolves it before a
Device is installed and before a stylist flush (#3710), once a media query has
read it (`style_resolution/media_font.rs`, #3746: the Stylo fork's
`Device::used_media_query_font`, set by a media query in `ex`, `ch`, `cap`, `ic`,
`lh` or a root form, folded into `media_font_used` across Devices). The first
evaluation that reads it may read the fallback, so it is resolved right after and
the media queries asked again (`settle_media_font`), restyling the document when
an answer flipped; a flush rebuilds the flipped origins before anything is
styled. `note_fonts_registered` resolves it again and, when a query's answer
flipped, restyles the whole document (`full_restyle_media_fonts`); a document
whose media queries read no face skips both. A vertical writing mode's `ch` (rinch lays none out)
still gets the fallback. rinch-web is unaffected: the browser resolves the units.

**Window chrome inset (not ThemeProvider-generated).** `--rinch-window-top-inset`
is published at runtime by whatever chrome rinch draws above your content — the
DOM menu bar (28px, on Linux and in the browser alike: `render_with_menu_bar`
publishes it on its own wrapper *and* on `scope.body_handle()`) and the
`BorderlessWindow` titlebar (its `titlebar_height`, 36px by default, +28 when
the menu bar sits below it). That chrome reserves space with in-document padding,
so normal flow content clears it automatically; a `position: fixed` element does
**not**, because fixed resolves against the real viewport (matching browsers and
rinch-web). Full-height overlays must therefore opt in:

```rust
div { style: "position: fixed; top: var(--rinch-window-top-inset, 0px); bottom: 0; left: 0; right: 0;" }
```

The `left: 0; right: 0` is not decoration: a fixed box with both insets of an
axis `auto` keeps its static position on that axis (#633), so `top`/`bottom`
alone leaves its x wherever its parent put it.

`Drawer`, `Modal`, and the top-anchored `Notification` positions already do this.
`DropdownMenu`'s and `Select`'s click-catching backdrops, and the DOM menu
bar's dismiss overlay (`.rinch-app-menu-bar__overlay`), are fixed at
`top: 0` and deliberately do **not** take the inset: a dismiss region has to
cover the chrome, or clicking the title bar leaves the menu open. Do **not**
"fix" an overlay of your own by insetting the fixed containing block — that
would break CSS semantics and make desktop diverge from rinch-web.

#### Component sheets on demand (#3315)

A theme is a `rinch_core::ThemeCss`: the **head** (the `:root` custom
properties, the base styles and, under `ComponentStyles::Layered`, the
`@layer rinch-theme, rinch-components;` statement with the theme in
`rinch-theme`) and the **component sheets**, a `ComponentSheets` naming the
static catalog `rinch_components::styles::CATALOG` (one entry a style module,
in the order the sheets were always concatenated) and the mode.
`rinch::generate_theme` builds it, `rinch::update_theme` puts it in the
thread's slot (`rinch_core::set_current_theme` / `get_current_theme`), and an
embed context or `TestApp` keeps its own (`RinchApp::set_owned_theme`).

The desktop document installs the head with `set_theme_css` and hands the
sheets to `RinchDocument::set_component_sheets`
(`crates/rinch-dom/src/style_resolution/component_sheets.rs`). A sheet is
parsed only when an element first carries a class of one of its trigger
**blocks** (`ComponentSheet::triggers`; a class's block is the class up to its
first `__` or `--`, `ComponentSheet::block_of`): in `set_attribute` for
`class`, and over the existing elements when the sheets are set. So a hand-
written `div { class: "rinch-paper" }` brings the Paper sheet in as the
`Paper` component does. Until then no rule of the sheet can match, so leaving
it out changes no style. That rests on one invariant, which
`crates/rinch/tests/it/component_sheet_triggers_3315.rs` holds every catalog
entry to by parsing it with Stylo (`rinch_dom::css_audit`): every selector
requires, outside `:not()`/`:is()`/`:where()`/`:has()`, a class of one of the
sheet's trigger blocks; no sheet holds a rule that applies without matching
an element (`@font-face`, `@property`…); and a sheet's `@keyframes` are named
by no other sheet. A new rule whose class is of another block fails it with
the list to paste.

**Cascade order is unchanged.** An installed sheet is inserted before the
next installed sheet after it in the catalog, else before the app's first
sheet (`load_css`, then `<style>`): the head, the installed sheets in catalog
order, then the app's CSS, however late a sheet comes in. `set_theme_css`
re-inserts the head before the first installed component sheet. Under
`Layered` each sheet is wrapped in `@layer rinch-components { … }`, one layer
across sheets.

**A theme switch replaces only the head.** Component CSS reads the theme
through custom properties and takes no theme argument, so the same
`ComponentSheets` again is a no-op and the installed sheets stay parsed;
another mode (or `None`) removes every installed sheet and installs what the
existing elements use. A sheet, once in, stays in for the document's life.

**The reduced-motion re-parse** (#2209) keeps a component sheet's source as
its catalog entry (`SheetSource::Component`), regenerating the text, not a
copy of it.

**The web backend** installs the whole theme at once: `get_current_theme_css`
returns `ThemeCss::full_text` (the head and every included sheet), which goes
into the `<style data-rinch-theme>` element. The browser's style engine keeps
it outside the wasm heap. `generate_theme_css_string` and
`compose_theme_and_component_css` build the same text.

### Cross-target platform calls (#1773)

- **Message dialogs on the web.** `crates/rinch/src/dialogs.rs` is two modules:
  `native` (rfd, every dialog) and `web` (wasm32: `message` /
  `MessageDialogBuilder` / `MessageLevel` over `window.alert` /
  `window.confirm`). `rfd` is a `cfg(not(target_arch = "wasm32"))` dependency,
  and so is tokio, which `file-dialogs` builds for the portal runtime below,
  so `file-dialogs` on wasm links no crate, and the module is compiled on
  wasm32 with or without that feature (`lib.rs`:
  `cfg(any(feature = "file-dialogs", target_arch = "wasm32"))`, #1821). Pin
  (built without `file-dialogs`, rinch-web's dev-dependency):
  `rinch-web/tests/it/document/confirm_dialog_1773.rs` (stubs `window.confirm`/`alert`; a
  real one would block headless Chrome).
- **The portal runtime (#1526).** On Linux and the BSDs rfd shows every dialog
  through the XDG portal (ashpd over zbus) and blocks on it with pollster on
  the caller's thread. zbus has one mode per build, the union of every crate's
  features; in tokio mode (ksni for `system-tray`, ashpd's defaults, any app's
  own zbus) it spawns with `tokio::spawn`, which panicked outside a runtime
  ("there is no reactor running"). `dialogs/portal_runtime.rs` keeps one
  multi-thread runtime (one worker, `rinch-dialogs`) for the process and enters
  it around each rfd call (`rinch::dialogs` and `file::FilePicker`); one for the process because ashpd caches its
  connection in a static whose tasks live on the runtime that made it. Pin:
  `dialogs::portal_runtime::tests::a_portal_call_works_in_either_zbus_mode`
  (a private `dbus-daemon`, the call rfd makes; `RINCH_1526_ZBUS_MODE` asserts
  the mode, run in both by the `feature-gated` shard).
- **Dialogs that leave the loop running (#3146).** The `_async` file and
  folder dialogs and `file::FilePicker` go through
  `dialogs/pending.rs`: the builder fills a plain, `Send` `Request`
  (`dialogs/request.rs`), `pending::start` makes a `Ticket` and returns a
  `Pending` future at once. Where the desktop runtime drains the native-event
  queue, the ticket rides `RinchNativeEvent::ShowFileDialog` (for the caller's
  document) to `RinchRuntime::show_file_dialog`
  (`shell/rinch_runtime/file_dialogs.rs`), which shows it on the main thread
  parented to that window (`pending::WinitParent`, rwh through winit's
  `dyn Window`); with no runtime (before `App::run`, an embed host, no
  `windowing`) it is shown at once, unparented. `Ticket::show` begins rfd's
  `AsyncFileDialog` on the main thread (macOS begins its sheet there; Windows
  spawns its own owned-dialog thread; the portal request is lazy) and drives
  the future on a short-lived `rinch-dialog` thread inside the portal runtime
  with pollster; a panic (beginning the dialog or later) or a thread that
  cannot be made answers `None`, and a dialog that panics as it begins holds
  no window. A dialog that holds a window sends its answer back with
  `rinch_core::HostThread::dispatch` to the thread that showed it (the main
  thread, or a TestApp's own, #2778), where one callback ends the modal hold
  and resolves the future. One that holds none (no runtime) resolves the
  future from the dialog thread itself, since the thread that asked may drain
  nothing. `HostThread::current` is unrouted (`0`) on any thread that is not a
  host thread (`mark_host_thread`), as `route_write` is: a worker gets a
  thread tag at its first signal but never drains, and a closure routed to it
  never ran. **The modal hold** (`dialogs/pending/modal.rs`): a per-document
  count; while it is non-zero, the shell drops presses, moves, wheels,
  key-downs, IME text and file drags for that window, and lets releases,
  cancels, modifiers, focus and every non-input event through. It asks at
  every place it hands an app input: `RinchRuntime::dispatch_event`, the
  winit press path in `window_event_for` (which makes its own `MouseDown`,
  and drops the press before light dismiss or the pressed pointers see it;
  its trackpad pinch, which goes to a surface or `onwheel` directly; and its
  key-down, before `route_key_event` can match a menu shortcut), and
  `dispatch_to_app` for an `InjectedPlatformEvent`; TestApp asks in its
  `dispatch`/`key_down`. Not held: native (muda) menu activations, which
  belong to no window; accessibility actions; and the rinch-debug server's
  commands, which drive the app directly. rinch holds input itself
  because a portal or zenity dialog is another process's window, which the
  compositor does not make modal to ours. **TestApp** takes the event in
  `capture_native_event` into `testing::FileDialog`s
  (`TestApp::take_file_dialogs`); answer, cancel or drop one to close it. A
  dropped `Pending` (unmounted asker) cannot close rfd's dialog; its answer is
  dropped. The blocking forms are unchanged. Pins:
  `dialogs::pending::tests`, `shell::rinch_runtime::file_dialogs::tests`
  (a real winit press, pinch and menu chord on a held window), `testing::file_dialog_tests`,
  `rinch_core`'s `reactive::host_thread::tests`.
- **iOS's file dialogs** (`file/ios.rs`, `file-dialogs` on iOS). Not an rfd
  backend and not in the pipeline above: the document picker gives copies, not
  paths, and reports failures, so `rinch::dialogs` and the shell's dialog code
  are compiled out there (the `desktop_dialogs` cfg from `build.rs`, which is
  the feature everywhere else; write that and not the feature name in the shell
  and `testing`) and only `rinch::file` uses it. UIKit runs in blocks on the
  main queue, never in the asking call, which is inside winit's handler
  (`get_handler(mtm).handle` panics when entered again). The picker *owns* its
  delegate (an associated object; its own `delegate` is weak) and the delegate
  the `Session`, whose `Reply` (`file/reply.rs`) resolves the future when sent
  *or dropped*, so a picker freed unanswered is a cancel and nothing can hang or
  answer twice. A swipe is `presentationControllerDidDismiss:`. `Up` is the one
  dialog there may be. A new dialog asked for as the last one slides away is
  waited with for 2 s (`present`). The picker goes up some time after
  `presentViewController:`, once its remote process has made its content, and
  UIKit only logs a refusal, so `presentingViewController` is watched (10 s);
  presenting again meanwhile is refused. Files are asked for `asCopy`: iOS
  downloads an iCloud placeholder and no security scope is held; `PickedCopy`
  deletes the copy, `ExportFile` the folder an export is written to
  (`file/export.rs`, tested on every host).
- **`rinch::init_logging()`** (`crates/rinch/src/logging.rs`): desktop (and
  the `android` feature on a non-Android host) = tracing-subscriber `fmt` to
  stderr, ANSI only when `stderr().is_terminal()`, `RUST_LOG` else the given
  filter, `log` bridged by tracing-log. The desktop shell's fallback
  (`logging::install_shell_subscriber`, called by both entry points in
  `shell/rinch_runtime/entry.rs`) is the same call with `"warn"`: it used to
  build its own `fmt()` with the default writer, stdout, so an app's log lines
  went to stdout or stderr depending on whether it called the initialiser,
  both with colour codes in a log file (#2482; pinned by child processes in
  `logging::stream_tests`);
  Android = `android_logger::init_once`, no tracing-subscriber (its `LogTracer`
  would take the `log` slot logcat needs); wasm32 and a native build without
  the desktop shell = `logging::simple`, a hand-written `tracing::Subscriber`
  plus `log::Log` (filter: a level and `target=level` directives, longest
  target wins) writing to the console method of the event's level on wasm32
  and to stderr natively, and on wasm32 a panic hook (message + JS stack to
  `console.error`, then the previous hook, so a test harness's still runs).
  Hand-written so that a web app's lock gains nothing: tracing-subscriber on
  wasm brought eight packages into every web app's dependency tree (measured
  on `examples/menu-bar-web/Cargo.lock`). `log` is a plain rinch dependency
  (already in every lock through `tracing`); `log::set_logger` with a leaked
  box, since `set_boxed_logger` needs `log`'s `std` feature. The web panic hook
  has no fixture: a wasm32 panic aborts, so a test cannot survive one.
  With a `log` logger already set, tracing-subscriber's `try_init` sets the
  subscriber first and then fails at `LogTracer` (`util.rs` in 0.3.22), so
  `tracing` events reach rinch's output and `log` records stay with the app's
  logger; `simple::install` sets the two slots independently, same result.
  Pinned natively by child processes in `rinch/tests/init_logging_1773.rs`
  (`log_records_and_tracing_events_both_reach_stderr`,
  `an_app_logger_set_first_keeps_the_log_records`).
- **`rinch_storage::open_app_store`** (`crates/rinch-storage/src/app_store.rs`):
  native `dirs::data_dir()/<app>/<store>` (Android: always `Unavailable`,
  since `dirs` reads it as Linux and answers a path the app cannot write;
  names are checked against Windows' rule on every target, since `C:` joined
  onto the data dir replaces it and `app:x` names an NTFS stream), web the
  IndexedDB database
  `"<app>/<store>"`. One database per store because `IdbStore::open` creates
  its object store only in `onupgradeneeded`, which an existing database never
  fires: a second store name in one database is never created
  (`rinch-storage/tests/idb.rs::a_second_store_in_an_existing_database_is_not_created`).
- **Owner-only `FsStore` files** (#1819, `crates/rinch-storage/src/native/files.rs`):
  on Unix each `put`'s temp file is opened `create_new` with mode `0600`
  (`OpenOptionsExt::mode`, so the mode is there from creation and the umask
  can only narrow it), then renamed into place, so a file written with another
  mode is replaced by a `0600` one at its next `put`; `FsStore::open` creates
  missing directories with `DirBuilder` mode `0700` and leaves an existing
  base alone; `open_app_store` `chmod`s its own store directory to `0700`
  (`native::files::restrict_dir`), which covers files not written since. Windows:
  nothing set, the parent's inherited ACL applies. Pin, its own binary because
  it sets the process umask to 0: `rinch-storage/tests/owner_only_1819.rs`.
- **`FsStore`'s worker thread** (#3936, `crates/rinch-storage/src/native/worker.rs`):
  one thread for the process, started by the first operation and never ended,
  runs every store's file work from one queue. One queue rather than one per
  directory: it gives a single order without having to tell when two paths are
  one directory, and costs that a slow disk holds up stores on other disks. An
  operation is queued by its future's first poll; the job owns all it needs, so
  dropping the future changes nothing. Each job runs under `catch_unwind` (a
  panic is a `StorageError::Io`), and so does the wake, which is called on the
  worker: `spawn_local`'s waker only queues a poll on the task's `HostThread`, so
  any interface thread is woken. `finish_writes` counts writes started and
  finished and waits for those started before it; the count moves before the wake,
  so it never needs the thread that waits. An `atexit` handler registered with the
  thread calls it with a 10 s limit. That covers `main` returning and, except on
  Windows (`ExitProcess` ends the other threads first), `std::process::exit`. It
  does not cover `_exit`, which `interface_thread::end_process` uses for a stuck
  interface: that comes 5 s or more after the interface last answered, so what it
  had started has normally finished. The handler does nothing in a forked child,
  which has no worker, and `finish_writes` on the worker itself never waits (a
  waker or a panic hook that ends the process would wait for its own thread).
  Handlers run last registered first, so a graphics driver loaded after the first
  operation is taken apart before the wait, while other threads may still draw;
  `finish_writes` before `std::process::exit` avoids that. `FsStore::open` and
  `open_app_store` still make their directory on the calling thread.
  `rinch-storage` does not depend on
  `rinch-core`, so it cannot run tasks `spawn_local` has not polled yet: a save
  spawned in the very handler that ends the app is not waited for (documented on
  `finish_writes`). Pins: `rinch-storage/tests/worker_3936.rs`, where a FIFO in
  the store's directory is the slow disk, and the worker's unit tests.

### Audio DSP output (#1963)

`rinch_av::audio::open_dsp_output` (`crates/rinch-av/src/audio/dsp.rs`, web half `dsp_web.rs`) plays a
`rinch_dsp::DspProcessor` on the audio thread. User guide: `docs/src/guide/audio-dsp.md`.

- **`rinch-dsp` has zero dependencies** on purpose. On the web the processor is a raw `cdylib`
  instantiated in an AudioWorklet with an empty import object, and anything that imports from the
  page (wasm-bindgen glue) breaks it. `export_dsp!` gives the module its C ABI. The exports are
  `unsafe extern "C"` over one `static Slot`. `Slot::host` is a private `unsafe fn`, so nothing safe
  reaches the cell: the `unsafe impl Sync` holds only under the exports' one-thread contract (the
  PR as opened had safe exports and a safe `host`, a data race natively).
- **ABI version**: `rinch_dsp::ABI_VERSION`, exported as `rinch_dsp_abi`. The worklet script has
  it substituted in (`{ABI}` in `dsp_web::PROCESSOR`) and refuses any other value. Bump it on any
  change to the exports' signatures or meaning, and rebuild `crates/rinch-av/tests/fixtures/dsp_echo.wasm`
  (the recipe is in the fixture crate's `src/lib.rs`).
- **Native callback** (`native::callback`, device-free and unit-tested): byte rings from `rtrb`
  carry length-framed messages and replies (`push_frame` checks room for header and bytes before
  writing either, so the one consumer never sees half a frame). The audio side reads messages into
  one buffer sized to the ring, and reserves the reply buffer to the reply ring's size. The planar
  buffer is pre-sized from the requested `buffer_size` (4096 frames when the backend chooses). It
  grows only if a device hands a longer buffer. A full reply ring drops and counts
  (`Status::dropped_replies`). The processor's panic is caught (`catch_unwind`, so it does not
  unwind into cpal) and recorded in `Status::error` (a `OnceLock`); the callback is silent after
  that.
- **Web port protocol**, worklet → page: a `Uint8Array` is a reply, `{applied: n}` returns `n`
  bytes of message budget (`Shared::in_flight`), and `{error}` is a failure, sent once. The page
  enforces both budgets: the worklet itself never drops a message. The page checks
  `WebAssembly.Module.imports/exports` before creating the node. The worklet checks the ABI,
  `try`/`catch`es `process`, and the node's `onprocessorerror` is a second route. Its views of
  module memory are cached and re-made when `memory.buffer` changes identity (growth detaches the
  old buffer) or the render pointer moves.
- **Tests**: `dsp_web::tests` renders through an `OfflineAudioContext` (`open_dsp_output_in`, test
  only) and reads samples per channel. `tests/it/dsp_web.rs` covers order, rate, quanta, every failure
  route (with a hand-assembled module for the ABI-version check) and the queue bounds. These run
  in CI's existing `cargo test -p rinch-av --features audio,camera --target wasm32-unknown-unknown`,
  under the autoplay-allowing `webdriver.json`.
