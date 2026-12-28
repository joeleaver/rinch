//! A renderer whose frames another thread presents (#3894).

use std::collections::{HashMap, HashSet};
use std::ops::Deref;
use std::sync::Arc;

use peniko::Color;
use peniko::kurbo::Rect;
use rinch_dom::paint::SurfacePixelData;

use super::WgpuRenderer;
#[cfg(test)]
use crate::render_surface::read_probe;
use crate::render_surface::{
    InSceneReason, PlaceSource, PlacedPixels, Placement, SurfaceShared, drawn_by_callback,
    pixel_buffer_of, shared_of,
};
use crate::shell::presenter::{
    Painted, PlacedAt, PresenterThread, StoppingPresenter, SurfacePlace, UiFrame, UiRing,
};

/// A surface whose CPU frames the presenter thread may show. It is shown so
/// though it has a texture by the end of the paint, which drew a place for
/// pixels: a texture no frame places has the interface asked for a paint
/// ([`Mailbox::surface_frame`]).
///
/// [`Mailbox::surface_frame`]: crate::shell::presenter::Mailbox::surface_frame
pub(crate) struct PixelPlace {
    pub(crate) id: usize,
    source: PlacedPixels,
    shared: Arc<SurfaceShared>,
    /// The frame's size this paint is made for.
    pub(crate) size: (u32, u32),
    /// Its place in `composite_layers`, when the paint has layers: a
    /// `GameViewport`'s.
    pub(crate) layer: Option<usize>,
}

/// The renderer's end of its window's presenter thread.
pub(crate) struct Threaded {
    thread: PresenterThread,
    ring: UiRing,
    /// The pixels copied into the ring since [`Self::take_copied`].
    copied: u64,
}

impl Deref for Threaded {
    type Target = PresenterThread;
    fn deref(&self) -> &PresenterThread {
        &self.thread
    }
}

impl Threaded {
    /// The pixels copied for the presenter since this was last asked.
    pub(crate) fn take_copied(&mut self) -> u64 {
        std::mem::take(&mut self.copied)
    }
}

/// Whether a layer at `viewport`, cut to `clip`, is anywhere in the window.
/// Rects are `(x, y, w, h)` in physical pixels.
fn in_view(
    viewport: (f32, f32, f32, f32),
    clip: Option<(f32, f32, f32, f32)>,
    window: (u32, u32),
) -> bool {
    let mut seen = Rect::new(0.0, 0.0, window.0 as f64, window.1 as f64);
    for (x, y, w, h) in std::iter::once(viewport).chain(clip) {
        let rect = Rect::from_origin_size((x as f64, y as f64), (w as f64, h as f64));
        // Disjoint ones meet in an empty rect.
        seen = seen.intersect(rect);
    }
    seen.area() > 0.0
}

impl WgpuRenderer {
    /// Present from a thread of its own from now on, to `window`; see
    /// [`PresenterThread::start`]. Without one it goes on in line, and says so.
    pub(crate) fn start_presenter(
        &mut self,
        window: Option<&dyn winit::window::Window>,
        handlers: Option<crate::composited_frame::PresenterHandlers>,
        wake: Box<dyn Fn() + Send + Sync>,
    ) {
        let presenter = self.presenter.take_for_thread();
        match PresenterThread::start(presenter, window, handlers, wake) {
            Ok(thread) => {
                self.thread = Some(Threaded {
                    thread,
                    ring: UiRing::default(),
                    copied: 0,
                });
            }
            Err((presenter, e)) => {
                tracing::error!("rinch: no presenter thread for a window: {e}");
                self.presenter = *presenter;
            }
        }
    }

    /// Stop the presenter thread, if there is one: the window has to outlive
    /// what is answered.
    pub(crate) fn stop_presenter(&mut self) -> Option<StoppingPresenter> {
        self.thread.take().map(|t| t.thread.stop())
    }

    /// Start a paint's [`Self::pixel_places`] with the `RenderSurface` frames
    /// it collected. Answers the surfaces it may split; none in line.
    pub(crate) fn start_pixel_places(
        &mut self,
        frames: &HashMap<usize, SurfacePixelData>,
    ) -> HashSet<usize> {
        self.pixel_places.clear();
        if self.thread.is_none() {
            return HashSet::new();
        }
        for (id, px) in frames {
            // Not a texture's pixels, read back.
            if pixel_buffer_of(*id).is_some() {
                self.place_pixels(*id, (px.width, px.height), None);
            }
        }
        self.pixel_places.iter().map(|place| place.id).collect()
    }

    /// Have the presenter thread, if there is one, show surface `id`, whose
    /// CPU frame of this `size` the paint collected. Not one no texture can
    /// hold.
    pub(crate) fn place_pixels(&mut self, id: usize, size: (u32, u32), layer: Option<usize>) {
        let side = 1..=self.device.limits().max_texture_dimension_2d;
        if self.thread.is_none() || !side.contains(&size.0) || !side.contains(&size.1) {
            return;
        }
        let buffer = crate::render_surface::buffer_of(id);
        if let Some((buffer, shared)) = buffer.zip(shared_of(id)) {
            self.pixel_places.push(PixelPlace {
                id,
                source: PlacedPixels::new(buffer),
                shared,
                size,
                layer,
            });
        }
    }

    /// Whether surface `id` is split already, for CPU frames of this `size`: a
    /// new one is then no damage.
    pub(crate) fn keeps_split_pixels(&self, id: usize, size: (u32, u32)) -> bool {
        self.split.kept_extents(id) == Some(size)
    }

    /// Give the presenter thread the UI texture as it is now: copy what
    /// `painted` changed there, submitted with the frame's `encoder`.
    pub(super) fn hand_to_thread(
        &mut self,
        base_color: Color,
        mut encoder: wgpu::CommandEncoder,
        painted: &Painted,
    ) {
        let mut frame = self.ui_frame(base_color);
        #[cfg(test)]
        read_probe::at(read_probe::Point::Placing);
        self.place_surfaces(&mut frame);
        let Some(threaded) = &mut self.thread else {
            return;
        };
        threaded.ring.note_painted(painted);
        if !threaded.ring.has_free() {
            // The frame nobody took has one.
            threaded.thread.mailbox().withdraw_frame();
        }
        let (slot, pixels) = threaded
            .ring
            .copy(&self.device, &mut encoder, &self.render_texture);
        threaded.copied += pixels;
        // Before the frame is given: the presenter's read comes after.
        let end = crate::gpu_submit::submit(&self.queue, Some(encoder.finish()));
        self.in_flight.end(end);
        frame.ui = slot.texture().clone();
        frame.slot = Some(slot);
        #[cfg(test)]
        read_probe::at(read_probe::Point::Painted);
        for surface in threaded.thread.put_frame(frame) {
            crate::render_surface::repaint_window(surface);
        }
        // The frame reads the textures from their slots.
        self.texture_holds.clear();
        self.image_holds.clear();
    }

    /// Have `frame` show the app's textures from their slots, the newest at
    /// each composite, and not the ones this paint held.
    fn place_surfaces(&mut self, frame: &mut UiFrame) {
        frame.generation = self
            .texture_holds
            .iter()
            .chain(&self.image_holds)
            .map(|(_, t)| t.generation)
            .find(|g| *g != 0)
            .unwrap_or_else(crate::shell::desktop::gpu_generation);
        let layered = !self.gpu_layers.is_empty();
        let split = self.split_surface_ids();
        let window = (self.render_texture.width(), self.render_texture.height());
        // A viewport out of view is placed too: its next texture is no reason
        // to paint.
        let viewports = self.texture_holds.iter().enumerate().map(|(index, held)| {
            if layered {
                let layer = &self.gpu_layers[index];
                let seen = in_view(layer.viewport, layer.clip_rect, window);
                (held, PlacedAt::Layer(index), seen)
            } else {
                (held, PlacedAt::Split, split.contains(&held.0))
            }
        });
        // One drawn in the scene is in the UI texture: its next texture takes
        // a paint.
        let images = self
            .image_holds
            .iter()
            .filter(|(id, _)| split.contains(id))
            .map(|held| (held, PlacedAt::Split, true));
        frame.surfaces = viewports
            .chain(images)
            .filter_map(|((id, texture), at, seen)| {
                Some(SurfacePlace {
                    id: *id,
                    source: PlaceSource::Texture(Placement::new(
                        crate::render_surface::texture_slot_of(*id)?,
                    )),
                    painted_for: (texture.width, texture.height),
                    at,
                    seen,
                    shared: shared_of(*id)?,
                })
            })
            .collect();
        let cpu_layered = !self.composite_layers.is_empty();
        let layers = &self.composite_layers;
        let pixels = self.pixel_places.drain(..).filter_map(|place| {
            let (at, seen) = match place.layer.filter(|_| cpu_layered) {
                Some(index) => {
                    let layer = &layers[index];
                    let seen = in_view(layer.viewport, layer.clip_rect, window);
                    (PlacedAt::PixelLayer(index), seen)
                }
                // A slice of one with a GPU render callback shows that, and one
                // whose first texture came amid the collection the texture.
                None if split.contains(&place.id)
                    && !drawn_by_callback(place.id)
                    && !self.texture_holds.iter().any(|(id, _)| *id == place.id) =>
                {
                    (PlacedAt::Split, true)
                }
                None => return None,
            };
            Some(SurfacePlace {
                id: place.id,
                source: PlaceSource::Pixels(place.source),
                painted_for: place.size,
                at,
                seen,
                shared: place.shared,
            })
        });
        frame.surfaces.extend(pixels);
        // A placed one's frames take no paint, unless a paint draws them.
        frame.in_scene = std::mem::take(&mut self.in_scene);
        frame.in_scene.retain(|(id, why)| {
            *why == InSceneReason::RenderCallback || !frame.surfaces.iter().any(|p| p.id == *id)
        });
        if let Some(split) = &mut frame.split {
            split.forget_live(frame.surfaces.iter().map(|place| place.id));
        }
    }

    /// The debug screenshot of a window a presenter thread presents.
    #[cfg(any(feature = "debug", test))]
    pub(crate) fn capture_from(
        &self,
        thread: &PresenterThread,
    ) -> Result<(u32, u32, Vec<u8>), rinch_platform::RenderError> {
        use rinch_platform::RenderError;
        let picture = thread.capture().map_err(RenderError::Internal)?;
        let texture = &picture.texture;
        let (w, h) = (texture.width(), texture.height());
        crate::shell::screenshot::capture_live_texture_rgba(
            &self.life,
            &self.device,
            &self.queue,
            texture,
            w,
            h,
            texture.format(),
        )
        .map(|rgba| (w, h, rgba))
        .map_err(RenderError::Internal)
    }
}
