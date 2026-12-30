//! Image loading: `<img>` placeholders, load requests, background images,
//! and draining finished loads.

use super::RinchDocument;
use crate::node::DirtyFlags;
use crate::node::RawNodeId;

impl RinchDocument {
    /// Make `<img>` `node_id`'s measure context say what its placeholder is
    /// owed (#2309, [`crate::img_placeholder`]): its shaped alt text
    /// ([`AltText`]) while it is a placeholder with alt, and no natural size
    /// while the cache holds no picture for its `src` (removed, emptied,
    /// failed, or another source still loading: the old picture's size
    /// stayed before). Answers whether the context changed; it then queues
    /// the node for layout and paint itself. A change of what is drawn alone
    /// (a sized one's load failed) is the caller's to mark for paint; a
    /// restyle (the escape hatch toggled) marks it already.
    ///
    /// [`AltText`]: crate::img_placeholder::AltText
    pub(crate) fn sync_img_placeholder(&mut self, node_id: RawNodeId) -> bool {
        let Some(node) = self.tree.nodes.get(node_id) else {
            return false;
        };
        if node.tag() != Some("img") {
            return false;
        }
        let Some(taffy_id) = self.tree.taffy.taffy_of_node(node.id) else {
            return false;
        };
        let Some(crate::node::NodeContext::Image(image)) =
            self.tree.taffy.get_node_context(taffy_id)
        else {
            return false;
        };
        let (have, has_natural) = (image.alt.clone(), image.natural.is_some());
        let want = crate::img_placeholder::wanted_alt(
            &self.tree,
            node,
            have.as_ref(),
            &mut self.font_cx,
            &mut self.layout_cx,
        );
        let stale = has_natural
            && node
                .attributes()
                .get("src")
                .is_none_or(|s| self.tree.image_cache.get(s).is_none());
        // Whether its Taffy style should drop its size (an alt placeholder
        // too small for its box), against whether it does: a failure or a
        // picture arriving changes that without a restyle.
        let ignore = crate::img_placeholder::ignores_size(&self.tree, node);
        let ignored = node.img_size_ignored;
        // And whether a grid should keep it at its own size: a failed
        // picture is an ordinary box there, which stretches (#2700).
        let aligns = crate::replaced::normal_aligns_as_start(&self.tree, node);
        let aligned = self
            .tree
            .taffy
            .style(taffy_id)
            .is_ok_and(|s| s.normal_aligns_as_start);
        if ignore != ignored || aligns != aligned {
            self.tree.nodes[node_id].img_size_ignored = ignore;
            self.rewrite_taffy_style(node_id);
        }
        if want == have && !stale && ignore == ignored {
            return false;
        }
        let Some(crate::node::NodeContext::Image(image)) =
            self.tree.taffy.get_node_context_mut(taffy_id)
        else {
            return false;
        };
        image.alt = want;
        if stale {
            image.natural = None;
        }
        let _ = self.tree.taffy.mark_dirty(taffy_id);
        self.tree.invalidation.layout_dirty = true;
        // A default `<img>` is an atomic inline, measured detached from the
        // root tree, as `drain_pending_images` explains.
        self.tree
            .seed_ifc(node_id, crate::ifc_scope::IfcSeed::Subtree);
        self.mark_atomic_inline_dirty(node_id);
        self.push_dirty_flags(node_id, DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        true
    }

    /// Request an image load for a node's `src` attribute.
    ///
    /// If the image is already decoded in the cache, updates intrinsic dimensions
    /// immediately. Otherwise kicks off an async load on a background thread.
    pub(crate) fn request_image_load_for_node(&mut self, node_id: RawNodeId, src: &str) {
        if src.is_empty() {
            // `src=""` names nothing to load, and the browser fires `error`
            // for it (a missing `src` fires nothing, and never reaches here).
            self.tree.queue_img_error(node_id);
            return;
        }

        // Data URIs are decoded synchronously and inserted directly into the
        // image cache (not the pending queue). This ensures that when a signal
        // triggers a re-render and creates a new img element, the cache lookup
        // in the "already in cache" path below finds the Decoded entry immediately.
        if src.starts_with("data:") {
            if !self.tree.image_cache.contains(src) {
                self.decode_data_url_in_place(src);
            }
            // Fall through to the "already in cache" path to set NodeContext
            // dimensions on this node (works for both first render and re-renders).
        } else if !self.tree.image_cache.contains(src)
            && let Some(loader) = self.tree.image_loader.clone()
            && rinch_core::image::is_rgba_source(src)
        {
            // Recorded before the registry is read, so that a reload from
            // another thread after the read reaches this document (review of
            // #2860; `resolve_registered`).
            self.tree.image_cache.mark_loading(src.to_string());
            match crate::image_cache::resolve_registered(src) {
                // A `register_rgba` picture is decoded and in memory
                // already: it is in the cache now, in the frame that names
                // it (#2857). A failure (no such name) falls to "already
                // known" below, and the next drain gives the `<img>` its
                // placeholder.
                Some(answer) => self.tree.image_cache.take_resolved(src, answer),
                // An app's loader answers the scheme: as any source.
                None => {
                    if !self.tree.image_cache.take_shared(src, &loader) {
                        self.start_img_load(node_id, src, loader);
                        return;
                    }
                }
            }
        } else if !self.tree.image_cache.contains(src)
            && let Some(loader) = self.tree.image_loader.clone()
            && !self.tree.image_cache.take_shared(src, &loader)
        {
            // No document shows it: `take_shared` marked it loading (before
            // it asked the store, so a reload from another thread reaches
            // this document, review of #2760); start its load. When one
            // does, it is in the cache now and the path below sizes the node.
            self.start_img_load(node_id, src, loader);
            return;
        }

        // Check if already in cache
        if let Some(img) = self.tree.image_cache.get(src) {
            // Already decoded — update intrinsic dimensions on the Taffy node
            let natural = img.natural();
            let aspect = self.tree.nodes[node_id].computed_style.aspect_ratio;
            if let Some(taffy_id) = self.tree.taffy.taffy_of_node(node_id) {
                let _ = self.tree.taffy.set_node_context(
                    taffy_id,
                    Some(crate::node::NodeContext::Image(Box::new(
                        crate::node::ImageMeasure {
                            src: src.to_string(),
                            natural: Some(natural),
                            aspect,
                            ..crate::node::ImageMeasure::new(node_id)
                        },
                    ))),
                );
                let _ = self.tree.taffy.mark_dirty(taffy_id);
            }
            // A default `<img>` is an atomic inline, measured detached from
            // the root tree (`drain_pending_images`): without this a picture
            // written over an inline alt placeholder (#2309) kept the
            // placeholder's box, and at an unchanged viewport no layout ran.
            self.tree.invalidation.layout_dirty = true;
            self.tree
                .seed_ifc(node_id, crate::ifc_scope::IfcSeed::Subtree);
            self.mark_atomic_inline_dirty(node_id);
            self.push_dirty_flags(node_id, DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            return;
        }

        // If already loading, don't re-request
        if self.tree.image_cache.contains(src) {
            // A picture already known to have failed — another element's
            // earlier load, or a malformed `data:` URL just decoded in place —
            // fails for this element too: the browser fires `error` at every
            // `<img>` naming it (#2202/#2203). A failure listed among the
            // newly failed is queued again by the drain; the queue keeps one.
            if self.tree.image_cache.is_failed(src) {
                self.tree.queue_img_error(node_id);
            }
            return;
        }

        // Mark as loading and kick off background load
        let Some(loader) = self.tree.image_loader.clone() else {
            return;
        };

        self.tree.image_cache.mark_loading(src.to_string());
        self.start_img_load(node_id, src, loader);
    }

    /// Give an `<img>` whose `src` was just marked loading its 0x0 context
    /// and start the load.
    fn start_img_load(
        &mut self,
        node_id: RawNodeId,
        src: &str,
        loader: std::sync::Arc<dyn rinch_core::image::ImageLoader>,
    ) {
        // Update NodeContext with src (0x0 dims while loading)
        let aspect = self.tree.nodes[node_id].computed_style.aspect_ratio;
        if let Some(taffy_id) = self.tree.taffy.taffy_of_node(node_id) {
            let _ = self.tree.taffy.set_node_context(
                taffy_id,
                Some(crate::node::NodeContext::Image(Box::new(
                    crate::node::ImageMeasure {
                        src: src.to_string(),
                        natural: None,
                        aspect,
                        ..crate::node::ImageMeasure::new(node_id)
                    },
                ))),
            );
        }

        // Kick off async load — result goes to PENDING_IMAGES static queue,
        // tagged with this document's identity (#137)
        crate::image_cache::request_image_load(self.doc_key, src.to_string(), loader);
    }

    /// Load `src` again in this document: what
    /// [`reload_image`](crate::image_cache::reload_image) does to each live
    /// document at its next layout, available directly to a host that holds
    /// the document. See [`ImageCache::begin_reload`](crate::image_cache::ImageCache::begin_reload)
    /// for what happens to a failed, decoded, loading or unknown source.
    /// Nothing happens while the document has no loader.
    ///
    /// Decoded pictures are shared between documents (#2757): this forgets
    /// the shared one, so this document's load is a fresh one. Other documents
    /// keep showing what they hold until they are reloaded themselves
    /// ([`reload_image`](crate::image_cache::reload_image) reaches them all).
    pub fn reload_image(&mut self, src: &str) {
        if self.tree.image_loader.is_none() {
            return;
        }
        crate::image_cache::forget_shared(src);
        self.reload_image_here(src);
    }

    /// Drop, at this document's next layout, every cached picture no node
    /// uses: what
    /// [`release_unused_images`](crate::image_cache::release_unused_images)
    /// does to each live document, available directly to a host that holds
    /// the document. Pictures still loading, reloading or retried, and the
    /// ones the app inserted itself, are kept.
    pub fn release_unused_images(&self) {
        crate::image_cache::request_release(self.doc_key);
    }

    /// [`Self::reload_image`] for a source the process-wide reload already
    /// forgot in the shared store: every document it reaches shares one new
    /// load.
    fn reload_image_here(&mut self, src: &str) {
        // An unregistered name has nothing to load (#3026). One with a load
        // out is marked as any reload is, and handled when that answer lands.
        if rinch_core::image::is_unregistered_rgba(src) && !self.tree.image_cache.load_out(src) {
            self.take_picture_away(src);
            return;
        }
        let Some(loader) = self.tree.image_loader.clone() else {
            return;
        };
        if self.tree.image_cache.begin_reload(src) {
            crate::image_cache::request_image_load(self.doc_key, src.to_string(), loader);
        }
    }

    /// Let go of the picture of `src`, an unregistered `register_rgba` name
    /// ([`ImageCache::take_away`](crate::image_cache::ImageCache::take_away)).
    /// The drain that follows repaints what names it.
    fn take_picture_away(&mut self, src: &str) {
        let cache = &self.tree.image_cache;
        if !cache.contains(src) || cache.is_failed(src) {
            return;
        }
        let named = self
            .tree
            .nodes
            .iter()
            .any(|(_, node)| crate::image_cache::sources_used_by(node).any(|used| used == src));
        self.tree.image_cache.take_away(src, named);
    }

    /// Decode a `data:` URL's picture into the cache now, on this thread: no
    /// loader is offered one, and none is needed (#2100). A malformed one is
    /// recorded as failed, so it is not decoded again per element.
    fn decode_data_url_in_place(&mut self, src: &str) {
        match crate::image_cache::decode_data_url_image(src) {
            Ok(img) => self
                .tree
                .image_cache
                .insert_reloadable(src.to_string(), std::sync::Arc::new(img)),
            Err(e) => {
                tracing::warn!("Failed to decode data URI image: {}", e);
                self.tree.image_cache.mark_failed(src.to_string(), e);
            }
        }
    }

    /// Start the loads of the background-image URLs the cascade produced
    /// since the last call.
    ///
    /// A `data:` URL is decoded here, in place, as an `<img>`'s is: it is in
    /// the cache before this frame paints, and needs no loader (#2100; it
    /// used to go to the document's loader, which read it as a file name).
    pub fn request_background_image_loads(&mut self) {
        // Only URLs a cascade produced since the last call (see
        // `PendingImages::pending_background_urls`), never a walk of the slab.
        if self.tree.images.pending_background_urls.is_empty() {
            return;
        }
        let loader = self.tree.image_loader.clone();
        let mut kept = Vec::new();
        for url in std::mem::take(&mut self.tree.images.pending_background_urls) {
            // A URL two nodes share, or one that finished loading since it
            // was noted, is started once.
            if self.tree.image_cache.contains(&url) {
                continue;
            }
            if url.starts_with("data:") {
                self.decode_data_url_in_place(&url);
                continue;
            }
            // Kept for the first layout with a loader installed.
            let Some(loader) = loader.clone() else {
                kept.push(url);
                continue;
            };
            // A `register_rgba` picture is taken in now, in this frame
            // (#2857): it is decoded and in memory already. Recorded before
            // the registry is read, so that a reload from another thread
            // after the read reaches this document (review of #2860).
            if rinch_core::image::is_rgba_source(&url) {
                self.tree.image_cache.mark_loading(url.clone());
                if let Some(answer) = crate::image_cache::resolve_registered(&url) {
                    self.tree.image_cache.take_resolved(&url, answer);
                    continue;
                }
            }
            // Another document shows this picture: take it, no load
            // (#2757). Otherwise `take_shared` marked it loading.
            if self.tree.image_cache.take_shared(&url, &loader) {
                continue;
            }
            crate::image_cache::request_image_load(self.doc_key, url, loader);
        }
        self.tree.images.pending_background_urls = kept;
    }

    /// The `<img>` elements whose picture failed to load since the last call
    /// (#2202/#2203): what the browser fires `error` at. The facade fires
    /// each one's `onerror` (`data-onerror`) after layout. Each element is
    /// listed once per call, and only while it still names a picture that
    /// failed, or an empty `src` (which the browser fails too): one whose `src`
    /// was rewritten to a good picture since is left out.
    pub fn drain_img_errors(&mut self) -> Vec<rinch_core::dom::NodeId> {
        let queued = std::mem::take(&mut self.tree.images.pending_img_errors);
        queued
            .into_iter()
            .filter(|&id| {
                self.tree.nodes.get(id).is_some_and(|n| {
                    n.tag() == Some("img")
                        && n.attributes()
                            .get("src")
                            .is_some_and(|s| s.is_empty() || self.tree.image_cache.shows_failure(s))
                })
            })
            .map(rinch_core::dom::NodeId)
            .collect()
    }

    /// Drain completed image loads and update Taffy nodes with intrinsic dimensions.
    ///
    /// Called before layout to pick up newly decoded images.
    ///
    /// Returns true only if a decode changed an `<img>`'s intrinsic size, i.e.
    /// if the tree needs a Taffy recompute. A `background-image` decode changes
    /// no box, so it returns false and is published by marking its users
    /// paint-dirty instead — a full re-layout for a paint-only change would be
    /// wasted work, and leaving those users *out* of `paint_dirty_nodes` would
    /// let the software renderer's dirty-region path repaint some other node's
    /// rect and skip the freshly decoded background entirely.
    pub fn drain_pending_images(&mut self) -> bool {
        // Pictures the last paint drew at another size than the level held
        // (#3234): a smaller level taken, or a load to decode one again.
        self.fit_pictures_to_draws();
        // Sources `reload_image` named since the last drain are started first.
        for src in crate::image_cache::take_pending_reloads(self.doc_key) {
            self.reload_image_here(&src);
        }
        let newly_decoded = self.tree.image_cache.drain_pending(self.doc_key);
        // An answer that was in flight when its source was reloaded has been
        // dropped by the drain; ask for the source again.
        let retries = self.tree.image_cache.take_retries();
        for src in retries {
            if rinch_core::image::is_unregistered_rgba(&src) {
                self.take_picture_away(&src);
            } else if let Some(loader) = self.tree.image_loader.clone() {
                crate::image_cache::request_image_load(self.doc_key, src, loader);
            }
        }
        // A picture decoded again at a larger size (#3234) changes no box.
        for src in self.tree.image_cache.take_regrown() {
            self.repaint_picture_users(&src);
        }
        let mut layout_changed = false;
        // A failed load turns each `<img>` naming it into a placeholder
        // (#2309): an inline one changes its box, a sized one only what it
        // draws.
        for src in self.tree.image_cache.take_newly_failed() {
            // A `register_rgba` picture taken away: the backgrounds that drew
            // it now draw nothing, so they repaint too. (Any other failure
            // had no picture before, so its backgrounds drew nothing already.)
            if rinch_core::image::is_unregistered_rgba(&src) {
                let bg_ids: Vec<RawNodeId> = self
                    .tree
                    .nodes
                    .iter()
                    .filter_map(|(id, node)| {
                        node.computed_style
                            .paint_image_urls()
                            .any(|url| *url == src)
                            .then_some(id)
                    })
                    .collect();
                for node_id in bg_ids {
                    self.push_dirty_flags(node_id, DirtyFlags::PAINT);
                }
            }
            let node_ids: Vec<RawNodeId> = self
                .tree
                .nodes
                .iter()
                .filter(|(_, node)| {
                    node.tag() == Some("img") && node.attributes().get("src") == Some(src.as_str())
                })
                .map(|(id, _)| id)
                .collect();
            for node_id in node_ids {
                layout_changed |= self.sync_img_placeholder(node_id);
                self.push_dirty_flags(node_id, DirtyFlags::PAINT);
                // Its `error` event (#2202/#2203), fired by the facade after
                // layout (`drain_img_errors`).
                self.tree.queue_img_error(node_id);
            }
        }
        if newly_decoded.is_empty() {
            return layout_changed;
        }
        // For each newly decoded image, find <img> nodes referencing it
        // and update their intrinsic dimensions
        for src in &newly_decoded {
            // `background-image: url(src)` and `mask-image: url(src)` users
            // (#2099): no intrinsic size feeds layout, but their pixels
            // changed, so they must be in the dirty region the next paint
            // clears and redraws.
            let bg_ids: Vec<RawNodeId> = self
                .tree
                .nodes
                .iter()
                .filter_map(|(id, node)| {
                    node.computed_style
                        .paint_image_urls()
                        .any(|url| url == src)
                        .then_some(id)
                })
                .collect();
            for node_id in bg_ids {
                self.push_dirty_flags(node_id, DirtyFlags::PAINT);
            }

            let Some(natural) = self.tree.image_cache.get(src).map(|i| i.natural()) else {
                continue;
            };

            // Scan all nodes for img elements with matching src
            let node_ids: Vec<RawNodeId> = self
                .tree
                .nodes
                .iter()
                .filter_map(|(id, node)| {
                    if node.tag() == Some("img") && node.attributes().get("src") == Some(src) {
                        Some(id)
                    } else {
                        None
                    }
                })
                .collect();

            for node_id in node_ids {
                let aspect = self.tree.nodes[node_id].computed_style.aspect_ratio;
                if let Some(taffy_id) = self.tree.taffy.taffy_of_node(node_id) {
                    let _ = self.tree.taffy.set_node_context(
                        taffy_id,
                        Some(crate::node::NodeContext::Image(Box::new(
                            crate::node::ImageMeasure {
                                src: src.clone(),
                                natural: Some(natural),
                                aspect,
                                ..crate::node::ImageMeasure::new(node_id)
                            },
                        ))),
                    );
                    let _ = self.tree.taffy.mark_dirty(taffy_id);
                }
                self.push_dirty_flags(node_id, DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                // A source that had failed and now decodes (a reload) leaves
                // the placeholder state its failure gave the Taffy style: a
                // dropped size, and `normal_aligns_as_start` off. Bring them
                // back to what the picture asks for, as a failure does above.
                self.sync_img_placeholder(node_id);

                // `<img>` is `inline-block` in the UA sheet, so a default-styled
                // one is *detached from the root Taffy tree* and pre-measured by
                // `compute_inline_block_layouts` — which `resolve_layout` runs
                // only under `ifc_dirty`. Re-contexting the detached Taffy node
                // therefore changes nothing on its own: the 0x0 box measured
                // while the image was still loading is what stays, however many
                // frames the wake produces. This is the invalidation that makes
                // the decoded size actually reach the box.
                self.tree
                    .seed_ifc(node_id, crate::ifc_scope::IfcSeed::Subtree);

                layout_changed = true;
            }
        }

        layout_changed
    }
}
