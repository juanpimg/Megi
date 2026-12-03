//! Submodule of [`super`]: visit extracted from the document model.

use super::*;

impl<'a> Builder<'a> {
    pub(crate) fn visit_children(
        &mut self,
        element: &'a XmlElement,
        ancestors: &mut Vec<&'a XmlElement>,
        transform: Transform,
        style: &Style,
        opacity: f32,
        depth: usize,
    ) -> Result<(), SvgError> {
        for child in &element.children {
            if let XmlNode::Element(child) = child {
                self.visit(child, ancestors, transform, style, opacity, depth + 1)?;
            }
        }
        Ok(())
    }

    fn visit(
        &mut self,
        element: &'a XmlElement,
        ancestors: &mut Vec<&'a XmlElement>,
        transform: Transform,
        parent_style: &Style,
        group_opacity: f32,
        depth: usize,
    ) -> Result<(), SvgError> {
        if depth > self.limits.max_depth {
            return Err(SvgError::Limit("SVG element nesting too deep".to_owned()));
        }
        if self.shapes.len() >= self.limits.max_shapes {
            return Err(SvgError::Limit("too many SVG shapes".to_owned()));
        }
        let name = element.local_name_lower();
        let mut style = parent_style.clone();
        // `clip-path`/`mask`/`filter` are not inherited: descendants only see them through
        // the active-effect stack, so clear any value copied from the parent style.
        style.clear_non_inherited_effects();
        let mut selector_budget = SelectorBudget {
            used: self.selector_checks_used,
            max: self.limits.max_selector_checks,
        };
        style.apply(
            element,
            self.rules,
            ancestors,
            self.gradient_ids,
            self.pattern_ids,
            &mut selector_budget,
        )?;
        // All declarations are applied now, including `color` from CSS/inline styles.
        style.resolve_current_color();
        self.selector_checks_used = selector_budget.used;
        let local_transform = element
            .attribute("transform")
            .and_then(Transform::parse)
            .filter(|transform| transform.is_finite())
            .unwrap_or(Transform::IDENTITY);
        let transform = transform.then(local_transform);
        let opacity = group_opacity * parse_opacity_attribute(element, "opacity").unwrap_or(1.0);
        ancestors.push(element);
        // `display: none` removes the whole subtree (#37).
        if !style.display {
            ancestors.pop();
            return Ok(());
        }
        let visible = style.visibility;
        let result = if visible {
            match name.as_str() {
                "svg" => {
                    let viewport = nested_viewport_transform(element);
                    let transform = transform.then(viewport);
                    let (clips, masks, filter) = self.own_effects(&style, transform, None, true);
                    let start = self.shapes.len();
                    let active = !clips.is_empty() || !masks.is_empty() || filter.is_some();
                    self.group_bbox_stack
                        .push(GroupBboxFrame { bbox: None, active });
                    let previous = self.push_effects(&clips, &masks, filter.as_ref());
                    let result =
                        self.visit_children(element, ancestors, transform, &style, opacity, depth);
                    self.pop_effects(previous);
                    let frame = self.group_bbox_stack.pop().expect("group bbox frame");
                    if active {
                        self.apply_group_bbox(start, &clips, &masks, filter.as_ref(), frame.bbox);
                    }
                    result
                }
                "g" | "a" | "switch" => {
                    let (clips, masks, filter) = self.own_effects(&style, transform, None, true);
                    let start = self.shapes.len();
                    let active = !clips.is_empty() || !masks.is_empty() || filter.is_some();
                    self.group_bbox_stack
                        .push(GroupBboxFrame { bbox: None, active });
                    let previous = self.push_effects(&clips, &masks, filter.as_ref());
                    // SVG 1.1 §5.10: `<switch>` paints only the first direct child whose
                    // conditional attributes match (or nothing when none does), so the
                    // alternative content mechanism works as a fallback.
                    let result = if name == "switch" {
                        match select_switch_child(element) {
                            Some(child) => {
                                self.visit(child, ancestors, transform, &style, opacity, depth + 1)
                            }
                            None => Ok(()),
                        }
                    } else {
                        self.visit_children(element, ancestors, transform, &style, opacity, depth)
                    };
                    self.pop_effects(previous);
                    let frame = self.group_bbox_stack.pop().expect("group bbox frame");
                    if active {
                        self.apply_group_bbox(start, &clips, &masks, filter.as_ref(), frame.bbox);
                    }
                    result
                }
                "defs" | "title" | "desc" | "metadata" | "style" | "linearGradient"
                | "radialGradient" | "pattern" | "clipPath" | "mask" | "filter" | "symbol"
                | "marker" | "tspan" | "image" | "foreignObject" | "script" | "stop" => Ok(()),
                "text" => self.push_text(element, transform, &style, opacity),
                "use" => {
                    let reference = element
                        .attribute("href")
                        .or_else(|| element.attribute("xlink:href"))
                        .unwrap_or_default();
                    let Some(id) = reference.strip_prefix('#') else {
                        ancestors.pop();
                        return Ok(());
                    };
                    let Some(target) = self.defs.get(id).copied() else {
                        ancestors.pop();
                        return Ok(());
                    };
                    if self.use_stack.iter().any(|seen| seen == id) {
                        ancestors.pop();
                        return Ok(());
                    }
                    if self.use_stack.len() >= self.limits.max_use_depth {
                        ancestors.pop();
                        return Err(SvgError::Limit(
                            "nested <use> expansion too deep".to_owned(),
                        ));
                    }
                    if self.use_expansions >= self.limits.max_use_expansions {
                        ancestors.pop();
                        return Err(SvgError::Limit("too many <use> expansions".to_owned()));
                    }
                    self.use_expansions += 1;
                    let x = parse_length(element.attribute("x"), 0.0).unwrap_or(0.0);
                    let y = parse_length(element.attribute("y"), 0.0).unwrap_or(0.0);
                    let use_transform = transform.then(Transform::translate(x, y));
                    let (clips, masks, filter) =
                        self.own_effects(&style, use_transform, None, true);
                    let start = self.shapes.len();
                    let active = !clips.is_empty() || !masks.is_empty() || filter.is_some();
                    self.group_bbox_stack
                        .push(GroupBboxFrame { bbox: None, active });
                    let previous = self.push_effects(&clips, &masks, filter.as_ref());
                    self.use_stack.push(id.to_owned());
                    let result = if target.local_name_lower() == "symbol" {
                        // A <symbol> is never painted directly; <use> instantiates its children
                        // through the symbol's viewBox/preserveAspectRatio viewport mapping (#38).
                        // The `<use>` viewport: its own size, else the one it sits in.
                        let use_viewport = {
                            let width =
                                parse_length(element.attribute("width"), 0.0).unwrap_or(0.0);
                            let height =
                                parse_length(element.attribute("height"), 0.0).unwrap_or(0.0);
                            if width > 0.0 && height > 0.0 {
                                Some((width, height))
                            } else {
                                Some(self.viewport)
                            }
                        };
                        let symbol_transform =
                            use_transform.then(nested_viewport_transform_in(target, use_viewport));
                        self.visit_children(
                            target,
                            ancestors,
                            symbol_transform,
                            &style,
                            opacity,
                            depth + 1,
                        )
                    } else {
                        self.visit(target, ancestors, use_transform, &style, opacity, depth + 1)
                    };
                    self.use_stack.pop();
                    self.pop_effects(previous);
                    let frame = self.group_bbox_stack.pop().expect("group bbox frame");
                    if active {
                        self.apply_group_bbox(start, &clips, &masks, filter.as_ref(), frame.bbox);
                    }
                    result
                }
                _ => self.push_shape(element, &name, transform, &style, opacity),
            }
        } else {
            // Hidden subtrees are not painted, but descendants may opt back in with
            // `visibility: visible`, so keep walking the tree (#37).
            self.visit_children(element, ancestors, transform, &style, opacity, depth)
        };
        ancestors.pop();
        result
    }
}

/// Document language used to resolve `<switch systemLanguage>` conditions.
///
/// The engine has no locale/i18n layer and its output must be deterministic, so the
/// document language is fixed to English instead of reading the host locale (which would
/// make one document render differently per machine).
const SWITCH_LANGUAGE: &str = "en";

/// Returns the direct child a `<switch>` must process (SVG 1.1 §5.10).
///
/// The first direct child whose `requiredFeatures`, `requiredExtensions` and
/// `systemLanguage` attributes are satisfied is selected; when none is satisfied the
/// switch renders nothing, exactly as the spec requires. Child elements whose
/// `display`/`visibility` hide them still take part in the selection (the spec matches
/// conditions, not paintability), so those are handled by the normal visit path.
pub(crate) fn select_switch_child(element: &XmlElement) -> Option<&XmlElement> {
    element.children.iter().find_map(|node| {
        let XmlNode::Element(child) = node else {
            return None;
        };
        switch_child_matches(child).then_some(child)
    })
}

/// Evaluates the conditional attributes of a `<switch>` candidate.
///
/// `requiredFeatures`/`requiredExtensions` are always unsupported: the engine implements
/// a fixed, audited feature set and has no FEATURE/EXTENSION registry, so any non-empty
/// value means "does not match" (the attribute being empty or whitespace is treated as
/// absent, matching the SVG DOM's behavior for empty condition lists).
fn switch_child_matches(child: &XmlElement) -> bool {
    let unsupported = |name: &str| {
        child
            .attribute(name)
            .is_some_and(|value| !value.trim().is_empty())
    };
    if unsupported("requiredFeatures") || unsupported("requiredExtensions") {
        return false;
    }
    match child.attribute("systemLanguage") {
        Some(value) if !value.trim().is_empty() => system_language_matches(value),
        _ => true,
    }
}

/// Matches an SVG `systemLanguage` list against [`SWITCH_LANGUAGE`].
///
/// Language tags are matched case-insensitively by prefix on `-` boundaries (`en` matches
/// `en-US`; `enx` does not). `systemLanguage` uses RFC 4646 prefix matching, and because
/// the document language is fixed there is no locale negotiation to perform.
fn system_language_matches(raw: &str) -> bool {
    raw.split(',')
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .any(|tag| {
            let tag = tag.to_ascii_lowercase();
            tag == SWITCH_LANGUAGE
                || tag
                    .strip_prefix(SWITCH_LANGUAGE)
                    .is_some_and(|rest| rest.starts_with('-'))
        })
}
