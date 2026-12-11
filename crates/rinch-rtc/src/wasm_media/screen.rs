//! Screen share on the web (#3207): `getDisplayMedia`, the browser's own
//! picker, asked for a picture no larger than [`ScreenOptions`] allows at
//! no more than its frame rate, the track marked `contentHint = "detail"`
//! (the browser's encoder then keeps text sharp rather than motion smooth).
//! The person stopping the share from the browser's own bar ends the track
//! (its `ended` event), as an unplugged camera does.
//!
//! Tests replace `getDisplayMedia` with their own function
//! (`testing::fake_display_media`), so no picker is ever shown.

use super::*;
use crate::media::ScreenOptions;
use web_sys::DisplayMediaStreamConstraints;

thread_local! {
    /// A test's stand-in for `navigator.mediaDevices.getDisplayMedia`:
    /// called with the constraints, it returns a promise of a stream.
    pub(super) static FAKE: RefCell<Option<js_sys::Function>> = const { RefCell::new(None) };
}

/// `{ max: v }`, for a constraint.
fn at_most(v: f64) -> Object {
    let o = Object::new();
    let _ = Reflect::set(&o, &"max".into(), &v.into());
    o
}

fn constraints(o: &ScreenOptions) -> DisplayMediaStreamConstraints {
    let video = MediaTrackConstraints::new();
    let _ = Reflect::set(
        &video,
        &"width".into(),
        &at_most(f64::from(o.max_width.max(1))),
    );
    let _ = Reflect::set(
        &video,
        &"height".into(),
        &at_most(f64::from(o.max_height.max(1))),
    );
    let _ = Reflect::set(
        &video,
        &"frameRate".into(),
        &at_most(f64::from(o.fps.clamp(1, 60))),
    );
    // The Screen Capture spec's `cursor`; a browser that does not know it
    // ignores it (and shows the pointer).
    let cursor = if o.cursor { "always" } else { "never" };
    let _ = Reflect::set(&video, &"cursor".into(), &cursor.into());
    let c = DisplayMediaStreamConstraints::new();
    c.set_video(&video);
    c.set_audio(&JsValue::FALSE);
    c
}

/// Calls `getDisplayMedia` now, synchronously, so the call is inside the
/// click or key handler that called `LocalTrack::screen` (a browser allows
/// it only there), and gives the future of its answer.
fn get_display_media(
    c: DisplayMediaStreamConstraints,
) -> impl Future<Output = Result<MediaStream, MediaError>> + 'static {
    let promise = (|| -> Result<js_sys::Promise, MediaError> {
        Ok(match FAKE.with(|f| f.borrow().clone()) {
            Some(fake) => fake
                .call1(&JsValue::NULL, &c)
                .map(|p| js_sys::Promise::resolve(&p))
                .map_err(|e| gum_error(&e))?,
            None => window()
                .ok_or_else(|| MediaError::NotSupported("no window".into()))?
                .navigator()
                .media_devices()
                .map_err(|_| {
                    MediaError::NotSupported(
                        "navigator.mediaDevices (needs a secure context)".into(),
                    )
                })?
                .get_display_media_with_constraints(&c)
                // No getDisplayMedia at all (a phone's browser): a TypeError.
                .map_err(|e| gum_error(&e))?,
        })
    })();
    async move {
        JsFuture::from(promise?)
            .await
            .map(|s| s.unchecked_into())
            .map_err(|e| gum_error(&e))
    }
}

/// [`LocalTrack::can_share_screen`](crate::media::LocalTrack::can_share_screen)
/// on the web: `navigator.mediaDevices.getDisplayMedia` is a function (or a
/// test replaced it). It is absent outside a secure context and in most
/// phones' browsers.
pub(crate) fn screen_availability() -> Result<(), MediaError> {
    if FAKE.with(|f| f.borrow().is_some()) {
        return Ok(());
    }
    let devices = window()
        .ok_or_else(|| MediaError::NotSupported("no window".into()))?
        .navigator()
        .media_devices()
        .map_err(|_| {
            MediaError::NotSupported("navigator.mediaDevices (needs a secure context)".into())
        })?;
    match Reflect::get(&devices, &"getDisplayMedia".into()) {
        Ok(f) if f.is_function() => Ok(()),
        _ => Err(MediaError::NotSupported(
            "this browser has no getDisplayMedia".into(),
        )),
    }
}

/// [`LocalTrack::screen`](crate::media::LocalTrack::screen) on the web.
pub(crate) fn open_screen(
    key: u64,
    o: ScreenOptions,
) -> impl Future<Output = Result<(), MediaError>> + 'static {
    request_with(
        key,
        MediaKind::Video,
        get_display_media(constraints(&o)),
        |track| {
            // `contentHint` is not in web-sys's MediaStreamTrack.
            let _ = Reflect::set(track, &"contentHint".into(), &"detail".into());
        },
    )
}
