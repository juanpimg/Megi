use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FindState {
    query: String,
    matches: Vec<FindMatch>,
    current: usize,
}

impl FindState {
    pub const fn new() -> Self {
        Self {
            query: String::new(),
            matches: Vec::new(),
            current: 0,
        }
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn matches(&self) -> &[FindMatch] {
        &self.matches
    }

    pub fn len(&self) -> usize {
        self.matches.len()
    }

    pub fn is_empty(&self) -> bool {
        self.matches.is_empty()
    }

    pub const fn current(&self) -> usize {
        self.current
    }

    pub fn current_match(&self) -> Option<&FindMatch> {
        self.matches.get(self.current)
    }

    pub fn set_results(&mut self, query: impl Into<String>, matches: Vec<FindMatch>) {
        self.query = query.into();
        self.matches = matches;
        self.current = 0;
    }

    pub fn set_matches(&mut self, matches: Vec<FindMatch>) {
        self.matches = matches;
        if self.current >= self.matches.len() {
            self.current = 0;
        }
    }

    pub fn next_hit(&mut self) -> bool {
        if self.matches.is_empty() {
            self.current = 0;
            return false;
        }
        self.current = (self.current + 1) % self.matches.len();
        true
    }

    pub fn previous_hit(&mut self) -> bool {
        if self.matches.is_empty() {
            self.current = 0;
            return false;
        }
        self.current = if self.current == 0 {
            self.matches.len() - 1
        } else {
            self.current - 1
        };
        true
    }

    pub fn set_current(&mut self, index: usize) {
        self.current = index.min(self.matches.len().saturating_sub(1));
    }

    pub fn clear(&mut self) {
        self.query.clear();
        self.matches.clear();
        self.current = 0;
    }

    /// Highlight rectangles of the current query, recomputed from `layout`.
    ///
    /// The current hit is index-clamped modulo the rectangle count (the DOM hit list and the
    /// layout fragment list can differ when one fragment contains several hits).
    pub fn current_rect(&self, layout: &LayoutBox) -> Option<CssRect> {
        if self.query.is_empty() {
            return None;
        }
        let rects = highlight_rects(layout, &self.query);
        if rects.is_empty() {
            return None;
        }
        Some(rects[self.current % rects.len()])
    }
}
