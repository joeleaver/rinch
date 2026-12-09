//! Keeping each picture at the size it is drawn at, not its file's (#3234).
//!
//! A photo decoded at its file's size holds `w * h * 4` bytes however small
//! it is drawn: a 4032x3024 phone photo is 46.5 MiB, drawn 776px wide in a
//! mail. Paint already draws a picture minified to half its size or less from
//! a mipmap level of it (`crate::image_minify`, as Chrome does), so the full
//! pixels are only the source of that level. This module lets a document's
//! cache entry hold the level in their place, and decode the file again when
//! the picture is drawn larger than the level held allows.
//!
//! **What reaches the cache.** Every draw of a reducible picture
//! ([`DecodedImage::reducible`]: pixels rinch decoded from a file it can be
//! given again) is noted with the mipmap level *of the file* it needs
//! ([`ImageCache::note_draw`]): the transform it was drawn under is the
//! file's pixels to the device, the window's scale factor and any CSS
//! transform included, so a HiDPI window needs the larger level it should.
//! A draw at the level held notes nothing, so a picture settled at its size
//! costs one comparison a draw. Several draws of one picture (two `<img>`s
//! naming it, two sizes) note the smallest level, the largest size.
//!
//! **When it changes**, at the document's next layout
//! ([`RinchDocument::fit_pictures_to_draws`](crate::RinchDocument)):
//! - Drawn **smaller** than the level held: the entry takes the minified copy
//!   paint made for that draw (`image_minify::cached_copy`), which *is* that
//!   level of the file. No pixels are made or copied for it, and the file's
//!   pixels are freed once no document holds them. When the copy is not
//!   made yet (the frame's minify budget refused it, and asked for a repaint
//!   that makes it), the next draw notes the picture again.
//! - Drawn **larger** than the level held allows: the file is decoded again
//!   (a `data:` URL in place; any other source through its loader, sharing
//!   the store as any load does), and until it lands the level held is drawn
//!   scaled up, as a browser draws a picture still decoding at its new size.
//!
//! **No thrash.** A picture drawn at two sizes by turns, one of them in a
//! part of the window that is not repainted for a while, would otherwise be
//! reduced at each repaint of the small one and decoded again at each of the
//! large one. Each entry keeps the largest size a regrow was for (its
//! `floor`, the smallest level) and is never reduced past it again, so a
//! picture is decoded again at most once per level it grows through. A
//! regrow can bring more than its floor (a `data:` URL's whole file, or the
//! store's primary): drawn small again before its large draw paints, the
//! picture is reduced to the floor, that level made from the pixels held
//! under the draws' minify budget, since no draw made it.
//!
//! **Loads in flight and failures.** While a reload or a regrow of a picture
//! is out, its draws note nothing: the answer is fitted when it is drawn. A
//! regrow that failed (the loader's error, or no loader) keeps the level
//! held and is not tried again until the picture is replaced, so a failing
//! loader is not asked at every paint.
//!
//! **Shared pictures (#2757).** Documents on one thread drawing one shared
//! picture at one size take the same copy (`image_minify` keys its copies by
//! the picture's identity and size), so they share the level as they shared
//! the file's pixels. The store keeps the levels a document took
//! ([`note_reduced`]), so a document asking for the
//! source afterwards takes the best one still held instead of decoding the
//! file again.
//!
//! **Not reduced:** pixels an app handed over (`register_rgba`,
//! [`ImageLoadResult::Decoded`], [`ImageCache::insert_decoded`]), which are
//! the app's own buffer, and SVG files, which are rasterised per draw. An app
//! that needs a picture's original pixels has its file: its loader gave it,
//! or the `data:` URL is the file.

use super::*;
use std::cell::RefCell;

/// What a document's cache does about one picture's noted draws
/// ([`ImageCache::fit_to_draws`]).
pub(crate) enum Fit {
    /// Nothing: the level held fits, or the entry changed since.
    Keep,
    /// The level the entry is to hold is not made yet (this frame's minify
    /// budget refused it): its users repaint, so the next frame notes the
    /// picture again and makes more of it.
    Pending,
    /// The entry now holds a smaller level; the nodes drawing it repaint, so
    /// nothing drawn holds the larger pixels any more.
    Reduced,
    /// The picture is drawn larger than the level held: decode the file again
    /// ([`ImageCache::begin_regrow`] has marked it).
    Regrow,
}

/// The draws a document's paint noted since its last layout: each source's
/// smallest file level drawn (see the module docs).
#[derive(Default)]
pub(crate) struct NotedDraws(pub(super) RefCell<HashMap<String, u32>>);

impl ImageCache {
    /// Note that `image`, the picture held for `src`, was drawn under
    /// `file_to_device` (its file's pixels to the device) with `sampling`.
    /// Notes nothing when the draw needs the level held, so a picture
    /// settled at its size costs one comparison a draw.
    ///
    /// Only an `Auto` draw is drawn from a mipmap level (`image_minify`); a
    /// `pixelated` or `crisp-edges` one samples the file's own pixels, so it
    /// needs level 0 at any size.
    pub fn note_draw(
        &self,
        src: &str,
        image: &DecodedImage,
        file_to_device: peniko::kurbo::Affine,
        sampling: crate::paint::painter::ImageSampling,
    ) {
        if !image.reducible() {
            return;
        }
        let level = match sampling {
            crate::paint::painter::ImageSampling::Auto => {
                let (fw, fh) = image.file_size();
                crate::image_minify::mip_level(fw, fh, file_to_device)
            }
            _ => 0,
        };
        let held = image.level();
        if level == held || self.reloading.contains_key(src) {
            // The level held fits, or a load of the picture (a reload or a
            // regrow) is in flight, whose answer is noted when it is drawn.
            return;
        }
        let Some(entry) = self.entries.get(src) else {
            return;
        };
        if entry.pinned
            || (level > held && entry.floor <= held)
            || (level < held && entry.regrow_failed)
        {
            // An app's own picture, one already as small as its floor lets
            // it be, or one that could not be decoded again larger.
            return;
        }
        let mut noted = self.noted.0.borrow_mut();
        match noted.get_mut(src) {
            Some(at) => *at = (*at).min(level),
            None => {
                noted.insert(src.to_string(), level);
            }
        }
    }

    /// Whether paint noted a picture drawn at a size the level held does not
    /// fit: the next layout owes it `fit_to_draws`, which a host whose
    /// loop runs only when something is dirty must ask about
    /// (`NodeTree::has_deferred_minify` does).
    pub fn has_noted_draws(&self) -> bool {
        !self.noted.0.borrow().is_empty()
    }

    /// The draws noted since the last call: each source with the smallest
    /// file level a draw of it needed.
    pub(crate) fn take_noted(&mut self) -> Vec<(String, u32)> {
        self.noted.0.get_mut().drain().collect()
    }

    /// Fit `src`'s entry to its draws, the smallest of which needed file level
    /// `drawn` (see the module docs). `doc_loader` is the document's own loader,
    /// which the store keys a level it takes by, as it keys the load.
    pub(crate) fn fit_to_draws(
        &mut self,
        src: &str,
        drawn: u32,
        doc_loader: Option<&Arc<dyn ImageLoader>>,
    ) -> Fit {
        let Some(entry) = self.entries.get_mut(src) else {
            return Fit::Keep;
        };
        let ImageState::Decoded(image) = &entry.state else {
            return Fit::Keep;
        };
        if entry.pinned || !image.reducible() {
            return Fit::Keep;
        }
        let held = image.level();
        if drawn < held {
            if entry.regrow_failed {
                return Fit::Keep;
            }
            entry.floor = entry.floor.min(drawn);
            return if self.begin_regrow(src) {
                Fit::Regrow
            } else {
                Fit::Keep
            };
        }
        let target = drawn.min(entry.floor);
        // A reload is on its way: what it brings is fitted when drawn.
        if target <= held || self.reloading.contains_key(src) {
            return Fit::Keep;
        }
        let (fw, fh) = image.file_size();
        let (w, h) = crate::image_minify::level_size(fw, fh, target);
        let level = if target == drawn {
            // Paint drew from this copy; a draw the budget refused asked for
            // its node again, whose draw notes the picture again.
            let Some(level) = crate::image_minify::cached_copy(image, w, h) else {
                return Fit::Keep;
            };
            level
        } else {
            // The floor keeps the picture larger than any draw now needs, at
            // a level no draw made: a regrow's answer larger than it asked
            // for (a `data:` URL's whole file, or the store's primary) whose
            // large draw is gone. Make that level, under the draws' budget.
            match crate::image_minify::level_copy(image, w, h, target - held) {
                Some(level) => level,
                None => return Fit::Pending,
            }
        };
        debug_assert_eq!(level.level(), target);
        if !src.starts_with("data:")
            && let Some(loader) = doc_loader
        {
            note_reduced(src, loader, &level);
        }
        self.put(src.to_string(), ImageState::Decoded(level));
        Fit::Reduced
    }

    /// Mark `src`, drawn larger than its level held allows, for decoding
    /// again: the picture held stays on screen until the new one lands, as
    /// for a reload of a decoded picture, and a failure keeps it. Answers
    /// whether the caller should start the load: `false` while a load of it
    /// is already in flight (a reload or a regrow), whose answer is fitted
    /// when drawn.
    fn begin_regrow(&mut self, src: &str) -> bool {
        if self.reloading.contains_key(src) {
            return false;
        }
        self.reloading.insert(src.to_string(), false);
        self.regrowing.insert(src.to_string());
        true
    }

    /// Whether `src`'s load in flight is a regrow ([`Self::begin_regrow`]):
    /// its answer is the same picture at a larger size, which changes no
    /// box, so its users only repaint.
    pub(super) fn take_regrow_answer(&mut self, src: &str) -> bool {
        self.regrowing.remove(src)
    }

    /// The sources whose regrow answer [`Self::drain_pending`] took in since
    /// the last call: their users repaint (no box changed).
    pub fn take_regrown(&mut self) -> Vec<String> {
        std::mem::take(&mut self.regrown)
    }

    /// Take the answer of a `data:` URL's regrow, decoded again in place: the
    /// file's own pixels in `src`'s entry, or, when the decode failed, the
    /// level held kept.
    pub(crate) fn finish_regrow_in_place(
        &mut self,
        src: &str,
        answer: Result<Arc<DecodedImage>, String>,
    ) {
        self.regrowing.remove(src);
        self.reloading.remove(src);
        match answer {
            Ok(image) => self.put(src.to_string(), ImageState::Decoded(image)),
            Err(e) => {
                tracing::warn!("Decoding {src} again at a larger size failed: {e}");
                self.note_regrow_failed(src);
            }
        }
    }

    /// Record that `src`'s regrow failed and its level held stays: it is not
    /// decoded again for a larger draw until its picture is replaced.
    pub(super) fn note_regrow_failed(&mut self, src: &str) {
        if let Some(entry) = self.entries.get_mut(src)
            && matches!(entry.state, ImageState::Decoded(_))
        {
            entry.regrow_failed = true;
        }
    }
}
