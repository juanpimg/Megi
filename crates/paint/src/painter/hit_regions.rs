use super::*;

/// Emits a `PushClip` display item and mirrors it into the hit-region clip stack.
pub(super) fn push_clip_item(list: &mut DisplayList, resources: &PaintResources<'_>, rect: Rect) {
    list.push(DisplayItem::PushClip { rect });
    resources.push_clip(rect);
}
/// Emits a `PopClip` display item and mirrors it into the hit-region clip stack.
pub(super) fn pop_clip_item(list: &mut DisplayList, resources: &PaintResources<'_>) {
    list.push(DisplayItem::PopClip);
    resources.pop_clip();
}
/// Emits a clip-node reference for `rect` when the side table has room, and
/// mirrors the clip into the hit-region stack. Returns `true` when the node
/// form was emitted, so the matching pop can mirror it.
pub(super) fn push_clip_node_item(
    list: &mut DisplayList,
    resources: &PaintResources<'_>,
    rect: Rect,
) -> bool {
    let is_node = match list.try_intern_clip(ClipNode::rect(rect)) {
        Some(id) => {
            list.push(DisplayItem::PushClipNode { id });
            true
        }
        None => {
            list.push(DisplayItem::PushClip { rect });
            false
        }
    };
    resources.push_clip(rect);
    is_node
}
/// Pops the clip pushed by [`push_clip_node_item`], in the same form.
pub(super) fn pop_clip_node_item(
    list: &mut DisplayList,
    resources: &PaintResources<'_>,
    is_node: bool,
) {
    list.push(if is_node {
        DisplayItem::PopClipNode
    } else {
        DisplayItem::PopClip
    });
    resources.pop_clip();
}
/// Emits a `PushRoundedGroup` display item and mirrors its bounding rect into
/// the hit-region clip stack.
pub(super) fn push_rounded_group(
    list: &mut DisplayList,
    resources: &PaintResources<'_>,
    rect: Rect,
    radii: megi_css::BorderRadii,
) {
    list.push(DisplayItem::PushRoundedGroup { rect, radii });
    resources.push_clip(rect);
}
/// Emits a `PopRoundedGroup` display item and pops its mirrored clip.
pub(super) fn pop_rounded_group(list: &mut DisplayList, resources: &PaintResources<'_>) {
    list.push(DisplayItem::PopRoundedGroup);
    resources.pop_clip();
}
/// Emits a `PushTextMaskGroup` display item and mirrors its bounding rect into
/// the hit-region clip stack.
pub(super) fn push_text_mask_group(
    list: &mut DisplayList,
    resources: &PaintResources<'_>,
    rect: Rect,
    runs: std::sync::Arc<Vec<TextMaskRun>>,
) {
    list.push(DisplayItem::PushTextMaskGroup { rect, runs });
    resources.push_clip(rect);
}
/// Emits a `PopTextMaskGroup` display item and pops its mirrored clip.
pub(super) fn pop_text_mask_group(list: &mut DisplayList, resources: &PaintResources<'_>) {
    list.push(DisplayItem::PopTextMaskGroup);
    resources.pop_clip();
}
/// Emits a `PushMaskGroup` display item (CSS Masking 1 §6.1) and mirrors its
/// bounding rect into the hit-region clip stack.
pub(super) fn push_mask_group(
    list: &mut DisplayList,
    resources: &PaintResources<'_>,
    rect: Rect,
    mask: std::sync::Arc<megi_image::RgbaImage>,
) {
    list.push(DisplayItem::PushMaskGroup { rect, mask });
    resources.push_clip(rect);
}
/// Emits a `PopMaskGroup` display item and pops its mirrored clip.
pub(super) fn pop_mask_group(list: &mut DisplayList, resources: &PaintResources<'_>) {
    list.push(DisplayItem::PopMaskGroup);
    resources.pop_clip();
}
