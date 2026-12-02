use super::{CloseOutcome, Tab, TabsState};

pub const MAX_WORKSPACES: u8 = 3;

const SLOTS: usize = MAX_WORKSPACES as usize;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    pub id: u8,

    pub name: String,
}

impl Workspace {
    pub fn new(id: u8) -> Self {
        Self {
            id,
            name: Self::label(id),
        }
    }

    pub fn label(id: u8) -> String {
        let strings = crate::i18n::strings(crate::i18n::Locale::current());
        format!("{} {}", strings.workspace, id + 1)
    }
}

pub(super) fn initial_slots() -> [Option<usize>; SLOTS] {
    let mut slots = [None; SLOTS];
    slots[0] = Some(0);
    slots
}

pub(super) fn rebuild_slots(tabs: &[Tab], active: usize) -> [Option<usize>; SLOTS] {
    let mut slots = [None; SLOTS];
    for (index, tab) in tabs.iter().enumerate() {
        let workspace = usize::from(tab.workspace).min(SLOTS - 1);
        if slots[workspace].is_none() {
            slots[workspace] = Some(index);
        }
    }
    if let Some(tab) = tabs.get(active) {
        let workspace = usize::from(tab.workspace).min(SLOTS - 1);
        slots[workspace] = Some(active);
    }
    slots
}

fn used_workspaces(tabs: &[Tab]) -> Vec<bool> {
    (0..SLOTS)
        .map(|workspace| {
            tabs.iter()
                .any(|tab| usize::from(tab.workspace) == workspace)
        })
        .collect()
}

#[allow(dead_code)]
fn visible_positions(tabs: &[Tab], workspace: u8) -> Vec<usize> {
    tabs.iter()
        .enumerate()
        .filter(|(_, tab)| tab.workspace == workspace)
        .map(|(index, _)| index)
        .collect()
}

#[allow(dead_code)]
fn peer_indices(tabs: &[Tab], index: usize, workspace: u8) -> Vec<usize> {
    tabs.iter()
        .enumerate()
        .filter(|&(peer, tab)| peer != index && tab.workspace == workspace)
        .map(|(peer, _)| peer)
        .collect()
}

#[allow(dead_code)]
fn neighbour_of(peers: &[usize], index: usize) -> usize {
    peers
        .iter()
        .copied()
        .find(|&peer| peer > index)
        .map(|peer| peer - 1)
        .or_else(|| peers.iter().copied().rfind(|&peer| peer < index))
        .unwrap_or(index)
}

#[allow(dead_code)]
fn shift_slots(slots: &mut [Option<usize>; SLOTS], index: usize) {
    for slot in slots {
        *slot = slot.map(|old| if old > index { old - 1 } else { old });
    }
}

impl TabsState {
    pub fn workspace(&self) -> u8 {
        self.workspace
    }

    pub fn workspace_info(&self) -> Workspace {
        Workspace::new(self.workspace)
    }

    pub fn has_multiple_workspaces(&self) -> bool {
        used_workspaces(&self.tabs)
            .into_iter()
            .filter(|used| *used)
            .count()
            > 1
    }

    pub fn workspace_status_text(&self) -> Option<String> {
        self.has_multiple_workspaces()
            .then(|| self.workspace_info().name)
    }

    pub fn visible_tabs(&self) -> impl Iterator<Item = &Tab> {
        let workspace = self.workspace;
        self.tabs
            .iter()
            .filter(move |tab| tab.workspace == workspace)
    }

    pub fn visible_len(&self) -> usize {
        self.visible_tabs().count()
    }

    pub fn visible_active_index(&self) -> usize {
        self.tabs[..self.active]
            .iter()
            .filter(|tab| tab.workspace == self.workspace)
            .count()
    }

    pub fn visible_tab_index(&self, visible: usize) -> Option<usize> {
        self.tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| tab.workspace == self.workspace)
            .nth(visible)
            .map(|(index, _)| index)
    }

    pub(super) fn note_active(&mut self, index: usize) {
        self.active = index;
        self.workspace = self.tabs[index].workspace;
        self.workspace_active[usize::from(self.workspace)] = Some(index);
    }

    #[allow(dead_code)]
    pub(super) fn step_tab(&mut self, forward: bool) -> usize {
        let positions = visible_positions(&self.tabs, self.workspace);
        if positions.is_empty() {
            return self.active;
        }
        let current = positions
            .iter()
            .position(|&index| index == self.active)
            .unwrap_or(0);
        let target = if forward {
            (current + 1) % positions.len()
        } else {
            (current + positions.len() - 1) % positions.len()
        };
        let index = positions[target];
        self.note_active(index);
        index
    }

    #[allow(dead_code)]
    pub(super) fn close_tab(&mut self, index: usize) -> CloseOutcome {
        if index >= self.tabs.len() {
            return CloseOutcome::Invalid;
        }
        let workspace_id = self.tabs[index].workspace;
        let workspace = usize::from(workspace_id);
        let peers = peer_indices(&self.tabs, index, workspace_id);
        if peers.is_empty() {
            let mut blank = Tab::blank();
            blank.workspace = workspace_id;
            self.tabs[index] = blank;
            self.workspace_active[workspace] = Some(index);
            return CloseOutcome::ResetLast;
        }
        let neighbour = neighbour_of(&peers, index);
        self.tabs.remove(index);
        shift_slots(&mut self.workspace_active, index);
        self.workspace_active[workspace] = Some(neighbour);
        if index < self.active {
            self.active -= 1;
        } else if index == self.active {
            self.active = neighbour;
        }
        CloseOutcome::Closed
    }

    fn valid_slot(&self, workspace: usize) -> Option<usize> {
        self.workspace_active[workspace].filter(|&index| {
            index < self.tabs.len() && usize::from(self.tabs[index].workspace) == workspace
        })
    }

    fn first_in_workspace(&self, workspace: usize) -> Option<usize> {
        self.tabs
            .iter()
            .enumerate()
            .find_map(|(index, tab)| (usize::from(tab.workspace) == workspace).then_some(index))
    }

    pub(super) fn activate_workspace(&mut self, workspace: usize) -> u8 {
        if workspace >= SLOTS {
            return self.workspace;
        }
        let id = u8::try_from(workspace).unwrap_or(MAX_WORKSPACES - 1);
        let remembered = self.valid_slot(workspace);
        if remembered.is_none() {
            let first = self.first_in_workspace(workspace);
            if let Some(index) = first {
                self.workspace_active[workspace] = Some(index);
            } else if !self.is_full() {
                let index = self.tabs.len();
                let mut tab = Tab::blank();
                tab.workspace = id;
                self.tabs.push(tab);
                self.workspace_active[workspace] = Some(index);
            } else {
                return self.workspace;
            }
        }
        self.workspace = id;
        self.active = self.workspace_active[workspace].unwrap_or(self.active);
        self.workspace_active[workspace] = Some(self.active);
        self.workspace
    }

    pub fn cycle_workspace(&mut self) -> u8 {
        let next = (usize::from(self.workspace) + 1) % SLOTS;
        self.activate_workspace(next)
    }

    fn empty_workspace_after(&self, current: usize) -> Option<usize> {
        let used = used_workspaces(&self.tabs);
        (1..SLOTS)
            .map(|offset| (current + offset) % SLOTS)
            .find(|&target| !used[target])
    }

    pub fn new_workspace(&mut self) -> u8 {
        let current = usize::from(self.workspace);
        if let Some(target) = self.empty_workspace_after(current) {
            return self.activate_workspace(target);
        }
        self.cycle_workspace()
    }

    fn remap_slots(
        &self,
        kept_indices: &[usize],
        kept: &[Tab],
        current: usize,
    ) -> [Option<usize>; SLOTS] {
        let mut slots = [None; SLOTS];
        for (workspace, slot) in slots
            .iter_mut()
            .enumerate()
            .filter(|&(index, _)| index != current)
        {
            *slot = self.workspace_active[workspace]
                .and_then(|old| kept_indices.iter().position(|&kept| kept == old))
                .or_else(|| {
                    kept_indices
                        .iter()
                        .position(|&old| usize::from(kept[old].workspace) == workspace)
                });
        }
        slots
    }

    pub fn close_workspace(&mut self) -> bool {
        let current = usize::from(self.workspace);
        let used = used_workspaces(&self.tabs);
        let target = (1..SLOTS)
            .map(|offset| (current + offset) % SLOTS)
            .find(|&workspace| used[workspace]);
        let Some(target) = target else {
            let mut blank = Tab::blank();
            blank.workspace = self.workspace;
            self.tabs[self.active] = blank;
            self.workspace_active[current] = Some(self.active);
            return false;
        };

        let mut kept_indices = Vec::new();
        let mut kept = Vec::new();
        for (old, tab) in self.tabs.drain(..).enumerate() {
            if usize::from(tab.workspace) != current {
                kept_indices.push(old);
                kept.push(tab);
            }
        }
        let slots = self.remap_slots(&kept_indices, &kept, current);
        self.tabs = kept;
        self.workspace_active = slots;
        self.workspace = u8::try_from(target).unwrap_or(0);
        self.active = slots[target].unwrap_or(0);
        true
    }

    pub fn move_active_to_workspace(&mut self, workspace: u8) -> bool {
        let target = usize::from(workspace);
        if target >= SLOTS || workspace == self.workspace {
            return false;
        }
        let source = usize::from(self.workspace);
        let index = self.active;
        let peers = peer_indices(&self.tabs, index, self.workspace);
        if peers.is_empty() && self.is_full() {
            return false;
        }
        let mut moved = self.tabs[index].clone();
        moved.workspace = workspace;
        if peers.is_empty() {
            let mut blank = Tab::blank();
            blank.workspace = self.workspace;
            self.tabs[index] = blank;
            self.workspace_active[source] = Some(index);
        } else {
            let neighbour = neighbour_of(&peers, index);
            self.tabs.remove(index);
            shift_slots(&mut self.workspace_active, index);
            self.workspace_active[source] = Some(neighbour);
        }
        let moved_index = self.tabs.len();
        self.tabs.push(moved);
        self.workspace_active[target] = Some(moved_index);
        self.workspace = workspace;
        self.active = moved_index;
        true
    }
}
