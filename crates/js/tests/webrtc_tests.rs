//! M10#3 TDD tests for WebRTC (`RTCPeerConnection`, `RTCDataChannel`, `MediaStreamTrack`).

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::runtime::JsRuntime;

#[test]
fn peer_connection_signaling_ice_datachannel_and_media_track_end_to_end() {
    let mut rt = JsRuntime::new().expect("runtime");
    let _ = rt
        .eval(
            "
            var pc1 = new RTCPeerConnection({ iceServers: [{ urls: 'stun:127.0.0.1:3478' }] });
            var pc2 = new RTCPeerConnection({ iceServers: [{ urls: 'stun:127.0.0.1:3478' }] });
            var trackEvents = [];
            var iceCount = 0;
            var chatLog = [];

            var localTrack = new MediaStreamTrack('video', 'cam-0');
            var localStream = new MediaStream([localTrack]);
            pc1.addTrack(localTrack, localStream);

            var dc1 = pc1.createDataChannel('telemetry');
            dc1.onmessage = function(ev) { chatLog.push('dc1:' + ev.data); };

            pc2.ontrack = function(ev) {
                trackEvents.push(ev.track.kind + ':' + ev.track.id);
            };
            pc2.ondatachannel = function(ev) {
                var dc2 = ev.channel;
                dc2.onmessage = function(m) {
                    chatLog.push('dc2:' + m.data);
                    dc2.send('ack:' + m.data);
                };
            };

            pc1.onicecandidate = function(ev) {
                if (ev.candidate) {
                    iceCount += 1;
                    pc2.addIceCandidate(ev.candidate);
                }
            };
            pc2.onicecandidate = function(ev) {
                if (ev.candidate) {
                    iceCount += 1;
                    pc1.addIceCandidate(ev.candidate);
                }
            };

            var handshakeDone = false;
            pc1.createOffer().then(function(offer) {
                return pc1.setLocalDescription(offer).then(function() { return offer; });
            }).then(function(offer) {
                return pc2.setRemoteDescription(offer);
            }).then(function() {
                return pc2.createAnswer();
            }).then(function(answer) {
                return pc2.setLocalDescription(answer).then(function() { return answer; });
            }).then(function(answer) {
                return pc1.setRemoteDescription(answer);
            }).then(function() {
                handshakeDone = true;
                dc1.send('ping-m10');
            });
            ",
            "webrtc_e2e.js",
        )
        .expect("eval webrtc");

    for _ in 0..8 {
        let _ = rt.run_microtasks();
    }

    assert_eq!(rt.eval("String(handshakeDone)", "hs.js").unwrap(), "true");
    assert_eq!(rt.eval("iceCount >= 2", "ice.js").unwrap(), "true");
    assert_eq!(
        rt.eval("trackEvents.join(',')", "trk.js").unwrap(),
        "video:cam-0"
    );
    assert_eq!(
        rt.eval("chatLog.join(',')", "dc.js").unwrap(),
        "dc2:ping-m10,dc1:ack:ping-m10"
    );
    assert_eq!(rt.eval("pc1.signalingState", "s1.js").unwrap(), "stable");
    assert_eq!(rt.eval("pc2.signalingState", "s2.js").unwrap(), "stable");
}
