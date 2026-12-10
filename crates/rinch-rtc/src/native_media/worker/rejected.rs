//! Which m-sections a negotiation rejected: their transceivers are
//! stopped, and the remote tracks they carried end (`PeerWorker::refresh`).

use std::sync::Arc;

use webrtc::peer_connection::PeerConnection;

/// The mids of the m-sections the negotiated descriptions reject (port 0,
/// not `bundle-only`): their transceivers are stopped for good (RFC 8829,
/// 5.10 and 5.11).
pub(super) async fn rejected_mids(pc: &Arc<dyn PeerConnection>) -> Vec<String> {
    let mut out = Vec::new();
    for d in [
        pc.current_remote_description().await,
        pc.current_local_description().await,
    ]
    .into_iter()
    .flatten()
    {
        out.extend(rejected_in(&d.sdp));
    }
    out
}

/// [`rejected_mids`] of one SDP.
fn rejected_in(sdp: &str) -> Vec<String> {
    // Per m-section: (port 0, bundle-only, mid).
    let mut sections: Vec<(bool, bool, Option<String>)> = Vec::new();
    for line in sdp.lines().map(str::trim_end) {
        if let Some(m) = line.strip_prefix("m=") {
            let port = m.split_whitespace().nth(1).unwrap_or("");
            sections.push((port == "0" || port.starts_with("0/"), false, None));
        } else if let Some(s) = sections.last_mut() {
            if line == "a=bundle-only" {
                s.1 = true;
            } else if let Some(mid) = line.strip_prefix("a=mid:") {
                s.2 = Some(mid.to_string());
            }
        }
    }
    sections
        .into_iter()
        .filter(|(zero, bundle_only, _)| *zero && !*bundle_only)
        .filter_map(|(_, _, mid)| mid)
        .collect()
}

#[cfg(test)]
mod rejected_tests {
    use super::rejected_in;

    #[test]
    fn only_a_port_0_section_that_is_not_bundle_only_is_rejected() {
        let sdp = "v=0\r\n\
            m=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:0\r\n\
            m=video 0 UDP/TLS/RTP/SAVPF 96\r\na=inactive\r\na=mid:1\r\n\
            m=video 0 UDP/TLS/RTP/SAVPF 96\r\na=bundle-only\r\na=mid:2\r\n\
            m=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\na=mid:3\r\n";
        assert_eq!(rejected_in(sdp), ["1"]);
    }
}
