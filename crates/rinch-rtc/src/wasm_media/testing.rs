//! Hooks for rinch-rtc's own tests (not API).

/// Remote `<audio>` elements in the page, over every peer.
pub fn remote_audio_elements() -> u32 {
    super::document()
        .and_then(|d| d.query_selector_all("[data-rinch-rtc-audio]").ok())
        .map(|l| l.length())
        .unwrap_or(0)
}

/// Local tracks whose browser track is held.
pub fn live_local_tracks() -> usize {
    super::LOCAL_WEB.with(|l| l.borrow().len())
}

/// Frames a video source painted into its track.
pub fn video_frames_taken(writer: &crate::media::VideoSourceWriter) -> u64 {
    writer.slot.taken.load(std::sync::atomic::Ordering::Relaxed)
}

/// Samples an audio source took off its queue.
pub fn audio_samples_taken(writer: &crate::media::AudioSourceWriter) -> u64 {
    writer
        .queue
        .taken
        .load(std::sync::atomic::Ordering::Relaxed)
}

/// The browser track behind a remote track.
pub fn remote_media_track(track: &crate::media::RemoteTrack) -> Option<web_sys::MediaStreamTrack> {
    super::with_peer(track.peer, |p| {
        p.remotes.get(&track.key).map(|r| Clone::clone(&r.track))
    })
    .flatten()
}

/// The id of the browser track `sender` carries.
pub fn sender_track_id(sender: &crate::media::Sender) -> Option<String> {
    super::sender(sender.peer, sender.key)?
        .track()
        .map(|t| t.id())
}

/// The browser track behind a local track (to feed a test's own
/// analysis).
pub fn local_media_track(track: &crate::media::LocalTrack) -> Option<web_sys::MediaStreamTrack> {
    super::local_track(track.key())
}
