//! Per-realm `RTCPeerConnection` and `RTCDataChannel` state table for [`crate::host::Host`].

use boa_engine::JsValue;

const MAX_PEER_CONNECTIONS: usize = 32;
const MAX_DATA_CHANNELS: usize = 64;

#[derive(Clone, Debug)]
pub(crate) struct LocalTrackSpec {
    pub kind: String,
    pub id: String,
}

#[derive(Clone, Debug)]
struct DataChannelEntry {
    label: String,
    paired_dc: Option<usize>,
    js_obj: Option<JsValue>,
}

#[derive(Clone, Debug)]
struct PeerEntry {
    signaling_state: String,
    ice_state: String,
    connection_state: String,
    remote_peer: Option<usize>,
    local_tracks: Vec<LocalTrackSpec>,
    local_channels: Vec<usize>,
    delivered_remote_tracks: bool,
    delivered_remote_channels: bool,
    js_obj: Option<JsValue>,
}

/// Per-realm WebRTC signaling, track, and DataChannel store with private fields.
#[derive(Default)]
pub(crate) struct WebRtcStore {
    peers: Vec<PeerEntry>,
    channels: Vec<DataChannelEntry>,
}

impl WebRtcStore {
    pub(crate) fn create_peer(&mut self, js_obj: JsValue) -> Result<usize, &'static str> {
        if self.peers.len() >= MAX_PEER_CONNECTIONS {
            return Err("RTCPeerConnection limit exceeded");
        }
        let id = self.peers.len();
        self.peers.push(PeerEntry {
            signaling_state: "stable".to_owned(),
            ice_state: "new".to_owned(),
            connection_state: "new".to_owned(),
            remote_peer: None,
            local_tracks: Vec::new(),
            local_channels: Vec::new(),
            delivered_remote_tracks: false,
            delivered_remote_channels: false,
            js_obj: Some(js_obj),
        });
        Ok(id)
    }

    pub(crate) fn create_channel(
        &mut self,
        pc_id: usize,
        label: String,
    ) -> Result<usize, &'static str> {
        if self.channels.len() >= MAX_DATA_CHANNELS {
            return Err("RTCDataChannel limit exceeded");
        }
        let id = self.channels.len();
        self.channels.push(DataChannelEntry {
            label,
            paired_dc: None,
            js_obj: None,
        });
        if let Some(peer) = self.peers.get_mut(pc_id) {
            peer.local_channels.push(id);
        }
        Ok(id)
    }

    pub(crate) fn attach_channel_obj(&mut self, dc_id: usize, obj: JsValue) {
        if let Some(dc) = self.channels.get_mut(dc_id) {
            dc.js_obj = Some(obj);
        }
    }

    pub(crate) fn channel_obj(&self, dc_id: usize) -> Option<JsValue> {
        self.channels.get(dc_id).and_then(|d| d.js_obj.clone())
    }

    pub(crate) fn paired_channel_id(&self, dc_id: usize) -> Option<usize> {
        self.channels.get(dc_id).and_then(|d| d.paired_dc)
    }

    pub(crate) fn peer_obj(&self, pc_id: usize) -> Option<JsValue> {
        self.peers.get(pc_id).and_then(|p| p.js_obj.clone())
    }

    pub(crate) fn add_track(&mut self, pc_id: usize, kind: String, id: String) {
        if let Some(peer) = self.peers.get_mut(pc_id) {
            peer.local_tracks.push(LocalTrackSpec { kind, id });
        }
    }

    pub(crate) fn build_sdp(&self, pc_id: usize) -> Result<String, &'static str> {
        let Some(peer) = self.peers.get(pc_id) else {
            return Err("invalid RTCPeerConnection");
        };
        let mut lines = vec![
            "v=0".to_owned(),
            format!("o=megi {} 2 IN IP4 127.0.0.1", pc_id + 1000),
            "s=MegiWebRTC".to_owned(),
            "t=0 0".to_owned(),
            format!("a=megi-peer:{pc_id}"),
        ];
        for (idx, t) in peer.local_tracks.iter().enumerate() {
            lines.push(format!("m={} 9 UDP/TLS/RTP/SAVPF 96", t.kind));
            lines.push(format!("a=mid:t{idx}"));
            lines.push(format!("a=ice-ufrag:ufrag{pc_id}"));
            lines.push(format!("a=ice-pwd:pwdmegiwebrtc{:08}", pc_id));
            lines.push("a=fingerprint:sha-256 00:11:22:33".to_owned());
            lines.push(format!("a=megi-track:{}:{}", t.kind, t.id));
        }
        for &dc_id in &peer.local_channels {
            let label = &self.channels[dc_id].label;
            lines.push("m=application 9 UDP/DTLS/SCTP webrtc-datachannel".to_owned());
            lines.push(format!("a=mid:dc{dc_id}"));
            lines.push(format!("a=ice-ufrag:ufrag{pc_id}"));
            lines.push(format!("a=ice-pwd:pwdmegiwebrtc{:08}", pc_id));
            lines.push(format!("a=megi-dc:{dc_id}:{label}"));
        }
        Ok(lines.join("\r\n") + "\r\n")
    }

    pub(crate) fn set_local_desc(
        &mut self,
        pc_id: usize,
        sdp_type: &str,
    ) -> (&'static str, String) {
        let sig = if sdp_type == "offer" {
            "have-local-offer"
        } else {
            "stable"
        };
        if let Some(peer) = self.peers.get_mut(pc_id) {
            peer.signaling_state = sig.to_owned();
            if sdp_type == "answer" {
                peer.ice_state = "connected".to_owned();
                peer.connection_state = "connected".to_owned();
            } else {
                peer.ice_state = "checking".to_owned();
                peer.connection_state = "connecting".to_owned();
            }
        }
        let cand = format!(
            "candidate:1 1 udp 2122260223 127.0.0.1 {} typ host",
            50000 + pc_id
        );
        (sig, cand)
    }

    pub(crate) fn set_remote_desc(
        &mut self,
        pc_id: usize,
        sdp_type: &str,
        sdp: &str,
    ) -> Result<RemoteSetOutcome, &'static str> {
        if !sdp.contains("v=0") {
            return Err("invalid SDP missing v=0");
        }
        let remote_id = sdp.lines().find_map(|line| {
            line.trim()
                .strip_prefix("a=megi-peer:")
                .and_then(|s| s.parse::<usize>().ok())
        });
        let sig = if sdp_type == "offer" {
            "have-remote-offer"
        } else {
            "stable"
        };
        if let Some(peer) = self.peers.get_mut(pc_id) {
            peer.signaling_state = sig.to_owned();
            peer.remote_peer = remote_id;
            if sdp_type == "answer" {
                peer.ice_state = "connected".to_owned();
                peer.connection_state = "connected".to_owned();
            }
        }
        if let Some(rid) = remote_id
            && let Some(rp) = self.peers.get_mut(rid)
        {
            rp.remote_peer = Some(pc_id);
        }

        let mut incoming_tracks = Vec::new();
        let mut new_channels = Vec::new();
        if let Some(rid) = remote_id {
            let should_tracks = self
                .peers
                .get_mut(pc_id)
                .is_some_and(|p| !std::mem::replace(&mut p.delivered_remote_tracks, true));
            if should_tracks && let Some(rp) = self.peers.get(rid) {
                incoming_tracks = rp.local_tracks.clone();
            }

            // Deliver any DataChannels originated by either side once the peer link is established.
            let target_ids = [pc_id, rid];
            for receiver_id in target_ids {
                let sender_id = if receiver_id == pc_id { rid } else { pc_id };
                let should_dc = self
                    .peers
                    .get(sender_id)
                    .is_some_and(|s| !s.local_channels.is_empty())
                    && self.peers.get_mut(receiver_id).is_some_and(|r| {
                        !std::mem::replace(&mut r.delivered_remote_channels, true)
                    });
                if should_dc {
                    let sender_dcs = self.peers[sender_id].local_channels.clone();
                    for s_dc_id in sender_dcs {
                        if self.channels[s_dc_id].paired_dc.is_none()
                            && self.channels.len() < MAX_DATA_CHANNELS
                        {
                            let label = self.channels[s_dc_id].label.clone();
                            let r_dc_id = self.channels.len();
                            self.channels.push(DataChannelEntry {
                                label: label.clone(),
                                paired_dc: Some(s_dc_id),
                                js_obj: None,
                            });
                            self.channels[s_dc_id].paired_dc = Some(r_dc_id);
                            new_channels.push((receiver_id, r_dc_id, label));
                        }
                    }
                }
            }
        }

        Ok(RemoteSetOutcome {
            signaling_state: sig,
            connection_state: if sdp_type == "answer" {
                "connected"
            } else {
                "connecting"
            },
            incoming_tracks,
            new_channels,
        })
    }

    pub(crate) fn mark_ice_connected(&mut self, pc_id: usize) -> Option<&'static str> {
        let peer = self.peers.get_mut(pc_id)?;
        peer.ice_state = "connected".to_owned();
        Some("connected")
    }
}

pub(crate) struct RemoteSetOutcome {
    pub signaling_state: &'static str,
    pub connection_state: &'static str,
    pub incoming_tracks: Vec<LocalTrackSpec>,
    pub new_channels: Vec<(usize, usize, String)>,
}
