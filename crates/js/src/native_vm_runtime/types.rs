//! Public compatibility types matching the `js` feature API without `boa_engine`.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use megi_core::NodeId;

use crate::ModuleOutcome;
use crate::error::JsError;
use crate::vm::{UiEventFields, VmError};

static EXTERNAL_CODECS: AtomicBool = AtomicBool::new(false);

/// Declares the availability of the external media decoder for this process.
pub fn set_external_media_codecs(available: bool) {
    EXTERNAL_CODECS.store(available, Ordering::Relaxed);
}

pub(crate) fn external_media_codecs() -> bool {
    EXTERNAL_CODECS.load(Ordering::Relaxed)
}

/// Anti-DoS budget for script execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// Maximum loop/VM steps per `eval`.
    pub loop_iterations: u64,
    /// Maximum JS call recursion depth.
    pub recursion_limit: usize,
    /// VM stack-size limit.
    pub stack_size_limit: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            loop_iterations: 5_000_000,
            recursion_limit: 512,
            stack_size_limit: 20_480,
        }
    }
}

impl Budget {
    /// Conservative budget for small pages and tests.
    pub const SMALL: Self = Self {
        loop_iterations: 100_000,
        recursion_limit: 256,
        stack_size_limit: 10_240,
    };
}

/// Timer/time budget for the deterministic loop driving top-level `await`.
#[derive(Clone, Copy, Debug)]
pub struct ModuleAsyncBudget {
    pub timer_tasks: usize,
    pub virtual_time_ms: u64,
}

impl Default for ModuleAsyncBudget {
    fn default() -> Self {
        Self {
            timer_tasks: 10_000,
            virtual_time_ms: 1_000,
        }
    }
}

/// Result of `JsRuntime::eval_module_async_with_budget`.
#[derive(Debug)]
pub struct ModuleAsyncOutcome {
    pub outcome: ModuleOutcome,
    pub timer_tasks: usize,
    pub virtual_time_ms: u64,
    pub limited: bool,
}

/// Target of a synthetic event dispatched from Rust.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JsEventTarget {
    Window,
    Document,
    Node(NodeId),
}

/// Kind and initialization data for a structured UI event dispatched from Rust.
#[derive(Clone, Debug, PartialEq)]
pub enum JsUiEventKind {
    Simple,
    Keyboard {
        key: String,
        code: String,
        ctrl_key: bool,
        shift_key: bool,
        alt_key: bool,
        meta_key: bool,
        repeat: bool,
    },
    Input {
        data: Option<String>,
        input_type: String,
    },
    Focus,
    Composition {
        data: String,
    },
    Animation {
        animation_name: String,
        elapsed_time: f64,
        pseudo_element: String,
    },
    Transition {
        property_name: String,
        elapsed_time: f64,
        pseudo_element: String,
    },
}

/// Metadata seeded by the resource/decode stage for a media element.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaMetadata {
    pub current_src: String,
    pub duration: f64,
    pub video_width: u32,
    pub video_height: u32,
    pub ready_state: u16,
    pub has_audio: bool,
    pub has_video: bool,
}

/// Decoded frame returned by `MediaDecodeProvider`.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaFrameView {
    pub pts_secs: f64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decoded video frames and PCM audio returned by `MediaDecodeProvider`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DecodedMediaView {
    pub duration_secs: f64,
    pub width: u32,
    pub height: u32,
    pub frames: Vec<MediaFrameView>,
    pub sample_rate: u32,
    pub channels: u16,
    pub pcm: Vec<f32>,
}

/// Host media decode provider callback.
pub type MediaDecodeProvider =
    Arc<dyn Fn(&[u8], &str) -> Result<DecodedMediaView, String> + Send + Sync>;

/// Synthetic MSE source payload.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MseSourceData {
    pub current_src: String,
    pub duration_secs: f64,
    pub width: u32,
    pub height: u32,
    pub frames: Vec<MediaFrameView>,
    pub sample_rate: u32,
    pub channels: u16,
    pub pcm: Vec<f32>,
    /// Merged buffered time ranges `(start_secs, end_secs)`.
    pub buffered: Vec<(f64, f64)>,
}

/// Per-node MSE media store.
#[derive(Clone, Debug, Default)]
pub struct MseMediaStore {
    entries: HashMap<NodeId, MseSourceData>,
}

impl MseMediaStore {
    pub fn attach(&mut self, node: NodeId, source: MseSourceData) {
        self.entries.insert(node, source);
    }

    pub fn get(&self, node: NodeId) -> Option<&MseSourceData> {
        self.entries.get(&node)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn detach(&mut self, node: NodeId) {
        self.entries.remove(&node);
    }

    pub fn entries(&self) -> impl Iterator<Item = (NodeId, &MseSourceData)> {
        self.entries.iter().map(|(&n, d)| (n, d))
    }

    /// Returns metadata derived from stored MSE frames/PCM for `node`.
    #[must_use]
    pub fn metadata(&self, node: NodeId) -> Option<MediaMetadata> {
        let entry = self.entries.get(&node)?;
        let ready_state =
            if !entry.frames.is_empty() || !entry.pcm.is_empty() || !entry.buffered.is_empty() {
                4
            } else if entry.duration_secs > 0.0 {
                1
            } else {
                0
            };
        Some(MediaMetadata {
            current_src: entry.current_src.clone(),
            duration: entry.duration_secs,
            video_width: entry.width,
            video_height: entry.height,
            ready_state,
            has_audio: !entry.pcm.is_empty() || entry.channels > 0,
            has_video: !entry.frames.is_empty() || (entry.width > 0 && entry.height > 0),
        })
    }

    /// PCM samples from `time_secs` to the end of the buffer.
    #[must_use]
    pub fn pcm_since(&self, node: NodeId, time_secs: f64) -> &[f32] {
        let Some(entry) = self.entries.get(&node) else {
            return &[];
        };
        if entry.pcm.is_empty() || entry.sample_rate == 0 || entry.channels == 0 {
            return &[];
        }
        let frames_offset = (time_secs.max(0.0) * f64::from(entry.sample_rate)).floor() as usize;
        let sample_offset = frames_offset.saturating_mul(usize::from(entry.channels));
        entry.pcm.get(sample_offset..).unwrap_or(&[])
    }

    /// Returns interleaved PCM samples across `[from_secs, to_secs)` aligned to channel count.
    #[must_use]
    pub fn drain_pcm(&self, node: NodeId, from_secs: f64, to_secs: f64) -> Vec<f32> {
        let Some(entry) = self.entries.get(&node) else {
            return Vec::new();
        };
        if entry.pcm.is_empty()
            || entry.sample_rate == 0
            || entry.channels == 0
            || !from_secs.is_finite()
            || !to_secs.is_finite()
            || to_secs <= from_secs
        {
            return Vec::new();
        }
        let ch = usize::from(entry.channels);
        let total_frames = entry.pcm.len() / ch;
        let start_frame = ((from_secs.max(0.0) * f64::from(entry.sample_rate)).floor() as usize)
            .min(total_frames);
        let end_frame =
            ((to_secs.max(0.0) * f64::from(entry.sample_rate)).floor() as usize).min(total_frames);
        if end_frame <= start_frame {
            return Vec::new();
        }
        entry.pcm[start_frame * ch..end_frame * ch].to_vec()
    }

    pub fn frame_at(&self, node: NodeId, time_secs: f64) -> Option<&MediaFrameView> {
        let src = self.entries.get(&node)?;
        src.frames
            .iter()
            .rfind(|f| f.pts_secs <= time_secs)
            .or_else(|| src.frames.first())
    }
}

/// Service-worker synthetic navigation response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwNavigationResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

pub(super) fn map_ui_event_kind(kind: &JsUiEventKind) -> UiEventFields {
    match kind {
        JsUiEventKind::Simple => UiEventFields::Simple,
        JsUiEventKind::Keyboard {
            key,
            code,
            ctrl_key,
            shift_key,
            alt_key,
            meta_key,
            repeat,
        } => UiEventFields::Keyboard {
            key: key.clone(),
            code: code.clone(),
            ctrl_key: *ctrl_key,
            shift_key: *shift_key,
            alt_key: *alt_key,
            meta_key: *meta_key,
            repeat: *repeat,
        },
        JsUiEventKind::Input { data, input_type } => UiEventFields::Input {
            data: data.clone(),
            input_type: input_type.clone(),
        },
        JsUiEventKind::Focus => UiEventFields::Focus,
        JsUiEventKind::Composition { data } => UiEventFields::Composition { data: data.clone() },
        JsUiEventKind::Animation {
            animation_name,
            elapsed_time,
            pseudo_element,
        } => UiEventFields::Animation {
            animation_name: animation_name.clone(),
            elapsed_time: *elapsed_time,
            pseudo_element: pseudo_element.clone(),
        },
        JsUiEventKind::Transition {
            property_name,
            elapsed_time,
            pseudo_element,
        } => UiEventFields::Transition {
            property_name: property_name.clone(),
            elapsed_time: *elapsed_time,
            pseudo_element: pseudo_element.clone(),
        },
    }
}

pub(super) fn map_vm_error(err: VmError) -> JsError {
    match err {
        VmError::Syntax { message, .. } => JsError::Syntax(message),
        VmError::BudgetExceeded(msg) => JsError::Budget(msg.to_owned()),
        VmError::Reference(msg) | VmError::Type(msg) => JsError::Runtime(msg),
        VmError::Thrown(value) => JsError::Runtime(format!("{value:?}")),
    }
}
