# YouTube Playback Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Reproducir vídeos de YouTube de forma completa en Megi: primer frame, audio, seek, pausa, cambio de calidad, fullscreen y degradación honesta, con una suite E2E offline y un gate manual sobre URLs reales.

**Architecture:** El shim MSE de Boa acumula segmentos fMP4/WebM y llama a un `MediaDecodeProvider` del host, que hoy usa el backend aislado `ffmpeg`/`ffprobe` de `megi-image` y mañana podrá ser un decoder Rust puro. El proveedor devuelve frames RGBA + PCM a un `MseMediaStore` por elemento; el pipeline de render compone el frame de `currentTime` y el shell reproduce el PCM por `AudioSink`, sincronizado con `AvMasterClock`. Un parser MPD/ABR pide los segmentos por HTTP Range. Las tablas `canPlayType`/`isTypeSupported` solo anuncian códecs que el host puede decodificar.

**Tech Stack:** Rust 1.91, Boa 0.22, `std::process` (`ffmpeg`/`ffprobe`, opcional), MSE/fMP4/`StreamingMediaBuffer`, `VideoLayerCompositor`, `AudioSink`, `AvMasterClock`, HTTP Range existente.

**Spec:** `docs/superpowers/specs/2026-11-24-megi-ambition-design.md` (M6, M10), `docs/audit/COMPLETE-AUDIT-2026-12.md`, `docs/WEBRTC-STRATEGY.md` (precedente de proceso aislado).

## Baseline actual (no repetir)

- `crates/image/src/media/external.rs`: decode VP9/AV1/H.264 + Opus/AAC por `ffmpeg`, con límites y `DecodedMedia`.
- `crates/image/src/media.rs`: `can_play_type` consulta `external::available()`; WebM con pista de audio usa el backend externo.
- `crates/js`: `set_external_media_codecs(bool)` y tablas `canPlayType`/`isTypeSupported` honestas.
- `crates/render`: `<video>` directo VP9/Opus pinta píxeles (test E2E).
- `crates/js/src/runtime/media/mse_prelude.js`: `MediaSource`/`SourceBuffer` solo mantienen rangos; **no decodifican**.

## Global Constraints

- `#![forbid(unsafe_code)]`; cero `Rc`/`RefCell` en estado nuevo; DAG de `AGENTS.md` §3.
- `megi-js` no importa `megi-image` ni `megi-render`: el decode provider se inyecta como trait/fn pointer.
- `ffmpeg`/`ffprobe` son procesos opcionales; nunca enlazados, nunca FFI. Sin ellos: error tipado y degradación visible.
- Archivos nuevos ≤400 líneas (tope 500); si un archivo crece, se divide en submódulo.
- TDD: rojo → implementación mínima → verde → commit atómico con DCO.
- CI offline: ningún test depende de YouTube ni de red externa; fixtures locales versionados.
- Cada cambio de capacidad actualiza `docs/status/progress.toml` con evidencia y mueve una métrica.
- Las tablas de capacidades no pueden anunciar un códec que el host no decodifica.

## Review Focus

1. `appendBuffer` con init segment + media segment parcial: no debe perder samples ni rangos.
2. `timestampOffset`/`appendWindowStart`/`appendWindowEnd`/`remove()` en bordes exactos de seek.
3. Cambio de codec/calidad (ABR) a mitad de reproducción: el frame y el audio no deben desincronizarse.
4. Audio/video sync tras pausa, seek y reproducción a 2×: drift < 50 ms.
5. Ausencia de `ffmpeg` o códec no soportado: mensaje/evento `error` visible, nunca pánico ni spinner eterno.
6. Contenido DRM/EME: fallo explícito y documentado, no intento de reproducir bytes cifrados.
7. Memoria: buffer eviction y límites ante un stream largo (30 min) sin OOM.

---

## File Structure

- `crates/js/src/runtime/media/providers.rs` (nuevo): `MediaDecodeProvider`, `DecodedMediaView`, `MediaFrameView`.
- `crates/js/src/runtime/media/mse_store.rs` (nuevo): `MseMediaStore` por `NodeId`/blob URL; frames, PCM, metadata, ranges.
- `crates/js/src/runtime/media/mse.rs`: registrar `__megi_mse_decode`, `__megi_mse_attach`, `__megi_mse_detach`.
- `crates/js/src/runtime/media/mse_prelude.js`: acumular bytes, llamar al decode provider, emitir `updateend`.
- `crates/js/src/host/state.rs`: añadir `mse_media: MseMediaStore` y el provider opcional.
- `crates/js/src/runtime/media/state.rs`: `MediaMetadata`/`MediaStore` aceptan frames PCM del MSE store.
- `crates/render/src/scripts/execution.rs`: instalar el provider que llama a `megi_image::media::decode_media`.
- `crates/render/src/media.rs`: post-script media pass; `LoadedMediaEntry` acepta `mse_frames`.
- `crates/render/src/pipeline/resources.rs`: fusionar el MSE store en `LoadedMediaMap` después de scripts.
- `crates/browser/src/audio.rs` + `audio/sink.rs`: cola PCM del elemento activo → `AudioSink`.
- `crates/webview/src/video_layer.rs`: composición de frames MSE con letterbox (ya existe).
- `crates/net/src/dash.rs` (nuevo) o `crates/net/src/rtc/sdp.rs` vecino: parser MPD y selección de representación.
- `crates/image/src/media/stream.rs`: mantiene samples/ranges; expone `drain_samples(from, to)`.
- `tests/fixtures/media/`: `vp9_opus.webm` (existe), `dash/` con MPD + init/media segments.

---

### Task 1: Contrato del decode provider (sin tocar YouTube todavía)

**Files:**
- Create: `crates/js/src/runtime/media/providers.rs`
- Modify: `crates/js/src/runtime/media.rs`, `crates/js/src/host/state.rs`
- Test: `crates/js/tests/mse_decode_provider_tests.rs`

**Interfaces:**
- Produces: `pub struct MediaFrameView { pts_secs: f64, width: u32, height: u32, rgba: Vec<u8> }`
- Produces: `pub struct DecodedMediaView { duration_secs, width, height, frames: Vec<MediaFrameView>, sample_rate: u32, channels: u16, pcm: Vec<f32> }`
- Produces: `pub type MediaDecodeProvider = Box<dyn Fn(&[u8], &str) -> Result<DecodedMediaView, String> + Send + Sync>`
- Produces: `Host::set_media_decode_provider(provider)`, `Host::decode_media(bytes, mime) -> Option<Result<...>>`

- [x] **Step 1: Write the failing test** — un provider falso devuelve un frame rojo 2×2 y PCM `[0.5, -0.5]`; `Host::decode_media(b"x", "video/webm")` devuelve `Some(Ok(view))`, y devuelve `None` si no hay provider.
- [x] **Step 2: Run it** — `cargo test -p megi-js --test mse_decode_provider_tests`; expected FAIL (provider/Host API missing).
- [x] **Step 3: Implement** the provider types, `Host` field, setter and `decode_media` wrapper; no MSE changes yet.
- [x] **Step 4: Run** the test; expected PASS.
- [x] **Step 5: Commit** `feat(js): add the media decode provider contract`.

### Task 2: Acumular y decodificar segmentos en `SourceBuffer`

**Files:**
- Modify: `crates/js/src/runtime/media/mse.rs`, `mse_prelude.js`
- Test: `crates/js/tests/mse_streaming_tests.rs`

**Interfaces:**
- Consumes: `Host::decode_media`, `StreamingMediaBuffer`.
- Produces: `SourceBuffer.appendBuffer` acumula `_appended: Uint8Array`; en microtask llama `__megi_mse_decode`; emite `updatestart/update/updateend` solo tras decodificar.
- Produces: `SourceBuffer._decoded: DecodedMediaView` y `_ranges` coherentes con `buffered`.

- [x] **Step 1: Write the failing test** — append de init segment + un media segment VP9/Opus (fixture local, skip si no hay ffmpeg); `buffered.end(0) > 0` y `_decoded.frames.len() >= 2`.
- [x] **Step 2: Run** `cargo test -p megi-js --test mse_streaming_tests`; expected FAIL (no decode).
- [x] **Step 3: Implement** the accumulation + native call + error event on decode failure.
- [x] **Step 4: Run**; expected PASS (or skip explícito sin ffmpeg).
- [x] **Step 5: Commit** `feat(js): decode appended MSE segments`.

### Task 3: `MseMediaStore` por elemento

**Files:**
- Create: `crates/js/src/runtime/media/mse_store.rs`
- Modify: `crates/js/src/host/state.rs`, `mse.rs`, `state.rs`
- Test: `crates/js/tests/mse_store_tests.rs`

**Interfaces:**
- Produces: `MseMediaStore::attach(node: NodeId, source: MediaSource)`, `detach(node)`, `metadata(node) -> Option<MediaMetadata>`, `frame_at(node, t) -> Option<&MediaFrameView>`, `pcm_since(node, t) -> &[f32]`.
- Produces: `MediaStore::seed_mse_metadata(node, meta)`; `HTMLMediaElement.videoWidth/videoHeight/duration/readyState` leen del store.

- [x] **Step 1: Write the failing test** — tras `srcObject = ms`, `v.videoWidth === 2`, `v.duration` refleja el segmento, y `frame_at` devuelve el frame rojo.
- [x] **Step 2: Run**; expected FAIL.
- [x] **Step 3: Implement** the store and wire `src`/`srcObject` attach/detach.
- [x] **Step 4: Run**; expected PASS.
- [x] **Step 5: Commit** `feat(js): keep decoded MSE frames and PCM per element`.

### Task 4: Renderizar frames MSE en el pipeline

**Files:**
- Modify: `crates/render/src/media.rs`, `crates/render/src/pipeline/resources.rs`, `crates/render/src/pipeline/script.rs`
- Test: `crates/render/tests/mse_render_tests.rs`

**Interfaces:**
- Consumes: `Host::mse_media()` from the script stage.
- Produces: `LoadedMediaEntry.mse_frames: Option<Vec<VideoFrame>>`; `frame_at` elige el frame MSE cuando `decoded` es `None`.
- Produces: post-script media merge in `run_resource_stage` (no second fetch for `blob:megi/mse-*`).

- [x] **Step 1: Write the failing test** — HTML con `<video>` + MSE que appendea el fixture VP9; render a `t=0` y `t=0.5`; PNGs distintos y no blancos.
- [x] **Step 2: Run** `cargo test -p megi-render --test mse_render_tests`; expected FAIL (no frames).
- [x] **Step 3: Implement** the merge and `frame_at` fallback.
- [x] **Step 4: Run**; expected PASS.
- [x] **Step 5: Commit** `feat(render): composite MSE frames at currentTime`.

### Task 5: Audio del MSE al `AudioSink`

**Files:**
- Modify: `crates/browser/src/audio.rs`, `crates/browser/src/audio/sink.rs`, `crates/js/src/runtime/media/mse_store.rs`
- Test: `crates/browser/tests/mse_audio_tests.rs`

**Interfaces:**
- Produces: `MseMediaStore::drain_pcm(node, from_secs, to_secs) -> Vec<f32>`.
- Produces: `AudioPump::push_element(node, &mut dyn AudioSink)`; respeta `paused`, `volume`, `muted`, `loop`.
- Consumes: `AvMasterClock` para el instante de reproducción.

- [x] **Step 1: Write the failing test** — un elemento MSE con 0.1 s de PCM alimenta un `MemoryAudioSink` y `frames_written > 0`; pausa → 0.
- [x] **Step 2: Run**; expected FAIL.
- [x] **Step 3: Implement** the pump and clock-based slicing.
- [x] **Step 4: Run**; expected PASS.
- [x] **Step 5: Commit** `feat(browser): play MSE PCM through the audio sink`.

### Task 6: Semántica MSE completa (seek, offset, remove, abort)

**Files:**
- Modify: `crates/js/src/runtime/media/mse_prelude.js`, `mse_store.rs`
- Test: `crates/js/tests/mse_semantics_tests.rs`

**Interfaces:**
- Produces: exact `timestampOffset`, `appendWindowStart/End`, `remove(start,end)`, `abort()`, `readyState`/`sourceended` transitions.
- Produces: `buffered` ranges merge/split identical to W3C MSE §3.

- [x] **Step 1: Write the failing tests** — append 0–2 s with `timestampOffset=10`, `remove(10.5,11)`, `buffered` = `[10,10.5]∪[11,12]`; `abort` durante updating emite `abort`+`updateend`.
- [x] **Step 2: Run**; expected FAIL.
- [x] **Step 3: Implement** the range/offset semantics in JS and store.
- [x] **Step 4: Run**; expected PASS.
- [x] **Step 5: Commit** `feat(js): complete MSE buffer semantics`.

### Task 7: Parser MPD + selección de representación

**Files:**
- Create: `crates/net/src/dash.rs`
- Modify: `crates/net/src/lib.rs`
- Test: `crates/net/tests/dash_tests.rs`

**Interfaces:**
- Produces: `DashManifest::parse(xml: &str) -> Result<DashManifest, DashError>`.
- Produces: `DashManifest::representations()`, `select_for(bandwidth_bps, width, height)`, `segment_urls(rep, time_range)`.
- Consumes: HTTP Range client (`crates/net/src/http.rs`) for `SegmentBase`/`SegmentList`.

- [x] **Step 1: Write the failing test** — un MPD mínimo con dos representaciones 480p/1080p; `select_for(2_000_000, 1280, 720)` elige 480p; `segment_urls` devuelve init + 2 media.
- [x] **Step 2: Run**; expected FAIL.
- [x] **Step 3: Implement** the XML subset (no external parser) and range math.
- [x] **Step 4: Run**; expected PASS.
- [x] **Step 5: Commit** `feat(net): parse DASH MPD and select representations`.

### Task 8: H.264/AAC y matriz de capacidades

**Files:**
- Modify: `crates/image/src/media/external.rs`, `crates/js/src/runtime/media/ops.rs`, `mse.rs`
- Test: `crates/image/tests/media/`, `crates/js/tests/media_capabilities_external.rs`

**Interfaces:**
- Produces: `VideoCodec::H264` + `AudioCodec::Aac` end-to-end (ya añadidos); `can_play_type("video/mp4; codecs=\"avc1,mp4a\"")` = `"probably"` con backend.
- Produces: capability matrix per host; `isTypeSupported` never claims more than the backend.

- [x] **Step 1: Write the failing test** — fixture `h264_aac.mp4` (ffmpeg) decodes to frames+PCM; capability table returns `""` when the backend is disabled.
- [x] **Step 2: Run**; expected FAIL.
- [x] **Step 3: Implement** the decode path and capability gating.
- [x] **Step 4: Run**; expected PASS.
- [x] **Step 5: Commit** `feat(media): support H.264/AAC fallback honestly`.

### Task 9: ABR y cambio de codec en caliente

**Files:**
- Modify: `crates/js/src/runtime/media/mse_store.rs`, `mse_prelude.js`
- Test: `crates/js/tests/mse_abr_tests.rs`

**Interfaces:**
- Produces: `SourceBuffer.changeType(mime)` validates against the host; `MseMediaStore::switch_representation(rep)` preserves currentTime and PCM continuity.
- Produces: `MediaSource` quality switch without `sourceended`.

- [x] **Step 1: Write the failing test** — dos representaciones VP9 del mismo contenido; cambio a mitad; `currentTime` no salta y el siguiente frame corresponde al nuevo segmento.
- [x] **Step 2: Run**; expected FAIL.
- [x] **Step 3: Implement** the switch and range continuity.
- [x] **Step 4: Run**; expected PASS.
- [x] **Step 5: Commit** `feat(js): switch MSE representations without restarting playback`.

### Task 10: Compatibilidad JS del player de YouTube

**Files:**
- Modify: `crates/js/src/runtime/globals/*`, `crates/js/src/runtime/observers/*`
- Test: `crates/js/tests/youtube_compat_tests.rs` (extender)

**Interfaces:**
- Produces: the APIs the real player probes (`requestVideoFrameCallback`, `videoWidth/Height`, `MediaCapabilities`, `TextTrack`, `PictureInPicture`, `fullscreen`, `PerformanceObserver`, `ResizeObserver`, `IntersectionObserver`, `Web Components` gaps found by the failing trace).
- Each API gets a typed stub or real implementation, never a silent `undefined`.

- [ ] **Step 1: Capture the real player console trace** against a local YouTube-like page; add the first missing API as a failing test.
- [ ] **Step 2: Run**; expected FAIL.
- [ ] **Step 3: Implement** the API.
- [ ] **Step 4: Run**; expected PASS; repeat for the next missing API in the same task.
- [ ] **Step 5: Commit** `feat(js): cover the remaining YouTube player APIs`.

### Task 11: Rendimiento y presupuesto del event loop

**Files:**
- Modify: `crates/render/src/scripts/event_loop.rs`, `crates/js/src/runtime.rs`, `crates/webview/src/video_layer.rs`
- Test: `crates/render/tests/youtube_budget_tests.rs`

**Interfaces:**
- Produces: a `performance` profile budget for a 30 s MSE stream; frame scheduling at 60 fps; no timer starvation.
- Produces: a published benchmark in `docs/PERFORMANCE.md`.

- [ ] **Step 1: Write the failing benchmark** — 30 s stream, 60 fps; assert p95 frame interval < 20 ms and no `virtual-time budget exhausted`.
- [ ] **Step 2: Run**; expected FAIL (current budget).
- [ ] **Step 3: Implement** the budget/profile changes.
- [ ] **Step 4: Run**; expected PASS.
- [ ] **Step 5: Commit** `perf(render): sustain 60 fps MSE playback`.

### Task 12: E2E offline "YouTube-like" y gate real

**Files:**
- Create: `tests/fixtures/media/dash/` (MPD + segments), `tests/fixtures/render/youtube_mse.html`
- Test: `crates/render/tests/youtube_e2e_tests.rs`
- Modify: `tools/production_gate.py` (new bar `youtube_playback`)

**Interfaces:**
- Produces: an offline page that creates `MediaSource`, fetches the local MPD/segments, plays 30 s, seeks, switches quality, and exposes `console.log('YT_OK ...')`.
- Produces: a manual/nightly live check for 10 public YouTube URLs; not part of the offline gate.

- [ ] **Step 1: Write the failing E2E** — assert `YT_OK`, video pixels change over time, audio frames written, no console errors.
- [ ] **Step 2: Run**; expected FAIL.
- [ ] **Step 3: Implement** the fixture/page and the gate.
- [ ] **Step 4: Run**; expected PASS.
- [ ] **Step 5: Commit** `test(render): add the offline YouTube MSE E2E`.

### Task 13: DRM/EME: decisión y degradación

**Files:**
- Modify: `docs/adr/2026-11-24-drm-eme-decision.md`, `crates/js/src/runtime/media/mse_prelude.js`
- Test: `crates/js/tests/eme_tests.rs`

**Interfaces:**
- Produces: `navigator.requestMediaKeySystemAccess` returning a typed `NotSupportedError` (no CDM) with a visible player message; or a real CDM if a licence is approved.
- Produces: `MediaSource` refuses encrypted init segments with `MEDIA_ERR_SRC_NOT_SUPPORTED`.

- [ ] **Step 1: Write the failing test** — an encrypted init segment produces `error` and no decode attempt.
- [ ] **Step 2: Run**; expected FAIL.
- [ ] **Step 3: Implement** the refusal/degradation and document the limit.
- [ ] **Step 4: Run**; expected PASS.
- [ ] **Step 5: Commit** `feat(media): degrade EME-protected streams explicitly`.

### Task 14: Retirar la dependencia de `ffmpeg` (opcional, M8/M9)

**Files:**
- Create: `docs/adr/YYYY-MM-DD-pure-rust-media-codecs.md`
- Modify: `crates/image/src/media/external.rs` to a backend trait; add `crates/image/src/media/vp9/`, `opus/`, `aac/` behind feature gates.
- Test: parity tests against the ffmpeg backend on the fixture corpus.

**Interfaces:**
- Produces: `MediaBackend` trait; `FfmpegBackend` and `PureRustBackend`; the host picks the best available.
- Produces: no mandatory system dependency for distribution.

- [ ] **Step 1: Write the failing parity test** — same fixture decoded by both backends, frames/PCM within tolerance.
- [ ] **Step 2: Run**; expected FAIL (pure backend missing).
- [ ] **Step 3: Implement** VP9/Opus first (the YouTube default), then AAC.
- [ ] **Step 4: Run**; expected PASS; remove ffmpeg from the required path.
- [ ] **Step 5: Commit** `feat(media): add the pure-Rust backend for YouTube codecs`.

---

## Acceptance bar ("YouTube perfecto")

- **Offline gate (CI):** the local DASH fixture plays 30 s: first frame < 1 s, 60 fps p95 < 20 ms, A/V drift < 50 ms, seek ±100 ms, quality switch, fullscreen, 0 console errors.
- **Live gate (nightly/manual):** 10 public, unencrypted YouTube URLs: video visible, audio audible, pause/seek/quality/fullscreen, 0 uncaught console errors, first frame < 3 s on a 10 Mbps link.
- **Capability honesty:** `canPlayType`/`isTypeSupported`/`MediaCapabilities` never claim a codec the backend cannot decode; without `ffmpeg` the player shows a clear error.
- **DRM:** either EME works or the player shows the documented limit; no infinite spinner.
- **Memory:** 30-minute stream under the documented RSS cap; buffer eviction works.
- **Distribution:** the pure-Rust backend (Task 14) removes the `ffmpeg` requirement, or the release documents it as an optional dependency.

## Self-Review

- **Spec coverage:** M6 (media codecs) → Tasks 1–9, 14; M10 (YouTube/streaming) → Tasks 7–12; M12 (DRM) → Task 13; performance → Task 11; honesty → Tasks 8, 13.
- **Step scan:** every task has a failing test, a run command, a minimal implementation, a green run and a commit.
- **Type consistency:** `MediaFrameView`/`DecodedMediaView` are defined in Task 1 and consumed in Tasks 2–4; `MseMediaStore` methods are defined in Task 3 and used in 4–6/9.
- **Review focus:** each of the seven risks maps to a task (partial segments → 2; seek/offset → 6; ABR → 9; A/V sync → 5; no ffmpeg → 8/13; DRM → 13; memory → 11/12).
- **Proportion:** the plan is a decision map, not a transcript; code bodies are omitted except exact signatures and fixtures.
