//! Port of error-reporting from `cmd/compile/internal/types2/errors.go`
//! (plus the type-rendering slice of `format.go`).
//!
//! Go reports errors eagerly: `Checker.error`/`errorf` build an `error_`, then
//! `report()` calls `conf.Error` (or bails on the first one). Our checker has
//! no callback — instead [`Checker::error`] *collects* diagnostics into
//! `self.errors` (and remembers the first message in `self.first_err`) so
//! tests can inspect the whole set. See §6.6 of the migration plan.
//! `report`'s follow-on suppression is ported (`is_follow_on_error`).
//!
//! ## `errorf` convention (chunk-19)
//!
//! Rust has no variadic `printf`, so we do **not** port `errorf`. Every Go
//! `check.errorf(at, Code, "x %s", y)` becomes
//! `self.error(at, Code, format!("x {}", y))` at the call site. Type names in
//! a `%s` position are rendered with [`Checker::type_str`].
//!
//! ## Deferrals (chunk-19, see §8)
//!
//! - `soft` errors, `runtime.Caller` source locations, `ErrorURL`, and
//!   duplicate-report suppression are all omitted. Sub-errors (`desc
//!   []errorDesc`) go through [`Checker::error_with_lines`] and
//!   [`Checker::error_with_parts`].
//! - The rich `format.go` `sprintf` (operands, objects, positions, `this`)
//!   is deferred to chunk-40; only type rendering is wired here.

use guff_types_errors::Code;

use crate::arena::{ObjectId, TypeId};
use crate::check::Checker;

impl Checker {
    /// Record a type-checking error at `pos` with code `code` and message
    /// `msg`. The first message also becomes [`Checker::first_err`].
    ///
    /// Equivalent to `Checker.error` followed by `report`/`handleError`, in
    /// the collecting model (no eager callback, no bailout). Like `report`,
    /// a follow-on message is dropped — and does not count as reported — see
    /// [`is_follow_on_error`].
    pub fn error(&mut self, pos: u32, code: Code, msg: impl Into<String>) {
        let msg = msg.into();
        if self.first_err.is_some() && is_follow_on_error(&msg) {
            return;
        }
        self.push_error(pos, code, msg);
    }

    /// An error go/types builds from several sub-errors without positions
    /// (`err.addf(at, head)` then `err.addf(noposn, line)` per line), which
    /// it reports as one message, the lines joined with `"\n\t"`. Only
    /// `head` — go/types' `desc[0]` — decides whether it is a follow-on
    /// ([`is_follow_on_error`]): `want ([]invalid type)` in a count error
    /// does not drop it.
    pub(crate) fn error_with_lines(&mut self, pos: u32, code: Code, head: String, lines: &[String]) {
        if self.first_err.is_some() && is_follow_on_error(&head) {
            return;
        }
        let mut msg = head;
        for l in lines {
            msg.push_str("\n\t");
            msg.push_str(l);
        }
        self.push_error(pos, code, msg);
    }

    /// An error go/types builds from several sub-errors that have positions of
    /// their own (`err.addf(at, head)` then `err.addf(pos, part)`). go/types
    /// reports each part as an error whose message starts with a tab; only
    /// `head` decides whether the whole is a follow-on
    /// ([`is_follow_on_error`]). A part without a position is left out.
    pub(crate) fn error_with_parts(&mut self, pos: u32, code: Code, head: String, parts: &[(u32, String)]) {
        if self.first_err.is_some() && is_follow_on_error(&head) {
            return;
        }
        self.push_error(pos, code, head);
        for (at, part) in parts {
            if *at != 0 {
                self.push_error(*at, code, format!("\t{part}"));
            }
        }
    }

    /// `head` at `pos`, followed by where `alt` is declared.
    ///
    /// Equivalent to `error_.addf` + `error_.addAltDecl`. An object of another
    /// package (a dot-import) gets no second part: its position, if it has
    /// one, is not in this checker's `FileSet`. The compiler does print it.
    pub(crate) fn error_with_alt_decl(&mut self, pos: u32, code: Code, head: String, alt: ObjectId) {
        let at = if alt.pkg(&self.objects) == Some(self.pkg) { alt.pos(&self.objects) } else { 0 };
        let part = format!("other declaration of {}", alt.name(&self.objects));
        self.error_with_parts(pos, code, head, &[(at, part)]);
    }

    pub(crate) fn push_error(&mut self, pos: u32, code: Code, msg: String) {
        let mut msg = msg;

        // Report invalid syntax trees explicitly (mirrors handleError).
        if code == Code::InvalidSyntaxTree {
            msg = format!("invalid syntax tree: {}", msg);
        }

        if self.first_err.is_none() {
            self.first_err = Some(msg.clone());
        }

        self.errors
            .push(crate::api::TypeCheckError { pos, code, msg, at: 0, at_line: false });
    }

    /// An error whose message ends with the position `at`
    /// ([`crate::TypeCheckError::at`]).
    pub(crate) fn error_at(&mut self, pos: u32, code: Code, msg: impl Into<String>, at: u32) {
        let before = self.errors.len();
        self.error(pos, code, msg);
        if let Some(e) = self.errors.get_mut(before) {
            e.at = at;
        }
    }

    /// An error whose message ends with the line of `at`.
    pub(crate) fn error_at_line(&mut self, pos: u32, code: Code, msg: impl Into<String>, at: u32) {
        let before = self.errors.len();
        self.error(pos, code, msg);
        if let Some(e) = self.errors.get_mut(before) {
            e.at = at;
            e.at_line = true;
        }
    }

    /// Remember the error state before a speculative evaluation (a type
    /// probe that may be undone). go/types has no such probes, so whatever
    /// they report must vanish completely on [`Checker::rollback_errors`] —
    /// including `first_err`, which decides [`is_follow_on_error`] drops.
    pub(crate) fn errors_mark(&self) -> ErrorsMark {
        ErrorsMark {
            len: self.errors.len(),
            first_err: self.first_err.clone(),
        }
    }

    /// Undo every error reported since `mark` (see [`Checker::errors_mark`]).
    pub(crate) fn rollback_errors(&mut self, mark: ErrorsMark) {
        self.errors.truncate(mark.len);
        self.first_err = mark.first_err;
    }

    /// Render a type as a string for embedding in an error message, qualifying
    /// foreign packages by name and leaving same-package types bare.
    ///
    /// This is the type-name slice of Go's `Checker.sprintf` `%s` handling; the
    /// package qualifier matches `(*Checker).qualifier` (see `format.rs`,
    /// chunk-59). The remaining `sprintf` argument renderers (operands,
    /// type/operand lists) also live in `format.rs`.
    pub fn type_str(&self, t: TypeId) -> String {
        let cur = self.pkg;
        let qf = move |pkg, parena: &crate::arena::PackageArena| {
            crate::format::qualifier(cur, pkg, parena)
        };
        crate::typestring::type_string(&self.types, &self.objects, &self.packages, t, Some(&qf))
    }
}

/// The error state saved by [`Checker::errors_mark`].
pub(crate) struct ErrorsMark {
    len: usize,
    first_err: Option<String>,
}

/// go/types' `report` "cheap trick": once an error has been reported, a
/// message that contains "invalid operand" or "invalid type" anywhere but at
/// its start is a follow-on error and is dropped (`strings.Index(msg, …) > 0`).
/// go/types looks at the first sub-error (`desc[0]`) only. A guff message
/// passed to [`Checker::error`] is that first sub-error: multi-line cycle
/// reports keep only their first line, and a cause continued on `\n\t`
/// lines inside one `errorf` (`does not implement …` with `have`/`want`,
/// `impossible type assertion`) is one sub-error upstream too, so the whole
/// message is searched. Errors go/types assembles from several sub-errors
/// (the argument / return-value count errors) go through
/// [`Checker::error_with_lines`], which searches the head only.
///
/// Used by [`Checker::error`] and [`Checker::error_with_lines`] — every
/// diagnostic goes through one of them.
fn is_follow_on_error(msg: &str) -> bool {
    matches!(msg.find("invalid operand"), Some(i) if i > 0)
        || matches!(msg.find("invalid type"), Some(i) if i > 0)
}
