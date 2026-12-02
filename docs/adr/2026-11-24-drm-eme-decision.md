# ADR: Decisión y degradación explícita para DRM / EME (M12)

- **Estado**: Aprobado (degradación explícita sin CDM propietario)
- **Ámbito**: `megi-js` (`navigator.requestMediaKeySystemAccess`, `MediaSource`/`SourceBuffer`)

## Contexto

Los streams cifrados (Widevine, PlayReady, FairPlay, ClearKey con contenido CENC) requieren un Content Decryption Module (CDM) o manejo específico de claves. Megi no distribuye ningún CDM propietario ni intenta decodificar bytes cifrados a través del backend de vídeo.

## Decisión

1. `navigator.requestMediaKeySystemAccess(keySystem, configs)` rechaza la promesa de forma explícita con `DOMException(..., "NotSupportedError")` tras validar argumentos.
2. El inspector ISO BMFF de MSE (`crates/js/src/runtime/media/isobmff.rs`) detecta cajas de cifrado CENC (`pssh`, `encv`, `enca`, `sinf`).
3. Cuando `SourceBuffer.appendBuffer` recibe un segmento inicial cifrado, rechaza la operación antes de invocar `MediaDecodeProvider`: hace rollback de los bytes, dispara `error` + `updateend` en el `SourceBuffer` y fija `video.error.code = 4` (`MEDIA_ERR_SRC_NOT_SUPPORTED`).

## Consecuencias

- Las páginas como YouTube reciben un fallo estándar `NotSupportedError` en EME y pueden elegir streams sin DRM o mostrar un aviso claro al usuario sin quedarse cargando indefinidamente.
- Ningún flujo DRM queda en silencio ni entra al decodificador `ffmpeg`.
