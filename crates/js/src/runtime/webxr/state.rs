//! Per-realm `XRSession` state table for [`crate::host::Host`].

use boa_engine::JsValue;

use crate::host::XrSessionMode;

const MAX_XR_SESSIONS: usize = 16;

#[derive(Clone, Debug)]
struct XrSessionState {
    mode: XrSessionMode,
    frame_index: u64,
    ended: bool,
    end_listeners: Vec<JsValue>,
}

/// Per-realm WebXR session registry with private state.
#[derive(Default)]
pub(crate) struct WebXrStore {
    sessions: Vec<XrSessionState>,
}

impl WebXrStore {
    pub(crate) fn start_session(&mut self, mode: XrSessionMode) -> Result<usize, &'static str> {
        if self.sessions.len() >= MAX_XR_SESSIONS {
            return Err("WebXR active session limit exceeded");
        }
        let id = self.sessions.len();
        self.sessions.push(XrSessionState {
            mode,
            frame_index: 0,
            ended: false,
            end_listeners: Vec::new(),
        });
        Ok(id)
    }

    pub(crate) fn is_ended(&self, id: usize) -> bool {
        self.sessions.get(id).is_none_or(|s| s.ended)
    }

    pub(crate) fn advance_frame(&mut self, id: usize) -> Option<(XrSessionMode, u64)> {
        let session = self.sessions.get_mut(id)?;
        if session.ended {
            return None;
        }
        let idx = session.frame_index;
        session.frame_index = session.frame_index.saturating_add(1);
        Some((session.mode, idx))
    }

    pub(crate) fn add_end_listener(&mut self, id: usize, callback: JsValue) {
        if let Some(session) = self.sessions.get_mut(id)
            && !session.ended
            && callback.is_callable()
        {
            session.end_listeners.push(callback);
        }
    }

    pub(crate) fn end_session(&mut self, id: usize) -> Vec<JsValue> {
        let Some(session) = self.sessions.get_mut(id) else {
            return Vec::new();
        };
        if session.ended {
            return Vec::new();
        }
        session.ended = true;
        std::mem::take(&mut session.end_listeners)
    }
}
