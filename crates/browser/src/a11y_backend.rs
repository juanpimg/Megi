//! Platform accessibility backend (ADR-002): maps Megi's deterministic shell accessibility
//! snapshot to AccessKit nodes, which the platform adapters publish as AT-SPI (Linux), UI
//! Automation (Windows) or NSAccessibility (macOS).
//!
//! This module performs no native I/O: it is a pure, testable mapping. The platform adapter is
//! activated by the window shell behind the `a11y` feature; headless rendering is unaffected.

pub use crate::a11y_at_bus::{AtBus, AtChangeLog};
use accesskit::{Action, Node, NodeId, Role, Toggled, TreeInfo, TreeUpdate};

use crate::a11y::{LivePoliteness, SnapshotNode};
use megi_webview::core::NodeId as DomNodeId;

/// Maps a Megi semantic role string (from `a11y::role`) to an AccessKit role.
pub fn map_role(role: &str) -> Role {
    match role.to_ascii_lowercase().as_str() {
        "document" => Role::Document,
        "button" => Role::Button,
        "heading" => Role::Heading,
        "link" => Role::Link,
        "textbox" | "input" | "searchbox" => Role::TextInput,
        "checkbox" => Role::CheckBox,
        "radio" => Role::RadioButton,
        "img" | "image" => Role::Image,
        "list" => Role::List,
        "listitem" => Role::ListItem,
        "table" => Role::Table,
        "row" => Role::Row,
        "cell" | "columnheader" | "rowheader" => Role::Cell,
        "navigation" => Role::Navigation,
        "tablist" => Role::TabList,
        "tab" => Role::Tab,
        "main" => Role::Main,
        "banner" => Role::Banner,
        "contentinfo" => Role::ContentInfo,
        "dialog" => Role::Dialog,
        "alert" => Role::Alert,
        "progressbar" => Role::ProgressIndicator,
        "region" | "section" => Role::Section,
        "label" => Role::Label,
        _ => Role::GenericContainer,
    }
}

fn accesskit_id(id: DomNodeId) -> NodeId {
    NodeId(id.get() as u64)
}

/// Builds a complete `TreeUpdate` from a shell accessibility snapshot.
///
/// The first node is the tree root unless another node is explicitly designated; each snapshot
/// node carries its DOM parent, so the parent/child links are reconstructed here. Interactive
/// nodes advertise the `Click` and `Focus` actions; disabled nodes only advertise `Focus`.
pub fn build_tree_update(snapshot: &[SnapshotNode], focused: DomNodeId) -> TreeUpdate {
    let mut nodes = Vec::with_capacity(snapshot.len() + 1);
    for entry in snapshot {
        let role = map_role(&entry.role);
        let mut node = Node::new(role);
        if !entry.name.is_empty() {
            node.set_label(entry.name.clone());
        }
        if !entry.description.is_empty() {
            node.set_description(entry.description.clone());
        }
        if entry.disabled {
            node.set_disabled();
        }
        if entry.focusable {
            node.add_action(Action::Focus);
        }
        if let Some(checked) = entry.checked {
            node.set_toggled(if checked {
                Toggled::True
            } else {
                Toggled::False
            });
        }
        if let Some(pressed) = entry.pressed {
            node.set_toggled(if pressed {
                Toggled::True
            } else {
                Toggled::False
            });
        }
        if let Some(expanded) = entry.expanded {
            node.set_expanded(expanded);
        }
        if let Some(level) = entry.level {
            node.set_level(usize::from(level));
        }
        if let Some(value) = &entry.value {
            node.set_value(value.clone());
        }
        if let Some(politeness) = entry.live {
            node.set_live(match politeness {
                crate::a11y::LivePoliteness::Off => accesskit::Live::Off,
                crate::a11y::LivePoliteness::Polite => accesskit::Live::Polite,
                crate::a11y::LivePoliteness::Assertive => accesskit::Live::Assertive,
            });
        }
        if matches!(
            role,
            Role::Button
                | Role::Link
                | Role::CheckBox
                | Role::RadioButton
                | Role::MenuItem
                | Role::ListBoxOption
        ) && !entry.disabled
        {
            node.add_action(Action::Click);
        }
        nodes.push((accesskit_id(entry.id), node));
    }
    if nodes.is_empty() {
        return TreeUpdate {
            nodes,
            tree: None,
            focus: accesskit_id(focused),
            tree_id: accesskit::TreeId::ROOT,
        };
    }

    // Rebuild parent→children links from each snapshot node's DOM parent.
    let parent_of: Vec<Option<NodeId>> = snapshot
        .iter()
        .map(|entry| entry.parent.map(accesskit_id))
        .collect();
    let mut children: Vec<Vec<NodeId>> = vec![Vec::new(); nodes.len()];
    for (index, parent) in parent_of.iter().enumerate() {
        if index == 0 {
            continue;
        }
        // A snapshot node whose DOM ancestors have no exposed role has `parent: None`.
        // Leaving it rootless makes `accesskit_consumer` reject the whole update when a
        // real AT activates (live AT-SPI audit, #989): mount it under the exposed root
        // instead so the published tree always has exactly one root.
        let parent_index = parent
            .and_then(|parent| nodes.iter().position(|(id, _)| *id == parent))
            .unwrap_or(0);
        children[parent_index].push(nodes[index].0);
    }
    for (index, (_, node)) in nodes.iter_mut().enumerate() {
        if !children[index].is_empty() {
            node.set_children(children[index].clone());
        }
    }

    let root = nodes[0].0;
    // A focus target outside the exposed snapshot (e.g. `body`) would dangle for AT consumers.
    let focus = if nodes.iter().any(|(id, _)| *id == accesskit_id(focused)) {
        accesskit_id(focused)
    } else {
        root
    };
    let mut tree = TreeInfo::new(root);
    tree.toolkit_name = Some("Megi".to_owned());
    tree.toolkit_version = Some(env!("CARGO_PKG_VERSION").to_owned());
    // The currently focused DOM node becomes the AccessKit tree focus (when present).
    let _ = focused;
    TreeUpdate {
        nodes,
        tree: Some(tree),
        focus,
        tree_id: accesskit::TreeId::ROOT,
    }
}

/// Publishes the shell tab strip (or vertical rail) as a `tablist` with one `tab`
/// per title. The nodes use reserved high ids so they never collide with DOM ids.
pub fn build_tree_update_with_shell_tabs(
    snapshot: &[SnapshotNode],
    focused: DomNodeId,
    shell_tabs: &[crate::chrome::ShellTabA11y],
) -> TreeUpdate {
    let mut update = build_tree_update(snapshot, focused);
    if shell_tabs.is_empty() {
        return update;
    }
    let root = update.tree.as_ref().map_or(NodeId(0), |tree| tree.root);
    let tablist_id = NodeId(u64::MAX - 4096);
    let mut tablist = Node::new(Role::TabList);
    tablist.set_label(shell_tabs[0].name.clone());
    let mut children = Vec::with_capacity(shell_tabs.len());
    for (offset, entry) in shell_tabs.iter().enumerate() {
        if entry.role == "tablist" {
            continue;
        }
        let id = NodeId(u64::MAX - 4095 - offset as u64);
        let mut node = Node::new(map_role(entry.role));
        node.set_label(entry.name.clone());
        node.add_action(Action::Focus);
        children.push(id);
        update.nodes.push((id, node));
    }
    tablist.set_children(children);
    update.nodes.push((tablist_id, tablist));
    if let Some((_, root_node)) = update.nodes.iter_mut().find(|(id, _)| *id == root) {
        let mut root_children = root_node.children().to_vec();
        root_children.push(tablist_id);
        root_node.set_children(root_children);
    }
    update
}

/// FNV-1a signature of a shell accessibility snapshot plus the focused DOM node.
///
/// Used to avoid re-publishing an identical tree to the platform adapter on every frame.
pub fn snapshot_signature(snapshot: &[SnapshotNode], focused: DomNodeId) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut mix = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
    };
    for node in snapshot {
        mix(node.id.get().to_be_bytes().as_slice());
        mix(node.role.as_bytes());
        mix(node.name.as_bytes());
        mix(&[
            u8::from(node.disabled),
            u8::from(node.hidden),
            u8::from(node.focusable),
        ]);
        // #2385: widget states change what a screen reader announces, so they must
        // change the gate used by `publish_accessibility_tree` (ADR-002 §1). Tags keep
        // the tri-state booleans and optional strings domain-separated.
        let tri = |value: Option<bool>| match value {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        };
        mix(&[1, tri(node.checked)]);
        mix(&[2, tri(node.pressed)]);
        mix(&[3, tri(node.expanded)]);
        mix(&[4, node.level.unwrap_or(0)]);
        if let Some(value) = &node.value {
            mix(&[5]);
            mix(&(value.len() as u64).to_be_bytes());
            mix(value.as_bytes());
        } else {
            mix(&[6]);
        }
        mix(&[match node.live {
            Some(LivePoliteness::Off) => 7,
            Some(LivePoliteness::Polite) => 8,
            Some(LivePoliteness::Assertive) => 9,
            None => 10,
        }]);
        mix(&[11]);
        mix(&(node.description.len() as u64).to_be_bytes());
        mix(node.description.as_bytes());
    }
    mix(focused.get().to_be_bytes().as_slice());
    hash
}

/// Pure state deciding whether a tree must be re-published (TDD / ADR-002).
#[derive(Debug, Default)]
pub struct AccessibilityPublisher {
    last_signature: Option<u64>,
    publications: usize,
}

impl AccessibilityPublisher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of trees published so far (diagnostics and tests).
    pub fn publications(&self) -> usize {
        self.publications
    }

    /// Returns `true` only when `signature` differs from the last published one.
    pub fn should_publish(&mut self, signature: u64) -> bool {
        if self.last_signature == Some(signature) {
            return false;
        }
        self.last_signature = Some(signature);
        self.publications += 1;
        true
    }

    /// Forces the next update to be a full tree (AT re-activation / new document).
    pub fn invalidate(&mut self) {
        self.last_signature = None;
    }
}

/// Validates the structural coherence of a published tree update, the way an AT consumer
/// would before walking it. Returns the first violation found (F7-A11Y verifiable AT tree).
pub fn validate_tree_update(update: &TreeUpdate) -> Result<(), String> {
    let mut ids = std::collections::HashSet::new();
    for (id, node) in &update.nodes {
        if !ids.insert(*id) {
            return Err(format!("duplicate node id {:?}", id.0));
        }
        for child in node.children() {
            if !ids.contains(child) && !update.nodes.iter().any(|(other, _)| other == child) {
                return Err(format!("dangling child {:?}", child.0));
            }
        }
    }
    if let Some(tree) = &update.tree
        && !ids.contains(&tree.root)
    {
        return Err("tree root is not present in the update".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_mapping_covers_common_semantic_roles() {
        assert_eq!(map_role("button"), Role::Button);
        assert_eq!(map_role("LINK"), Role::Link);
        assert_eq!(map_role("heading"), Role::Heading);
        assert_eq!(map_role("checkbox"), Role::CheckBox);
        assert_eq!(map_role("unmapped"), Role::GenericContainer);
    }

    #[test]
    fn empty_snapshot_produces_an_empty_update() {
        let update = build_tree_update(&[], DomNodeId::from_index(0));
        assert!(update.nodes.is_empty());
        assert!(update.tree.is_none());
    }
}

#[cfg(test)]
#[path = "a11y_backend/publisher_tests.rs"]
mod publisher_tests;
