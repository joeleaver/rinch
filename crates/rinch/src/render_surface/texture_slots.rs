//! A surface's texture slot: the newest texture given to it, who still reads
//! which texture, and the ones the producer may draw into again (#3894).
//!
//! The slot keeps the newest texture until another replaces it, whatever
//! becomes of the window. Everyone who reads a texture takes a *hold* on it
//! ([`TextureSlot::hold`]) and drops it once the submission that reads it has
//! been made. A [published](GpuTextureRegistrar::publish) texture is free when
//! it has been replaced and the last hold on it is gone: that is the drop of
//! the last [`TextureHold`], which the slot's own entry counts among. Nothing
//! waits for the GPU: one queue runs submissions in order, so what the
//! producer submits next runs after the last read.
//!
//! No lock is held while wgpu or the app's code runs.

use std::collections::VecDeque;
use std::sync::{MutexGuard, Weak};

use super::*;

/// How often a texture replaced while its surface is not
/// [visible](GpuTextureRegistrar::is_visible) comes free: a producer that
/// waits for free textures then draws once a second instead of spinning.
const HIDDEN_FREE_INTERVAL_MS: u32 = 1000;

/// A texture handed to a surface with [`GpuTextureRegistrar::publish`], and
/// handed back by [`GpuTextureRegistrar::take_free`].
#[derive(Debug)]
pub struct SurfaceTexture {
    /// The texture, with `TEXTURE_BINDING` usage, and `COPY_SRC` for a
    /// `RenderSurface` component, which reads it back.
    pub texture: wgpu::Texture,
    /// The view the window composites.
    pub view: wgpu::TextureView,
    /// Width and height in pixels.
    pub size: (u32, u32),
    /// The [generation](crate::shell::desktop::GpuHandle::generation) of the
    /// device it was made on.
    pub generation: u64,
    /// The app's own number, which rinch only hands back.
    pub token: u64,
}

/// The count on one published texture: its last clone's drop gives the
/// texture back to its slot.
pub(crate) struct TextureHold {
    slot: Weak<TextureSlot>,
    frame: Option<SurfaceTexture>,
}

impl Drop for TextureHold {
    fn drop(&mut self) {
        if let (Some(frame), Some(slot)) = (self.frame.take(), self.slot.upgrade()) {
            slot.give_back(frame);
        }
    }
}

#[derive(Default)]
struct SlotState {
    /// The texture the surface shows.
    newest: Option<TextureSource>,
    /// `newest` was published and nothing has read it yet: a producer that
    /// draws one frame for each that is shown waits for this to end.
    unread: bool,
    /// Textures the producer may take.
    free: Vec<SurfaceTexture>,
    /// Textures given back while the surface was not visible: one a second
    /// becomes free.
    waiting: VecDeque<SurfaceTexture>,
    /// The timer that frees one of `waiting` is armed.
    timer: bool,
    /// Published textures not free yet: the newest, held and waiting ones.
    out: usize,
    /// The last handle is gone: nothing can show the surface again, but the
    /// frames that place it already.
    closed: bool,
    /// The frames of a presenter thread that place the surface
    /// ([`Placement`]): the presenter reads the newest texture for as long.
    placed: usize,
}

type OnFree = Arc<dyn Fn() + Send + Sync>;

/// One surface's texture slot, shared by its handle and its registrars.
pub(crate) struct TextureSlot {
    surface_id: usize,
    /// The interface thread the surface was made on, whose timers free the
    /// waiting textures.
    pub(super) home: rinch_core::HostThread,
    state: Mutex<SlotState>,
    on_free: Mutex<Option<OnFree>>,
    /// rinch's own producer, a surface worker's thread: told when a texture
    /// comes free, when the newest is first read, and at a mount.
    watcher: Mutex<Option<OnFree>>,
    /// The surface is registered (its component is mounted, or it is a named
    /// one that has not been unregistered).
    mounted: AtomicBool,
}

/// Every surface's slot, mounted or not: a lost device's textures leave them
/// all.
static SLOTS: Mutex<Vec<Weak<TextureSlot>>> = Mutex::new(Vec::new());

thread_local! {
    /// The slots whose `on_free` callback is running on this thread.
    static CALLING: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

impl TextureSlot {
    fn new(surface_id: usize) -> Arc<Self> {
        let slot = Arc::new(Self {
            surface_id,
            home: rinch_core::HostThread::current(),
            state: Mutex::default(),
            on_free: Mutex::new(None),
            watcher: Mutex::new(None),
            mounted: AtomicBool::new(false),
        });
        let mut slots = SLOTS.lock().unwrap();
        slots.retain(|slot| slot.strong_count() > 0);
        slots.push(Arc::downgrade(&slot));
        slot
    }

    fn state(&self) -> MutexGuard<'_, SlotState> {
        self.state.lock().unwrap()
    }

    pub(super) fn set_mounted(&self, mounted: bool) {
        self.mounted.store(mounted, Ordering::Release);
        self.tell_watcher();
    }

    /// Have `f` told of what the slot's textures do (see `watcher`), from
    /// whichever thread it happens on. It must not block.
    #[cfg(surface_worker)]
    pub(crate) fn watch(&self, f: Option<OnFree>) {
        let replaced = std::mem::replace(&mut *self.watcher.lock().unwrap(), f);
        drop(replaced);
    }

    pub(super) fn tell_watcher(&self) {
        let watcher = self.watcher.lock().unwrap().clone();
        if let Some(f) = watcher {
            f();
        }
    }

    /// Whether the newest texture was published and nothing has read it yet.
    #[cfg(surface_worker)]
    pub(crate) fn awaits_reader(&self) -> bool {
        let state = self.state();
        state.unread && state.newest.is_some()
    }

    /// Whether the surface is mounted and in a window that is shown, and not
    /// minimised or covered as far as its presenter thread was told.
    pub(super) fn is_visible(&self) -> bool {
        self.mounted.load(Ordering::Acquire) && surface_shown(self.surface_id)
    }

    /// Make `source` the newest texture. The one it replaces is let go of
    /// after the lock.
    pub(super) fn set(&self, source: TextureSource) {
        let mut state = self.state();
        let replaced = if state.closed {
            Some(source)
        } else {
            state.unread = false;
            state.newest.replace(source)
        };
        drop(state);
        drop(replaced);
    }

    /// [`GpuTextureRegistrar::publish`]'s swap.
    #[expect(
        clippy::result_large_err,
        reason = "the texture itself is handed back; a box would allocate to refuse it"
    )]
    pub(super) fn publish(self: &Arc<Self>, frame: SurfaceTexture) -> Result<(), SurfaceTexture> {
        let mut state = self.state();
        // Asked under the lock: a texture of a device replaced before this is
        // refused, and one let in is there for `drop_lost_textures`, which
        // looks after the generation has moved.
        if !made_on_current_device(frame.generation) {
            return Err(frame);
        }
        if state.closed {
            // Nothing will show it, and it is not handed back: a producer that
            // goes by its free textures would never run out of them, nor see
            // that its callback is gone.
            return Ok(());
        }
        state.out += 1;
        state.unread = true;
        let source = TextureSource {
            texture: frame.texture.clone(),
            view: frame.view.clone(),
            width: frame.size.0,
            height: frame.size.1,
            generation: frame.generation,
            _hold: Some(Arc::new(TextureHold {
                slot: Arc::downgrade(self),
                frame: Some(frame),
            })),
        };
        let replaced = state.newest.replace(source);
        drop(state);
        drop(replaced);
        Ok(())
    }

    /// Ask `f` about the newest texture, if its device has not been replaced
    /// (#1788). A texture source of an old device is dropped: a render thread
    /// may register one after `forget_gpu_device` cleared the slot. A published
    /// texture is left to [`Self::drop_lost`], which misses none: dropping it
    /// calls the app, and the caller may have the registry borrowed.
    fn with_live<R>(&self, f: impl FnOnce(Option<&TextureSource>) -> R) -> R {
        self.with_live_and_unread(|source, _| f(source))
    }

    /// [`Self::with_live`], with [`SlotState::unread`] under the same lock.
    fn with_live_and_unread<R>(&self, f: impl FnOnce(Option<&TextureSource>, &mut bool) -> R) -> R {
        let live = |source: &TextureSource| made_on_current_device(source.generation);
        let mut guard = self.state();
        let state = &mut *guard;
        let stale = state
            .newest
            .take_if(|source| !live(source) && source._hold.is_none());
        let answer = f(
            state.newest.as_ref().filter(|source| live(source)),
            &mut state.unread,
        );
        drop(guard);
        if stale.is_some() {
            tracing::debug!("rinch: a texture registered on a replaced GPU device is dropped");
        }
        answer
    }

    /// The newest texture, held until the answer is dropped: keep it until
    /// the submission that reads the texture has been made.
    pub(crate) fn hold(&self) -> Option<TextureSource> {
        // One lock: a texture published after this one was taken stays unread.
        let (held, first) = self.with_live_and_unread(|source, unread| {
            let held = source.map(TextureSource::share);
            let first = held.is_some() && std::mem::take(unread);
            (held, first)
        });
        if first {
            self.tell_watcher();
        }
        held
    }

    /// Whether the slot has a texture of the current device.
    pub(crate) fn has_texture(&self) -> bool {
        self.with_live(|source| source.is_some())
    }

    /// Whether the newest texture, if there is one, meets `f`.
    pub(super) fn newest_is(&self, f: impl FnOnce(&wgpu::Texture) -> bool) -> Option<bool> {
        self.with_live(|source| source.map(|s| f(&s.texture)))
    }

    pub(super) fn take_free(&self) -> Vec<SurfaceTexture> {
        std::mem::take(&mut self.state().free)
    }

    pub(super) fn set_on_free(&self, f: OnFree) {
        let replaced = self.on_free.lock().unwrap().replace(f);
        drop(replaced);
        // A surface closed already may have nothing left to announce.
        self.drop_callback_when_done();
    }

    /// The last hold on a replaced texture is gone.
    fn give_back(self: &Arc<Self>, frame: SurfaceTexture) {
        let visible = self.is_visible();
        let state = self.state();
        // One of a replaced device is only to be dropped, and a closed
        // surface shows nothing more: no reason to wait for either.
        if visible || state.closed || !made_on_current_device(frame.generation) {
            self.release(state, [frame]);
        } else {
            self.wait(state, frame);
            // Seen again since it was asked: whoever frees the waiting ones
            // for that may have looked before this one was there.
            if self.is_visible() {
                self.free_all_waiting();
            }
        }
    }

    /// Make `frames` free and tell the producer.
    fn release(
        &self,
        mut state: MutexGuard<'_, SlotState>,
        frames: impl IntoIterator<Item = SurfaceTexture>,
    ) {
        let before = state.free.len();
        state.free.extend(frames);
        let freed = state.free.len() - before;
        state.out -= freed;
        drop(state);
        if freed > 0 {
            self.tell_watcher();
            self.call_on_free();
        }
        self.drop_callback_when_done();
    }

    /// Put `frame` with the ones that come free one a second.
    fn wait(self: &Arc<Self>, mut state: MutexGuard<'_, SlotState>, frame: SurfaceTexture) {
        state.waiting.push_back(frame);
        // A presenter that places the surface frees them itself, also while
        // the interface thread is stuck (`free_one_placed`).
        let arm = state.placed == 0 && !std::mem::replace(&mut state.timer, true);
        drop(state);
        if arm {
            self.arm_timer();
        }
    }

    /// Once the surface is closed and every texture it had is free, drop the
    /// app's callback: it may own a registrar, which would keep the slot, and
    /// its textures, for good.
    fn drop_callback_when_done(&self) {
        let state = self.state();
        let callback = if state.closed && state.out == 0 {
            self.on_free.lock().unwrap().take()
        } else {
            None
        };
        drop(state);
        drop(callback);
    }

    /// Free one waiting texture in a second, on the interface thread's timer.
    fn arm_timer(self: &Arc<Self>) {
        let slot = Arc::downgrade(self);
        self.home.run(move || {
            rinch_core::unowned(|| {
                rinch_core::set_timeout(HIDDEN_FREE_INTERVAL_MS, move || {
                    if let Some(slot) = slot.upgrade() {
                        slot.free_one_waiting();
                    }
                });
            });
        });
    }

    fn free_one_waiting(self: &Arc<Self>) {
        let mut state = self.state();
        if state.placed > 0 {
            // A presenter has taken the surface over since the timer was set.
            state.timer = false;
            return;
        }
        let one = state.waiting.pop_front();
        state.timer = !state.waiting.is_empty();
        let again = state.timer;
        self.release(state, one);
        if again {
            self.arm_timer();
        }
    }

    /// Whether a texture waits to come free.
    pub(crate) fn has_waiting(&self) -> bool {
        !self.state().waiting.is_empty()
    }

    /// Free one waiting texture: the presenter thread's part, once a second
    /// while its window cannot be seen.
    pub(crate) fn free_one_placed(&self) {
        let mut state = self.state();
        let one = state.waiting.pop_front();
        self.release(state, one);
    }

    /// The size of the newest texture, of the current device.
    pub(crate) fn newest_size(&self) -> Option<(u32, u32)> {
        self.with_live(|source| source.map(|s| (s.width, s.height)))
    }

    /// Free every waiting texture now.
    pub(crate) fn free_all_waiting(&self) {
        let mut state = self.state();
        let waiting = std::mem::take(&mut state.waiting);
        self.release(state, waiting);
    }

    /// Give up what was made on a device that has been replaced.
    fn drop_lost(&self) {
        let stale = self
            .state()
            .newest
            .take_if(|source| !made_on_current_device(source.generation));
        drop(stale);
        self.free_all_waiting();
    }

    /// The surface's last handle is gone: its newest texture is free once
    /// nothing holds it, and the waiting ones are free now. While a presenter
    /// thread's frame places the surface, that frame goes on showing the
    /// newest texture, and the last [`Placement`]'s drop lets go of it.
    fn close(&self) {
        let mut state = self.state();
        state.closed = true;
        let newest = if state.placed == 0 {
            state.newest.take()
        } else {
            None
        };
        drop(state);
        drop(newest);
        self.free_all_waiting();
    }

    /// Call the app, with no lock held. Not from inside its own callback on
    /// this thread: one that publishes frees the texture it replaces, and
    /// would be called for that without end.
    fn call_on_free(&self) {
        struct Calling;
        impl Drop for Calling {
            fn drop(&mut self) {
                let _ = CALLING.try_with(|c| c.borrow_mut().pop());
            }
        }
        let Some(f) = self.on_free.lock().unwrap().clone() else {
            return;
        };
        // An error: the thread is ending, and nested calls cannot be told.
        let enter = CALLING.try_with(|calling| {
            let mut calling = calling.borrow_mut();
            let nested = calling.contains(&self.surface_id);
            if !nested {
                calling.push(self.surface_id);
            }
            !nested
        });
        if enter == Ok(true) {
            let _calling = Calling;
            f();
        }
    }
}

/// A surface's place in a frame given to a presenter thread: while one is
/// left, the slot keeps its newest texture, also after the surface's last
/// handle is gone, and the presenter frees what waits.
pub(crate) struct Placement(Arc<TextureSlot>);

impl Placement {
    pub(crate) fn new(slot: Arc<TextureSlot>) -> Self {
        slot.state().placed += 1;
        Self(slot)
    }

    pub(crate) fn slot(&self) -> &Arc<TextureSlot> {
        &self.0
    }
}

impl Drop for Placement {
    fn drop(&mut self) {
        let mut state = self.0.state();
        state.placed -= 1;
        if state.placed > 0 {
            return;
        }
        let newest = if state.closed {
            state.newest.take()
        } else {
            None
        };
        // What still waits comes free by the interface's timer from here.
        let arm = !state.waiting.is_empty() && !std::mem::replace(&mut state.timer, true);
        drop(state);
        drop(newest);
        if arm {
            self.0.arm_timer();
        }
    }
}

/// The slot as the surface's handles share it: the last one's drop closes it.
pub(crate) struct SlotOwner(Arc<TextureSlot>);

impl SlotOwner {
    pub(super) fn new(surface_id: usize) -> Self {
        Self(TextureSlot::new(surface_id))
    }

    pub(super) fn shared(&self) -> Arc<TextureSlot> {
        self.0.clone()
    }
}

impl std::ops::Deref for SlotOwner {
    type Target = Arc<TextureSlot>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for SlotOwner {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// Every slot's textures of a replaced device leave it, the surface mounted
/// or not, and come free for their producers to drop.
pub(super) fn drop_lost_textures() {
    let slots: Vec<_> = SLOTS
        .lock()
        .unwrap()
        .iter()
        .filter_map(Weak::upgrade)
        .collect();
    for slot in slots {
        slot.drop_lost();
    }
}

/// A device has been made or has replaced a lost one, or none will: the
/// producers that wait for one look again.
pub(crate) fn device_changed() {
    let slots: Vec<_> = SLOTS
        .lock()
        .unwrap()
        .iter()
        .filter_map(Weak::upgrade)
        .collect();
    for slot in slots {
        slot.tell_watcher();
    }
}

/// A window has painted the surfaces `ids`: what waited for one that is
/// visible again is free.
pub(super) fn free_waiting_of_shown(ids: &[usize]) {
    let slots: Vec<_> = SLOTS
        .lock()
        .unwrap()
        .iter()
        .filter_map(Weak::upgrade)
        .filter(|slot| ids.contains(&slot.surface_id))
        .collect();
    for slot in slots {
        if slot.is_visible() {
            slot.free_all_waiting();
        }
    }
}

/// What a surface worker's thread asks of its surface.
#[cfg(surface_worker)]
impl GpuTextureRegistrar {
    pub(crate) fn slot(&self) -> &TextureSlot {
        &self.texture_slot
    }

    pub(crate) fn is_mounted(&self) -> bool {
        self.shared.is_mounted()
    }
}

#[cfg(test)]
impl TextureSlot {
    /// Put `source` in the slot past every check.
    pub(crate) fn put_unchecked(&self, source: TextureSource) {
        self.state().newest = Some(source);
    }

    /// Whether a presenter thread's frame places the surface.
    pub(crate) fn is_placed(&self) -> bool {
        self.state().placed > 0
    }

    /// Whether the slot has no texture, a stale one counting as one.
    pub(crate) fn is_empty(&self) -> bool {
        self.state().newest.is_none()
    }
}

/// Tests: runs a closure where a read of the app's textures is submitted, in
/// [`readback_on`](super::readback_on) and in the window's composite.
#[cfg(test)]
pub(crate) mod read_probe {
    use std::cell::RefCell;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Point {
        /// The hold is taken, the read not submitted.
        Held,
        /// The read is submitted and the hold let go of, nothing waited for.
        Submitted,
        /// A window's paint has its viewports' CPU frames, not the textures.
        Collected,
        /// A window's paint is done, and what its frame places not looked up.
        Placing,
        /// A window's paint is done, and its presenter thread not told.
        Painted,
    }

    type Probe = Box<dyn FnMut(Point)>;

    thread_local! {
        static PROBE: RefCell<Option<Probe>> = const { RefCell::new(None) };
    }

    pub(crate) fn set(probe: Option<Probe>) {
        PROBE.with(|p| *p.borrow_mut() = probe);
    }

    pub(crate) fn at(point: Point) {
        PROBE.with(|p| {
            if let Some(probe) = p.borrow_mut().as_mut() {
                probe(point);
            }
        });
    }
}
