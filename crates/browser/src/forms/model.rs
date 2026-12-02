use super::*;

pub const FORM_ID_ATTR: &str = "data-megi-form-id";

pub const FOCUS_ATTR: &str = "data-megi-focused";

pub const ACTIVE_ATTR: &str = "data-megi-active";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormControlKind {
    TextInput,

    Checkbox,

    Radio,

    Submit,

    Reset,

    Button,

    Textarea,

    Select,
}

impl FormControlKind {
    pub const fn is_text_editable(self) -> bool {
        matches!(self, Self::TextInput | Self::Textarea)
    }

    pub const fn is_button(self) -> bool {
        matches!(self, Self::Submit | Self::Reset | Self::Button)
    }

    pub const fn is_checkable(self) -> bool {
        matches!(self, Self::Checkbox | Self::Radio)
    }

    /// Maps an HTML tag + `type` attribute to a control kind.
    pub fn from_element(tag: &str, type_attr: Option<&str>) -> Option<Self> {
        match tag {
            "textarea" => Some(Self::Textarea),
            "select" => Some(Self::Select),
            "button" => Some(Self::Button),
            "input" => match type_attr
                .map(str::trim)
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                Some("checkbox") => Some(Self::Checkbox),
                Some("radio") => Some(Self::Radio),
                Some("submit") => Some(Self::Submit),
                Some("reset") => Some(Self::Reset),
                Some("button") => Some(Self::Button),

                _ => Some(Self::TextInput),
            },
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectOption {
    pub label: String,

    pub value: String,

    pub selected: bool,

    pub group: Option<String>,
}

impl SelectOption {
    pub fn new(label: impl Into<String>, value: impl Into<String>, selected: bool) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            selected,
            group: None,
        }
    }

    pub fn with_group(mut self, group: Option<String>) -> Self {
        self.group = group;
        self
    }
}

/// One rendered form control (page CSS coordinates, stable id).
#[derive(Clone, Debug, PartialEq)]
pub struct FormControl {
    pub form_id: u32,

    pub name: String,
    /// DOM node in the current snapshot (changes after a re-render).
    pub node_id: NodeId,

    pub kind: FormControlKind,
    /// Border box in page CSS pixels.
    pub rect: CssRect,

    pub value: String,

    pub checked: bool,

    pub disabled: bool,

    pub options: Vec<SelectOption>,

    pub multiple: bool,
}
