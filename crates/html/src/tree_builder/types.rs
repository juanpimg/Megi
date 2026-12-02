//! Shared WHATWG tree-builder types and builder state.

use crate::fast_hash::{FastMap, FastSet};
use crate::scripting::ScriptExecutor;
use megi_core::{Document, Namespace, NodeId};

/// All 21 insertion modes of the WHATWG HTML Living Standard (§13.2.6.4.1 – §13.2.6.4.21).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum InsertionMode {
    #[default]
    Initial,

    BeforeHtml,

    BeforeHead,

    InHead,

    InHeadNoscript,

    AfterHead,

    InBody,

    Text,

    InTable,

    InTableText,

    InCaption,

    InColumnGroup,

    InTableBody,

    InRow,

    InCell,

    InTemplate,

    AfterBody,

    InFrameset,

    AfterFrameset,

    AfterAfterBody,

    AfterAfterFrameset,
}

/// Entry in the List of Active Formatting Elements (§13.2.4.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormattingEntry {
    Marker,
    Element {
        node_id: NodeId,
        tag_name: String,
        attributes: Vec<(String, String)>,
    },
}

/// Insertion location determined by "appropriate place for inserting a node" (§13.2.6.1).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AdjustedInsertionLocation {
    pub(crate) parent: NodeId,
    pub(crate) insert_before_sibling: Option<NodeId>,
}

/// Hard parsing limits applied by `parse_document_with_options` /
/// `parse_fragment_with_options`.
///
/// These are **anti-DoS defenses**, not conformance knobs: real-world pages and the
/// complete `html5lib-tests` corpus stay far below every default, so enabling the
/// defaults never changes the resulting tree for conforming input. Hostile input that
/// exceeds a limit is handled by *ignoring* further insertions and counting a
/// [`LimitViolations`] entry instead of panicking, aborting or recursing without bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseOptions {
    pub max_depth: usize,

    pub max_nodes: usize,

    pub max_attributes_per_element: usize,
    /// Maximum number of input bytes tokenized. The input is truncated on a UTF-8
    /// character boundary; a violation is recorded in the outcome.
    pub max_input_bytes: usize,

    pub max_text_bytes: usize,

    pub max_written_bytes: usize,

    pub max_script_executions: usize,

    pub max_script_text_bytes: usize,

    pub max_active_formatting: usize,
}

impl ParseOptions {
    /// Generous defaults, well above every official html5lib fixture (largest fixture is
    /// a few KB, at most a handful of attributes and nesting levels), but far below the
    /// input sizes that make the tokenizer/tree builder consume seconds of CPU or
    /// exhaust the stack.
    pub const DEFAULT: Self = Self {
        max_depth: 4096,
        max_nodes: 1_000_000,
        max_attributes_per_element: 4096,
        max_input_bytes: 16 * 1024 * 1024,
        max_text_bytes: 16 * 1024 * 1024,
        max_active_formatting: 256,
        max_written_bytes: 4 * 1024 * 1024,
        max_script_executions: 1024,
        max_script_text_bytes: 4 * 1024 * 1024,
    };
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LimitViolations {
    pub input_truncated: bool,

    pub depth_exceeded: u64,

    pub nodes_exceeded: u64,

    pub attributes_dropped: u64,

    pub detached_insertions: u64,

    pub text_bytes_dropped: u64,

    pub formatting_dropped: u64,

    pub written_bytes_dropped: u64,

    pub scripts_skipped: u64,
}

impl LimitViolations {
    pub const fn is_empty(&self) -> bool {
        !self.input_truncated
            && self.depth_exceeded == 0
            && self.nodes_exceeded == 0
            && self.text_bytes_dropped == 0
            && self.attributes_dropped == 0
            && self.detached_insertions == 0
            && self.formatting_dropped == 0
            && self.written_bytes_dropped == 0
            && self.scripts_skipped == 0
    }

    pub const fn total(&self) -> u64 {
        let truncated = self.input_truncated as u64;
        truncated
            + self.depth_exceeded
            + self.nodes_exceeded
            + self.attributes_dropped
            + self.detached_insertions
            + self.text_bytes_dropped
            + self.formatting_dropped
            + self.written_bytes_dropped
            + self.scripts_skipped
    }
}

#[derive(Debug)]
pub struct ParseOutcome {
    pub document: Document,

    pub limit_violations: LimitViolations,

    pub script_errors: Vec<String>,
    /// Non-fatal tree-construction parse errors (e.g. §13.2.6.5 foreign-content
    /// mismatched end tags), capped at [`crate::tokenizer::MAX_PARSE_ERRORS`].
    pub parse_errors: Vec<String>,
}

/// WHATWG HTML §13.2.6 Tree Builder state machine.
///
/// The insertion-mode/stack/formatting/head/form state is crate-private: external
/// consumers inspect it through the read-only accessors below (#2296). In particular
/// `open_elements` has O(1) mirrors (`open_ids`, `open_html_counts`,
/// `open_foreign_count`) that must be updated together with the stack; exposing it
/// mutably would let a caller desynchronize scope checks and corrupt token handling.
///
/// External consumers read the state through the accessors:
///
/// ```
/// use megi_html::{InsertionMode, TreeBuilder};
///
/// let builder = TreeBuilder::new(false);
/// assert_eq!(builder.mode(), InsertionMode::Initial);
/// assert!(builder.open_elements().is_empty());
/// assert_eq!(builder.head_element(), None);
/// ```
///
/// Direct mutation is a compile error, so the mirrors cannot be desynchronized:
///
/// ```compile_fail
/// use megi_html::TreeBuilder;
///
/// let mut builder = TreeBuilder::new(false);
/// builder.open_elements.clear();
/// ```
pub struct TreeBuilder {
    pub(crate) doc: Document,
    pub(crate) mode: InsertionMode,
    pub original_mode: InsertionMode,
    pub(crate) open_elements: Vec<NodeId>,
    pub(crate) active_formatting: Vec<FormattingEntry>,
    pub(crate) template_modes: Vec<InsertionMode>,
    pub(crate) head_element: Option<NodeId>,
    pub(crate) form_element: Option<NodeId>,
    pub scripting_enabled: bool,
    pub frameset_ok: bool,
    pub foster_parenting: bool,
    pub skip_next_lf: bool,
    pub fragment_context: Option<(Namespace, String)>,
    pub fragment_context_node: Option<NodeId>,
    pub pending_table_characters: Vec<char>,

    pub pending_table_char_bytes: usize,

    pub parse_options: ParseOptions,

    pub limit_violations: LimitViolations,

    pub(crate) text_bytes: usize,
    /// Whether any HTML `<select>` element was inserted; lets the end-of-parse
    /// `<selectedcontent>` fixup (which walks the whole tree) be skipped entirely for
    /// the overwhelmingly common documents without a `<select>`.
    pub(crate) has_select_element: bool,
    /// Anti-quadratic fast path for §13.2.4.2 scope checks: number of currently-open
    /// HTML-namespace elements per local name (audit finding F2). "The tag is not open at
    /// all" answers `has_element_in_*_scope` in O(1) instead of scanning the whole stack.
    pub(crate) open_html_counts: FastMap<String, u32>,

    pub(crate) open_ids: FastSet<NodeId>,
    /// Number of currently-open non-HTML (SVG/MathML) elements. Allows the per-token
    /// foreign-content dispatch to skip all node lookups for HTML-only pages.
    pub(crate) open_foreign_count: u32,

    pub(crate) script_executor: Option<Box<dyn ScriptExecutor>>,
    /// HTML written through `document.write` by the script processed in the current token.
    /// The tokenizer driver moves it into the tokenizer right after the token is handled.
    pub(crate) pending_written_html: String,

    pub(crate) written_bytes: usize,

    pub(crate) script_executions: usize,

    pub(crate) script_errors: Vec<String>,

    pub parse_errors: Vec<String>,

    pub(crate) html_element_seen: bool,
}

impl TreeBuilder {
    /// The document being built (§13.2.6). Read-only: use the parsing entry points to
    /// obtain an owned [`Document`].
    pub fn document(&self) -> &Document {
        &self.doc
    }

    /// The current insertion mode (§13.2.6.4.1 – §13.2.6.4.21).
    pub fn mode(&self) -> InsertionMode {
        self.mode
    }

    /// The stack of open elements (§13.2.4.2), with its mirrors kept in sync by the
    /// crate-private bookkeeping helpers.
    pub fn open_elements(&self) -> &[NodeId] {
        &self.open_elements
    }

    /// The list of active formatting elements (§13.2.4.3).
    pub fn active_formatting(&self) -> &[FormattingEntry] {
        &self.active_formatting
    }

    /// The saved insertion modes of open `<template>` elements (§13.2.6.4.16).
    pub fn template_modes(&self) -> &[InsertionMode] {
        &self.template_modes
    }

    /// The current `<head>` element, if one has been inserted (§13.2.6.4.3).
    pub fn head_element(&self) -> Option<NodeId> {
        self.head_element
    }

    /// The current `<form>` element, if one has been inserted (§13.2.6.4.7).
    pub fn form_element(&self) -> Option<NodeId> {
        self.form_element
    }
}
