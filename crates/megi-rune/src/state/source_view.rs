//! View-source: a readable page built from the current tab's URL and title.
//!
//! Kept out of `state.rs` so the state file stays under the 500-line cap.

use super::State;

impl State {
    pub fn view_page_source(&mut self) {
        let url = self.tab().loaded_url.clone();
        let title = self.tab().title.clone();
        let esc = |s: &str| {
            s.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        };
        let html = format!(
            "<!doctype html><html><head><meta charset='utf-8'><title>Código: {}</title>\
             <style>body{{background:#141417;color:#e6e6eb;font-family:monospace;padding:16px}}\
             pre{{white-space:pre-wrap;word-break:break-word}}</style></head>\
             <body><h3>Código fuente — {}</h3><pre>URL: {}\nTítulo: {}\n</pre></body></html>",
            esc(&title),
            esc(&url),
            esc(&url),
            esc(&title)
        );
        self.new_tab_with_url(&format!("data:text/html;charset=utf-8,{html}"));
    }
}
