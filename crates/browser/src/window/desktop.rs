//! Desktop window event loop and state (`winit` + `softbuffer`).
//!
//! Only compiled when the `window` feature is enabled.

pub(super) use std::num::NonZeroU32;
pub(super) use std::sync::Arc;
pub(super) use std::time::Instant;

pub(super) use winit::application::ApplicationHandler;
pub(super) use winit::dpi::LogicalSize;
pub(super) use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
pub(super) use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
pub(super) use winit::keyboard::{Key, ModifiersState, NamedKey};
pub(super) use winit::window::{Window, WindowId};

pub(super) use crate::a11y;
pub(super) use crate::chrome::{
    self, AddressBar, ChromeView, ContextMenu, DropdownState, MenuAction, NavigationButton, TabHit,
};
pub(super) use crate::convert::{WHITE_0RGB, expected_buffer_len};
pub(super) use crate::error::ShellError;
pub(super) use crate::find::{self, FindState};
pub(super) use crate::forms::{self, FocusState, FormControl, FormControlKind, TextEdit};
pub(super) use crate::history::{HistoryMenu, RecentHistory, is_history_url};
pub(super) use crate::links::{LinkRegion, link_url_at, physical_to_page, resolve_href};
pub(super) use crate::navigation::{NavigationOutcome, NavigationState};
pub(super) use crate::present;
pub(super) use crate::refresh::RefreshTimer;
pub(super) use crate::scale::{WindowMetrics, window_metrics_zoomed};
pub(super) use crate::scroll::{self, ScrollState};
pub(super) use crate::tabs::{self, CloseOutcome, TabsState};
pub(super) use crate::title::{self, StatusSummary};
pub(super) use crate::worker::{
    Debounce, FrameStore, MAX_SITE_RENDERERS, RENDER_DEBOUNCE, RenderRequest, RendererPool,
    SessionAutosave, Worker, spawn_worker,
};

use super::*;

use super::WindowViewOptions;

/// Runs the winit + softbuffer desktop event loop.
pub(super) fn run(
    input: String,
    title: String,
    width: u32,
    height: u32,
    render_options: megi_webview::render::RenderOptions,
    view: WindowViewOptions,
) -> Result<(), ShellError> {
    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .build()
        .map_err(|error| {
            ShellError::Window(format!(
                "cannot create the event loop (is an X11/Wayland session available?): {error}"
            ))
        })?;
    let proxy = event_loop.create_proxy();
    let mut app = WindowApp::new(input, title, width, height, proxy, render_options, view);
    event_loop
        .run_app(&mut app)
        .map_err(|error| ShellError::Window(format!("event loop failed: {error}")))
}
