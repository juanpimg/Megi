//! Drag-to-reorder state for the tab strip.

use rune::{Drag, Phase, Tx};

use super::State;

/// The tab being dragged and the slot it would land in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabDrag {
    pub id: u64,
    pub from: usize,
    pub to: usize,
    /// Horizontal pointer travel since the press, in points.
    pub dx: f32,
    /// Width of the dragged tab, so neighbours can open exactly one slot.
    pub w: f32,
    /// Vertical pointer travel since the press, in points.
    pub dy: f32,
}

impl State {
    /// Receives the tab's drag phases: press records the source, move picks the target
    /// slot from the horizontal travel, release commits the move.
    pub fn drag_tab(&mut self, id: u64, drag: &mut Drag, tx: &mut Tx) {
        match drag.phase {
            Phase::Down => {
                self.tab_drag = self
                    .tabs
                    .iter()
                    .position(|tab| tab.id == id)
                    .map(|from| TabDrag {
                        id,
                        from,
                        to: from,
                        dx: 0.0,
                        w: 1.0,
                        dy: 0.0,
                    });
            }
            Phase::Move => {
                if let Some(state) = self.tab_drag.as_mut() {
                    state.dx = drag.dx;
                    state.dy = drag.dy;
                    state.w = drag.w.max(1.0);
                    if drag.dx.abs() >= 4.0 {
                        let count = self.tabs.len() as isize;
                        let step = (drag.dx / state.w).round() as isize;
                        state.to = (state.from as isize + step).clamp(0, count - 1) as usize;
                        tx.request_poll();
                    }
                }
            }
            Phase::Up => {
                if let Some(state) = self.tab_drag.take() {
                    if !drag.cancelled() && state.dy < -48.0 {
                        let url = self.tabs.get(state.from).map(|tab| tab.loaded_url.clone());
                        if self.tabs.len() > 1 {
                            self.close_tab(state.id);
                        }
                        self.open_new_window_with_url(url);
                    } else if !drag.cancelled() && state.to != state.from {
                        self.move_tab(state.from, state.to);
                    }
                }
                tx.request_poll();
            }
        }
    }
}
