//! RFC 4566 / RFC 8829 Session Description Protocol (SDP) parser & serializer for WebRTC (M10#3).

use super::error::RtcNetError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SdpType {
    Offer,
    Answer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IceCandidateDesc {
    pub foundation: String,
    pub component: u16,
    pub protocol: String,
    pub priority: u32,
    pub address: String,
    pub port: u16,
    pub typ: String,
}

impl IceCandidateDesc {
    #[must_use]
    pub fn to_attr_line(&self) -> String {
        format!(
            "candidate:{} {} {} {} {} {} typ {}",
            self.foundation,
            self.component,
            self.protocol,
            self.priority,
            self.address,
            self.port,
            self.typ
        )
    }

    pub fn parse_attr_line(raw: &str) -> Result<Self, RtcNetError> {
        let trimmed = raw.trim().strip_prefix("candidate:").unwrap_or(raw.trim());
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() < 8 || parts[6] != "typ" {
            return Err(RtcNetError::InvalidSdp(format!(
                "malformed candidate: {raw}"
            )));
        }
        let component = parts[1]
            .parse::<u16>()
            .map_err(|_| RtcNetError::InvalidSdp("invalid candidate component".to_owned()))?;
        let priority = parts[3]
            .parse::<u32>()
            .map_err(|_| RtcNetError::InvalidSdp("invalid candidate priority".to_owned()))?;
        let port = parts[5]
            .parse::<u16>()
            .map_err(|_| RtcNetError::InvalidSdp("invalid candidate port".to_owned()))?;
        Ok(Self {
            foundation: parts[0].to_owned(),
            component,
            protocol: parts[2].to_owned(),
            priority,
            address: parts[4].to_owned(),
            port,
            typ: parts[7].to_owned(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaSection {
    pub kind: String,
    pub port: u16,
    pub proto: String,
    pub fmts: Vec<String>,
    pub mid: String,
    pub ice_ufrag: String,
    pub ice_pwd: String,
    pub fingerprint: String,
    pub candidates: Vec<IceCandidateDesc>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionDescription {
    pub sdp_type: SdpType,
    pub origin_user: String,
    pub origin_id: u64,
    pub session_name: String,
    pub media: Vec<MediaSection>,
}

impl SessionDescription {
    #[must_use]
    pub fn to_sdp_string(&self) -> String {
        let mut lines = Vec::new();
        lines.push("v=0".to_owned());
        lines.push(format!(
            "o={} {} 2 IN IP4 127.0.0.1",
            self.origin_user, self.origin_id
        ));
        lines.push(format!("s={}", self.session_name));
        lines.push("t=0 0".to_owned());
        if !self.media.is_empty() {
            let mids: Vec<&str> = self.media.iter().map(|m| m.mid.as_str()).collect();
            lines.push(format!("a=group:BUNDLE {}", mids.join(" ")));
        }
        for m in &self.media {
            lines.push(format!(
                "m={} {} {} {}",
                m.kind,
                m.port,
                m.proto,
                m.fmts.join(" ")
            ));
            lines.push(format!("a=mid:{}", m.mid));
            lines.push(format!("a=ice-ufrag:{}", m.ice_ufrag));
            lines.push(format!("a=ice-pwd:{}", m.ice_pwd));
            lines.push(format!("a=fingerprint:{}", m.fingerprint));
            for cand in &m.candidates {
                lines.push(format!("a={}", cand.to_attr_line()));
            }
        }
        lines.join("\r\n") + "\r\n"
    }

    pub fn parse(sdp_type: SdpType, raw: &str) -> Result<Self, RtcNetError> {
        let mut origin_user = "-".to_owned();
        let mut origin_id = 0u64;
        let mut session_name = "-".to_owned();
        let mut media: Vec<MediaSection> = Vec::new();
        let mut has_v = false;

        for line in raw.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if line == "v=0" {
                has_v = true;
            } else if let Some(rest) = line.strip_prefix("o=") {
                let mut parts = rest.split_whitespace();
                if let Some(u) = parts.next() {
                    origin_user = u.to_owned();
                }
                if let Some(id) = parts.next().and_then(|s| s.parse::<u64>().ok()) {
                    origin_id = id;
                }
            } else if let Some(rest) = line.strip_prefix("s=") {
                session_name = rest.to_owned();
            } else if let Some(rest) = line.strip_prefix("m=") {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                if parts.len() < 4 {
                    return Err(RtcNetError::InvalidSdp(format!(
                        "malformed m= line: {line}"
                    )));
                }
                let port = parts[1]
                    .parse::<u16>()
                    .map_err(|_| RtcNetError::InvalidSdp("invalid media port".to_owned()))?;
                media.push(MediaSection {
                    kind: parts[0].to_owned(),
                    port,
                    proto: parts[2].to_owned(),
                    fmts: parts[3..].iter().map(|s| (*s).to_owned()).collect(),
                    mid: media.len().to_string(),
                    ice_ufrag: String::new(),
                    ice_pwd: String::new(),
                    fingerprint: String::new(),
                    candidates: Vec::new(),
                });
            } else if let Some(cur) = media.last_mut()
                && let Some(attr) = line.strip_prefix("a=")
            {
                if let Some(mid) = attr.strip_prefix("mid:") {
                    cur.mid = mid.to_owned();
                } else if let Some(u) = attr.strip_prefix("ice-ufrag:") {
                    cur.ice_ufrag = u.to_owned();
                } else if let Some(p) = attr.strip_prefix("ice-pwd:") {
                    cur.ice_pwd = p.to_owned();
                } else if let Some(fp) = attr.strip_prefix("fingerprint:") {
                    cur.fingerprint = fp.to_owned();
                } else if attr.starts_with("candidate:") {
                    cur.candidates
                        .push(IceCandidateDesc::parse_attr_line(attr)?);
                }
            }
        }
        if !has_v {
            return Err(RtcNetError::InvalidSdp(
                "missing v=0 version line".to_owned(),
            ));
        }
        Ok(Self {
            sdp_type,
            origin_user,
            origin_id,
            session_name,
            media,
        })
    }
}
