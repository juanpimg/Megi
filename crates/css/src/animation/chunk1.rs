use super::*;

pub const MAX_TIME_MS: f32 = 10_000_000.0;

pub const MAX_ITERATIONS: f32 = 1_000_000.0;

#[derive(Clone, Debug, PartialEq)]
pub enum TimingFunction {
    Linear,

    Ease,

    EaseIn,

    EaseOut,

    EaseInOut,

    CubicBezier(f32, f32, f32, f32),

    Steps(u32, StepPosition),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepPosition {
    Start,

    End,

    JumpNone,

    JumpBoth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimationDirection {
    Normal,

    Reverse,

    Alternate,

    AlternateReverse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillMode {
    None,

    Forwards,

    Backwards,

    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayState {
    Running,

    Paused,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IterationCount {
    Number(f32),

    Infinite,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnimationSpec {
    pub name: String,

    pub duration_ms: f32,

    pub timing: TimingFunction,

    pub delay_ms: f32,

    pub iteration_count: IterationCount,

    pub direction: AnimationDirection,

    pub fill_mode: FillMode,

    pub play_state: PlayState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransitionProperty {
    All,

    None,

    Property(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct TransitionSpec {
    pub property: TransitionProperty,

    pub duration_ms: f32,

    pub timing: TimingFunction,

    pub delay_ms: f32,
}

pub fn parse_time_ms(value: &str) -> Option<f32> {
    let value = value.trim().to_ascii_lowercase();
    let time = if let Some(number) = value.strip_suffix("ms") {
        number.trim().parse::<f32>().ok()?
    } else if let Some(number) = value.strip_suffix('s') {
        number.trim().parse::<f32>().ok()? * 1000.0
    } else if value == "0" || value == "0.0" {
        0.0
    } else {
        return None;
    };
    time.is_finite().then_some(time)
}

pub fn parse_timing_function(value: &str) -> Option<TimingFunction> {
    let value = value.trim();
    match value.to_ascii_lowercase().as_str() {
        "linear" => return Some(TimingFunction::Linear),
        "ease" => return Some(TimingFunction::Ease),
        "ease-in" => return Some(TimingFunction::EaseIn),
        "ease-out" => return Some(TimingFunction::EaseOut),
        "ease-in-out" => return Some(TimingFunction::EaseInOut),
        "step-start" => return Some(TimingFunction::Steps(1, StepPosition::Start)),
        "step-end" => return Some(TimingFunction::Steps(1, StepPosition::End)),
        _ => {}
    }
    if let Some(args) = function_args(value, "cubic-bezier") {
        let parts: Vec<&str> = args
            .split([',', ' ', '\t'])
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect();
        let mut numbers = [0.0f32; 4];
        for (part, slot) in parts.iter().zip(numbers.iter_mut()) {
            *slot = (*part).parse::<f32>().ok().filter(|n| n.is_finite())?;
        }
        if parts.len() == 4
            && (0.0..=1.0).contains(&numbers[0])
            && (0.0..=1.0).contains(&numbers[2])
        {
            return Some(TimingFunction::CubicBezier(
                numbers[0], numbers[1], numbers[2], numbers[3],
            ));
        }
        return None;
    }
    if let Some(args) = function_args(value, "steps") {
        let mut parts = args
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty());
        let count: u32 = parts.next()?.parse().ok()?;
        if !(1..=10_000).contains(&count) {
            return None;
        }
        let position = match parts.next().map(str::to_ascii_lowercase).as_deref() {
            None | Some("end") | Some("jump-end") => StepPosition::End,
            Some("start") | Some("jump-start") => StepPosition::Start,
            Some("jump-none") => StepPosition::JumpNone,
            Some("jump-both") => StepPosition::JumpBoth,
            Some(_) => return None,
        };
        if parts.next().is_some() {
            return None;
        }
        return Some(TimingFunction::Steps(count, position));
    }
    None
}

pub fn parse_iteration_count(value: &str) -> Option<IterationCount> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("infinite") {
        return Some(IterationCount::Infinite);
    }
    let count = value.parse::<f32>().ok()?;
    (count.is_finite() && count >= 0.0).then(|| IterationCount::Number(count.min(MAX_ITERATIONS)))
}

pub fn parse_direction(value: &str) -> Option<AnimationDirection> {
    Some(match value.trim().to_ascii_lowercase().as_str() {
        "normal" => AnimationDirection::Normal,
        "reverse" => AnimationDirection::Reverse,
        "alternate" => AnimationDirection::Alternate,
        "alternate-reverse" => AnimationDirection::AlternateReverse,
        _ => return None,
    })
}

pub fn parse_fill_mode(value: &str) -> Option<FillMode> {
    Some(match value.trim().to_ascii_lowercase().as_str() {
        "none" => FillMode::None,
        "forwards" => FillMode::Forwards,
        "backwards" => FillMode::Backwards,
        "both" => FillMode::Both,
        _ => return None,
    })
}

pub fn parse_play_state(value: &str) -> Option<PlayState> {
    Some(match value.trim().to_ascii_lowercase().as_str() {
        "running" => PlayState::Running,
        "paused" => PlayState::Paused,
        _ => return None,
    })
}

pub fn parse_transition_property(value: &str) -> Option<TransitionProperty> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("all") {
        return Some(TransitionProperty::All);
    }
    if value.eq_ignore_ascii_case("none") {
        return Some(TransitionProperty::None);
    }
    (!value.is_empty()).then(|| TransitionProperty::Property(value.to_ascii_lowercase()))
}

pub(crate) fn function_args<'a>(value: &'a str, name: &str) -> Option<&'a str> {
    let value = value.trim();

    if value.len() <= name.len() + 1
        || !value.is_char_boundary(name.len())
        || !value.is_char_boundary(name.len() + 1)
    {
        return None;
    }
    if !value[..name.len()].eq_ignore_ascii_case(name) || !value.ends_with(')') {
        return None;
    }
    if value.as_bytes().get(name.len()) != Some(&b'(') {
        return None;
    }
    Some(&value[name.len() + 1..value.len() - 1])
}

pub(crate) fn split_top_level_components(value: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start: Option<usize> = None;
    for (index, ch) in value.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ch if ch.is_whitespace() && depth == 0 => {
                if let Some(begin) = start.take() {
                    parts.push(&value[begin..index]);
                }
            }
            _ => {
                if start.is_none() {
                    start = Some(index);
                }
            }
        }
    }
    if let Some(begin) = start {
        parts.push(&value[begin..]);
    }
    parts
}

pub(crate) fn split_top_level_commas(value: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (index, ch) in value.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(&value[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(&value[start..]);
    parts
}

pub(crate) fn declaration_value<'a>(entries: &Declarations<'a>, name: &str) -> Option<&'a str> {
    entries
        .get(name)
        .map(|declaration| declaration.raw_value.trim())
        .filter(|value| !value.is_empty() && !value.eq_ignore_ascii_case("initial"))
}

/// Value of the `name` list at `index`, cycling the list as CSS requires.
pub(crate) fn list_item<'a>(
    entries: &Declarations<'a>,
    name: &str,
    index: usize,
) -> Option<&'a str> {
    let raw = declaration_value(entries, name)?;
    let items = split_top_level_commas(raw);
    if items.is_empty() {
        return None;
    }
    Some(items[index % items.len()].trim())
}

pub(crate) fn parse_animations(entries: &Declarations<'_>) -> Vec<AnimationSpec> {
    let Some(raw_names) = declaration_value(entries, "animation-name") else {
        return Vec::new();
    };
    let mut animations = Vec::new();
    for (index, raw_name) in split_top_level_commas(raw_names).iter().enumerate() {
        let name = raw_name.trim();
        if name.is_empty()
            || name.eq_ignore_ascii_case("none")
            || name.eq_ignore_ascii_case("initial")
        {
            continue;
        }
        let duration_ms = list_item(entries, "animation-duration", index)
            .and_then(parse_time_ms)
            .map_or(0.0, |ms| ms.clamp(0.0, MAX_TIME_MS));
        let delay_ms = list_item(entries, "animation-delay", index)
            .and_then(parse_time_ms)
            .map_or(0.0, |ms| ms.clamp(-MAX_TIME_MS, MAX_TIME_MS));
        let timing = list_item(entries, "animation-timing-function", index)
            .and_then(parse_timing_function)
            .unwrap_or(TimingFunction::Ease);
        let iteration_count = list_item(entries, "animation-iteration-count", index)
            .and_then(parse_iteration_count)
            .unwrap_or(IterationCount::Number(1.0));
        let direction = list_item(entries, "animation-direction", index)
            .and_then(parse_direction)
            .unwrap_or(AnimationDirection::Normal);
        let fill_mode = list_item(entries, "animation-fill-mode", index)
            .and_then(parse_fill_mode)
            .unwrap_or(FillMode::None);
        let play_state = list_item(entries, "animation-play-state", index)
            .and_then(parse_play_state)
            .unwrap_or(PlayState::Running);
        animations.push(AnimationSpec {
            name: name.to_string(),
            duration_ms,
            timing,
            delay_ms,
            iteration_count,
            direction,
            fill_mode,
            play_state,
        });
    }
    animations
}
