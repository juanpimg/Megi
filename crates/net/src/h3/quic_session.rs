//! RFC 9000 / RFC 9001 QUIC v1 per-connection state machine (no `crate::http` dependency).

use std::collections::BTreeMap;
use std::sync::Arc;

use rustls::pki_types::ServerName;
use rustls::quic::{ClientConnection, Connection, KeyChange, ServerConnection, Version};
use rustls::{ClientConfig, ServerConfig, Side};

use crate::error::FetchError;

use super::quic_frame::{QuicFrame, decode_frames, encode_frames};
use super::quic_packet::{
    PacketSpace, QuicSpaces, decrypt_next_packet, encode_transport_params, encrypt_packet,
};

pub(crate) const MAX_STREAM_CHUNK: usize = 1050;
pub(crate) const INITIAL_MAX_DATA: u64 = 16 * 1024 * 1024;
pub(crate) const INITIAL_MAX_STREAM_DATA: u64 = 8 * 1024 * 1024;

pub(crate) fn random_cid() -> Result<Vec<u8>, FetchError> {
    let mut cid = vec![0u8; 8];
    rustls::crypto::ring::default_provider()
        .secure_random
        .fill(&mut cid)
        .map_err(|_| FetchError::Http3("CSPRNG failed generating QUIC CID".into()))?;
    Ok(cid)
}

#[derive(Default)]
pub(crate) struct StreamReassembler {
    pending: BTreeMap<u64, Vec<u8>>,
    next_offset: u64,
    fin_offset: Option<u64>,
    buffer: Vec<u8>,
}

impl StreamReassembler {
    pub(crate) fn push(
        &mut self,
        offset: u64,
        data: &[u8],
        fin: bool,
        max_bytes: usize,
    ) -> Result<usize, FetchError> {
        let end = offset.saturating_add(data.len() as u64);
        if fin {
            self.fin_offset = Some(end);
        }
        if !data.is_empty() {
            if self.buffer.len().saturating_add(data.len()) > max_bytes {
                return Err(FetchError::ResponseTooLarge);
            }
            self.pending.insert(offset, data.to_vec());
        }
        let before = self.buffer.len();
        while let Some(&first_off) = self.pending.keys().next() {
            if first_off > self.next_offset {
                break;
            }
            let chunk = self.pending.remove(&first_off).unwrap_or_default();
            let chunk_end = first_off.saturating_add(chunk.len() as u64);
            if chunk_end > self.next_offset {
                let skip = (self.next_offset - first_off) as usize;
                let slice = &chunk[skip..];
                if self.buffer.len().saturating_add(slice.len()) > max_bytes {
                    return Err(FetchError::ResponseTooLarge);
                }
                self.buffer.extend_from_slice(slice);
                self.next_offset = chunk_end;
            }
        }
        Ok(self.buffer.len() - before)
    }

    pub(crate) fn is_complete(&self) -> bool {
        self.fin_offset.is_some_and(|fin| self.next_offset >= fin)
    }

    pub(crate) fn len(&self) -> usize {
        self.buffer.len()
    }

    pub(crate) fn slice_from(&self, offset: usize) -> &[u8] {
        &self.buffer[offset..]
    }

    pub(crate) fn take_bytes(self) -> Vec<u8> {
        self.buffer
    }
}

pub(crate) struct QuicSession {
    tls: Connection,
    spaces: QuicSpaces,
    local_cid: Vec<u8>,
    peer_cid: Vec<u8>,
    is_client: bool,
    crypto_tx_off: [u64; 3],
    crypto_rx: [StreamReassembler; 3],
    pending_hs_tx: Vec<(PacketSpace, Vec<u8>)>,
    streams: BTreeMap<u64, StreamReassembler>,
    ack_pending: [bool; 3],
    handshake_done: bool,
    peer_closed: bool,
}

impl QuicSession {
    pub(crate) fn is_handshake_ready(&self) -> bool {
        !self.tls.is_handshaking() && self.has_application_keys()
    }

    pub(crate) fn has_application_keys(&self) -> bool {
        self.spaces.keys[PacketSpace::Application as usize].is_some()
    }

    pub(crate) fn alpn_protocol(&self) -> Option<&[u8]> {
        self.tls.alpn_protocol()
    }

    pub(crate) fn is_peer_closed(&self) -> bool {
        self.peer_closed
    }

    pub(crate) fn is_stream_complete(&self, id: u64) -> bool {
        self.streams
            .get(&id)
            .is_some_and(StreamReassembler::is_complete)
    }

    pub(crate) fn take_stream(&mut self, id: u64) -> Vec<u8> {
        self.streams
            .remove(&id)
            .map(StreamReassembler::take_bytes)
            .unwrap_or_default()
    }

    pub(crate) fn drain_completed_client_streams(
        &mut self,
        handled: &mut std::collections::HashSet<u64>,
    ) -> Vec<(u64, Vec<u8>)> {
        let ready_ids: Vec<u64> = self
            .streams
            .iter()
            .filter(|&(&id, st)| id % 4 == 0 && st.is_complete() && !handled.contains(&id))
            .map(|(&id, _)| id)
            .collect();
        let mut out = Vec::with_capacity(ready_ids.len());
        for id in ready_ids {
            handled.insert(id);
            out.push((id, self.take_stream(id)));
        }
        out
    }
    pub(crate) fn new_client(
        tls_config: Arc<ClientConfig>,
        server_name: ServerName<'static>,
    ) -> Result<Self, FetchError> {
        let local_cid = random_cid()?;
        let peer_cid = random_cid()?;
        let params = encode_transport_params(
            &local_cid,
            INITIAL_MAX_DATA,
            INITIAL_MAX_STREAM_DATA,
            128,
            16,
        )?;
        let conn = ClientConnection::new(tls_config, Version::V1, server_name, params)
            .map_err(|err| FetchError::Tls(format!("QUIC TLS init failed: {err}")))?;
        Ok(Self {
            tls: Connection::Client(conn),
            spaces: QuicSpaces::new(&peer_cid, Side::Client),
            local_cid,
            peer_cid,
            is_client: true,
            crypto_tx_off: [0; 3],
            crypto_rx: std::array::from_fn(|_| StreamReassembler::default()),
            pending_hs_tx: Vec::new(),
            streams: BTreeMap::new(),
            ack_pending: [false; 3],
            handshake_done: false,
            peer_closed: false,
        })
    }

    pub(crate) fn new_server(
        tls_config: Arc<ServerConfig>,
        client_initial_dcid: &[u8],
        client_scid: Vec<u8>,
    ) -> Result<Self, FetchError> {
        let local_cid = random_cid()?;
        let params = encode_transport_params(
            &local_cid,
            INITIAL_MAX_DATA,
            INITIAL_MAX_STREAM_DATA,
            128,
            16,
        )?;
        let conn = ServerConnection::new(tls_config, Version::V1, params)
            .map_err(|err| FetchError::Tls(format!("QUIC server TLS init failed: {err}")))?;
        Ok(Self {
            tls: Connection::Server(conn),
            spaces: QuicSpaces::new(client_initial_dcid, Side::Server),
            local_cid,
            peer_cid: client_scid,
            is_client: false,
            crypto_tx_off: [0; 3],
            crypto_rx: std::array::from_fn(|_| StreamReassembler::default()),
            pending_hs_tx: Vec::new(),
            streams: BTreeMap::new(),
            ack_pending: [false; 3],
            handshake_done: false,
            peer_closed: false,
        })
    }

    fn current_tx_space(&self) -> PacketSpace {
        if self.spaces.keys[PacketSpace::Application as usize].is_some() {
            PacketSpace::Application
        } else if self.spaces.keys[PacketSpace::Handshake as usize].is_some() {
            PacketSpace::Handshake
        } else {
            PacketSpace::Initial
        }
    }

    fn advance_tls_state(&mut self) {
        loop {
            let mut hs_bytes = Vec::new();
            let space = self.current_tx_space();
            let change = self.tls.write_hs(&mut hs_bytes);
            let hs_empty = hs_bytes.is_empty();
            if !hs_empty {
                self.pending_hs_tx.push((space, hs_bytes));
            }
            let had_change = match change {
                Some(KeyChange::Handshake { keys }) => {
                    self.spaces.keys[PacketSpace::Handshake as usize] = Some(keys);
                    true
                }
                Some(KeyChange::OneRtt { keys, .. }) => {
                    self.spaces.keys[PacketSpace::Application as usize] = Some(keys);
                    true
                }
                None => false,
            };
            if hs_empty && !had_change {
                break;
            }
        }
    }

    pub(crate) fn emit_packets(
        &mut self,
        extra_app_frames: &[QuicFrame],
    ) -> Result<Vec<Vec<u8>>, FetchError> {
        self.advance_tls_state();
        let mut datagrams = Vec::new();
        let queued = std::mem::take(&mut self.pending_hs_tx);

        for (space, hs_bytes) in queued {
            for chunk in hs_bytes.chunks(MAX_STREAM_CHUNK) {
                let off = self.crypto_tx_off[space as usize];
                self.crypto_tx_off[space as usize] += chunk.len() as u64;
                let mut frames = vec![QuicFrame::Crypto {
                    offset: off,
                    data: chunk.to_vec(),
                }];
                if self.ack_pending[space as usize] {
                    self.ack_pending[space as usize] = false;
                    frames.insert(
                        0,
                        QuicFrame::Ack {
                            largest: self.spaces.largest_rx_pn[space as usize],
                            delay: 0,
                            first_range: 0,
                        },
                    );
                }
                let mut plain = Vec::new();
                encode_frames(&frames, &mut plain)?;
                let pad = self.is_client && space == PacketSpace::Initial;
                datagrams.push(encrypt_packet(
                    &mut self.spaces,
                    space,
                    &self.peer_cid,
                    &self.local_cid,
                    &plain,
                    pad,
                )?);
            }
        }

        for space in [
            PacketSpace::Initial,
            PacketSpace::Handshake,
            PacketSpace::Application,
        ] {
            if self.ack_pending[space as usize] && self.spaces.keys[space as usize].is_some() {
                self.ack_pending[space as usize] = false;
                let ack = [QuicFrame::Ack {
                    largest: self.spaces.largest_rx_pn[space as usize],
                    delay: 0,
                    first_range: 0,
                }];
                let mut plain = Vec::new();
                encode_frames(&ack, &mut plain)?;
                datagrams.push(encrypt_packet(
                    &mut self.spaces,
                    space,
                    &self.peer_cid,
                    &self.local_cid,
                    &plain,
                    false,
                )?);
            }
        }

        if !extra_app_frames.is_empty()
            && self.spaces.keys[PacketSpace::Application as usize].is_some()
        {
            let mut plain = Vec::new();
            encode_frames(extra_app_frames, &mut plain)?;
            datagrams.push(encrypt_packet(
                &mut self.spaces,
                PacketSpace::Application,
                &self.peer_cid,
                &self.local_cid,
                &plain,
                false,
            )?);
        }
        Ok(datagrams)
    }

    pub(crate) fn process_datagram(
        &mut self,
        raw: &mut [u8],
        max_stream_bytes: usize,
    ) -> Result<(), FetchError> {
        let mut offset = 0usize;
        while offset < raw.len() {
            let (maybe_pkt, next_offset) =
                decrypt_next_packet(raw, offset, self.local_cid.len(), &mut self.spaces)?;
            offset = next_offset;
            let Some((space, _pn, plain, peer_scid)) = maybe_pkt else {
                continue;
            };
            if space == PacketSpace::Initial
                && self.is_client
                && let Some(scid) = peer_scid
                && !scid.is_empty()
            {
                self.peer_cid = scid;
            }
            self.ack_pending[space as usize] = true;
            for frame in decode_frames(&plain)? {
                match frame {
                    QuicFrame::Padding
                    | QuicFrame::Ping
                    | QuicFrame::Ack { .. }
                    | QuicFrame::MaxData(_)
                    | QuicFrame::MaxStreamData { .. } => {}
                    QuicFrame::HandshakeDone => self.handshake_done = true,
                    QuicFrame::ConnectionClose { error_code, reason } => {
                        self.peer_closed = true;
                        if error_code != 0 {
                            return Err(FetchError::Http3(format!(
                                "peer closed QUIC connection ({error_code}): {reason}"
                            )));
                        }
                    }
                    QuicFrame::Crypto { offset, data } => {
                        let prev = self.crypto_rx[space as usize].len();
                        let added = self.crypto_rx[space as usize].push(
                            offset,
                            &data,
                            false,
                            256 * 1024,
                        )?;
                        if added > 0 {
                            let new_bytes = self.crypto_rx[space as usize].slice_from(prev);
                            self.tls.read_hs(new_bytes).map_err(|err| {
                                FetchError::Tls(format!("QUIC TLS handshake error: {err}"))
                            })?;
                            self.advance_tls_state();
                        }
                    }
                    QuicFrame::Stream {
                        id,
                        offset,
                        fin,
                        data,
                    } => {
                        self.streams.entry(id).or_default().push(
                            offset,
                            &data,
                            fin,
                            max_stream_bytes,
                        )?;
                    }
                }
            }
        }
        Ok(())
    }
}
