//! Spatial/clip node side-table contract: interning, nesting, scroll offsets,
//! merging of worker lists and the DPR geometry transform.

use megi_display::{
    ClipNode, DisplayItem, DisplayList, MAX_NODE_TABLE_ENTRIES, RasterScale, Rect, SpatialId,
    SpatialKind, SpatialNode,
};

fn solid() -> DisplayItem {
    DisplayItem::SolidColor {
        rect: Rect::new(0.0, 0.0, 4.0, 4.0),
        color: megi_display::Color::RED,
    }
}

#[test]
fn interning_the_same_transform_reuses_the_id() {
    let mut list = DisplayList::new();
    let matrix = [1.0, 0.0, 0.0, 1.0, 12.0, 8.0];
    let first = list.try_intern_spatial(SpatialNode::transform(matrix));
    let second = list.try_intern_spatial(SpatialNode::transform(matrix));
    assert_eq!(first, second);
    assert_eq!(list.spatial_nodes.len(), 1);

    let other = list.try_intern_spatial(SpatialNode::transform([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]));
    assert_ne!(first, other);
    assert_eq!(list.spatial_nodes.len(), 2);
}

#[test]
fn interning_the_same_clip_reuses_the_id() {
    let mut list = DisplayList::new();
    let rect = Rect::new(2.0, 3.0, 10.0, 20.0);
    let first = list.try_intern_clip(ClipNode::rect(rect));
    let second = list.try_intern_clip(ClipNode::rect(rect));
    assert_eq!(first, second);
    assert_eq!(list.clip_nodes.len(), 1);
    assert_eq!(
        list.clip_node(first.expect("interned")).map(|n| n.rect),
        Some(rect)
    );
}

#[test]
fn nested_clip_chain_resolves_in_order() {
    let mut list = DisplayList::new();
    let outer = list
        .try_intern_clip(ClipNode::rect(Rect::new(0.0, 0.0, 100.0, 100.0)))
        .expect("outer");
    let inner = list
        .try_intern_clip(ClipNode::rect(Rect::new(10.0, 10.0, 20.0, 20.0)))
        .expect("inner");
    assert_ne!(outer, inner);
    // A chain is a sequence of pushes: each id resolves to its own rect and a
    // later re-intern of the outer clip still yields the original id.
    assert_eq!(
        list.clip_node(outer).map(|n| n.rect),
        Some(Rect::new(0.0, 0.0, 100.0, 100.0))
    );
    assert_eq!(
        list.clip_node(inner).map(|n| n.rect),
        Some(Rect::new(10.0, 10.0, 20.0, 20.0))
    );
    assert_eq!(
        list.try_intern_clip(ClipNode::rect(Rect::new(0.0, 0.0, 100.0, 100.0))),
        Some(outer)
    );
}

#[test]
fn scroll_offset_is_applied_as_a_translation() {
    let node = SpatialNode::scroll(30.0, -12.0);
    assert_eq!(node.kind, SpatialKind::Scroll);
    assert_eq!(node.matrix(), [1.0, 0.0, 0.0, 1.0, 30.0, -12.0]);

    // Scroll composes after a transform: translate first, then the scroll.
    let node = SpatialNode {
        transform: [2.0, 0.0, 0.0, 2.0, 5.0, 5.0],
        scroll_offset: (10.0, 20.0),
        kind: SpatialKind::Scroll,
    };
    assert_eq!(node.matrix(), [2.0, 0.0, 0.0, 2.0, 25.0, 45.0]);
}

#[test]
fn node_cap_falls_back_but_keeps_existing_ids() {
    let mut list = DisplayList::new();
    let first = list
        .try_intern_spatial(SpatialNode::transform([1.0, 0.0, 0.0, 1.0, 0.0, 1.0]))
        .expect("first node");
    for i in 0..MAX_NODE_TABLE_ENTRIES {
        let node = SpatialNode::transform([1.0, 0.0, 0.0, 1.0, i as f32 + 2.0, 0.0]);
        list.try_intern_spatial(node);
    }
    assert_eq!(list.spatial_nodes.len(), MAX_NODE_TABLE_ENTRIES);
    // A new node is refused (producers fall back to `PushTransform`)...
    assert_eq!(
        list.try_intern_spatial(SpatialNode::transform([1.0, 0.0, 0.0, 1.0, -1.0, -1.0])),
        None
    );
    // ...but an already-interned node still resolves to its id.
    assert_eq!(
        list.try_intern_spatial(SpatialNode::transform([1.0, 0.0, 0.0, 1.0, 0.0, 1.0])),
        Some(first)
    );
}

#[test]
fn merge_remaps_worker_local_ids_and_deduplicates() {
    let shared = SpatialNode::transform([1.0, 0.0, 0.0, 1.0, 7.0, 0.0]);
    let mut main = DisplayList::new();
    let shared_main = main.try_intern_spatial(shared).expect("shared");
    main.push(DisplayItem::PushSpatial { id: shared_main });
    main.push(solid());
    main.push(DisplayItem::PopSpatial);

    // A worker list starts its own table at id 0.
    let mut worker = DisplayList::new();
    let local_shared = worker.try_intern_spatial(shared).expect("shared");
    assert_eq!(local_shared, SpatialId::from_index(0));
    let local_new = worker
        .try_intern_spatial(SpatialNode::scroll(5.0, 5.0))
        .expect("new");
    worker.push(DisplayItem::PushSpatial { id: local_new });
    let local_clip = worker
        .try_intern_clip(ClipNode::rect(Rect::new(1.0, 1.0, 2.0, 2.0)))
        .expect("clip");
    worker.push(DisplayItem::PushClipNode { id: local_clip });
    worker.push(solid());
    worker.push(DisplayItem::PopClipNode);
    worker.push(DisplayItem::PopSpatial);
    worker.push(DisplayItem::PushSpatial { id: local_shared });
    worker.push(DisplayItem::PopSpatial);

    main.merge(worker);
    assert_eq!(main.spatial_nodes.len(), 2, "shared node deduplicated");
    let DisplayItem::PushSpatial { id } = main.items[3] else {
        panic!("worker push at index 3, got {:?}", main.items[3]);
    };
    assert_eq!(main.spatial_node(id), Some(&SpatialNode::scroll(5.0, 5.0)));
    let DisplayItem::PushClipNode { id } = main.items[4] else {
        panic!("clip push");
    };
    assert_eq!(
        main.clip_node(id).map(|node| node.rect),
        Some(Rect::new(1.0, 1.0, 2.0, 2.0))
    );
    let DisplayItem::PushSpatial { id } = main.items[8] else {
        panic!("worker shared push");
    };
    assert_eq!(id, shared_main, "duplicate mapped back to the main id");
}

#[test]
fn raster_scale_scales_node_tables() {
    let mut list = DisplayList::new();
    let spatial = list
        .try_intern_spatial(SpatialNode {
            transform: [1.0, 0.0, 0.0, 1.0, 10.0, 20.0],
            scroll_offset: (3.0, 4.0),
            kind: SpatialKind::Scroll,
        })
        .expect("spatial");
    let clip = list
        .try_intern_clip(ClipNode::rect(Rect::new(1.0, 2.0, 10.0, 20.0)))
        .expect("clip");
    list.push(DisplayItem::PushSpatial { id: spatial });
    list.push(DisplayItem::PushClipNode { id: clip });

    let scaled = RasterScale::new(2.0).apply(&list);
    assert_eq!(
        scaled.spatial_node(spatial).map(SpatialNode::matrix),
        Some([1.0, 0.0, 0.0, 1.0, 26.0, 48.0])
    );
    assert_eq!(
        scaled.clip_node(clip).map(|node| node.rect),
        Some(Rect::new(2.0, 4.0, 20.0, 40.0))
    );
    assert!(matches!(
        scaled.items.as_slice(),
        [
            DisplayItem::PushSpatial { .. },
            DisplayItem::PushClipNode { .. }
        ]
    ));
}
