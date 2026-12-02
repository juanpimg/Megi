# WebRTC — fundación STUN/ICE (M10)

- **Estado**: fundación implementada (2026-12-02); `RTCPeerConnection`, TURN y media siguen
  pendientes.
- **Contexto**: el criterio M10#3 pide «WebRTC completo (señalización, STUN/TURN, media)».
  Antes de exponer la API JS hace falta el transporte: ICE usa STUN para descubrir la
  dirección server-reflexive y TURN para relay cuando no hay conectividad directa.

## Implementado

`crates/net/src/stun.rs` (Rust puro, `#![forbid(unsafe_code)]`, sin dependencias nuevas):

- Codec STUN RFC 5389/8489: método/clase, magic cookie, transaction ID de 96 bits,
  atributos TLV con padding de 4 bytes, límites anti-DoS y errores tipados.
- Atributos ICE/TURN: `MAPPED-ADDRESS`, `XOR-MAPPED-ADDRESS` (IPv4 e IPv6 con el
  transaction ID), `USERNAME`, `ERROR-CODE`, `REALM`, `NONCE`, `SOFTWARE`, `PRIORITY`,
  `USE-CANDIDATE`, `ICE-CONTROLLED`, `ICE-CONTROLLING`, `REQUESTED-TRANSPORT`,
  `XOR-RELAYED-ADDRESS`, `LIFETIME`.
- `MESSAGE-INTEGRITY` (HMAC-SHA1 sobre los bytes de cable, respetando el padding original)
  y `FINGERPRINT` (CRC-32 XOR `0x5354554e`).
- Cliente UDP `binding_request(server, timeout)` que valida transaction ID y devuelve la
  dirección server-reflexive.
- Tests: vectores RFC 5769 §2.1/§2.2 (request y response reales con integridad y
  fingerprint), round-trip IPv4/IPv6, atributos desconocidos, mensajes truncados y un
  servidor STUN loopback.

## Siguiente trabajo (no incluido)

1. **ICE** (RFC 8445): gathering de candidatos host/srflx/relay, pair checks, nomination.
2. **TURN** (RFC 8656): Allocate/Refresh/CreatePermission/ChannelBind con long-term
   credentials (realm/nonce) y relay UDP.
3. **SDP** (RFC 8866): offer/answer, m-lines de audio/vídeo/datachannel.
4. **API JS** `RTCPeerConnection`/`RTCDataChannel` sobre el runtime Boa.
5. **Media**: RTP/RTCP, codecs libres (Opus/VP8) y jitter buffer; requiere el trabajo de
   media de M6.
6. **Seguridad**: DTLS-SRTP (RFC 5764) sobre el transporte TLS existente.

## Límites explícitos

- Este módulo no implementa ICE, TURN, SDP ni media: es el codec STUN y el cliente Binding.
- No hay todavía API JS (`RTCPeerConnection`); el criterio M10#3 permanece abierto.
- El cliente Binding usa UDP bloqueante con timeout; no hay retransmisión ICE todavía.
