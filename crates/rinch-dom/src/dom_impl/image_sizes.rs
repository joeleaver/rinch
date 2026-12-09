//! Keeping each picture at the size it is drawn at (#3234): the document's
//! half of `image_cache::draw_size`, run at each layout before the pending
//! loads are drained.

use super::RinchDocument;
use crate::image_cache::Fit;
use crate::node::DirtyFlags;
use crate::node::RawNodeId;

impl RinchDocument {
    /// Fit each picture paint drew since the last layout to the size it was
    /// drawn at: hold a smaller level of its file in place of the pixels
    /// held, or decode the file again for a draw larger than the level held
    /// allows (see `image_cache::draw_size`). The nodes drawing a picture
    /// whose pixels changed repaint; no box changes, as a picture is placed
    /// by its file's size whatever level is held.
    pub(crate) fn fit_pictures_to_draws(&mut self) {
        let noted = self.tree.image_cache.take_noted();
        if noted.is_empty() {
            return;
        }
        let loader = self.tree.image_loader.clone();
        for (src, drawn) in noted {
            match self
                .tree
                .image_cache
                .fit_to_draws(&src, drawn, loader.as_ref())
            {
                Fit::Keep => {}
                Fit::Pending => self.repaint_picture_users(&src),
                Fit::Reduced => {
                    self.tree.perf.bump(crate::perf::Counter::ImageReductions);
                    self.repaint_picture_users(&src);
                }
                Fit::Regrow => {
                    self.tree.perf.bump(crate::perf::Counter::ImageRegrows);
                    self.start_regrow(&src, drawn, loader.as_ref());
                }
            }
        }
    }

    /// Decode `src`'s file again for a draw that needs file level `drawn`
    /// (`ImageCache::fit_to_draws` marked it): a `data:` URL here, in place,
    /// as its first decode was; any other source through the loader, whose
    /// answer [`Self::drain_pending_images`] takes in.
    fn start_regrow(
        &mut self,
        src: &str,
        drawn: u32,
        loader: Option<&std::sync::Arc<dyn rinch_core::image::ImageLoader>>,
    ) {
        if src.starts_with("data:") {
            let answer = crate::image_cache::decode_data_url_image(src).map(std::sync::Arc::new);
            let ok = answer.is_ok();
            self.tree.image_cache.finish_regrow_in_place(src, answer);
            if ok {
                self.repaint_picture_users(src);
            }
            return;
        }
        match loader {
            Some(loader) => crate::image_cache::request_image_load_at(
                self.doc_key,
                src.to_string(),
                loader.clone(),
                drawn,
            ),
            // The loader was taken away since the picture loaded: nothing can
            // decode it again, so the level held stays.
            None => self
                .tree
                .image_cache
                .finish_regrow_in_place(src, Err("no image loader".to_string())),
        }
    }

    /// Mark every node drawing `src` paint-dirty: its `<img>`s and the
    /// nodes whose `background-image` or `mask-image` names it.
    pub(crate) fn repaint_picture_users(&mut self, src: &str) {
        let ids: Vec<RawNodeId> = self
            .tree
            .nodes
            .iter()
            .filter_map(|(id, node)| {
                let img = node.tag() == Some("img") && node.attributes().get("src") == Some(src);
                (img || node.computed_style.paint_image_urls().any(|url| url == src)).then_some(id)
            })
            .collect();
        for id in ids {
            self.push_dirty_flags(id, DirtyFlags::PAINT);
        }
    }
}
