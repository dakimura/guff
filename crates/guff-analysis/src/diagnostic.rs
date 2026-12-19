//! Diagnostics reported by analyzers.
//!
//! Port of `go/analysis/diagnostic.go`.

/// A message associated with a source location or range.
///
/// Equivalent to `analysis.Diagnostic`. All position values are interpreted
/// relative to [`super::Pass::fset`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Diagnostic {
    /// Start position (guff token position; `0` = unknown).
    pub pos: u32,
    /// Optional end position for range diagnostics.
    pub end: u32,
    /// Optional category string for classification / documentation lookup.
    pub category: String,
    /// Human-readable message.
    pub message: String,
    /// Optional severity from the linter (`warning`, `error`, …). Empty when unset.
    pub severity: String,
    /// Column to report, overriding the one `pos` resolves to.
    ///
    /// Not part of `analysis.Diagnostic`: it exists because some upstream
    /// linters build a `token.Position` by hand instead of deriving it from a
    /// `token.Pos`, and so can report a column a byte offset cannot express.
    /// revive's `line-length-limit` and `file-length-limit` are the instances —
    /// both set `Column: 0`, which no offset resolves to (offsets are 1-based).
    pub column: Option<u32>,
    /// Optional link to additional documentation.
    pub url: String,
    /// Optional quick fixes for the diagnostic.
    pub suggested_fixes: Vec<SuggestedFix>,
    /// Optional secondary locations.
    pub related: Vec<RelatedInformation>,
}

/// A suggested code change for a diagnostic.
///
/// Port of `analysis.SuggestedFix`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestedFix {
    pub message: String,
    pub text_edits: Vec<TextEdit>,
}

/// A replacement of a byte range in a source file.
///
/// Port of `analysis.TextEdit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    pub pos: u32,
    pub end: u32,
    pub new_text: String,
    /// Upstream's `NewText` is a non-nil empty slice (`[]byte("")`, a
    /// `[]byte(s)` of an empty `s`, `buf.Bytes()` of an empty buffer) rather
    /// than nil. Only observable when `new_text` is empty: the json printer
    /// writes `"NewText":""` instead of `null`. False — nil, the zero value of
    /// an omitted `NewText` — for every edit that does not say otherwise.
    pub empty_non_nil: bool,
}

impl TextEdit {
    /// An edit whose `NewText` upstream builds as `[]byte(text)`: non-nil
    /// even when `text` is empty.
    pub fn bytes(pos: u32, end: u32, new_text: impl Into<String>) -> Self {
        Self { pos, end, new_text: new_text.into(), empty_non_nil: true }
    }
}

/// Secondary position and message related to a primary diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelatedInformation {
    pub pos: u32,
    pub end: u32,
    pub message: String,
}
