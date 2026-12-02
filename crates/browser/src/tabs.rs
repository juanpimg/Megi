//! Tabs: independent browsing state for several pages in one window (no native tab bar).
//!
//! Each [`Tab`] owns its own navigation history, document title/URL, scroll offset, page zoom
//! and find-in-page state. [`TabsState`] keeps a bounded list of tabs (`MAX_TABS`) and one
//! active index; \[`TabsState::next`\]/\[`TabsState::previous`\] wrap around and `Alt+1..9`
//! activates a concrete tab.
//!
//! **Closing policy** (documented, deterministic): closing a tab that is not the last one
//! keeps the active tab when the closed one was after it, shifts the active index down when
//! the closed one was before it, and activates the tab that followed the closed one (same
//! index, or the previous tab when the closed one was last) when it was active; it returns
//! [`CloseOutcome::Closed`].
//! Closing the **last remaining tab** does not close the window (the shell has no tab bar to
//! show a "reopen" affordance): the tab is reset to a blank **New Tab** document
//! ([`BLANK_TAB_URL`]) and [`CloseOutcome::ResetLast`] is returned.
//!
//! The window keeps exactly one live render state (one worker, generation-cancelled frames);
//! switching tabs copies the active tab's state back into its [`Tab`], loads the target tab
//! and requests a fresh render for its URL, so frames never leak between tabs. There is no
//! persistent session, no tab bar, no tab reordering and no per-tab process isolation yet.
//!
//! Local workspaces ([`Workspace`]) group tabs in memory: only the active group is visible
//! in the rail/tab strip, and `Ctrl+Alt+W` cycles groups without touching their tab state.
//! With a single workspace all indices and painted bytes stay identical to the legacy path;
//! persistence of the workspace assignment is deferred to phase 5.

use crate::find::FindState;
use crate::navigation::NavigationState;
use crate::scroll::ScrollState;
use crate::zoom;
use megi_webview::net::url::{Scheme, percent_decode};

mod workspaces;

pub use workspaces::{MAX_WORKSPACES, Workspace};

pub const MAX_TABS: usize = 32;

/// Initial URL of a freshly opened tab (`Ctrl+T` / last-tab close): a blank data page.
pub const BLANK_TAB_URL: &str = "data:text/html,%3Ctitle%3ENew%20Tab%3C%2Ftitle%3E";

pub const BLANK_TAB_TITLE: &str = "New Tab";

fn blank_tab_title() -> &'static str {
    crate::i18n::strings(crate::i18n::Locale::current()).new_tab
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseOutcome {
    Closed,

    ResetLast,

    Invalid,
}

/// One tab: its own history, URL, title, scroll, zoom and find state.
#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub navigation: NavigationState,

    pub title: Option<String>,
    /// Current URL (normalized; equals the history entry unless a redirect is pending).
    pub url: String,

    pub scroll: ScrollState,

    pub zoom: f64,

    pub find: FindState,

    pub find_editing: bool,

    pub error: Option<String>,

    pub content_capped: bool,

    pub history_log: crate::history::HistoryLog,

    pub last_download: Option<String>,

    pub workspace: u8,
}

impl Tab {
    /// Creates a tab for `url`, which must be an absolute URL the window can render.
    pub fn new(url: impl Into<String>) -> Option<Self> {
        let url = url.into();
        let parsed = megi_webview::net::Url::parse(&url).ok()?;
        let mut navigation = NavigationState::new();
        navigation.navigate_to(parsed);
        Some(Self {
            navigation,
            title: None,
            url,
            scroll: ScrollState::default(),
            zoom: zoom::DEFAULT_ZOOM,
            find: FindState::new(),
            find_editing: false,
            error: None,
            content_capped: false,
            history_log: crate::history::HistoryLog::new(),
            last_download: None,
            workspace: 0,
        })
    }

    pub(crate) fn blank() -> Self {
        let mut tab = Self::new(BLANK_TAB_URL).unwrap_or_else(|| Self {
            navigation: NavigationState::new(),
            title: None,
            url: BLANK_TAB_URL.to_string(),
            scroll: ScrollState::default(),
            zoom: zoom::DEFAULT_ZOOM,
            find: FindState::new(),
            find_editing: false,
            error: None,
            content_capped: false,
            history_log: crate::history::HistoryLog::new(),
            last_download: None,
            workspace: 0,
        });
        tab.title = Some(blank_tab_title().to_string());
        tab
    }

    /// Rebuilds a tab from persisted session state (history, URL, zoom, scroll).
    pub(crate) fn restored(
        navigation: NavigationState,
        url: String,
        zoom: f64,
        scroll: ScrollState,
    ) -> Self {
        Self {
            navigation,
            title: None,
            url,
            scroll,
            zoom: zoom::sanitize_zoom(zoom),
            find: FindState::new(),
            find_editing: false,
            error: None,
            content_capped: false,
            history_log: crate::history::HistoryLog::new(),
            last_download: None,
            workspace: 0,
        }
    }

    /// Title used for the window title: document title, else the URL, else the localized blank-tab title.
    pub fn display_title(&self) -> String {
        match self.title.as_deref() {
            Some(title) if !title.is_empty() => title.to_string(),
            _ => title_fallback(self),
        }
    }
}

fn title_fallback(tab: &Tab) -> String {
    let Some(url) = tab.navigation.current() else {
        return blank_tab_title().to_string();
    };
    // WHATWG URL §4.4 "path": a `file:` URL's last non-empty path segment is the
    // file name; a root path has none, so the serialized URL stays the fallback.
    if url.scheme() == Scheme::File
        && let Some(name) = url
            .path()
            .rsplit('/')
            .find(|segment| !segment.is_empty())
            .map(percent_decode)
    {
        return name;
    }
    url.as_str()
}

#[derive(Clone, Debug, PartialEq)]
pub struct TabSnapshot {
    pub url: String,
    pub history: Vec<String>,
    pub index: usize,
    pub zoom: f64,
    pub scroll: u32,
    pub workspace: u8,
}

/// Parses the URL list into tabs, dropping bad URLs and capping the count.
fn tabs_from_urls(urls: &[String]) -> Vec<Tab> {
    let mut tabs: Vec<Tab> = urls
        .iter()
        .filter_map(|url| Tab::new(url.clone()))
        .collect();
    tabs.truncate(MAX_TABS);
    tabs
}

fn distinct_site_keys(tabs: &[Tab]) -> Vec<crate::site::SiteKey> {
    let mut keys: Vec<crate::site::SiteKey> = Vec::new();
    for tab in tabs {
        let key = crate::site::site_key(&tab.url);
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

fn display_titles(tabs: &[Tab]) -> Vec<String> {
    tabs.iter().map(Tab::display_title).collect()
}

fn workspace_ids(tabs: &[Tab]) -> Vec<u8> {
    tabs.iter().map(|tab| tab.workspace).collect()
}

fn clamp_workspace_ids(tabs: &mut [Tab]) {
    for tab in tabs {
        if usize::from(tab.workspace) >= usize::from(MAX_WORKSPACES) {
            tab.workspace = MAX_WORKSPACES - 1;
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TabsState {
    tabs: Vec<Tab>,
    active: usize,
    workspace: u8,
    workspace_active: [Option<usize>; MAX_WORKSPACES as usize],
}

impl TabsState {
    pub fn new(url: impl Into<String>) -> Self {
        let tab = Tab::new(url).unwrap_or_else(Tab::blank);
        Self {
            tabs: vec![tab],
            active: 0,
            workspace: 0,
            workspace_active: workspaces::initial_slots(),
        }
    }

    pub fn from_urls(urls: Vec<String>) -> Self {
        let mut tabs = tabs_from_urls(&urls);
        if tabs.is_empty() {
            tabs.push(Tab::blank());
        }
        Self {
            tabs,
            active: 0,
            workspace: 0,
            workspace_active: workspaces::initial_slots(),
        }
    }

    fn distinct_sites(&self) -> usize {
        distinct_site_keys(&self.tabs).len()
    }

    pub fn has_cross_site_tabs(&self) -> bool {
        self.distinct_sites() > 1
    }

    pub(crate) fn from_parts(mut tabs: Vec<Tab>, active: usize) -> Self {
        if tabs.is_empty() {
            return Self::new(BLANK_TAB_URL);
        }
        tabs.truncate(MAX_TABS);

        clamp_workspace_ids(&mut tabs);
        let active = active.min(tabs.len() - 1);
        let workspace_active = workspaces::rebuild_slots(&tabs, active);
        let workspace = tabs[active].workspace;
        Self {
            tabs,
            active,
            workspace,
            workspace_active,
        }
    }

    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    pub const fn active_index(&self) -> usize {
        self.active
    }

    pub fn active(&self) -> &Tab {
        &self.tabs[self.active]
    }

    #[allow(dead_code)]
    pub(crate) fn active_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    #[allow(dead_code)]
    pub(crate) fn url_labels(&self) -> Vec<String> {
        self.tabs.iter().map(|tab| tab.url.clone()).collect()
    }

    pub fn rail_labels(&self) -> (Vec<String>, Vec<u8>) {
        (display_titles(&self.tabs), workspace_ids(&self.tabs))
    }

    fn snapshot_of(tab: &Tab) -> TabSnapshot {
        TabSnapshot {
            url: tab.url.clone(),
            history: tab
                .navigation
                .history()
                .iter()
                .map(|url| url.as_str().to_owned())
                .collect(),
            index: tab.navigation.index(),
            zoom: tab.zoom,
            scroll: tab.scroll.offset(),
            workspace: tab.workspace,
        }
    }

    pub(crate) fn snapshots(&self, limit: usize) -> Vec<TabSnapshot> {
        self.tabs
            .iter()
            .take(limit)
            .map(Self::snapshot_of)
            .collect()
    }

    pub(crate) fn is_full(&self) -> bool {
        self.tabs.len() >= MAX_TABS
    }

    /// Opens `url` as a new active tab; `None` when the limit is reached or the URL is bad.
    pub fn open_tab(&mut self, url: impl Into<String>) -> Option<usize> {
        if self.is_full() {
            return None;
        }
        let workspace = self.workspace;
        let mut tab = Tab::new(url)?;
        tab.workspace = workspace;
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        self.workspace_active[usize::from(workspace)] = Some(self.active);
        Some(self.active)
    }

    pub fn activate(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() {
            return false;
        }
        self.note_active(index);
        true
    }

    #[allow(dead_code)]
    pub(crate) fn next_tab(&mut self) -> usize {
        self.step_tab(true)
    }

    #[allow(dead_code)]
    pub(crate) fn previous_tab(&mut self) -> usize {
        self.step_tab(false)
    }

    #[allow(dead_code)]
    pub(crate) fn close(&mut self, index: usize) -> CloseOutcome {
        self.close_tab(index)
    }

    #[allow(dead_code)]
    pub(crate) fn close_active(&mut self) -> CloseOutcome {
        self.close(self.active)
    }

    pub(crate) fn indexed_title(index: usize, total: usize, title: &str) -> String {
        if total > 1 {
            format!("[{}/{}] {title}", index + 1, total)
        } else {
            title.to_string()
        }
    }

    pub fn window_title(&self) -> String {
        Self::indexed_title(
            self.visible_active_index(),
            self.visible_len(),
            &self.active().display_title(),
        )
    }
}

#[cfg(test)]
#[path = "tabs/tests.rs"]
mod tests;
