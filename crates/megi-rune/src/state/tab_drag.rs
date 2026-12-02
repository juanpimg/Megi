use rune::{Drag, Phase, Tx};

use super::State;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabDrag {
    pub id: u64,
    pub from: usize,
    pub to: usize,
}

impl State {
    pub fn drag_tab(&mut self, id: u64, drag: &mut Drag, tx: &mut Tx) {
        match drag.phase {
            Phase::Down => {
                self.tab_drag = self
                    .tabs
                    .iter()
                    .position(|tab| tab.id == id)
                    .map(|from| TabDrag { id, from, to: from });
            }
            Phase::Move => {
                if let Some(state) = self.tab_drag.as_mut()
                    && drag.dx.abs() >= 4.0
                {
                    let count = self.tabs.len() as isize;
                    let step = (drag.dx / drag.w.max(1.0)).round() as isize;
                    state.to = (state.from as isize + step).clamp(0, count - 1) as usize;
                    tx.request_poll();
                }
            }
            Phase::Up => {
                if let Some(state) = self.tab_drag.take()
                    && !drag.cancelled()
                    && state.to != state.from
                {
                    self.move_tab(state.from, state.to);
                }
                tx.request_poll();
            }
        }
    }
}
