//! Publisher-gate and AT-consumer tests (ADR-002 / #2385).
//!
//! Extracted from `a11y_backend.rs` to keep that module below the 500-line cap (AGENTS.md §4).

use super::*;
use crate::a11y::SnapshotNode;
use megi_webview::core::NodeId;

fn node(id: usize, role: &str, name: &str) -> SnapshotNode {
    SnapshotNode {
        id: NodeId::from_index(id),
        parent: None,
        role: role.to_owned(),
        name: name.to_owned(),
        disabled: false,
        hidden: false,
        focusable: false,
        checked: None,
        pressed: None,
        expanded: None,
        level: None,
        value: None,
        live: None,
        description: String::new(),
    }
}

#[test]
fn signature_changes_with_name_disabled_and_focus() {
    let a = snapshot_signature(&[node(1, "button", "Go")], NodeId::from_index(1));
    let renamed = snapshot_signature(&[node(1, "button", "Stop")], NodeId::from_index(1));
    assert_ne!(a, renamed, "name must affect the signature");

    let mut disabled = node(1, "button", "Go");
    disabled.disabled = true;
    let disabled_sig = snapshot_signature(&[disabled], NodeId::from_index(1));
    assert_ne!(a, disabled_sig, "disabled must affect the signature");

    let refocused = snapshot_signature(&[node(1, "button", "Go")], NodeId::from_index(2));
    assert_ne!(a, refocused, "focused node must affect the signature");
}

#[test]
fn publisher_sig_changes_when_widget_states_change() {
    // #2385: checking a box / changing a value / expanding a node / updating an
    // aria-live region must reach the platform adapter. The publisher gate uses
    // this signature, so every state carried by SnapshotNode must be mixed in.
    let base = node(1, "checkbox", "Accept");
    let base_sig = snapshot_signature(std::slice::from_ref(&base), NodeId::from_index(1));
    let focused = NodeId::from_index(1);

    let mut checked = base.clone();
    checked.checked = Some(true);
    assert_ne!(
        base_sig,
        snapshot_signature(&[checked], focused),
        "checked must affect the signature"
    );

    let mut pressed = base.clone();
    pressed.pressed = Some(true);
    assert_ne!(
        base_sig,
        snapshot_signature(&[pressed], focused),
        "pressed must affect the signature"
    );

    let mut expanded = base.clone();
    expanded.expanded = Some(true);
    assert_ne!(
        base_sig,
        snapshot_signature(&[expanded], focused),
        "expanded must affect the signature"
    );

    let mut level = base.clone();
    level.level = Some(3);
    assert_ne!(
        base_sig,
        snapshot_signature(&[level], focused),
        "level must affect the signature"
    );

    let mut value = base.clone();
    value.value = Some("typed".to_owned());
    assert_ne!(
        base_sig,
        snapshot_signature(&[value], focused),
        "value must affect the signature"
    );

    let mut live = base.clone();
    live.live = Some(crate::a11y::LivePoliteness::Polite);
    assert_ne!(
        base_sig,
        snapshot_signature(&[live], focused),
        "live must affect the signature"
    );

    let mut described = base;
    described.description = "helper text".to_owned();
    assert_ne!(
        base_sig,
        snapshot_signature(&[described.clone()], focused),
        "description must affect the signature"
    );

    // The observable gate: a newly checked control must be republished.
    let mut publisher = AccessibilityPublisher::new();
    assert!(publisher.should_publish(base_sig));
    assert!(publisher.should_publish(snapshot_signature(&[described], focused)));
    assert_eq!(publisher.publications(), 2);
}

#[test]
fn publisher_skips_identical_snapshots() {
    let mut publisher = AccessibilityPublisher::new();
    let snapshot = [node(1, "button", "Go")];
    let signature = snapshot_signature(&snapshot, NodeId::from_index(1));
    assert!(
        publisher.should_publish(signature),
        "first update is published"
    );
    assert!(
        !publisher.should_publish(signature),
        "identical snapshot must not be re-published"
    );
    assert_eq!(publisher.publications(), 1);
}

#[test]
fn publisher_republishes_after_invalidation() {
    let mut publisher = AccessibilityPublisher::new();
    let signature = snapshot_signature(&[node(1, "button", "Go")], NodeId::from_index(1));
    assert!(publisher.should_publish(signature));
    publisher.invalidate();
    assert!(
        publisher.should_publish(signature),
        "invalidate forces a full-tree republish (AT re-activation)"
    );
    assert_eq!(publisher.publications(), 2);
}

#[test]
fn validator_rejects_dangling_children_and_duplicate_ids() {
    let root = DomNodeId::from_index(1);
    let child = DomNodeId::from_index(2);
    let mut node_root = Node::new(Role::Document);
    node_root.set_children([accesskit_id(child)]);
    let node_child = Node::new(Role::Button);
    let mut update = TreeUpdate {
        nodes: vec![
            (accesskit_id(root), node_root),
            (accesskit_id(child), node_child),
        ],
        tree: Some(TreeInfo::new(accesskit_id(root))),
        focus: accesskit_id(root),
        tree_id: accesskit::TreeId::ROOT,
    };
    assert!(validate_tree_update(&update).is_ok());

    update.nodes[0].1.set_children([NodeId(999)]);
    assert!(
        validate_tree_update(&update).is_err(),
        "dangling child must be rejected"
    );

    update.nodes[0].1.set_children([accesskit_id(child)]);
    update.nodes[1].0 = accesskit_id(root);
    assert!(
        validate_tree_update(&update).is_err(),
        "duplicate ids must be rejected"
    );
}

#[test]
fn build_tree_update_focus_falls_back_to_root_for_unfocused_snapshot() {
    let root = DomNodeId::from_index(1);
    let absent_focus = DomNodeId::from_index(99);
    // With no nodes the root itself is absent; use a real snapshot instead.
    let node = crate::a11y::SnapshotNode {
        id: root,
        parent: None,
        role: "document".to_owned(),
        name: String::new(),
        disabled: false,
        hidden: false,
        focusable: false,
        checked: None,
        pressed: None,
        expanded: None,
        level: None,
        value: None,
        live: None,
        description: String::new(),
    };
    let update = build_tree_update(std::slice::from_ref(&node), absent_focus);
    assert_eq!(
        update.focus,
        accesskit_id(root),
        "focus must point into the tree"
    );
    assert!(validate_tree_update(&update).is_ok());
}

#[test]
fn an_accesskit_consumer_walks_the_published_tree_and_reads_widget_states() {
    // A real AT walks the tree through accesskit_consumer, not our own validator. Feed it
    // the exact TreeUpdate we publish and verify role, label, toggled state and actions.
    use accesskit_consumer::{FilterResult, Tree};
    let root = DomNodeId::from_index(1);
    let node =
        |id: usize, role: &str, name: &str, checked: Option<bool>, parent: Option<DomNodeId>| {
            SnapshotNode {
                id: DomNodeId::from_index(id),
                parent,
                role: role.to_owned(),
                name: name.to_owned(),
                disabled: false,
                hidden: false,
                focusable: true,
                checked,
                pressed: None,
                expanded: None,
                level: None,
                value: None,
                live: None,
                description: String::new(),
            }
        };
    let snapshot = [
        node(1, "document", "", None, None),
        node(2, "checkbox", "Remember", Some(true), Some(root)),
        node(3, "button", "Save", None, Some(root)),
    ];
    let update = build_tree_update(&snapshot, root);
    let tree = Tree::new(update, true);
    let tree_root = tree.state().root();
    let children: Vec<_> = tree_root.children().collect();
    assert_eq!(children.len(), 2, "consumer must see both exposed widgets");

    let checkbox = children
        .iter()
        .find(|n| n.role() == accesskit::Role::CheckBox)
        .expect("checkbox exposed to AT");
    assert_eq!(checkbox.label().as_deref(), Some("Remember"));
    assert_eq!(checkbox.toggled(), Some(accesskit::Toggled::True));
    let include = |_n: &accesskit_consumer::NodeRef<'_>| FilterResult::Include;
    assert!(checkbox.supports_action(accesskit::Action::Click, &include));

    let button = children
        .iter()
        .find(|n| n.role() == accesskit::Role::Button)
        .expect("button exposed to AT");
    assert_eq!(button.label().as_deref(), Some("Save"));
    assert!(button.supports_action(accesskit::Action::Click, &include));
}
