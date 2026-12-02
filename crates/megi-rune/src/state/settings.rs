use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchEngine {
    #[default]
    DuckDuckGo,

    Google,

    Startpage,

    Wikipedia,
}

impl SearchEngine {
    pub const ALL: [Self; 4] = [
        Self::DuckDuckGo,
        Self::Google,
        Self::Startpage,
        Self::Wikipedia,
    ];

    /// URL prefix the query is appended to.
    #[must_use]
    pub fn prefix(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "https://duckduckgo.com/?q=",
            Self::Google => "https://www.google.com/search?q=",
            Self::Startpage => "https://www.startpage.com/sp/search?query=",
            Self::Wikipedia => "https://es.wikipedia.org/w/index.php?search=",
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Google => "Google",
            Self::Startpage => "Startpage",
            Self::Wikipedia => "Wikipedia",
        }
    }

    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "duckduckgo",
            Self::Google => "google",
            Self::Startpage => "startpage",
            Self::Wikipedia => "wikipedia",
        }
    }

    #[must_use]
    pub fn from_key(value: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|engine| engine.key().eq_ignore_ascii_case(value.trim()))
            .unwrap_or_default()
    }

    #[must_use]
    pub fn next(self) -> Self {
        let index = Self::ALL
            .iter()
            .position(|engine| *engine == self)
            .unwrap_or(0);
        Self::ALL[(index + 1) % Self::ALL.len()]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    Dark,

    Light,
}

impl Theme {
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    #[must_use]
    pub fn from_key(value: &str) -> Self {
        if value.trim().eq_ignore_ascii_case("light") {
            Self::Light
        } else {
            Self::Dark
        }
    }

    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub search_engine: SearchEngine,

    pub show_loading_bar: bool,

    pub theme: Theme,

    pub site_zooms: BTreeMap<String, f32>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            search_engine: SearchEngine::default(),
            show_loading_bar: true,
            theme: Theme::default(),
            site_zooms: BTreeMap::new(),
        }
    }
}

impl Settings {
    #[must_use]
    pub fn zoom_for_host(&self, host: &str) -> Option<f32> {
        self.site_zooms.get(&host.to_ascii_lowercase()).copied()
    }

    pub fn set_zoom_for_host(&mut self, host: &str, zoom: f32) {
        let key = host.trim().to_ascii_lowercase();
        if key.is_empty() || !zoom.is_finite() {
            return;
        }
        if (zoom - 1.0).abs() <= 0.01 {
            self.site_zooms.remove(&key);
        } else {
            self.site_zooms.insert(key, zoom.clamp(0.25, 3.0));
        }
    }

    #[must_use]
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let mut settings = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let k = key.trim();
            match k {
                "search_engine" => settings.search_engine = SearchEngine::from_key(value),
                "show_loading_bar" => settings.show_loading_bar = value.trim() != "false",
                "theme" => settings.theme = Theme::from_key(value),
                _ if k.starts_with("zoom.") => {
                    let host = k.trim_start_matches("zoom.").trim();
                    if let Ok(val) = value.trim().parse::<f32>()
                        && val.is_finite()
                        && (0.25..=3.0).contains(&val)
                    {
                        settings.set_zoom_for_host(host, val);
                    }
                }
                _ => {}
            }
        }
        settings
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut text = format!(
            "search_engine={}\nshow_loading_bar={}\ntheme={}\n",
            self.search_engine.key(),
            self.show_loading_bar,
            self.theme.key()
        );
        for (host, zoom) in &self.site_zooms {
            text.push_str(&format!("zoom.{host}={zoom:.2}\n"));
        }
        std::fs::write(path, text)
    }

    #[must_use]
    pub fn default_path() -> PathBuf {
        if let Ok(config) = std::env::var("XDG_CONFIG_HOME")
            && !config.trim().is_empty()
        {
            return PathBuf::from(config).join("megi").join("settings.tsv");
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".config")
                .join("megi")
                .join("settings.tsv");
        }
        std::env::temp_dir().join("megi-settings.tsv")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("megi-set-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        dir.join("settings.tsv")
    }

    #[test]
    fn defaults_use_duckduckgo_and_the_loading_bar() {
        let settings = Settings::default();
        assert_eq!(settings.search_engine, SearchEngine::DuckDuckGo);
        assert!(settings.show_loading_bar);
    }

    #[test]
    fn settings_round_trip_through_the_file() {
        let path = temp("round");
        let settings = Settings {
            search_engine: SearchEngine::Wikipedia,
            show_loading_bar: false,
            theme: Theme::Light,
            ..Settings::default()
        };
        settings.save(&path).expect("save");
        assert_eq!(Settings::load(&path), settings);
    }

    #[test]
    fn unknown_keys_and_junk_lines_are_ignored() {
        let path = temp("junk");
        std::fs::write(&path, "basura\nsin-igual\nsearch_engine=google\n").expect("write");
        let settings = Settings::load(&path);
        assert_eq!(settings.search_engine, SearchEngine::Google);
        assert!(settings.show_loading_bar);
    }

    #[test]
    fn an_unknown_engine_falls_back_to_the_default() {
        let path = temp("unknown");
        std::fs::write(&path, "search_engine=askjeeves\n").expect("write");
        assert_eq!(
            Settings::load(&path).search_engine,
            SearchEngine::DuckDuckGo
        );
    }

    #[test]
    fn missing_file_is_the_default() {
        assert_eq!(
            Settings::load(Path::new("/no/existe/settings.tsv")),
            Settings::default()
        );
    }

    #[test]
    fn engines_cycle_through_every_variant() {
        let mut engine = SearchEngine::DuckDuckGo;
        for _ in 0..SearchEngine::ALL.len() {
            engine = engine.next();
        }
        assert_eq!(engine, SearchEngine::DuckDuckGo);
        assert_eq!(SearchEngine::Wikipedia.next(), SearchEngine::DuckDuckGo);
    }

    #[test]
    fn every_engine_has_a_distinct_prefix_and_label() {
        let mut prefixes: Vec<&str> = SearchEngine::ALL.iter().map(|e| e.prefix()).collect();
        prefixes.sort_unstable();
        prefixes.dedup();
        assert_eq!(prefixes.len(), SearchEngine::ALL.len());
        for engine in SearchEngine::ALL {
            assert!(!engine.label().is_empty());
            assert_eq!(SearchEngine::from_key(engine.key()), engine);
        }
    }

    #[test]
    fn site_zooms_round_trip_and_clamp_out_of_range() {
        let path = temp("site-zoom");
        let mut settings = Settings::default();
        settings.set_zoom_for_host("example.com", 1.25);
        settings.set_zoom_for_host("reset.example", 1.0);
        settings.save(&path).expect("save");

        let mut loaded = Settings::load(&path);
        assert_eq!(loaded.zoom_for_host("example.com"), Some(1.25));
        assert_eq!(loaded.zoom_for_host("reset.example"), None);

        std::fs::write(&path, "zoom.bad=99.0\nzoom.good=1.5\n").expect("write");
        loaded = Settings::load(&path);
        assert_eq!(loaded.zoom_for_host("bad"), None);
        assert_eq!(loaded.zoom_for_host("good"), Some(1.5));
    }
}
