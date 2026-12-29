//! A device that keeps getting lost, driven through the event loop's own
//! `settle_gpu_slot` on a slot of the test's own, with no device: `publish`
//! notes one was made, as a window's renderer does, and `lose` is what the
//! device-lost callback calls.
use super::*;
use crate::device_recovery::{GPU_QUICK_LOSS_LIMIT, GPU_SETTLED_AFTER};
use crate::render_surface::compositor_routing_tests::presenting_lock;
use crate::shell::renderer::{Renderer, gpu_presenting, set_gpu_presenting};

fn component(scope: &mut RenderScope) -> NodeHandle {
    scope.create_element("div")
}

struct Driver {
    rt: RinchRuntime,
    slot: &'static GpuSlot,
    now: Instant,
}

impl Driver {
    fn new() -> Self {
        Self {
            rt: RinchRuntime::new("t", 800, 600, component, &[]),
            slot: Box::leak(Box::new(GpuSlot::new())),
            now: Instant::now(),
        }
    }

    /// A window for the next rebuild to try, which it takes from the one
    /// before: one closed since, so its try settles it with no GPU.
    fn await_a_window(&mut self) {
        let window = WindowRole::Other(4242);
        self.rt.gpu_rebuild = Some(GpuRebuild::new(vec![window], Vec::new(), self.now));
    }

    fn settle(&mut self) {
        self.rt.settle_gpu_slot(self.slot, self.now);
    }

    /// The device made now is lost after `uptime`. Answers how long the
    /// event loop waits before it makes the next one.
    fn lose_after(&mut self, uptime: Duration) -> Duration {
        self.slot.note_published(self.now);
        self.now += uptime;
        self.await_a_window();
        let generation = self.slot.generation();
        self.slot
            .lost(generation, wgpu::DeviceLostReason::Unknown, "driver fault");
        self.settle();
        assert_eq!(self.slot.generation(), generation + 1, "retired");
        let Some(next) = self.rt.gpu_rebuild_deadline() else {
            return Duration::ZERO;
        };
        let wait = next - self.now;
        // Not before its time.
        self.now = next - Duration::from_millis(1);
        self.settle();
        assert!(self.rt.gpu_rebuild.is_some(), "still waiting");
        self.now = next;
        self.settle();
        assert!(self.rt.gpu_rebuild.is_none(), "rebuilt");
        wait
    }
}

const QUICK: Duration = Duration::from_millis(20);

fn ms(v: u64) -> Duration {
    Duration::from_millis(v)
}

/// A device lost at once after every rebuild is replaced after longer and
/// longer waits, and given up on at the limit: the windows present with
/// software, one prepared or shown later too, and none makes another device.
#[test]
fn a_device_lost_at_once_each_time_is_given_up_on() {
    let _p = presenting_lock();
    set_gpu_presenting(true);
    let mut d = Driver::new();
    let waits: Vec<_> = (1..GPU_QUICK_LOSS_LIMIT)
        .map(|_| d.lose_after(QUICK))
        .collect();
    assert_eq!(waits, [ms(0), ms(500), ms(1000), ms(2000)]);
    assert!(!gpu_given_up());

    // The last: a prepared window waits for a renderer, and is settled
    // without one.
    d.rt.main.prepared = Some((1.0, 0));
    d.rt.main.awaits_gpu = true;
    assert_eq!(d.lose_after(QUICK), ms(0));
    assert!(gpu_given_up());
    assert!(!gpu_presenting(), "surfaces go the software way");
    assert!(d.rt.gpu_rebuild.is_none(), "nothing left to try");
    assert!(d.rt.main.parked_renderer.is_none(), "none on the GPU");
    assert!(
        !d.rt.main.prepare_gpu(Renderer::Auto, 1.0, (10, 10)),
        "a window prepared later is prepared with software"
    );
}

/// Devices lost just before they count as settled are one recovery; one that
/// ran for longer has a fresh allowance, however many such losses there are.
#[test]
fn a_loss_after_the_device_ran_well_is_replaced_at_once() {
    let mut d = Driver::new();
    for _ in 0..4 * GPU_QUICK_LOSS_LIMIT {
        assert_eq!(d.lose_after(GPU_SETTLED_AFTER), ms(0));
    }
    // Quick losses up to the limit, then a device that lasts.
    let almost = GPU_SETTLED_AFTER - ms(1);
    for wait in [500, 1000, 2000] {
        assert_eq!(d.lose_after(almost), ms(wait));
    }
    assert_eq!(d.lose_after(Duration::from_secs(3600)), ms(0));
    assert_eq!(d.lose_after(QUICK), ms(500), "the count began again");
    assert!(!gpu_given_up());
}

/// Devices the app hands over (`replace_external_gpu`) are taken up at once
/// however often, and neither add to the losses nor clear them.
#[test]
fn a_device_the_app_hands_over_is_no_loss() {
    let mut d = Driver::new();
    assert_eq!(d.lose_after(QUICK), ms(0));
    for _ in 0..4 * GPU_QUICK_LOSS_LIMIT {
        d.slot.note_published(d.now);
        let generation = d.slot.generation();
        d.slot.mark_due(Due::Handover);
        d.await_a_window();
        d.settle();
        assert_eq!(d.slot.generation(), generation + 1, "taken up");
        assert!(d.rt.gpu_rebuild.is_none(), "at once");
    }
    assert!(!gpu_given_up());
    assert_eq!(d.lose_after(QUICK), ms(500), "the second loss in a row");
}

/// An app that allows no software fallback panics, as at startup.
#[test]
fn giving_up_panics_where_the_startup_rule_does() {
    for (choice, configured) in [(Renderer::Gpu, false), (Renderer::Auto, true)] {
        let panic = std::panic::catch_unwind(|| give_up_on_gpu(choice, configured))
            .expect_err("no fallback");
        let message = panic.downcast_ref::<String>().expect("a message");
        assert!(message.contains("lost 5 times in a row"), "{message}");
        assert!(!gpu_given_up());
    }
}
