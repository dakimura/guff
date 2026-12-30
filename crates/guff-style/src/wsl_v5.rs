//! Port of [`github.com/bombsimon/wsl/v5`](https://github.com/bombsimon/wsl)
//! v5.9.0 (golangci-lint wrapper `wsl_v5`): `wsl.go`, `cursor.go` and the
//! reporting loop of `analyzer.go`.
//!
//! The structure follows upstream function for function, including the parts
//! that read like accidents, because the findings depend on them:
//!
//! - A [`Cursor`]'s `Save()` restores only the index, never the check type —
//!   `SetChecker` outlives the call that set it.
//! - `checkDefer` moves the cursor back two statements to look past an `if`
//!   and, when that statement does not share a variable, keeps going with the
//!   moved cursor (the restore is deferred to the end of the function).
//! - Issues are keyed by report position: the first message at a position wins
//!   and later reports only add a fix range that does not overlap one already
//!   there (`addErrorWithMessageAndFix`).
//! - Deferred calls run in upstream's order (`checkAppend` after `checkAssign`,
//!   `checkAfter*` last, the labeled statement after the label).
//!
//! The pass AST carries no comments. `w.file.Comments` comes from a scan of
//! the file's bytes ([`comments::scanned_file_comments`], grouped as the
//! parser groups them); the `ValueSpec.Doc`/`Comment` that
//! `asGenDeclWithValueSpecs` reads comes from a comment-bearing re-parse
//! ([`comments::reparse_with_comments`]), made only when a declaration it asks
//! about has a comment on one of its lines (PERF_TASKS_V9 §V9-115).

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use guff::ast::{
    BlockStmt, CaseClause, CommClause, Decl, Expr, GenDecl, IfStmt, Spec, Stmt, ValueSpec,
};
use guff::format;
use guff::position::{File as PosFile, Pos, NO_POS};
use guff::printer::PrintNode;
use guff::token::Token;
use guff::walk::{expr_ref, preorder_prune, stmt_ref, NodeRef};
use guff_analysis::comments;
use guff_analysis::passes::inspect;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};
use guff_types::api_predicates::api_implements;
use guff_types::alias::unalias_readonly;
use guff_types::arena::{ObjectData, ObjectId, TypeArena, TypeData};
use guff_types::TypeId;

use crate::options::{WslV5Check, WslV5Options};

const MSG_ABOVE: &str = "missing whitespace above this line";
const MSG_BELOW: &str = "missing whitespace below this line";
const MSG_REMOVE: &str = "unnecessary whitespace";

/// Upstream's `CheckType.String()` for the cursor's current checker. The two
/// values that are not a [`WslV5Check`] are `invalid` (a fresh cursor) and
/// `case-trailing-newline` (reporting only, gated by `case-max-lines`).
type CheckName = &'static str;
const CHECK_INVALID: CheckName = "invalid";
const CHECK_CASE_TRAILING_NEWLINE: CheckName = "case-trailing-newline";

/// `cursor.go`. `Save()` is a copy of `idx`; restoring writes it back.
struct Cursor<'a> {
    idx: isize,
    stmts: &'a [Stmt],
    check: CheckName,
    /// `rbraceLine`: 0 when the enclosing block is unknown (case clauses).
    rbrace_line: i64,
}

impl<'a> Cursor<'a> {
    fn new(stmts: &'a [Stmt]) -> Self {
        Cursor { idx: -1, stmts, check: CHECK_INVALID, rbrace_line: 0 }
    }

    fn new_block(stmts: &'a [Stmt], rbrace_line: i64) -> Self {
        Cursor { idx: -1, stmts, check: CHECK_INVALID, rbrace_line }
    }

    fn next(&mut self) -> bool {
        if self.idx >= self.stmts.len() as isize - 1 {
            return false;
        }
        self.idx += 1;
        true
    }

    fn previous(&mut self) -> bool {
        if self.idx <= 0 {
            return false;
        }
        self.idx -= 1;
        true
    }

    fn next_node(&self) -> Option<&'a Stmt> {
        let i = self.idx + 1;
        if i >= 0 && (i as usize) < self.stmts.len() {
            Some(&self.stmts[i as usize])
        } else {
            None
        }
    }

    fn previous_node(&self) -> Option<&'a Stmt> {
        if self.idx <= 0 {
            return None;
        }
        Some(&self.stmts[(self.idx - 1) as usize])
    }

    fn stmt(&self) -> &'a Stmt {
        &self.stmts[self.idx as usize]
    }

    fn len(&self) -> usize {
        self.stmts.len()
    }

    fn nth(&self, n: usize) -> &'a Stmt {
        &self.stmts[n]
    }

    fn nth_previous(&self, n: usize) -> Option<&'a Stmt> {
        let i = self.idx - n as isize;
        if i < 0 {
            return None;
        }
        Some(&self.stmts[i as usize])
    }
}

/// One comment of `w.file.Comments`, positioned in the pass `FileSet`.
struct CommentPos {
    pos: Pos,
    end: Pos,
}

struct CommentGroupPos {
    pos: Pos,
    end: Pos,
    list: Vec<CommentPos>,
}

#[derive(Default)]
struct Issue {
    message: String,
    fixes: Vec<(Pos, Pos, String)>,
}

/// Lazily computed `error` interface and a scratch copy of the type arena for
/// `types.Implements` (which may intern types).
struct ErrIface {
    err: Option<TypeId>,
    scratch: Option<TypeArena>,
}

struct Wsl<'a, 'p> {
    pass: &'a Pass<'p>,
    file: Arc<PosFile>,
    /// The pass AST of the file, re-parsed for [`Self::commented_specs`].
    ast_file: &'a guff::ast::File,
    comments: Vec<CommentGroupPos>,
    /// Start positions (pass `FileSet`) of `ValueSpec`s with a `Doc` or
    /// `Comment` in the comment-bearing re-parse; built on first use.
    commented_specs: OnceCell<HashSet<i64>>,
    /// The comment-bearing re-parse, for the text of a grouped declaration.
    reparsed: OnceCell<Option<comments::Reparsed>>,
    config: &'a WslV5Options,
    skip: &'a HashSet<u32>,
    err_iface: &'a mut Option<ErrIface>,
    issues: HashMap<i64, Issue>,
    order: Vec<i64>,
}

fn is_assign_decl_or_inc_dec(n: Option<&Stmt>) -> bool {
    matches!(
        n,
        Some(Stmt::AssignStmt(_) | Stmt::DeclStmt(_) | Stmt::IncDecStmt(_))
    )
}

fn unlabeled_stmt(mut n: Option<&Stmt>) -> Option<&Stmt> {
    while let Some(Stmt::LabeledStmt(l)) = n {
        n = Some(&l.stmt);
    }
    n
}

fn idents_intersect(a: &[&str], b: &[&str]) -> bool {
    a.iter().any(|x| b.iter().any(|y| x == y))
}

/// `hasSelectorCall`: the outermost selector expressions of `node` (not inside
/// a nested block) — does one of them select a name in `names`?
fn has_selector_call(node: NodeRef<'_>, names: &[&str]) -> bool {
    let mut found = false;
    preorder_prune(node, |n| {
        if found {
            return false;
        }
        match n {
            NodeRef::BlockStmt(_) => false,
            NodeRef::SelectorExpr(s) => {
                found = names.contains(&s.sel.name.as_str());
                false
            }
            _ => true,
        }
    });
    found
}

/// Start positions (pass `FileSet`) of the `ValueSpec`s of `file` with a
/// `Doc` or `Comment` in the comment-bearing re-parse; empty when it fails.
fn commented_specs(pass: &Pass<'_>, file: &guff::ast::File) -> HashSet<i64> {
    let mut out = HashSet::new();
    let Some(r) = comments::reparse_with_comments(pass, file) else {
        return out;
    };
    // go/parser hands an ungrouped declaration's spec a nil Doc
    // (`f(nil, keyword, 0)`; the lead comment is the GenDecl's), while guff's
    // parser copies the GenDecl doc onto that spec — so a spec's own Doc only
    // counts inside parentheses.
    preorder_prune(NodeRef::File(&r.file), |n| {
        if let NodeRef::GenDecl(g) = n {
            let grouped = g.lparen.is_valid();
            for spec in &g.specs {
                if let Spec::ValueSpec(vs) = spec {
                    if (grouped && vs.doc.is_some()) || vs.comment.is_some() {
                        out.insert(r.rebase(value_spec_pos(vs)).0);
                    }
                }
            }
        }
        true
    });
    out
}

fn gen_decl_of(n: &Stmt) -> Option<&GenDecl> {
    let Stmt::DeclStmt(d) = n else {
        return None;
    };
    let Decl::GenDecl(g) = &d.decl else {
        return None;
    };
    Some(g)
}

fn value_spec_pos(v: &ValueSpec) -> Pos {
    v.names.first().map(|n| n.name_pos).unwrap_or(NO_POS)
}

impl<'a, 'p> Wsl<'a, 'p> {
    fn enabled(&self, c: WslV5Check) -> bool {
        self.config.checks.contains(&c)
    }

    fn line_for(&self, p: Pos) -> i64 {
        self.file.position_for(p, false).line
    }

    fn column_for(&self, p: Pos) -> i64 {
        self.file.position_for(p, false).column
    }

    /// `file.LineStart(line)`; `None` where Go would panic (out of range).
    fn line_start(&self, line: i64) -> Option<Pos> {
        if line < 1 || line as usize > self.file.line_count() {
            return None;
        }
        Some(self.file.line_start(line as usize))
    }

    fn line_start_of(&self, p: Pos) -> Pos {
        self.line_start(self.line_for(p)).unwrap_or(p)
    }

    /// `identsFromNode`: names of every identifier under `node` except type
    /// names, universe constants, `nil`, package names and `_`; with
    /// `skip_block`, nested blocks are not entered.
    fn idents(&self, node: Option<NodeRef<'a>>, skip_block: bool) -> Vec<&'a str> {
        let mut out: Vec<&'a str> = Vec::new();
        let Some(node) = node else {
            return out;
        };
        let skip = self.skip;
        preorder_prune(node, |n| {
            if skip_block {
                if let NodeRef::BlockStmt(_) = n {
                    return false;
                }
            }
            if let NodeRef::Ident(id) = n {
                let name = id.name.as_str();
                if name.is_empty() || name == "_" || skip.contains(&id.id) {
                    return true;
                }
                if !out.contains(&name) {
                    out.push(name);
                }
            }
            true
        });
        out
    }

    fn stmt_idents(&self, s: Option<&'a Stmt>, skip_block: bool) -> Vec<&'a str> {
        self.idents(s.map(stmt_ref), skip_block)
    }

    fn has_intersection(&self, a: Option<NodeRef<'a>>, b: Option<NodeRef<'a>>) -> bool {
        idents_intersect(&self.idents(a, true), &self.idents(b, true))
    }

    fn number_of_statements_above(&self, cursor: &mut Cursor<'a>) -> usize {
        let saved = cursor.idx;
        let mut n = 0;
        let mut current_start = self.line_for(cursor.stmt().pos());
        while cursor.previous() {
            if self.line_for(cursor.stmt().end()) != current_start - 1 {
                break;
            }
            current_start = self.line_for(cursor.stmt().pos());
            n += 1;
        }
        cursor.idx = saved;
        n
    }

    // ---- reporting -------------------------------------------------------

    fn add_error_with_message_and_fix(
        &mut self,
        report: Pos,
        start: Pos,
        end: Pos,
        message: String,
        fix: String,
    ) {
        let key = report.0;
        let iss = self.issues.entry(key).or_insert_with(|| {
            self.order.push(key);
            Issue { message, fixes: Vec::new() }
        });
        for (s, e, _) in &iss.fixes {
            if start.0 < e.0 && end.0 > s.0 {
                return;
            }
        }
        iss.fixes.push((start, end, fix));
    }

    fn add_error_with_message(&mut self, report: Pos, start: Pos, end: Pos, message: String) {
        self.add_error_with_message_and_fix(report, start, end, message, "\n".to_string());
    }

    fn add_error(&mut self, report: Pos, start: Pos, end: Pos, message: &str, ct: CheckName) {
        self.add_error_with_message(report, start, end, format!("{message} ({ct})"));
    }

    fn add_error_remove_newline(&mut self, start: Pos, end: Pos, ct: CheckName) {
        self.add_error_with_message_and_fix(
            start,
            start,
            end,
            format!("{MSG_REMOVE} ({ct})"),
            String::new(),
        );
    }

    fn add_above(&mut self, pos: Pos, what: &str, ct: CheckName) {
        let insert = self.line_start_of(pos);
        self.add_error_with_message(pos, insert, insert, format!("{MSG_ABOVE} ({what} {ct})"));
    }

    fn add_error_invalid_type_cuddle(&mut self, pos: Pos, ct: CheckName) {
        self.add_above(pos, "invalid statement above", ct);
    }

    fn add_error_too_many_statements(&mut self, pos: Pos, ct: CheckName) {
        self.add_above(pos, "too many statements above", ct);
    }

    fn add_error_no_intersection(&mut self, pos: Pos, ct: CheckName) {
        self.add_above(pos, "no shared variables above", ct);
    }

    fn add_error_variable_not_shared(&mut self, pos: Pos, ct: CheckName) {
        self.add_above(pos, "variable not shared with", ct);
    }

    fn add_error_too_many_lines(&mut self, pos: Pos, ct: CheckName) {
        self.add_above(pos, "too many lines above", ct);
    }

    fn add_error_never_allow(&mut self, pos: Pos, ct: CheckName) {
        self.add_above(pos, "never cuddle", ct);
    }

    // ---- types -----------------------------------------------------------

    fn implements_err(&mut self, id: &guff::ast::Ident) -> bool {
        let Some(info) = self.pass.types_info() else {
            return false;
        };
        let Some(artifacts) = self.pass.pkg().type_artifacts.as_ref() else {
            return false;
        };
        // `TypesInfo.TypeOf(ident)`: the recorded expression type, else the
        // type of the object it uses or defines.
        let typ = match info.types.get(&id.id) {
            Some(tv) => Some(tv.typ),
            None => {
                let obj: Option<ObjectId> = info
                    .uses
                    .get(&id.id)
                    .copied()
                    .or_else(|| info.defs.get(&id.id).copied().flatten());
                obj.and_then(|o| o.typ(&artifacts.objects))
            }
        };
        let Some(typ) = typ else {
            return false;
        };
        let iface = self.err_iface.get_or_insert_with(|| ErrIface {
            err: universe_error(self.pass),
            scratch: None,
        });
        let Some(err) = iface.err else {
            return false;
        };
        if typ == err {
            return true;
        }
        // A type with an empty method set cannot implement `error`; settle
        // those without the scratch arena (`if p == nil` on a pointer to a
        // basic type, a slice, a map, a func...). Structs may embed `error`,
        // so they take the full check like named types do.
        let no_methods = |t: TypeId| {
            matches!(
                artifacts.types.get(unalias_readonly(&artifacts.types, t)),
                TypeData::Basic(_)
                    | TypeData::Array(_)
                    | TypeData::Slice(_)
                    | TypeData::Map(_)
                    | TypeData::Chan(_)
                    | TypeData::Signature(_)
                    | TypeData::Tuple(_)
                    | TypeData::Pointer(_)
            )
        };
        let base = unalias_readonly(&artifacts.types, typ);
        let settled = match artifacts.types.get(base) {
            TypeData::Pointer(p) => no_methods(p.elem()),
            _ => no_methods(base),
        };
        if settled {
            return false;
        }
        let types = iface.scratch.get_or_insert_with(|| artifacts.types.clone());
        api_implements(types, &artifacts.objects, &artifacts.packages, typ, err)
    }

    /// `isErrNotNilCheck`.
    fn is_err_not_nil_check(&mut self, stmt: &'a Stmt) -> Option<&'a str> {
        let Stmt::IfStmt(i) = stmt else {
            return None;
        };
        if i.init.is_some() {
            return None;
        }
        let Expr::BinaryExpr(b) = &i.cond else {
            return None;
        };
        if b.op != Token::NEQ && b.op != Token::EQL {
            return None;
        }
        let Expr::Ident(x) = &*b.x else {
            return None;
        };
        if !self.implements_err(x) {
            return None;
        }
        let Expr::Ident(y) = &*b.y else {
            return None;
        };
        if y.name != "nil" {
            return None;
        }
        Some(x.name.as_str())
    }

    // ---- walking ---------------------------------------------------------

    fn check_stmt(&mut self, stmt: &'a Stmt, cursor: &mut Cursor<'a>) {
        match stmt {
            Stmt::IfStmt(s) => self.check_if(stmt, s, cursor, false),
            Stmt::ForStmt(s) => self.maybe_check_block(stmt, &s.body, cursor, WslV5Check::For),
            Stmt::RangeStmt(s) => self.maybe_check_block(stmt, &s.body, cursor, WslV5Check::Range),
            Stmt::SwitchStmt(s) => {
                self.maybe_check_block(stmt, &s.body, cursor, WslV5Check::Switch)
            }
            Stmt::TypeSwitchStmt(s) => {
                self.maybe_check_block(stmt, &s.body, cursor, WslV5Check::TypeSwitch)
            }
            Stmt::ReturnStmt(_) => self.check_return(stmt, cursor),
            Stmt::BranchStmt(_) => self.check_branch(stmt, cursor),
            Stmt::DeclStmt(_) => self.check_decl_stmt(stmt, cursor),
            Stmt::AssignStmt(_) => self.check_assign(stmt, cursor),
            Stmt::IncDecStmt(_) => self.check_inc_dec(stmt, cursor),
            Stmt::DeferStmt(_) => self.check_defer(stmt, cursor),
            Stmt::GoStmt(_) => self.check_go(stmt, cursor),
            Stmt::ExprStmt(_) => self.check_expr_stmt(stmt, cursor),
            Stmt::CaseClause(c) => self.check_case_clause(c, cursor),
            Stmt::CommClause(c) => self.check_comm_clause(c, cursor),
            Stmt::BlockStmt(b) => self.check_block(b, cursor),
            Stmt::SelectStmt(s) => {
                self.maybe_check_block(stmt, &s.body, cursor, WslV5Check::Select)
            }
            Stmt::SendStmt(_) => self.check_send(stmt, cursor),
            Stmt::LabeledStmt(_) => self.check_label(stmt, cursor),
            _ => {}
        }
    }

    fn walk_body(&mut self, cursor: &mut Cursor<'a>) {
        while cursor.next() {
            let s = cursor.stmt();
            self.check_stmt(s, cursor);
        }
    }

    fn check_body_block(&mut self, block: &'a BlockStmt) {
        let mut c = Cursor::new_block(&block.list, self.line_for(block.rbrace));
        self.walk_body(&mut c);
    }

    fn check_body_stmts(&mut self, stmts: &'a [Stmt]) {
        let mut c = Cursor::new(stmts);
        self.walk_body(&mut c);
    }

    fn check_cuddling_block(
        &mut self,
        stmt: &'a Stmt,
        block_list: &'a [Stmt],
        allowed: &[&'a str],
        cursor: &mut Cursor<'a>,
    ) {
        self.check_cuddling_max_allowed(stmt, block_list.first(), allowed, cursor, true);
    }

    fn check_cuddling(&mut self, stmt: &'a Stmt, cursor: &mut Cursor<'a>, enforce_limit: bool) {
        self.check_cuddling_max_allowed(stmt, None, &[], cursor, enforce_limit);
    }

    fn check_cuddling_max_allowed(
        &mut self,
        stmt: &'a Stmt,
        first_block_stmt: Option<&'a Stmt>,
        allowed: &[&'a str],
        cursor: &mut Cursor<'a>,
        enforce_limit: bool,
    ) {
        if let Stmt::LabeledStmt(_) = cursor.stmt() {
            return;
        }

        let previous_node = cursor.previous_node();
        let previous_stmt_node = unlabeled_stmt(previous_node);
        let num_above = self.number_of_statements_above(cursor);
        let previous_idents = self.stmt_idents(previous_stmt_node, true);

        if num_above == 0 {
            self.check_error(num_above, stmt, previous_node, cursor);
            return;
        }

        if self.is_lock_or_unlock(stmt, previous_stmt_node) {
            return;
        }

        let relaxes = matches!(stmt, Stmt::DeferStmt(_) | Stmt::GoStmt(_));

        if !is_assign_decl_or_inc_dec(previous_stmt_node) && !relaxes {
            self.add_error_invalid_type_cuddle(cursor.stmt().pos(), cursor.check);
            return;
        }

        let target = self.cuddle_target_idents(stmt, first_block_stmt, allowed);

        if !idents_intersect(&previous_idents, &target) {
            self.add_error_no_intersection(stmt.pos(), cursor.check);
            return;
        }

        if !enforce_limit {
            return;
        }

        let err_enabled = self.enabled(WslV5Check::Err);
        let err_ident = self.is_err_not_nil_check(stmt);
        if err_enabled {
            if let Some(e) = err_ident {
                if idents_intersect(&[e], &previous_idents) {
                    if num_above > 1 {
                        if let Some(n) = cursor.nth_previous(1) {
                            self.add_error_too_many_statements(n.pos(), cursor.check);
                        }
                    }
                    return;
                }
            }
        }

        if self.enabled(WslV5Check::CuddleGroup) {
            let (shared, stopped) =
                self.count_valid_cuddled_statements(&target, cursor, relaxes, usize::MAX);
            if stopped || shared > self.config.cuddle_max_statements {
                self.add_error_too_many_statements(cursor.stmt().pos(), cursor.check);
            }
            return;
        }

        let (allowed_count, stopped) = self.count_valid_cuddled_statements(
            &target,
            cursor,
            relaxes,
            self.config.cuddle_max_statements,
        );
        if num_above <= allowed_count {
            return;
        }

        let Some(error_node) = cursor.nth_previous(allowed_count) else {
            return;
        };

        if stopped {
            self.add_error_variable_not_shared(error_node.pos(), cursor.check);
        } else {
            self.add_error_too_many_statements(error_node.pos(), cursor.check);
        }
    }

    fn cuddle_target_idents(
        &self,
        stmt: &'a Stmt,
        first_block_stmt: Option<&'a Stmt>,
        allowed: &[&'a str],
    ) -> Vec<&'a str> {
        let mut idents = Vec::new();
        if self.config.allow_whole_block {
            idents.extend(self.stmt_idents(Some(stmt), false));
        } else {
            idents.extend(self.stmt_idents(Some(stmt), true));
            if self.config.allow_first_in_block {
                idents.extend(self.stmt_idents(first_block_stmt, true));
            }
        }
        idents.extend_from_slice(allowed);
        idents
    }

    fn count_valid_cuddled_statements(
        &self,
        target: &[&'a str],
        cursor: &mut Cursor<'a>,
        allow_any_stmt_type: bool,
        limit: usize,
    ) -> (usize, bool) {
        let saved = cursor.idx;
        let mut current_start = self.line_for(cursor.stmt().pos());
        let mut count = 0usize;
        let mut result = (0, false);
        let mut done = false;
        while cursor.previous() {
            if self.line_for(cursor.stmt().end()) != current_start - 1 {
                break;
            }
            if count >= limit {
                break;
            }
            let prev = cursor.stmt();
            if !is_assign_decl_or_inc_dec(Some(prev)) && !allow_any_stmt_type {
                break;
            }
            let prev_idents = self.stmt_idents(Some(prev), true);
            if !idents_intersect(&prev_idents, target) {
                result = (count, true);
                done = true;
                break;
            }
            count += 1;
            current_start = self.line_for(cursor.stmt().pos());
        }
        cursor.idx = saved;
        if done {
            result
        } else {
            (count, false)
        }
    }

    fn check_cuddling_without_intersection(&mut self, stmt: &'a Stmt, cursor: &mut Cursor<'a>) {
        if self.number_of_statements_above(cursor) == 0 {
            return;
        }
        if let Stmt::LabeledStmt(_) = cursor.stmt() {
            return;
        }

        let previous_node = cursor.previous_node();

        let curr_assign = match stmt {
            Stmt::AssignStmt(a) => Some(a),
            _ => None,
        };
        let prev_assign = match previous_node {
            Some(Stmt::AssignStmt(a)) => Some(a),
            _ => None,
        };
        let mut prev_is_assign = prev_assign.is_some();
        let mut prev_is_decl = matches!(previous_node, Some(Stmt::DeclStmt(_)));
        let mut prev_is_inc_dec = matches!(previous_node, Some(Stmt::IncDecStmt(_)));

        if self.enabled(WslV5Check::Decl) {
            prev_is_decl = false;
        }

        if self.enabled(WslV5Check::AssignExclusive) {
            prev_is_decl = false;
            prev_is_inc_dec = false;
            if let (Some(p), Some(c)) = (prev_assign, curr_assign) {
                prev_is_assign = p.tok == c.tok;
            }
        }

        let mut prev_is_valid_type =
            previous_node.is_none() || prev_is_assign || prev_is_decl || prev_is_inc_dec;

        if !self.enabled(WslV5Check::AssignExpr) {
            if let Some(p @ Stmt::ExprStmt(_)) = previous_node {
                if self.has_intersection(Some(stmt_ref(stmt)), Some(stmt_ref(p))) {
                    prev_is_valid_type = true;
                }
            }
        }

        if prev_is_valid_type {
            return;
        }

        if self.is_lock_or_unlock(stmt, previous_node) {
            return;
        }

        self.add_error_invalid_type_cuddle(stmt.pos(), cursor.check);
    }

    fn check_block(&mut self, block: &'a BlockStmt, cursor: &mut Cursor<'a>) {
        self.check_leading_newline(block.lbrace, &block.list);
        self.check_trailing_newline(block);
        self.check_newline_after_block(block, cursor);
        self.check_body_block(block);
    }

    fn check_newline_after_block(&mut self, block: &'a BlockStmt, cursor: &mut Cursor<'a>) {
        if !self.enabled(WslV5Check::AfterBlock) {
            return;
        }
        if cursor.len() == 0 {
            return;
        }
        let current = cursor.stmt();
        let current_is_err_check = self.is_err_not_nil_check(current).is_some();
        self.check_newline_after(
            block.rbrace,
            block.end(),
            current,
            cursor,
            WslV5Check::AfterBlock,
            &|w, next, prev| {
                if current_is_err_check {
                    if let (Stmt::DeferStmt(_), Some(prev)) = (next, prev) {
                        if w.has_intersection(Some(stmt_ref(prev)), Some(stmt_ref(next))) {
                            return true;
                        }
                    }
                }
                false
            },
        );
    }

    /// `checkNewlineAfter`; `boundary_end` is `boundary.End()`.
    #[allow(clippy::too_many_arguments)]
    fn check_newline_after(
        &mut self,
        report: Pos,
        boundary_end: Pos,
        current: &'a Stmt,
        cursor: &mut Cursor<'a>,
        check: WslV5Check,
        is_exception: &dyn Fn(&Self, &'a Stmt, Option<&'a Stmt>) -> bool,
    ) {
        if !self.enabled(check) {
            return;
        }
        if cursor.len() == 0 {
            return;
        }

        let saved = cursor.idx;
        let previous_node = cursor.previous_node();

        if !cursor.next() {
            if let Some(cpos) = self.comment_on_line_after(boundary_end) {
                let is_after = cpos.0 >= current.end().0;
                let same_line = self.line_for(cpos) == cursor.rbrace_line;
                let unknown_or_not_same = cursor.rbrace_line == 0 || !same_line;
                if is_after && unknown_or_not_same {
                    let insert = self.line_start_of(cpos);
                    self.add_error(report, insert, insert, MSG_BELOW, check.as_str());
                }
            }
            cursor.idx = saved;
            return;
        }

        let next = cursor.stmt();
        if is_exception(self, next, previous_node) {
            cursor.idx = saved;
            return;
        }

        let boundary_line = self.line_for(boundary_end);
        let mut next_pos = next.pos();
        let mut next_line = self.line_for(next_pos);

        for cg in &self.comments {
            if cg.end.0 <= boundary_end.0 {
                continue;
            }
            if cg.pos.0 < current.end().0 {
                continue;
            }
            if self.line_for(cg.end) == boundary_line {
                continue;
            }
            let cl = self.line_for(cg.pos);
            if cl > boundary_line && cl < next_line {
                next_pos = cg.pos;
                next_line = cl;
            }
            break;
        }

        if next_line <= boundary_line + 1 {
            let insert = self.line_start_of(next_pos);
            self.add_error(report, insert, insert, MSG_BELOW, check.as_str());
        }
        cursor.idx = saved;
    }

    fn check_case_clause(&mut self, cc: &'a CaseClause, cursor: &mut Cursor<'a>) {
        self.check_leading_newline(cc.colon, &cc.body);
        if self.config.case_max_lines != 0 {
            self.check_case_trailing_newline(&cc.body, cursor);
        }
        self.check_body_stmts(&cc.body);
    }

    fn check_comm_clause(&mut self, cc: &'a CommClause, cursor: &mut Cursor<'a>) {
        self.check_leading_newline(cc.colon, &cc.body);
        if self.config.case_max_lines != 0 {
            self.check_case_trailing_newline(&cc.body, cursor);
        }
        self.check_body_stmts(&cc.body);
    }

    fn check_assign(&mut self, stmt: &'a Stmt, cursor: &mut Cursor<'a>) {
        if self.enabled(WslV5Check::Assign) {
            cursor.check = WslV5Check::Assign.as_str();
            self.check_cuddling_without_intersection(stmt, cursor);
        }
        // deferred
        self.check_append(stmt, cursor);
    }

    fn check_append(&mut self, stmt: &'a Stmt, cursor: &mut Cursor<'a>) {
        if !self.enabled(WslV5Check::Append) {
            return;
        }
        if self.number_of_statements_above(cursor) == 0 {
            return;
        }
        let previous_node = cursor.previous_node();
        let Stmt::AssignStmt(a) = stmt else {
            return;
        };
        let mut append_node: Option<&'a Expr> = None;
        for e in &a.rhs {
            let Expr::CallExpr(c) = e else {
                continue;
            };
            if let Expr::Ident(f) = &*c.fun {
                if f.name == "append" {
                    append_node = Some(e);
                    break;
                }
            }
        }
        let Some(append_node) = append_node else {
            return;
        };
        if !self.has_intersection(Some(expr_ref(append_node)), previous_node.map(stmt_ref)) {
            self.add_error_no_intersection(stmt.pos(), WslV5Check::Append.as_str());
        }
    }

    fn check_branch(&mut self, stmt: &'a Stmt, cursor: &mut Cursor<'a>) {
        if !self.enabled(WslV5Check::Branch) {
            return;
        }
        cursor.check = WslV5Check::Branch.as_str();
        if self.number_of_statements_above(cursor) == 0 {
            return;
        }
        let last = &cursor.stmts[cursor.len() - 1];
        let first = cursor.nth(0);
        if self.line_for(last.end()) - self.line_for(first.pos())
            < self.config.branch_max_lines as i64
        {
            return;
        }
        self.add_error_too_many_lines(stmt.pos(), cursor.check);
    }

    fn check_decl_stmt(&mut self, stmt: &'a Stmt, cursor: &mut Cursor<'a>) {
        if self.enabled(WslV5Check::Decl) {
            cursor.check = WslV5Check::Decl.as_str();
            if self.number_of_statements_above(cursor) != 0 && !self.maybe_group_decl(stmt, cursor)
            {
                self.add_error_never_allow(stmt.pos(), cursor.check);
            }
        }
        // deferred: maybeGroupDecl may have advanced the cursor.
        let last_decl = match cursor.stmt() {
            s @ Stmt::DeclStmt(_) => s,
            _ => stmt,
        };
        self.check_after_decl(last_decl, cursor);
    }

    fn check_after_decl(&mut self, stmt: &'a Stmt, cursor: &mut Cursor<'a>) {
        let curr_tok = gen_decl_of(stmt).and_then(|g| g.tok);
        self.check_newline_after(
            stmt.end(),
            stmt.end(),
            stmt,
            cursor,
            WslV5Check::AfterDecl,
            &|_, next, _| match (curr_tok, gen_decl_of(next)) {
                (Some(t), Some(n)) => matches!(next, Stmt::DeclStmt(_)) && n.tok == Some(t),
                _ => false,
            },
        );
    }

    fn check_defer(&mut self, stmt: &'a Stmt, cursor: &mut Cursor<'a>) {
        let Stmt::DeferStmt(d) = stmt else {
            return;
        };
        if self.enabled(WslV5Check::Defer) {
            cursor.check = WslV5Check::Defer.as_str();
            let previous_node = cursor.previous_node();
            let previous_is_defer = matches!(previous_node, Some(Stmt::DeferStmt(_)));
            let previous_is_if = matches!(previous_node, Some(Stmt::IfStmt(_)));
            let saved = cursor.idx;
            let mut restore = false;
            'body: {
                if previous_is_if && self.number_of_statements_above(cursor) >= 2 {
                    restore = true;
                    cursor.previous();
                    cursor.previous();
                    if self.has_intersection(Some(stmt_ref(cursor.stmt())), Some(stmt_ref(stmt))) {
                        break 'body;
                    }
                }
                if previous_is_defer {
                    break 'body;
                }
                if let Expr::FuncLit(fl) = &*d.call.fun {
                    self.check_cuddling_block(stmt, &fl.body.list, &[], cursor);
                    break 'body;
                }
                self.check_cuddling(stmt, cursor, true);
            }
            if restore {
                cursor.idx = saved;
            }
        }
        // deferred
        self.check_newline_after(
            stmt.end(),
            stmt.end(),
            stmt,
            cursor,
            WslV5Check::AfterDefer,
            &|_, next, _| matches!(next, Stmt::DeferStmt(_)),
        );
    }

    /// `checkError`.
    fn check_error(
        &mut self,
        stmts_above: usize,
        if_stmt: &'a Stmt,
        previous_node: Option<&'a Stmt>,
        cursor: &mut Cursor<'a>,
    ) {
        if !self.enabled(WslV5Check::Err) {
            return;
        }
        if stmts_above > 0 {
            return;
        }
        if let Stmt::LabeledStmt(_) = cursor.stmt() {
            return;
        }

        let saved = cursor.idx;
        self.check_error_inner(if_stmt, previous_node, cursor);
        cursor.idx = saved;
    }

    fn check_error_inner(
        &mut self,
        if_stmt: &'a Stmt,
        previous_node: Option<&'a Stmt>,
        cursor: &mut Cursor<'a>,
    ) {
        let Some(err_ident) = self.is_err_not_nil_check(if_stmt) else {
            return;
        };

        let mut previous_idents: Vec<&'a str> = Vec::new();
        match previous_node {
            Some(Stmt::AssignStmt(a)) => {
                for lhs in &a.lhs {
                    previous_idents.extend(self.idents(Some(expr_ref(lhs)), true));
                }
            }
            Some(s @ Stmt::DeclStmt(_)) => {
                if let Some(g) = gen_decl_of(s) {
                    for spec in &g.specs {
                        if let Spec::ValueSpec(vs) = spec {
                            previous_idents.extend(vs.names.iter().map(|n| n.name.as_str()));
                        }
                    }
                }
            }
            _ => {}
        }

        if !idents_intersect(&[err_ident], &previous_idents) {
            return;
        }
        let Some(previous_node) = previous_node else {
            return;
        };

        cursor.check = WslV5Check::Err.as_str();

        let previous_end_line = self.line_for(previous_node.end());

        for cg in &self.comments {
            if cg.pos.0 >= if_stmt.pos().0 {
                break;
            }
            if cg.pos.0 < previous_node.end().0 || cg.end.0 > if_stmt.pos().0 {
                continue;
            }
            if self.line_for(cg.end) != previous_end_line {
                return;
            }
        }

        let if_line = self.line_for(if_stmt.pos());
        let (Some(remove_start), Some(remove_end)) =
            (self.line_start(previous_end_line + 1), self.line_start(if_line))
        else {
            return;
        };
        self.add_error_remove_newline(remove_start, remove_end, cursor.check);

        cursor.previous();

        if self.number_of_statements_above(cursor) > 0 {
            let insert = self.line_start_of(previous_node.pos());
            self.add_error(remove_start, insert, insert, MSG_ABOVE, cursor.check);
        }
    }

    fn check_expr_stmt(&mut self, stmt: &'a Stmt, cursor: &mut Cursor<'a>) {
        if self.enabled(WslV5Check::Expr) {
            cursor.check = WslV5Check::Expr.as_str();
            if !matches!(cursor.previous_node(), Some(Stmt::ExprStmt(_))) {
                self.check_cuddling(stmt, cursor, false);
            }
        }
        // deferred
        self.check_newline_after(
            stmt.end(),
            stmt.end(),
            stmt,
            cursor,
            WslV5Check::AfterExpr,
            &|w, next, _| match next {
                Stmt::ExprStmt(_) => true,
                Stmt::DeferStmt(_) => {
                    w.has_intersection(Some(stmt_ref(stmt)), Some(stmt_ref(next)))
                }
                _ => false,
            },
        );
    }

    fn check_go(&mut self, stmt: &'a Stmt, cursor: &mut Cursor<'a>) {
        let Stmt::GoStmt(g) = stmt else {
            return;
        };
        if self.enabled(WslV5Check::Go) {
            cursor.check = WslV5Check::Go.as_str();
            if !matches!(cursor.previous_node(), Some(Stmt::GoStmt(_))) {
                if let Expr::FuncLit(fl) = &*g.call.fun {
                    self.check_cuddling_block(stmt, &fl.body.list, &[], cursor);
                } else {
                    self.check_cuddling(stmt, cursor, true);
                }
            }
        }
        // deferred
        self.check_newline_after(
            stmt.end(),
            stmt.end(),
            stmt,
            cursor,
            WslV5Check::AfterGo,
            &|_, next, _| matches!(next, Stmt::GoStmt(_)),
        );
    }

    fn check_if(&mut self, stmt: &'a Stmt, i: &'a IfStmt, cursor: &mut Cursor<'a>, is_else: bool) {
        self.check_block(&i.body, cursor);

        match i.else_.as_deref() {
            Some(e @ Stmt::IfStmt(inner)) => self.check_if(e, inner, cursor, true),
            Some(Stmt::BlockStmt(b)) => self.check_block(b, cursor),
            _ => {}
        }

        if !is_else && self.enabled(WslV5Check::If) {
            cursor.check = WslV5Check::If.as_str();
            self.check_cuddling_block(stmt, &i.body.list, &[], cursor);
        } else if !is_else && self.enabled(WslV5Check::Err) {
            let previous_node = cursor.previous_node();
            let n = self.number_of_statements_above(cursor);
            self.check_error(n, stmt, previous_node, cursor);
        }
    }

    fn check_inc_dec(&mut self, stmt: &'a Stmt, cursor: &mut Cursor<'a>) {
        if !self.enabled(WslV5Check::IncDec) {
            return;
        }
        cursor.check = WslV5Check::IncDec.as_str();
        self.check_cuddling_without_intersection(stmt, cursor);
    }

    fn check_label(&mut self, stmt: &'a Stmt, cursor: &mut Cursor<'a>) {
        let Stmt::LabeledStmt(l) = stmt else {
            return;
        };
        if self.enabled(WslV5Check::Label) {
            cursor.check = WslV5Check::Label.as_str();
            if self.number_of_statements_above(cursor) != 0 {
                self.add_error_never_allow(stmt.pos(), cursor.check);
            }
        }
        // deferred
        self.check_stmt(&l.stmt, cursor);
    }

    fn check_return(&mut self, stmt: &'a Stmt, cursor: &mut Cursor<'a>) {
        if !self.enabled(WslV5Check::Return) {
            return;
        }
        cursor.check = WslV5Check::Return.as_str();
        if cursor.len() <= 1 {
            return;
        }
        if self.number_of_statements_above(cursor) == 0 {
            return;
        }
        let first = cursor.nth(0);
        if self.line_for(stmt.end()) - self.line_for(first.pos())
            < self.config.branch_max_lines as i64
        {
            return;
        }
        self.add_error_too_many_lines(stmt.pos(), cursor.check);
    }

    fn check_send(&mut self, stmt: &'a Stmt, cursor: &mut Cursor<'a>) {
        let Stmt::SendStmt(s) = stmt else {
            return;
        };
        if !self.enabled(WslV5Check::Send) {
            return;
        }
        cursor.check = WslV5Check::Send.as_str();
        // `ast.Inspect` keeps walking after a block: the last one wins.
        let mut stmts: &'a [Stmt] = &[];
        preorder_prune(expr_ref(&s.value), |n| {
            if let NodeRef::BlockStmt(b) = n {
                stmts = &b.list;
                return false;
            }
            true
        });
        self.check_cuddling_block(stmt, stmts, &[], cursor);
    }

    fn check_case_trailing_newline(&mut self, body: &'a [Stmt], cursor: &mut Cursor<'a>) {
        if body.is_empty() {
            return;
        }
        let saved = cursor.idx;
        if !cursor.next() {
            cursor.idx = saved;
            return;
        }
        let next_case_pos = match cursor.stmt() {
            Stmt::CaseClause(c) => c.case,
            Stmt::CommClause(c) => c.case,
            _ => {
                cursor.idx = saved;
                return;
            }
        };
        cursor.idx = saved;

        let first = &body[0];
        let last = &body[body.len() - 1];
        let total_lines = self.line_for(next_case_pos) - self.line_for(first.pos());
        if total_lines < self.config.case_max_lines as i64 {
            return;
        }

        let last_end_line = self.line_for(last.end());
        let next_case_line = self.line_for(next_case_pos);
        let next_case_col = self.column_for(next_case_pos);

        let mut last_or_comment_end = last.end();
        let mut next_or_left_comment = next_case_pos;
        let mut last_left_comment_end = NO_POS;

        for cg in &self.comments {
            if cg.pos.0 >= next_case_pos.0 {
                break;
            }
            if cg.end.0 <= last.end().0 {
                continue;
            }
            for c in &cg.list {
                let cl = self.line_for(c.pos);
                if cl <= last_end_line || cl >= next_case_line {
                    continue;
                }
                let col = self.column_for(c.pos);
                if col <= next_case_col {
                    if last_left_comment_end == NO_POS {
                        next_or_left_comment = c.pos;
                    }
                    last_left_comment_end = c.end;
                } else {
                    last_or_comment_end = c.end;
                }
            }
        }

        let last_or_comment_line = self.line_for(last_or_comment_end);
        let next_or_leading_line = self.line_for(next_or_left_comment);

        if last_left_comment_end != NO_POS {
            let last_leading_end_line = self.line_for(last_left_comment_end);
            if last_leading_end_line < next_case_line - 1 {
                if let (Some(s), Some(e)) =
                    (self.line_start(last_leading_end_line + 1), self.line_start(next_case_line))
                {
                    self.add_error_remove_newline(s, e, CHECK_CASE_TRAILING_NEWLINE);
                }
            }
        }

        if next_or_leading_line > last_or_comment_line + 1 {
            return;
        }

        let insert = self.line_start_of(next_or_left_comment);
        self.add_error(
            last_or_comment_end,
            insert,
            insert,
            MSG_BELOW,
            CHECK_CASE_TRAILING_NEWLINE,
        );
    }

    fn check_leading_newline(&mut self, start_pos: Pos, body: &'a [Stmt]) {
        if !self.enabled(WslV5Check::LeadingWhitespace) {
            return;
        }
        if body.is_empty() {
            return;
        }

        let check = WslV5Check::LeadingWhitespace.as_str();
        let open_line = self.line_for(start_pos);
        let first_stmt_pos = body[0].pos();
        let first_stmt_line = self.line_for(first_stmt_pos);

        let mut leading: Vec<(Pos, Pos)> = Vec::new();
        for cg in &self.comments {
            if cg.pos.0 >= first_stmt_pos.0 {
                break;
            }
            if cg.pos.0 > start_pos.0 {
                leading.push((cg.pos, cg.end));
            }
        }

        if leading.is_empty() {
            if first_stmt_line > open_line + 1 {
                if let (Some(s), Some(e)) =
                    (self.line_start(open_line + 1), self.line_start(first_stmt_line))
                {
                    self.add_error_remove_newline(s, e, check);
                }
            }
            return;
        }

        let mut first_content_line = first_stmt_line;
        let mut last_comment_end_line = open_line;
        for (p, e) in &leading {
            let start_line = self.line_for(*p);
            let end_line = self.line_for(*e);
            if start_line > open_line && start_line < first_content_line {
                first_content_line = start_line;
            }
            if end_line > last_comment_end_line {
                last_comment_end_line = end_line;
            }
        }

        if first_content_line > open_line + 1 {
            if let (Some(s), Some(e)) =
                (self.line_start(open_line + 1), self.line_start(first_content_line))
            {
                self.add_error_remove_newline(s, e, check);
            }
        }

        if last_comment_end_line > open_line && first_stmt_line > last_comment_end_line + 1 {
            if let (Some(s), Some(e)) =
                (self.line_start(last_comment_end_line + 1), self.line_start(first_stmt_line))
            {
                self.add_error_remove_newline(s, e, check);
            }
        }
    }

    fn check_trailing_newline(&mut self, body: &'a BlockStmt) {
        if !self.enabled(WslV5Check::TrailingWhitespace) {
            return;
        }
        let Some(last) = body.list.last() else {
            return;
        };
        if let Stmt::CaseClause(_) = last {
            return;
        }

        let mut last_content_pos = last.end();
        if let Stmt::LabeledStmt(l) = last {
            if let Stmt::EmptyStmt(_) = &*l.stmt {
                last_content_pos = last.pos();
            }
        }

        for cg in &self.comments {
            if cg.end.0 <= last_content_pos.0 {
                continue;
            }
            if cg.pos.0 >= body.rbrace.0 {
                break;
            }
            if cg.end.0 < body.rbrace.0 {
                last_content_pos = cg.end;
            }
        }

        let closing_line = self.line_for(body.rbrace);
        let last_content_line = self.line_for(last_content_pos);

        if closing_line > last_content_line + 1 {
            if let (Some(s), Some(e)) =
                (self.line_start(last_content_line + 1), self.line_start(closing_line))
            {
                self.add_error_remove_newline(s, e, WslV5Check::TrailingWhitespace.as_str());
            }
        }
    }

    /// `asGenDeclWithValueSpecs`.
    fn as_gen_decl_with_value_specs(&self, n: Option<&'a Stmt>) -> Option<&'a GenDecl> {
        let stmt = n?;
        let g = gen_decl_of(stmt)?;
        if !g.specs.iter().all(|s| matches!(s, Spec::ValueSpec(_))) {
            return None;
        }
        // A spec's `Doc` (inside the parentheses) or `Comment` (after it on its
        // line) lies on the declaration's lines; with no comment there, no
        // spec has either and the re-parse is not needed.
        let (first, last) = (self.line_for(stmt.pos()), self.line_for(stmt.end()));
        let near = self
            .comments
            .iter()
            .any(|cg| self.line_for(cg.pos) <= last && self.line_for(cg.end) >= first);
        if !near {
            return Some(g);
        }
        let commented = self.commented_specs.get_or_init(|| commented_specs(self.pass, self.ast_file));
        for spec in &g.specs {
            if let Spec::ValueSpec(vs) = spec {
                if commented.contains(&value_spec_pos(vs).0) {
                    return None;
                }
            }
        }
        Some(g)
    }

    /// `specs` as the comment-bearing re-parse has them, when a comment lies
    /// between `from` and `to`: `format.Node` prints the ones that hang on a
    /// struct's fields, and joining the declarations without them would delete
    /// them from the source.
    fn specs_with_comments(
        &self,
        specs: &[&Spec],
        from: Pos,
        to: Pos,
    ) -> Option<(Arc<guff::position::FileSet>, Vec<Spec>)> {
        if !self.comments.iter().any(|cg| from.0 <= cg.pos.0 && cg.pos.0 < to.0) {
            return None;
        }
        let r = self
            .reparsed
            .get_or_init(|| comments::reparse_with_comments(self.pass, self.ast_file))
            .as_ref()?;
        let mut twins: HashMap<i64, Spec> = HashMap::new();
        preorder_prune(NodeRef::File(&r.file), |n| {
            if let NodeRef::ValueSpec(vs) = n {
                let pos = r.rebase(value_spec_pos(vs)).0;
                if (from.0..to.0).contains(&pos) {
                    // The parser copies an ungrouped declaration's doc onto its
                    // spec; go/parser keeps it on the declaration. (A spec with
                    // comments of its own does not get here.)
                    let mut vs = vs.clone();
                    vs.doc = None;
                    vs.comment = None;
                    twins.insert(pos, Spec::ValueSpec(vs));
                }
            }
            true
        });
        let specs = specs
            .iter()
            .map(|s| match s {
                Spec::ValueSpec(vs) => twins.remove(&value_spec_pos(vs).0),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        Some((Arc::clone(&r.fset), specs))
    }

    fn maybe_group_decl(&mut self, stmt: &'a Stmt, cursor: &mut Cursor<'a>) -> bool {
        let Some(first) = self.as_gen_decl_with_value_specs(cursor.previous_node()) else {
            return false;
        };
        let first_pos = cursor.previous_node().map(|s| s.pos()).unwrap_or(NO_POS);
        let Some(current) = self.as_gen_decl_with_value_specs(Some(stmt)) else {
            return false;
        };
        if first.tok != current.tok {
            return false;
        }

        let mut specs: Vec<&'a Spec> = first.specs.iter().chain(current.specs.iter()).collect();
        let mut report: Vec<Pos> = vec![stmt.pos()];
        let mut last_end = stmt.end();

        loop {
            let Some(peeked) = cursor.next_node() else {
                break;
            };
            if self.line_for(last_end) < self.line_for(peeked.pos()) - 1 {
                break;
            }
            let Some(next) = self.as_gen_decl_with_value_specs(Some(peeked)) else {
                break;
            };
            if next.tok != first.tok {
                break;
            }
            cursor.next();
            specs.extend(next.specs.iter());
            report.push(peeked.pos());
            last_end = peeked.end();
        }

        let tok = first.tok.map(|t| t.to_string()).unwrap_or_default();
        let mut buf = format!("{tok} (\n").into_bytes();
        let twins = self.specs_with_comments(&specs, first_pos, last_end);
        for (i, spec) in specs.into_iter().enumerate() {
            let mut spec_buf = Vec::new();
            let (fset, spec) = match &twins {
                Some((fset, twins)) => (fset, &twins[i]),
                None => (self.pass.fset(), spec),
            };
            if format::node(&mut spec_buf, fset, PrintNode::Spec(spec)).is_err() {
                return false;
            }
            buf.extend_from_slice(&spec_buf);
            buf.push(b'\n');
        }
        buf.push(b')');
        let fix = String::from_utf8_lossy(&buf).into_owned();

        for p in report {
            self.add_error_with_message_and_fix(
                p,
                first_pos,
                last_end,
                format!("{MSG_ABOVE} (never cuddle {})", WslV5Check::Decl.as_str()),
                fix.clone(),
            );
        }
        true
    }

    fn maybe_check_block(
        &mut self,
        stmt: &'a Stmt,
        block: &'a BlockStmt,
        cursor: &mut Cursor<'a>,
        check: WslV5Check,
    ) {
        self.check_block(block, cursor);

        if self.enabled(check) {
            cursor.check = check.as_str();
            let (list, allowed): (&'a [Stmt], Vec<&'a str>) = match check {
                WslV5Check::Switch | WslV5Check::TypeSwitch | WslV5Check::Select => {
                    (&[], self.idents_from_case_arms(block))
                }
                _ => (&block.list, Vec::new()),
            };
            self.check_cuddling_block(stmt, list, &allowed, cursor);
        }
    }

    fn idents_from_case_arms(&self, body: &'a BlockStmt) -> Vec<&'a str> {
        let mut out: Vec<&'a str> = Vec::new();
        let mut add = |v: Vec<&'a str>| {
            for n in v {
                if !out.contains(&n) {
                    out.push(n);
                }
            }
        };
        for s in &body.list {
            match s {
                Stmt::CommClause(c) => add(self.stmt_idents(c.comm.as_deref(), true)),
                Stmt::CaseClause(c) => {
                    for e in &c.list {
                        add(self.idents(Some(expr_ref(e)), true));
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn comment_on_line_after(&self, node_end: Pos) -> Option<Pos> {
        let node_end_line = self.line_for(node_end);
        for cg in &self.comments {
            if cg.end.0 <= node_end.0 {
                continue;
            }
            let cl = self.line_for(cg.pos);
            if cl == node_end_line {
                continue;
            }
            if cl == node_end_line + 1 {
                return Some(cg.pos);
            }
            break;
        }
        None
    }

    fn is_lock_or_unlock(&self, current: &'a Stmt, previous: Option<&'a Stmt>) -> bool {
        if let Stmt::ExprStmt(_) = current {
            return has_selector_call(stmt_ref(current), &["Unlock", "RWUnlock"]);
        }
        if let Some(p) = previous {
            return has_selector_call(stmt_ref(p), &["Lock", "RWLock", "TryLock"]);
        }
        false
    }
}

fn universe_error(pass: &Pass<'_>) -> Option<TypeId> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    for oid in artifacts.objects.ids() {
        let ObjectData::TypeName(tn) = artifacts.objects.get(oid) else {
            continue;
        };
        if tn.name() != "error" {
            continue;
        }
        if oid.pkg(&artifacts.objects).is_some() {
            continue;
        }
        return tn.typ();
    }
    None
}

/// The node ids of identifiers `identsFromNode` filters out —
/// `isTypeOrPredeclConst` plus `*types.Nil` and `*types.PkgName`. An
/// identifier the checker never resolved is *kept*, as upstream keeps it.
fn ident_skip_set(pass: &Pass<'_>) -> HashSet<u32> {
    let mut skip = HashSet::new();
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref())
    else {
        return skip;
    };
    let objects = &artifacts.objects;
    let mut consider = |node: u32, obj: ObjectId| {
        let drop = match objects.get(obj) {
            ObjectData::TypeName(_) => true,
            ObjectData::Nil(_) => true,
            ObjectData::PkgName(_) => true,
            // `o.Parent() == types.Universe`: only the universe constants
            // (`true`, `false`, `iota`), not every named constant. guff gives
            // universe objects a parent scope too, so test for the package
            // instead — the universe constants are the only ones without one.
            ObjectData::Const(_) => obj.pkg(objects).is_none(),
            _ => false,
        };
        if drop {
            skip.insert(node);
        }
    };
    // `Uses` wins over `Defs` upstream; an ident is in at most one of them.
    for (node, obj) in &info.uses {
        consider(*node, *obj);
    }
    for (node, obj) in &info.defs {
        if info.uses.contains_key(node) {
            continue;
        }
        if let Some(obj) = obj {
            consider(*node, *obj);
        }
    }
    skip
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "wsl_v5 requires inspect analyzer".to_string())?;

    let options = pass
        .settings::<WslV5Options>("wsl_v5")
        .cloned()
        .unwrap_or_default();

    let skip = ident_skip_set(pass);
    let mut err_iface: Option<ErrIface> = None;
    let mut out: Vec<(Pos, Issue)> = Vec::new();

    {
        let pass_ref: &Pass<'_> = pass;
        for file in pass_ref.files() {
            let Some(pfile) = pass_ref.fset().file(file.pos()) else {
                continue;
            };
            if !pfile.name().ends_with(".go") {
                continue;
            }

            // Function bodies in `ast.Inspect` order: a FuncDecl's body, then
            // the function literals under it.
            let mut bodies: Vec<&BlockStmt> = Vec::new();
            preorder_prune(NodeRef::File(file), |n| {
                match n {
                    NodeRef::FuncDecl(f) => {
                        if let Some(b) = &f.body {
                            bodies.push(b);
                        }
                    }
                    NodeRef::FuncLit(f) => bodies.push(&f.body),
                    _ => {}
                }
                true
            });
            if bodies.is_empty() {
                continue;
            }

            let mut comments_out: Vec<CommentGroupPos> = Vec::new();
            for cg in comments::scanned_file_comments(pass_ref, file).unwrap_or_default() {
                let list: Vec<CommentPos> = cg
                    .list
                    .iter()
                    .map(|c| CommentPos { pos: c.slash, end: Pos(c.slash.0 + c.text.len() as i64) })
                    .collect();
                let (Some(f), Some(l)) = (list.first(), list.last()) else {
                    continue;
                };
                comments_out.push(CommentGroupPos { pos: f.pos, end: l.end, list });
            }

            let mut w = Wsl {
                pass: pass_ref,
                file: pfile,
                ast_file: file,
                comments: comments_out,
                commented_specs: OnceCell::new(),
                reparsed: OnceCell::new(),
                config: &options,
                skip: &skip,
                err_iface: &mut err_iface,
                issues: HashMap::new(),
                order: Vec::new(),
            };
            for b in bodies {
                let empty: &[Stmt] = &[];
                let mut c = Cursor::new(empty);
                w.check_block(b, &mut c);
            }
            let Wsl { mut issues, order, .. } = w;
            for k in order {
                if let Some(iss) = issues.remove(&k) {
                    out.push((Pos(k), iss));
                }
            }
        }
    }

    for (pos, iss) in out {
        pass.report(Diagnostic {
            pos: pos.0 as u32,
            message: iss.message,
            suggested_fixes: vec![SuggestedFix {
                message: String::new(),
                text_edits: iss
                    .fixes
                    .into_iter()
                    .map(|(s, e, t)| TextEdit {
                        pos: s.0 as u32,
                        end: e.0 as u32,
                        new_text: t,
                        // Every fix is a slice: `[]byte{}` (a removal),
                        // `[]byte("\n")` or a written buffer — never nil.
                        empty_non_nil: true,
                    })
                    .collect(),
            }],
            ..Diagnostic::default()
        });
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "wsl_v5",
        doc: "add or remove empty lines",
        url: "https://github.com/bombsimon/wsl",
        run: run as RunFn,
        run_despite_errors: true,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_checks_include_if_and_err() {
        let o = WslV5Options::default();
        assert!(o.checks.contains(&WslV5Check::If));
        assert!(o.checks.contains(&WslV5Check::Err));
        assert!(!o.checks.contains(&WslV5Check::AfterBlock));
        assert!(o.allow_first_in_block);
        assert!(!o.allow_whole_block);
        assert_eq!(o.branch_max_lines, 2);
        assert_eq!(o.cuddle_max_statements, 1);
    }

    /// The re-parse for `commented_specs` is skipped when no scanned comment
    /// group touches a declaration's lines (V9-115). Every declaration
    /// statement of the golden fixtures with a spec that has a `Doc` (grouped)
    /// or `Comment` in the comment-bearing parse must have one there.
    #[test]
    fn commented_specs_always_have_a_comment_on_their_lines() {
        use guff::parser::{parse_file, PARSE_COMMENTS};
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/testdata/wsl_v5-comment-scan");
        let mut checked = 0;
        let mut commented = 0;
        for name in ["decls.go", "linedir.go"] {
            let src = std::fs::read(dir.join(name)).unwrap();
            let fset = guff::FileSet::new();
            let f = parse_file(&fset, name, &src, PARSE_COMMENTS).unwrap();
            let pf = fset.file(f.package).unwrap();
            let line = |p: Pos| pf.line_for(p, false);
            let sset = guff::FileSet::new();
            let sfile = sset.add_file(name, sset.base(), src.len() as i64);
            let scanned: Vec<Vec<(i64, usize)>> = guff::scanner::comment_groups(&sfile, &src)
                .iter()
                .map(|g| g.iter().map(|c| (c.offset as i64, c.text.len())).collect())
                .collect();
            // The scan groups exactly as the parse does, comment by comment.
            let parsed: Vec<Vec<(i64, usize)>> = f
                .comments
                .iter()
                .map(|g| g.list.iter().map(|c| (pf.offset(c.slash), c.text.len())).collect())
                .collect();
            assert_eq!(scanned, parsed, "{name}");
            let groups: Vec<(i64, i64)> = scanned
                .iter()
                .map(|g| {
                    let (a, b) = (g[0], g[g.len() - 1]);
                    (line(pf.pos(a.0)), line(pf.pos(b.0 + b.1 as i64)))
                })
                .collect();
            preorder_prune(NodeRef::File(&f), |n| {
                if let NodeRef::DeclStmt(d) = n {
                    let Decl::GenDecl(g) = &d.decl else { return true };
                    checked += 1;
                    let grouped = g.lparen.is_valid();
                    let has = g.specs.iter().any(|s| match s {
                        Spec::ValueSpec(vs) => (grouped && vs.doc.is_some()) || vs.comment.is_some(),
                        _ => false,
                    });
                    if has {
                        commented += 1;
                        let (first, last) = (line(d.decl.pos()), line(d.decl.end()));
                        assert!(
                            groups.iter().any(|&(s, e)| s <= last && e >= first),
                            "{name}:{first}: commented spec with no comment on its lines"
                        );
                    }
                }
                true
            });
        }
        assert!(checked > 30 && commented >= 8, "checked {checked}, commented {commented}");
    }

    #[test]
    fn analyzer_name() {
        assert_eq!(analyzer().name, "wsl_v5");
    }
}
