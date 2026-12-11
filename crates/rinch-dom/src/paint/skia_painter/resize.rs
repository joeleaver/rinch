//! [`TinySkiaPainter::resize`]: a new surface, the old one's buffers given
//! back first.
//!
//! Assigning the new pixmap over the old one allocates the new before the
//! old is dropped, so the heap briefly held both, and with them every pooled
//! mask and layer pixmap at the old size: measured with `examples/mem-probe`
//! (scene `resize`), the heap's high-water rose 14 MB above the steady state
//! on the step to 4K. Everything surface-sized is now dropped before the new
//! surface is allocated.

use tiny_skia::Pixmap;

use super::TinySkiaPainter;

impl TinySkiaPainter {
    /// Resize the painting surface, clearing all content. A zero width or
    /// height, or the size the surface has, changes nothing.
    ///
    /// Every buffer the painter holds for the old surface (the surface, the
    /// clip masks and saved layers, the pooled mask buffers and layer
    /// pixmaps) is dropped
    /// before the new surface is allocated, so the old and new sizes are
    /// never held at once.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        if width == self.pixmap.width() && height == self.pixmap.height() {
            return;
        }
        self.clip_mask = None;
        self.layer_stack.clear();
        self.lifted.clear();
        self.layer_marks.clear();
        self.touched = None;
        // `clear` keeps a `Vec`'s capacity, not its elements' buffers: the
        // masks and pixmaps themselves are dropped here.
        self.mask_pool.clear();
        self.mask_pool_bytes = 0;
        self.layer_pool.clear();
        self.mask_use.live = 0;
        self.layer_use.live = 0;
        replace_freeing_first(
            &mut self.pixmap,
            || Pixmap::new(1, 1).expect("a 1x1 pixmap"),
            || Pixmap::new(width, height).expect("invalid pixmap dimensions"),
        );
    }
}

/// Replace `*slot` with `make()`, dropping the old value before `make` runs:
/// `*slot = make()` evaluates `make()` while the old value is still alive.
/// `placeholder` makes what `*slot` holds in between (a cheap value).
fn replace_freeing_first<T>(
    slot: &mut T,
    placeholder: impl FnOnce() -> T,
    make: impl FnOnce() -> T,
) {
    drop(std::mem::replace(slot, placeholder()));
    *slot = make();
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    /// A value that counts how many of its kind are alive, and records that
    /// count as each is made.
    struct Tracked {
        live: Rc<RefCell<usize>>,
    }

    impl Tracked {
        fn new(live: &Rc<RefCell<usize>>, alive_at_make: &RefCell<Vec<usize>>) -> Self {
            alive_at_make.borrow_mut().push(*live.borrow());
            *live.borrow_mut() += 1;
            Self { live: live.clone() }
        }
    }

    impl Drop for Tracked {
        fn drop(&mut self) {
            *self.live.borrow_mut() -= 1;
        }
    }

    #[test]
    fn the_old_value_is_dropped_before_the_new_is_made() {
        let live = Rc::new(RefCell::new(0));
        let alive_at_make = RefCell::new(Vec::new());
        let mut slot = Some(Tracked::new(&live, &alive_at_make));
        replace_freeing_first(
            &mut slot,
            || None,
            || Some(Tracked::new(&live, &alive_at_make)),
        );
        // The new value was made with none alive: the old one was gone.
        // `*slot = make()` would record `[0, 1]`.
        assert_eq!(*alive_at_make.borrow(), vec![0, 0]);
        assert_eq!(*live.borrow(), 1);
        assert!(slot.is_some());
    }

    #[test]
    fn resize_gives_a_cleared_surface_of_the_new_size_and_empties_the_pools() {
        let mut p = TinySkiaPainter::new(40, 30);
        p.pixmap.data_mut().fill(7);
        p.mask_pool.push(vec![0; 40 * 30]);
        p.mask_pool_bytes = 40 * 30;
        p.layer_pool.push(Pixmap::new(40, 30).unwrap());
        p.resize(60, 20);
        assert_eq!((p.pixmap.width(), p.pixmap.height()), (60, 20));
        assert!(p.pixmap.data().iter().all(|&b| b == 0));
        assert_eq!(p.pooled_buffers(), (0, 0));
        assert_eq!(p.pooled_mask_bytes(), 0);
    }

    #[test]
    fn resize_to_the_same_size_or_a_zero_dimension_keeps_the_surface() {
        let mut p = TinySkiaPainter::new(40, 30);
        p.pixmap.data_mut().fill(7);
        p.resize(40, 30);
        p.resize(0, 30);
        p.resize(40, 0);
        assert_eq!((p.pixmap.width(), p.pixmap.height()), (40, 30));
        assert!(p.pixmap.data().iter().all(|&b| b == 7));
    }
}
