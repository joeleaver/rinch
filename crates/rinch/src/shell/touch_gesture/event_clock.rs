//! [`EventClock`]: the device's motion-event timestamps on the loop's clock.

use super::*;

/// Puts `MotionEvent::event_time()` onto the loop's own clock, without assuming
/// the two are the same clock.
///
/// **Why the finger's own timestamps are worth this much code.** The launch
/// speed of a fling is a distance divided by a duration — see
/// [`VELOCITY_WINDOW`] — and until this existed the duration was a fiction.
/// Every event drained in one turn of the loop was stamped with the instant the
/// *loop woke up*, so a whole batch of samples carried the same time,
/// [`TouchGesture::push_sample`] collapsed them into one, and the span the
/// distance was divided by was quantised to the frame grid rather than measured
/// off the finger. On a 120Hz panel that is an error of up to 8.3ms on a span of
/// about 58ms. Measured against a digitiser jittering by a quarter of its own
/// interval, loop-stamped samples left 26% of variation in the estimate where
/// event-stamped ones leave 2%.
///
/// **What the handset actually reports**, because this was first written on a
/// guess and the guess was wrong. Across three real gestures on the moto g
/// stylus 5G — 836 position reports — the digitiser's own interval is 4.21ms
/// p50, about 238Hz, corroborated against `/proc/interrupts`. That is *twice*
/// the panel, not half of it. Android then normalises the stream to the
/// display's rate before the app is handed anything, so what arrives here is
/// 120Hz of real samples carrying real times; a 60Hz stream passes through as
/// 60Hz and nothing is ever upsampled. The timestamps are worth reading. The
/// report rate is not worth defending against — see the note on the `Scrolling`
/// arm of [`TouchGesture::process`] for the machinery that came off once that
/// was measured rather than assumed.
///
/// **Why it does not simply convert.** `AMotionEvent_getEventTime` is documented
/// as `java.lang.System.nanoTime()`, and `std::time::Instant` on Android is
/// `CLOCK_MONOTONIC`, and those are the same clock — but "are the same clock" is
/// a fact about a platform, not a fact this file can check, and a shell that
/// silently renders nonsense when it is wrong is a bad trade for the four lines
/// it saves. So no absolute conversion is ever done. Only *differences* within
/// the event clock are used, anchored to one instant the loop observed itself,
/// which is meaningful whatever base the device is counting in.
///
/// **And the anchor corrects itself.** Input latency is never negative: an
/// event exists before the loop reads it. So the anchor with the *smallest*
/// latency is the best estimate of the offset between the two clocks, and any
/// event whose mapped instant lands after the instant the loop observed it has
/// just proved itself the better anchor. Re-anchoring on exactly those events
/// converges on the minimum latency and stays there. An event that maps to more
/// than [`MAX_EVENT_AGE`] ago has not proved anything except that the anchor is
/// stale or the base is not what was assumed, and re-anchoring is the answer to
/// both.
///
/// **One case is deliberately given up on**, and it is worth naming because it
/// looks like a bug from the outside. On the very *first* turn of the loop after
/// an anchor is taken, that anchor pins its own event to the instant the loop
/// read it — a latency of zero, the most optimistic reading possible — so every
/// later event in the same batch maps into the future, is judged the better
/// anchor in turn, and collapses onto the same instant. The batch loses its
/// internal spacing exactly once, and a gesture that both began and ended inside
/// that one turn would have its launch speed measured across a span shorter than
/// it really was. It is the cheapest of the available wrong answers: a flick
/// lasts longer than one turn of the loop, and every turn after the first has an
/// anchor from a previous one to measure against, so the spacing survives —
/// which is the case this spends its life in, and the case
/// `the_event_clock_preserves_the_spacing_between_samples` asserts.
#[derive(Default)]
pub(crate) struct EventClock {
    /// An instant the loop observed, and the device's own timestamp for the
    /// event it observed at that instant.
    anchor: Option<(Instant, i64)>,
}

impl EventClock {
    pub(crate) fn new() -> Self {
        Self { anchor: None }
    }

    /// The instant, on the loop's clock, at which the event stamped `event_ns`
    /// was generated. `now` is when the loop observed it.
    pub(crate) fn instant_for(&mut self, now: Instant, event_ns: i64) -> Instant {
        let (anchor_at, anchor_ns) = *self.anchor.get_or_insert((now, event_ns));
        let offset = event_ns - anchor_ns;
        let mapped = if offset >= 0 {
            anchor_at.checked_add(Duration::from_nanos(offset as u64))
        } else {
            anchor_at.checked_sub(Duration::from_nanos(offset.unsigned_abs()))
        };

        match mapped {
            // The ordinary case: the event happened somewhere between the last
            // time the loop looked and now.
            Some(t) if t <= now && now.duration_since(t) <= MAX_EVENT_AGE => t,
            // Either this event beat the anchor's latency, or the anchor no
            // longer describes anything. Both are answered by believing this
            // event instead, and both leave the caller with `now` — which is
            // exactly what it had before this type existed.
            _ => {
                self.anchor = Some((now, event_ns));
                now
            }
        }
    }
}
