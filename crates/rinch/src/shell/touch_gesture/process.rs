//! [`TouchGesture::process`]: one motion event through the state machine.

use super::*;

impl TouchGesture {
    pub(crate) fn new() -> Self {
        Self {
            state: TouchState::Idle,
            velocity_x: 0.0,
            velocity_y: 0.0,
            scroll_origin: (0.0, 0.0),
            last_momentum: None,
            samples: [None; SAMPLE_WINDOW],
            sample_count: 0,
        }
    }

    /// `now` is passed in rather than read from the clock so that the whole
    /// recogniser stays a pure function of its inputs, and a test can hold a
    /// finger down for 500ms without sleeping.
    ///
    /// # Why a cancel and no scroll-end
    ///
    /// [`PlatformEvent::PointerCancel`] says "the interaction you had is gone",
    /// and the only thing here that takes one away is a scroll claiming the
    /// gesture. The obvious sibling — a "the finger lifted after scrolling"
    /// event — is deliberately absent, on three grounds:
    ///
    /// - Nothing could consume it. A scroll reaches the document as
    ///   `MouseWheel`, which only moves a container that can actually scroll; a
    ///   row that wants to know it was swiped never sees the deltas in the first
    ///   place, so handing it the lift would complete half a gesture.
    /// - The lift is not when the scroll ends. Momentum keeps emitting wheel
    ///   deltas after the finger is gone (see [`Self::tick_momentum`]), so an
    ///   end fired on `Up` would be a lie for as long as the list is still
    ///   coasting — an honest one has to wait for the fling to settle, which is
    ///   a design of its own and not this one.
    /// - It would be a second end-of-gesture channel. The pointer stream this
    ///   recogniser is being grown towards ends with a release the document
    ///   already understands, and two events meaning "the finger is up" is one
    ///   more than anyone can keep in agreement.
    pub(crate) fn process(
        &mut self,
        action: TouchAction,
        x: f32,
        y: f32,
        now: Instant,
        events: &mut Vec<PlatformEvent>,
    ) {
        match action {
            TouchAction::Down => {
                self.velocity_x = 0.0;
                self.velocity_y = 0.0;
                self.last_momentum = None;
                self.forget_samples();
                self.scroll_origin = (x, y);
                self.state = TouchState::Pending { x, y, down_at: now };
                events.push(PlatformEvent::MouseMove { x, y });
            }
            TouchAction::Move => {
                match self.state {
                    TouchState::Pending {
                        x: start_x,
                        y: start_y,
                        ..
                    } => {
                        let dx = x - start_x;
                        let dy = y - start_y;
                        if dx.abs() > SCROLL_THRESHOLD || dy.abs() > SCROLL_THRESHOLD {
                            // Crossed threshold — switch to scrolling, which
                            // also drops the pending long press.
                            //
                            // The scroll has just taken the gesture over, and
                            // this is the moment the document has to hear about
                            // it: not at the lift, half a second later, but now,
                            // while it still might complete whatever the press
                            // started. Emitted on the crossing frame, so exactly
                            // once per gesture — `Scrolling` never returns to
                            // `Pending`.
                            events.push(PlatformEvent::PointerCancel);
                            // The crossing point is where the drag starts from,
                            // so the slop the finger spent getting here is not
                            // also scrolled — the same place the old code
                            // started subtracting from.
                            self.state = TouchState::Scrolling;
                            self.push_sample(now, x, y);
                        }
                    }
                    // **A move draws itself, the moment it arrives**, and it
                    // is worth saying why that plain sentence needed defending.
                    //
                    // Card K40 briefly did not do this. It held the samples
                    // back and let a once-per-frame resampler decide how far
                    // the content had got to, on the theory that the digitiser
                    // reported more slowly than the 120Hz loop consumed, so
                    // that half of all presented frames carried no new finger
                    // position and the list advanced on the digitiser's clock
                    // while the pictures advanced on the panel's. It is a real
                    // failure mode and Android's own `InputConsumer` resamples
                    // for exactly it. It is not this handset's.
                    //
                    // Measured instead of assumed, the theory did not survive.
                    // The moto g stylus 5G's digitiser reports every 4.21ms at
                    // the median — about 238Hz, twice the panel and not half of
                    // it — and Android normalises that stream to the display's
                    // rate before the app is handed anything, so a `Move`
                    // arrives per frame and never less often. The share of
                    // presented frames on which the list did not move was 0.0%
                    // at every touch rate tried, *before* any fix: the thing
                    // the resampler existed to remove does not occur here. (A
                    // later run, after the removal, saw a few per cent of still
                    // frames — but only because the app's own frame took 18ms
                    // rather than the panel's 8.3, so the loop occasionally
                    // turned twice inside one touch interval. That is a paint
                    // that is too slow, and no amount of resampling the finger
                    // makes a frame arrive.) What
                    // it did do was cost 12ms of deliberate lag — 4 to 13px of
                    // a 349px drag, a list that visibly trails the finger — and
                    // make the 60Hz case on the GPU path worse rather than
                    // better, 18.0% of per-frame variation becoming 36.5% with
                    // a growing three-frame beat. So it came out. See
                    // [`EventClock`] for the numbers and how they were taken;
                    // the velocity rewrite in [`VELOCITY_WINDOW`] is the half
                    // of that card which measured true and stayed.
                    //
                    // The delta is read off the newest sample rather than a
                    // `last_x` kept beside it, so there is exactly one record
                    // of where the finger was and the launch speed is computed
                    // from the same positions the drag drew.
                    TouchState::Scrolling => {
                        let last = self.newest_position();
                        self.push_sample(now, x, y);
                        if let Some((last_x, last_y)) = last {
                            let (ox, oy) = self.scroll_origin;
                            events.push(PlatformEvent::MouseWheel {
                                x: ox,
                                y: oy,
                                delta_x: (x - last_x) as f64,
                                delta_y: (y - last_y) as f64,
                            });
                        }
                    }
                    // The menu is already open under the finger; scrolling what
                    // is behind it is never what was asked for.
                    TouchState::LongPressed => {}
                    TouchState::Idle => {
                        events.push(PlatformEvent::MouseMove { x, y });
                    }
                }
            }
            TouchAction::Up => {
                match self.state {
                    TouchState::Pending { x, y, .. } => {
                        // Didn't exceed threshold and didn't outlast the
                        // long-press deadline — this was a tap
                        events.push(PlatformEvent::MouseDown {
                            x,
                            y,
                            button: MouseButton::Left,
                        });
                        events.push(PlatformEvent::MouseUp {
                            x,
                            y,
                            button: MouseButton::Left,
                        });
                    }
                    TouchState::Scrolling => {
                        // The launch speed, measured here and nowhere else,
                        // because this is the last instant at which the samples
                        // that describe the flick still exist — `forget_samples`
                        // below is what ends the gesture. See
                        // [`VELOCITY_WINDOW`].
                        let (vx, vy) = self.sample_velocity(now);
                        self.velocity_x = vx;
                        self.velocity_y = vy;
                        // The fling starts here, so the first tick has a real
                        // instant to measure itself against like every tick
                        // after it. See `last_momentum` and issue #558.
                        self.last_momentum = Some(now);

                        // End of scroll drag — momentum will be applied in
                        // tick(). No event: the document was told this gesture
                        // was no longer its own back when the scroll claimed it,
                        // and a lift adds nothing to that. Nor is there any
                        // travel left owing: every move drew itself as it
                        // arrived, so the picture is already where the finger
                        // is and the fling starts from there.
                    }
                    // The context event was dispatched half a second ago. The
                    // release only closes the press it opened — no left-button
                    // pair, so the long press cannot also activate whatever it
                    // was held over.
                    TouchState::LongPressed => {
                        events.push(PlatformEvent::MouseUp {
                            x,
                            y,
                            button: MouseButton::Right,
                        });
                    }
                    TouchState::Idle => {}
                }
                self.state = TouchState::Idle;
                self.forget_samples();
            }
            TouchAction::Cancel => {
                match self.state {
                    // The system took the contact away from an unresolved press
                    // — a parent view claiming the gesture, the app going to the
                    // background. Same message as a scroll taking it over, for
                    // the same reason: the press will never be completed.
                    TouchState::Pending { .. } => events.push(PlatformEvent::PointerCancel),
                    // A long press that already fired still gets its release:
                    // the press pair stays balanced and `:active` cannot stick.
                    // It is not cancelled — the context event *completed*, and
                    // telling the document to tear down the menu the same finger
                    // just opened is the opposite of what happened.
                    TouchState::LongPressed => events.push(PlatformEvent::MouseUp {
                        x,
                        y,
                        button: MouseButton::Right,
                    }),
                    // Already cancelled on the crossing frame; a second one
                    // would be a cancel with nothing left to cancel.
                    TouchState::Scrolling | TouchState::Idle => {}
                }
                self.state = TouchState::Idle;
                self.velocity_x = 0.0;
                self.velocity_y = 0.0;
                // The clock goes with the velocity it timed, as it does on
                // `Down`. Nothing can read a stale one — `tick_momentum`'s
                // stop-threshold arm clears it before anything else looks —
                // so this is symmetry rather than a fix, and it is pinned on
                // the field because there is no behaviour to observe.
                self.last_momentum = None;
                self.forget_samples();
            }
            TouchAction::HoverMove => {
                events.push(PlatformEvent::MouseMove { x, y });
            }
            TouchAction::Other => {}
        }
    }
}
