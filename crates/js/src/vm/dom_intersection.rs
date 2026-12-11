//! `IntersectionObserver` for the native VM (W3C Intersection Observer
//! §2, §3.2). Geometry comes from the layout provider backing
//! `getBoundingClientRect`; entries are computed at the microtask
//! checkpoint with first-delivery plus threshold-crossing semantics.

use megi_core::NodeId;

use super::value::{FuncId, ObjId};

/// One rootMargin side as written (`10px` or `5%`).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct IoMargin {
    pub px: f64,
    pub pct: f64,
}

/// Per-observer configuration captured at construction.
#[cfg_attr(not(feature = "native-vm"), allow(dead_code))]
#[derive(Clone, Debug)]
pub(super) struct IoConfig {
    pub thresholds: Vec<f64>,
    pub root: Option<NodeId>,
    pub margins: [IoMargin; 4],
}

/// One observed target with its delivery state.
#[cfg_attr(not(feature = "native-vm"), allow(dead_code))]
#[derive(Clone, Debug)]
pub(super) struct IoRegistration {
    pub observer: ObjId,
    pub callback: FuncId,
    pub target: NodeId,
    pub thresholds: Vec<f64>,
    pub root: Option<NodeId>,
    pub margins: [IoMargin; 4],
    pub(super) delivered: bool,
    pub(super) last_satisfied: usize,
    pub(super) last_intersecting: bool,
}

pub(super) fn parse_io_margin_side(token: &str) -> Option<IoMargin> {
    if let Some(v) = token.strip_suffix('%') {
        v.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|px| IoMargin { px: 0.0, pct: px })
    } else if let Some(v) = token.strip_suffix("px") {
        v.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|px| IoMargin { px, pct: 0.0 })
    } else {
        None
    }
}

pub(super) fn parse_io_root_margin(text: &str) -> Option<[IoMargin; 4]> {
    let sides: Vec<IoMargin> = text
        .split_whitespace()
        .map(parse_io_margin_side)
        .collect::<Option<Vec<_>>>()?;
    Some(match sides.as_slice() {
        [] => [IoMargin::default(); 4],
        [all] => [*all; 4],
        [vertical, horizontal] => [*vertical, *horizontal, *vertical, *horizontal],
        [top, horizontal, bottom] => [*top, *horizontal, *bottom, *horizontal],
        [top, right, bottom, left] => [*top, *right, *bottom, *left],
        _ => return None,
    })
}

pub(super) fn format_io_margins(margins: &[IoMargin; 4]) -> String {
    margins
        .iter()
        .map(|m| {
            if m.pct != 0.0 {
                format!("{}%", m.pct)
            } else {
                format!("{}px", m.px)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
