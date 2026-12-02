//! Navigation timeline: where the time between a request and a painted page goes.

use std::time::{Duration, Instant};

/// One observable point in a navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationMark {
    /// The host asked for the document.
    Requested,
    /// The document was parsed and laid out.
    DocumentReady,
    /// The first viewport was rasterized and is ready to show.
    FirstFrame,
    /// The full-page scroll surface was rasterized.
    FullPageReady,
}

/// Ordered marks of one navigation, all relative to its request.
#[derive(Clone, Debug)]
pub struct NavigationTimeline {
    started: Instant,
    marks: Vec<(NavigationMark, Duration)>,
}

impl Default for NavigationTimeline {
    fn default() -> Self {
        Self::start()
    }
}

impl NavigationTimeline {
    /// Starts a timeline at the current instant.
    #[must_use]
    pub fn start() -> Self {
        Self {
            started: Instant::now(),
            marks: Vec::new(),
        }
    }

    /// Records `mark` at the current instant. Repeated marks keep the first one.
    pub fn mark(&mut self, mark: NavigationMark) {
        if self.at(mark).is_none() {
            self.marks.push((mark, self.started.elapsed()));
        }
    }

    /// When `mark` happened, relative to the request.
    #[must_use]
    pub fn at(&self, mark: NavigationMark) -> Option<Duration> {
        self.marks
            .iter()
            .find_map(|(seen, at)| (*seen == mark).then_some(*at))
    }

    /// Time from the request to the last mark.
    #[must_use]
    pub fn total(&self) -> Duration {
        self.marks.last().map_or(Duration::ZERO, |(_, at)| *at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_are_ordered_and_repeats_keep_the_first_instant() {
        let mut timeline = NavigationTimeline::start();
        timeline.mark(NavigationMark::Requested);
        std::thread::sleep(Duration::from_millis(2));
        timeline.mark(NavigationMark::FirstFrame);
        let first = timeline.at(NavigationMark::FirstFrame);
        std::thread::sleep(Duration::from_millis(2));
        timeline.mark(NavigationMark::FirstFrame);
        assert_eq!(timeline.at(NavigationMark::FirstFrame), first);
        assert!(timeline.at(NavigationMark::FirstFrame) >= timeline.at(NavigationMark::Requested));
        assert!(timeline.total() >= Duration::from_millis(2));
    }
}
