use super::*;
use std::collections::HashSet;

/// All 84 states of the WHATWG HTML Living Standard Tokenizer (§13.2.5.1 – §13.2.5.84).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum TokenizerState {
    #[default]
    Data,

    Rcdata,

    Rawtext,

    ScriptData,

    Plaintext,

    TagOpen,

    EndTagOpen,

    TagName,

    RcdataLessThanSign,

    RcdataEndTagOpen,

    RcdataEndTagName,

    RawtextLessThanSign,

    RawtextEndTagOpen,

    RawtextEndTagName,

    ScriptDataLessThanSign,

    ScriptDataEndTagOpen,

    ScriptDataEndTagName,

    ScriptDataEscapeStart,

    ScriptDataEscapeStartDash,

    ScriptDataEscaped,

    ScriptDataEscapedDash,

    ScriptDataEscapedDashDash,

    ScriptDataEscapedLessThanSign,

    ScriptDataEscapedEndTagOpen,

    ScriptDataEscapedEndTagName,

    ScriptDataDoubleEscapeStart,

    ScriptDataDoubleEscaped,

    ScriptDataDoubleEscapedDash,

    ScriptDataDoubleEscapedDashDash,

    ScriptDataDoubleEscapedLessThanSign,

    ScriptDataDoubleEscapeEnd,

    BeforeAttributeName,

    AttributeName,

    AfterAttributeName,

    BeforeAttributeValue,

    AttributeValueDoubleQuoted,

    AttributeValueSingleQuoted,

    AttributeValueUnquoted,

    AfterAttributeValueQuoted,

    SelfClosingStartTag,

    BogusComment,

    MarkupDeclarationOpen,

    CommentStart,

    CommentStartDash,

    Comment,

    CommentLessThanSign,

    CommentLessThanSignBang,

    CommentLessThanSignBangDash,

    CommentLessThanSignBangDashDash,

    CommentEndDash,

    CommentEnd,

    CommentEndBang,

    Doctype,

    BeforeDoctypeName,

    DoctypeName,

    AfterDoctypeName,

    AfterDoctypePublicKeyword,

    BeforeDoctypePublicIdentifier,

    DoctypePublicIdentifierDoubleQuoted,

    DoctypePublicIdentifierSingleQuoted,

    AfterDoctypePublicIdentifier,

    BetweenDoctypePublicAndSystemIdentifiers,

    AfterDoctypeSystemKeyword,

    BeforeDoctypeSystemIdentifier,

    DoctypeSystemIdentifierDoubleQuoted,

    DoctypeSystemIdentifierSingleQuoted,

    AfterDoctypeSystemIdentifier,

    BogusDoctype,

    CdataSection,

    CdataSectionBracket,

    CdataSectionEnd,

    ProcessingInstructionOpen,

    ProcessingInstructionTarget,

    AfterProcessingInstructionTarget,

    ProcessingInstructionData,

    ProcessingInstructionQuestionable,

    CharacterReference,

    NamedCharacterReference,

    AmbiguousAmpersand,

    NumericCharacterReference,

    HexadecimalCharacterReferenceStart,

    HexadecimalCharacterReference,

    DecimalCharacterReference,

    NumericCharacterReferenceEnd,
}

impl TokenizerState {
    /// Parses one of the 6 `initialStates` names used in `html5lib-tests/tokenizer/*.test`.
    pub fn from_test_name(name: &str) -> Option<Self> {
        match name {
            "Data state" => Some(Self::Data),
            "PLAINTEXT state" => Some(Self::Plaintext),
            "RCDATA state" => Some(Self::Rcdata),
            "RAWTEXT state" => Some(Self::Rawtext),
            "Script data state" => Some(Self::ScriptData),
            "CDATA section state" => Some(Self::CdataSection),
            _ => None,
        }
    }

    pub const fn is_attribute_value_state(self) -> bool {
        matches!(
            self,
            Self::AttributeValueDoubleQuoted
                | Self::AttributeValueSingleQuoted
                | Self::AttributeValueUnquoted
        )
    }
}

/// Token emitted by the HTML Tokenizer (§13.2.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    Doctype {
        name: Option<String>,
        public_id: Option<String>,
        system_id: Option<String>,
        force_quirks: bool,
    },
    StartTag {
        name: String,
        self_closing: bool,
        attributes: Vec<(String, String)>,
    },
    EndTag {
        name: String,
        self_closing: bool,
        attributes: Vec<(String, String)>,
    },
    Comment(String),
    ProcessingInstruction {
        target: String,
        data: String,
    },

    Character(u32),
    Eof,
}

#[derive(Clone, Debug, Default)]
pub struct TokenizerConfig {
    pub initial_state: TokenizerState,
    pub last_start_tag: Option<String>,
}

#[derive(Clone, Debug)]
pub(super) struct PendingTag {
    pub(super) is_end_tag: bool,
    pub(super) name: String,
    pub(super) self_closing: bool,
    pub(super) attributes: Vec<(String, String)>,

    pub(super) attribute_names: Option<HashSet<String>>,
    pub(super) current_attr_name: String,
    pub(super) current_attr_value: String,
    pub(super) has_current_attr: bool,
    /// 1-based `(line, col)` where the current attribute name ended (used for the
    /// `duplicate-attribute` position, matching html5lib-tests expectations).
    pub(super) name_end_line: usize,
    pub(super) name_end_col: usize,
}

impl PendingTag {
    pub(super) fn new_start() -> Self {
        Self {
            is_end_tag: false,
            name: String::new(),
            self_closing: false,
            attributes: Vec::new(),
            attribute_names: None,
            current_attr_name: String::new(),
            current_attr_value: String::new(),
            has_current_attr: false,
            name_end_line: 1,
            name_end_col: 1,
        }
    }

    pub(super) fn new_end() -> Self {
        Self {
            is_end_tag: true,
            name: String::new(),
            self_closing: false,
            attributes: Vec::new(),
            attribute_names: None,
            current_attr_name: String::new(),
            current_attr_value: String::new(),
            has_current_attr: false,
            name_end_line: 1,
            name_end_col: 1,
        }
    }

    pub(super) fn start_new_attribute(&mut self, errors: &mut Vec<ParseError>) {
        self.finish_attribute(errors);
        self.current_attr_name.clear();
        self.current_attr_value.clear();
        self.has_current_attr = true;
    }

    pub(super) fn finish_attribute(&mut self, errors: &mut Vec<ParseError>) {
        if !self.has_current_attr {
            return;
        }
        self.has_current_attr = false;
        if self.current_attr_name.is_empty() {
            return;
        }
        let name = std::mem::take(&mut self.current_attr_name);
        let value = std::mem::take(&mut self.current_attr_value);

        let duplicate = if let Some(names) = self.attribute_names.as_mut() {
            !names.insert(name.clone())
        } else if self.attributes.len() >= MANY_ATTRIBUTES {
            let mut names: HashSet<String> = self
                .attributes
                .iter()
                .map(|(name, _)| name.clone())
                .collect();
            let duplicate = !names.insert(name.clone());
            self.attribute_names = Some(names);
            duplicate
        } else {
            self.attributes
                .iter()
                .any(|(existing, _)| *existing == name)
        };
        if duplicate {
            if errors.len() < MAX_PARSE_ERRORS {
                errors.push(ParseError {
                    code: ParseErrorCode::DuplicateAttribute,
                    line: self.name_end_line,
                    col: self.name_end_col,
                });
            }
        } else if self.attributes.len() >= MAX_TOKENIZER_ATTRIBUTES {
        } else {
            self.attributes.push((name, value));
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct PendingDoctype {
    pub(super) name: Option<String>,
    pub(super) public_id: Option<String>,
    pub(super) system_id: Option<String>,
    pub(super) force_quirks: bool,
}
