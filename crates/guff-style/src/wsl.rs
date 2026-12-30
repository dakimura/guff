//! Port of [`github.com/bombsimon/wsl/v4`](https://github.com/bombsimon/wsl)
//! v4.7.0 (golangci-lint's deprecated `wsl`; [`crate::wsl_v5`] is v5).
//!
//! `wsl.go` translated function by function: which blocks are walked, what
//! `findLHS` / `findRHS` collect, the order of the cuddle rules, and the
//! leading / trailing whitespace checks with the comments in them. Upstream
//! keys its results by position, so a second report at one position only adds
//! its edit to the first ([`Wsl::add_error_range`]).
//!
//! Two places are not a translation:
//!
//! - Upstream builds an `ast.CommentMap` for every block and asks it what is
//!   attached to the first and the last statement. That answer nearly always
//!   follows from the lines involved ([`Wsl::leading_comments`],
//!   [`Wsl::last_comment_of`]); the map is built only where it does not
//!   ([`Wsl::needs_map`]).
//! - Upstream ranges over that map to collect the trailing comments of a
//!   block. With several, the order — and with it the edits — changes from
//!   run to run; here they are in source order, one of upstream's outcomes.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use guff::ast::{BlockStmt, CallExpr, CommentGroup, Decl, Expr, Spec, Stmt};
use guff::commentmap::{new_comment_map, CommentMap};
use guff::position::{File as PosFile, FileSet, Pos, NO_POS};
use guff::token::Token;
use guff::walk::{preorder_prune, stmt_ref, NodeRef};
use guff_analysis::comments;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};

use crate::options::WslOptions;

const REASON_ANON_SWITCH: &str = "anonymous switch statements should never be cuddled";
const REASON_APPEND: &str = "append only allowed to cuddle with appended value";
const REASON_ASSIGNS: &str = "assignments should only be cuddled with other assignments";
const REASON_BLOCK_END: &str = "block should not end with a whitespace (or comment)";
const REASON_BLOCK_START: &str = "block should not start with a whitespace";
const REASON_CASE_TOO_CUDDLY: &str = "case block should end with newline at this size";
const REASON_DEFER: &str =
    "defer statements should only be cuddled with expressions on same variable";
const REASON_EXPR_UNUSED: &str =
    "only cuddled expressions if assigning variable or using from line above";
const REASON_EXPR_BLOCK: &str = "expressions should not be cuddled with blocks";
const REASON_EXPR_DECL: &str = "expressions should not be cuddled with declarations or returns";
const REASON_FOR: &str =
    "for statements should only be cuddled with assignments used in the iteration";
const REASON_FOR_NO_COND: &str = "for statement without condition should never be cuddled";
const REASON_GO: &str = "go statements can only invoke functions assigned on line above";
const REASON_BRANCH: &str =
    "branch statements should not be cuddled if block has more than two lines";
const REASON_MUST_CUDDLE_ERR: &str =
    "if statements that check an error must be cuddled with the statement that assigned the error";
const REASON_DECL: &str = "declarations should never be cuddled";
const REASON_RETURN: &str =
    "return statements should not be cuddled if block has more than two lines";
const REASON_IF_ASSIGN: &str = "if statements should only be cuddled with assignments";
const REASON_IF_USED: &str =
    "if statements should only be cuddled with assignments used in the if statement itself";
const REASON_ONE_DEFER: &str = "only one cuddle assignment allowed before defer statement";
const REASON_ONE_FOR: &str = "only one cuddle assignment allowed before for statement";
const REASON_ONE_GO: &str = "only one cuddle assignment allowed before go statement";
const REASON_ONE_IF: &str = "only one cuddle assignment allowed before if statement";
const REASON_ONE_RANGE: &str = "only one cuddle assignment allowed before range statement";
const REASON_ONE_SWITCH: &str = "only one cuddle assignment allowed before switch statement";
const REASON_ONE_TYPE_SWITCH: &str =
    "only one cuddle assignment allowed before type switch statement";
const REASON_RANGE: &str = "ranges should only be cuddled with assignments used in the iteration";
const REASON_SHORT_DECL: &str =
    "short declaration should cuddle only with other short declarations";
const REASON_SWITCH: &str = "switch statements should only be cuddled with variables switched";
const REASON_TYPE_SWITCH: &str =
    "type switch statements should only be cuddled with variables switched";

/// `atLeastOneInListsMatch`.
fn overlap<A: AsRef<str>, B: AsRef<str>>(a: &[A], b: &[B]) -> bool {
    if a.len() * b.len() <= 256 {
        return a.iter().any(|x| b.iter().any(|y| x.as_ref() == y.as_ref()));
    }
    let set: HashSet<&str> = a.iter().map(AsRef::as_ref).collect();
    b.iter().any(|x| set.contains(x.as_ref()))
}

// ---- findLHS / findRHS -------------------------------------------------

fn lhs_of(s: &Stmt) -> Vec<&str> {
    let mut out = Vec::new();
    stmt_lhs(s, &mut out);
    out
}

fn rhs_of(s: &Stmt) -> Vec<&str> {
    let mut out = Vec::new();
    stmt_rhs(s, &mut out);
    out
}

/// `append(p.findLHS(n), p.findRHS(n)...)`.
fn both_of(s: &Stmt) -> Vec<&str> {
    let mut out = lhs_of(s);
    stmt_rhs(s, &mut out);
    out
}

/// The same for a function literal's body, `case *ast.BlockStmt` in both.
fn block_both(b: &BlockStmt) -> Vec<&str> {
    let mut out = Vec::new();
    for s in &b.list {
        stmt_lhs(s, &mut out);
    }
    for s in &b.list {
        stmt_rhs(s, &mut out);
    }
    out
}

fn stmt_lhs<'a>(s: &'a Stmt, out: &mut Vec<&'a str>) {
    match s {
        Stmt::IncDecStmt(i) => expr_lhs(&i.x, out),
        Stmt::AssignStmt(a) => a.lhs.iter().for_each(|e| expr_lhs(e, out)),
        Stmt::DeclStmt(d) => {
            if let Decl::GenDecl(g) = &d.decl {
                for sp in &g.specs {
                    if let Spec::ValueSpec(vs) = sp {
                        out.extend(vs.names.iter().map(|n| n.name.as_str()));
                    }
                }
            }
        }
        Stmt::BlockStmt(b) => b.list.iter().for_each(|s| stmt_lhs(s, out)),
        Stmt::IfStmt(i) => expr_lhs(&i.cond, out),
        Stmt::TypeSwitchStmt(t) => stmt_lhs(&t.assign, out),
        Stmt::SendStmt(s) => expr_lhs(&s.chan_, out),
        Stmt::ExprStmt(e) => expr_lhs(&e.x, out),
        _ => {}
    }
}

fn expr_lhs<'a>(e: &'a Expr, out: &mut Vec<&'a str>) {
    match e {
        Expr::Ident(i) => out.push(&i.name),
        Expr::BinaryExpr(b) => {
            expr_lhs(&b.x, out);
            expr_lhs(&b.y, out);
        }
        // `maybeX`: every other node with an `X` field that is not in the
        // "nothing to add" list (UnaryExpr and TypeAssertExpr are).
        Expr::ParenExpr(p) => expr_lhs(&p.x, out),
        Expr::SelectorExpr(s) => expr_lhs(&s.x, out),
        Expr::IndexExpr(i) => expr_lhs(&i.x, out),
        Expr::IndexListExpr(i) => expr_lhs(&i.x, out),
        Expr::SliceExpr(s) => expr_lhs(&s.x, out),
        Expr::StarExpr(s) => expr_lhs(&s.x, out),
        _ => {}
    }
}

fn stmt_rhs<'a>(s: &'a Stmt, out: &mut Vec<&'a str>) {
    match s {
        Stmt::AssignStmt(a) => a.rhs.iter().for_each(|e| expr_rhs(e, out)),
        Stmt::IfStmt(i) => {
            expr_rhs(&i.cond, out);
            if let Some(init) = &i.init {
                stmt_rhs(init, out);
            }
        }
        Stmt::TypeSwitchStmt(t) => stmt_rhs(&t.assign, out),
        Stmt::ReturnStmt(r) => r.results.iter().for_each(|e| expr_rhs(e, out)),
        Stmt::BlockStmt(b) => b.list.iter().for_each(|s| stmt_rhs(s, out)),
        Stmt::SwitchStmt(s) => {
            if let Some(tag) = &s.tag {
                expr_rhs(tag, out);
            }
        }
        Stmt::GoStmt(g) => call_rhs(&g.call, out),
        Stmt::DeferStmt(d) => call_rhs(&d.call, out),
        Stmt::ForStmt(f) => {
            if let Some(cond) = &f.cond {
                expr_rhs(cond, out);
            }
        }
        // `return p.findLHS(t.Value)`: LHS is upstream's.
        Stmt::SendStmt(s) => expr_lhs(&s.value, out),
        // `maybeX`.
        Stmt::ExprStmt(e) => expr_rhs(&e.x, out),
        Stmt::IncDecStmt(i) => expr_rhs(&i.x, out),
        Stmt::RangeStmt(r) => expr_rhs(&r.x, out),
        _ => {}
    }
}

fn call_rhs<'a>(c: &'a CallExpr, out: &mut Vec<&'a str>) {
    c.args.iter().for_each(|e| expr_rhs(e, out));
    expr_rhs(&c.fun, out);
}

fn expr_rhs<'a>(e: &'a Expr, out: &mut Vec<&'a str>) {
    match e {
        Expr::Ident(i) => out.push(&i.name),
        Expr::SelectorExpr(s) => {
            expr_rhs(&s.x, out);
            out.push(&s.sel.name);
        }
        Expr::CallExpr(c) => call_rhs(c, out),
        Expr::CompositeLit(c) => c.elts.iter().for_each(|e| expr_rhs(e, out)),
        Expr::BinaryExpr(b) => {
            expr_rhs(&b.x, out);
            expr_rhs(&b.y, out);
        }
        Expr::IndexExpr(i) => {
            expr_rhs(&i.index, out);
            expr_rhs(&i.x, out);
        }
        Expr::SliceExpr(s) => {
            expr_rhs(&s.x, out);
            if let Some(low) = &s.low {
                expr_rhs(low, out);
            }
            if let Some(high) = &s.high {
                expr_rhs(high, out);
            }
        }
        Expr::KeyValueExpr(kv) => {
            expr_rhs(&kv.key, out);
            expr_rhs(&kv.value, out);
        }
        // `maybeX`.
        Expr::ParenExpr(p) => expr_rhs(&p.x, out),
        Expr::IndexListExpr(i) => expr_rhs(&i.x, out),
        Expr::StarExpr(s) => expr_rhs(&s.x, out),
        Expr::TypeAssertExpr(t) => expr_rhs(&t.x, out),
        Expr::UnaryExpr(u) => expr_rhs(&u.x, out),
        _ => {}
    }
}

/// `findUsedVariablesInStatement`: every identifier under `s`.
fn idents_under(s: &Stmt) -> Vec<&str> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    preorder_prune(stmt_ref(s), |n| {
        if let NodeRef::Ident(i) = n {
            if seen.insert(i.name.as_str()) {
                out.push(i.name.as_str());
            }
        }
        true
    });
    out
}

// ---- findBlockStmt -----------------------------------------------------

fn stmt_blocks<'a>(s: &'a Stmt, out: &mut Vec<&'a BlockStmt>) {
    match s {
        Stmt::BlockStmt(b) => out.push(b),
        Stmt::AssignStmt(a) => a.rhs.iter().for_each(|e| expr_blocks(e, out)),
        Stmt::ExprStmt(e) => expr_blocks(&e.x, out),
        Stmt::ReturnStmt(r) => r.results.iter().for_each(|e| expr_blocks(e, out)),
        Stmt::DeferStmt(d) => call_blocks(&d.call, out),
        Stmt::GoStmt(g) => call_blocks(&g.call, out),
        Stmt::IfStmt(i) => {
            out.push(&i.body);
            if let Some(e) = &i.else_ {
                stmt_blocks(e, out);
            }
        }
        _ => {}
    }
}

fn call_blocks<'a>(c: &'a CallExpr, out: &mut Vec<&'a BlockStmt>) {
    expr_blocks(&c.fun, out);
    c.args.iter().for_each(|e| expr_blocks(e, out));
}

fn expr_blocks<'a>(e: &'a Expr, out: &mut Vec<&'a BlockStmt>) {
    match e {
        Expr::CallExpr(c) => call_blocks(c, out),
        Expr::FuncLit(f) => out.push(&f.body),
        _ => {}
    }
}

// ---- small predicates --------------------------------------------------

fn is_short_decl(s: &Stmt) -> bool {
    matches!(s, Stmt::AssignStmt(a) if a.tok == Some(Token::DEFINE))
}

fn is_assign_or_inc_dec(s: &Stmt) -> bool {
    matches!(s, Stmt::AssignStmt(_) | Stmt::IncDecStmt(_))
}

/// Whether `ast.Inspect` visits nothing under `s`.
fn is_leaf(s: &Stmt) -> bool {
    match s {
        Stmt::BadStmt(_) | Stmt::EmptyStmt(_) => true,
        Stmt::ReturnStmt(r) => r.results.is_empty(),
        Stmt::BranchStmt(b) => b.label.is_none(),
        Stmt::BlockStmt(b) => b.list.is_empty(),
        // `default:` with nothing under it.
        Stmt::CaseClause(c) => c.list.is_empty() && c.body.is_empty(),
        Stmt::CommClause(c) => c.comm.is_none() && c.body.is_empty(),
        _ => false,
    }
}

/// What `findLeadingAndTrailingWhitespaces` is called on: a block (`end` is
/// its `Rbrace`), or a case / comm clause (no `block`, no `end`).
struct Body<'a> {
    list: &'a [Stmt],
    start: Pos,
    end: Option<Pos>,
    block: Option<&'a BlockStmt>,
}

/// Where a comment group starts and ends.
type Span = (Pos, Pos);

fn span(c: &CommentGroup) -> Span {
    (c.pos(), c.end())
}

/// The comment map's entry for `s`.
fn entry(map: &CommentMap<'_>, s: &Stmt) -> Option<Vec<Span>> {
    Some(map.get(stmt_ref(s))?.iter().map(span).collect())
}

/// One entry of `processor.result`.
struct Report {
    pos: Pos,
    reason: &'static str,
    ranges: Vec<(Pos, Pos)>,
}

struct Wsl<'a> {
    fset: &'a Arc<FileSet>,
    file: Arc<PosFile>,
    config: &'a WslOptions,
    /// `file.Comments`, in source order.
    comments: &'a [CommentGroup],
    reports: Vec<Report>,
    by_pos: HashMap<Pos, usize>,
}

impl<'a> Wsl<'a> {
    /// `fileSet.Position(p).Line`: `//line` directives apply.
    fn line(&self, p: Pos) -> i64 {
        if p == NO_POS {
            return 0;
        }
        self.file.line_for(p, true)
    }

    fn start_line(&self, s: &Stmt) -> i64 {
        self.line(s.pos())
    }

    /// `nodeEnd`.
    fn end_line(&self, s: &Stmt) -> i64 {
        if let Stmt::LabeledStmt(l) = s {
            if matches!(*l.stmt, Stmt::EmptyStmt(_)) {
                return self.line(s.pos());
            }
        }
        self.line(s.end())
    }

    fn add_error_range(&mut self, at: Pos, start: Pos, end: Pos, reason: &'static str) {
        let reports = &mut self.reports;
        let i = *self.by_pos.entry(at).or_insert_with(|| {
            reports.push(Report { pos: at, reason, ranges: Vec::new() });
            reports.len() - 1
        });
        reports[i].ranges.push((start, end));
    }

    fn before(&mut self, s: &Stmt, reason: &'static str) {
        self.add_error_range(s.pos(), s.pos(), s.pos(), reason);
    }

    /// The comment groups that start at `from` or later.
    fn comments_from(&self, from: Pos) -> &'a [CommentGroup] {
        let i = self.comments.partition_point(|c| c.pos() < from);
        &self.comments[i..]
    }

    /// `parseBlockBody`.
    fn block_body(&mut self, name: Option<&str>, b: &'a BlockStmt) {
        self.whitespace(name, &Body { list: &b.list, start: b.lbrace, end: Some(b.rbrace), block: Some(b) }, None);
        self.statements(&b.list);
    }

    /// `firstBodyStatement`: walks the body of `list[i]`, and returns the
    /// statement a variable from the line above may be used in.
    fn first_body_statement(&mut self, i: usize, list: &'a [Stmt]) -> Option<&'a Stmt> {
        let (body, is_if) = match &list[i] {
            Stmt::IfStmt(s) => (&s.body, true),
            Stmt::ForStmt(s) => (&s.body, false),
            Stmt::RangeStmt(s) => (&s.body, false),
            Stmt::SwitchStmt(s) => (&s.body, false),
            Stmt::TypeSwitchStmt(s) => (&s.body, false),
            Stmt::SelectStmt(s) => (&s.body, false),
            Stmt::CaseClause(c) => {
                self.clause(c.colon, &c.body, list.get(i + 1));
                return None;
            }
            Stmt::CommClause(c) => {
                self.clause(c.colon, &c.body, list.get(i + 1));
                return None;
            }
            _ => return None,
        };
        // The bodies of an if / else-if chain were walked by `stmt_blocks`.
        if !is_if {
            self.block_body(None, body);
        }
        match body.list.first() {
            Some(Stmt::CaseClause(c)) if !c.body.is_empty() => c.body.first(),
            first => first,
        }
    }

    fn clause(&mut self, colon: Pos, body: &'a [Stmt], next: Option<&'a Stmt>) {
        self.whitespace(None, &Body { list: body, start: colon, end: None, block: None }, next);
        self.statements(body);
    }

    /// `nStatementsBefore`: the `n` statements above `list[i]` are cuddled.
    fn cuddled_before(&self, list: &[Stmt], i: usize, n: usize) -> bool {
        i >= n
            && (1..n).all(|j| self.start_line(&list[i - j]) - 1 == self.end_line(&list[i - j - 1]))
    }

    /// `parseBlockStatements`.
    fn statements(&mut self, list: &'a [Stmt]) {
        for (i, stmt) in list.iter().enumerate() {
            let mut blocks = Vec::new();
            stmt_blocks(stmt, &mut blocks);
            for b in blocks {
                self.block_body(None, b);
            }
            let first_in_body = self.first_body_statement(i, list);
            if i > 0 {
                self.cuddling(list, i, first_in_body);
            }
        }
    }

    /// The rest of `parseBlockStatements`' loop: `list[i]` against the
    /// statement above it.
    fn cuddling(&mut self, list: &'a [Stmt], i: usize, first_in_body: Option<&'a Stmt>) {
        let cfg = self.config;
        let (stmt, prev) = (&list[i], &list[i - 1]);
        let cuddled = self.end_line(prev) == self.start_line(stmt) - 1;
        if !cuddled {
            if !cfg.force_err_cuddling || self.start_line(prev) != self.end_line(prev) {
                return;
            }
            // Past here an uncuddled statement matters only to the error
            // check of an `if`; no other rule looks at one.
            if !matches!(stmt, Stmt::IfStmt(_)) {
                return;
            }
        }

        let multiline = cuddled && self.start_line(prev) != self.start_line(stmt) - 1;
        let (mut assigned_above, mut called_above) = (Vec::new(), Vec::new());
        if !multiline {
            assigned_above = lhs_of(prev);
            called_above = rhs_of(prev);
        } else if cfg.allow_multiline_assign && matches!(prev, Stmt::AssignStmt(_)) {
            assigned_above = lhs_of(prev);
        }

        let rhs = rhs_of(stmt);
        if overlap(&called_above, &cfg.allow_cuddle_with_calls)
            || overlap(&rhs, &cfg.allow_cuddle_with_rhs)
        {
            return;
        }
        let used_in_block = match first_in_body {
            None => Vec::new(),
            Some(_) if cfg.allow_cuddle_used_in_block => idents_under(stmt),
            Some(first) => both_of(first),
        };
        let both = both_of(stmt);
        let called_or_assigned_above: Vec<&str> =
            called_above.iter().chain(&assigned_above).copied().collect();

        if cfg.force_short_decl_cuddling && cuddled {
            self.short_decl_exclusive(prev, stmt);
        }

        // `isLastStatementInBlockOfOnlyTwoLines`.
        let two_lines =
            list.len() == 2 && i == 1 && self.end_line(stmt) - self.start_line(prev) <= 2;

        // `reportNewlineTwoLinesAbove`: when the assignment above is used
        // here and the one two lines above is not, break between those two.
        let one_cuddle = |w: &mut Self, reason: &'static str| {
            let used = |names: &[&str]| overlap(&both, names) || overlap(names, &used_in_block);
            let above = &list[i - 2];
            if used(&assigned_above)
                && !(matches!(above, Stmt::AssignStmt(_)) && used(&lhs_of(above)))
            {
                w.add_error_range(stmt.pos(), prev.pos(), prev.pos(), reason);
            } else {
                w.before(stmt, reason);
            }
        };

        match stmt {
            Stmt::IfStmt(t) => {
                if !cuddled {
                    // Only an error assigned by the statement above counts
                    // (https://github.com/bombsimon/wsl/issues/78).
                    let names = &cfg.error_variable_names;
                    let inline = t.init.as_deref().is_some_and(|s| overlap(&lhs_of(s), names));
                    if overlap(&both, names)
                        && matches!(prev, Stmt::AssignStmt(_))
                        && !inline
                        && overlap(&assigned_above, names)
                    {
                        self.add_error_range(
                            stmt.pos(),
                            prev.end(),
                            stmt.pos(),
                            REASON_MUST_CUDDLE_ERR,
                        );
                    }
                } else if assigned_above.is_empty() {
                    self.before(stmt, REASON_IF_ASSIGN);
                } else if self.cuddled_before(list, i, 2) {
                    one_cuddle(self, REASON_ONE_IF);
                } else if !overlap(&both, &assigned_above)
                    && !overlap(&assigned_above, &used_in_block)
                {
                    self.before(stmt, REASON_IF_USED);
                }
            }
            Stmt::ReturnStmt(_) => {
                if !two_lines {
                    self.before(stmt, REASON_RETURN);
                }
            }
            Stmt::BranchStmt(_) => {
                if !two_lines {
                    self.before(stmt, REASON_BRANCH);
                }
            }
            Stmt::AssignStmt(_) => {
                // `append` is the *last* name `findRHS` collects from
                // `x = append(x, y)`: a call's function comes after its
                // arguments.
                if rhs.last() == Some(&"append") {
                    if cfg.strict_append && !overlap(&called_or_assigned_above, &rhs) {
                        self.before(stmt, REASON_APPEND);
                    }
                    return;
                }
                if is_assign_or_inc_dec(prev)
                    || cfg.allow_assign_and_anything
                    || (matches!(prev, Stmt::DeclStmt(_)) && cfg.allow_cuddle_declarations)
                    || (cfg.allow_assign_and_call && overlap(&called_or_assigned_above, &both))
                {
                    return;
                }
                self.before(stmt, REASON_ASSIGNS);
            }
            Stmt::IncDecStmt(_) => {
                if !is_assign_or_inc_dec(prev) {
                    self.before(stmt, REASON_ASSIGNS);
                }
            }
            Stmt::DeclStmt(_) => {
                if !cfg.allow_cuddle_declarations {
                    self.before(stmt, REASON_DECL);
                }
            }
            Stmt::ExprStmt(_) => {
                match prev {
                    Stmt::DeclStmt(_) | Stmt::ReturnStmt(_) => {
                        if cfg.allow_assign_and_call && cfg.allow_cuddle_declarations {
                            return;
                        }
                        self.before(stmt, REASON_EXPR_DECL);
                    }
                    Stmt::IfStmt(_)
                    | Stmt::RangeStmt(_)
                    | Stmt::SwitchStmt(_)
                    | Stmt::TypeSwitchStmt(_)
                    | Stmt::ForStmt(_) => self.before(stmt, REASON_EXPR_BLOCK),
                    _ => {}
                }
                // No return above: a second reason at this position adds a
                // second edit to the first report.
                if cfg.allow_assign_and_call && overlap(&called_or_assigned_above, &both) {
                    return;
                }
                if !assigned_above.is_empty() && !overlap(&both, &assigned_above) {
                    self.before(stmt, REASON_EXPR_UNUSED);
                }
            }
            Stmt::RangeStmt(_) => {
                if self.cuddled_before(list, i, 2) {
                    one_cuddle(self, REASON_ONE_RANGE);
                } else if !overlap(&both, &assigned_above)
                    && !overlap(&assigned_above, &used_in_block)
                {
                    self.before(stmt, REASON_RANGE);
                }
            }
            Stmt::DeferStmt(t) => {
                if matches!(prev, Stmt::DeferStmt(_)) {
                    return;
                }
                if self.cuddled_before(list, i, 2) {
                    // Exactly three cuddled statements, and the defer uses
                    // something from the first of them.
                    let cuddled_after = list
                        .get(i + 1)
                        .is_some_and(|next| self.end_line(stmt) + 1 == self.start_line(next));
                    if !self.cuddled_before(list, i, 3)
                        && !cuddled_after
                        && overlap(&rhs, &both_of(&list[i - 2]))
                    {
                        return;
                    }
                    one_cuddle(self, REASON_ONE_DEFER);
                    return;
                }
                // `findRHS(previousStatement)`, so also a multi-line one.
                if overlap(&rhs, &rhs_of(prev)) {
                    return;
                }
                if let Expr::FuncLit(f) = &*t.call.fun {
                    if overlap(&assigned_above, &block_both(&f.body)) {
                        return;
                    }
                }
                if !overlap(&both, &assigned_above) {
                    self.before(stmt, REASON_DEFER);
                }
            }
            Stmt::ForStmt(_) => {
                if both.is_empty() && !cfg.allow_cuddle_used_in_block {
                    self.before(stmt, REASON_FOR_NO_COND);
                } else if self.cuddled_before(list, i, 2) {
                    one_cuddle(self, REASON_ONE_FOR);
                } else if !overlap(&both, &assigned_above)
                    && !overlap(&assigned_above, &used_in_block)
                {
                    self.before(stmt, REASON_FOR);
                }
            }
            Stmt::GoStmt(t) => {
                if matches!(prev, Stmt::GoStmt(_)) {
                    return;
                }
                if self.cuddled_before(list, i, 2) {
                    one_cuddle(self, REASON_ONE_GO);
                    return;
                }
                match &*t.call.fun {
                    Expr::SelectorExpr(c) => {
                        let mut names = Vec::new();
                        expr_lhs(&c.x, &mut names);
                        expr_rhs(&c.x, &mut names);
                        if overlap(&called_above, &names) {
                            return;
                        }
                    }
                    Expr::FuncLit(f) => {
                        if overlap(&assigned_above, &block_both(&f.body)) {
                            return;
                        }
                    }
                    _ => {}
                }
                if !overlap(&both, &assigned_above) {
                    self.before(stmt, REASON_GO);
                }
            }
            Stmt::SwitchStmt(_) => {
                if self.cuddled_before(list, i, 2) {
                    one_cuddle(self, REASON_ONE_SWITCH);
                } else if both.is_empty() {
                    if !cfg.allow_cuddle_used_in_block {
                        self.before(stmt, REASON_ANON_SWITCH);
                    }
                } else if !overlap(&both, &assigned_above) {
                    self.before(stmt, REASON_SWITCH);
                }
            }
            Stmt::TypeSwitchStmt(_) => {
                if self.cuddled_before(list, i, 2) {
                    one_cuddle(self, REASON_ONE_TYPE_SWITCH);
                } else if !overlap(&rhs, &assigned_above)
                    && !overlap(&assigned_above, &used_in_block)
                {
                    self.before(stmt, REASON_TYPE_SWITCH);
                }
            }
            _ => {}
        }
    }

    /// The `ForceExclusiveShortDeclarations` rule.
    fn short_decl_exclusive(&mut self, prev: &Stmt, stmt: &Stmt) {
        match (is_short_decl(prev), is_short_decl(stmt)) {
            (false, true) => {
                // Break after the last comment between the two, if any.
                let at = self
                    .comments_from(Pos(prev.end().0 + 1))
                    .iter()
                    .take_while(|c| c.end() < stmt.pos())
                    .last()
                    .map_or(prev.end(), CommentGroup::end);
                self.add_error_range(stmt.pos(), at, at, REASON_SHORT_DECL);
            }
            (true, false) => {
                self.add_error_range(prev.pos(), stmt.pos(), stmt.pos(), REASON_SHORT_DECL);
            }
            _ => {}
        }
    }

    /// Whether the comments of a block are attached in a way the lines alone
    /// do not tell. `NewCommentMap` gives a comment above the first statement
    /// to the *block* when it is on the line the block ends on, and the first
    /// statement's entry may hold a comment that follows the statement on the
    /// line of the `{`. gofmt leaves neither. With a `//line` directive the
    /// lines are in no order at all.
    fn needs_map(&self, first: Pos, start: Pos, rbrace: Pos) -> bool {
        if self.file.has_line_directives() {
            return true;
        }
        let (start_line, end_line) = (self.line(start), self.line(rbrace));
        let inside = self.comments_from(Pos(start.0 + 1));
        let after = inside.partition_point(|c| c.pos() < first);
        inside[..after].last().is_some_and(|c| self.line(c.pos()) == end_line)
            || inside.get(after).is_some_and(|c| self.line(c.end()) == start_line)
    }

    /// `firstStatementCommentGroups`: the first statement's entry in the
    /// comment map or, in a clause (and when there is no entry), every comment
    /// of the body that ends *before* the statement.
    ///
    /// Without a map, the entry of a block's first statement starts with every
    /// comment above it: `NewCommentMap` hands a comment that ends at or before
    /// the next node to that node, so `/* c */stmt` counts too. What else is in
    /// the entry does not matter then.
    fn leading_comments(&self, body: &Body<'_>, map: Option<&CommentMap<'_>>) -> Vec<Span> {
        if let Some(entry) = map.and_then(|m| entry(m, &body.list[0])) {
            return entry;
        }
        let first = body.list[0].pos();
        let tight = body.end.is_some() && map.is_none();
        self.comments_from(Pos(body.start.0 + 1))
            .iter()
            .take_while(|c| c.pos() < first)
            .filter(|c| c.end() < first || (tight && c.end() == first))
            .map(span)
            .collect()
    }

    /// `c[len(c)-1]` of the comment map's entry for `last`, the last
    /// statement of the block that ends at `rbrace` — if it lies between the
    /// two, which is all upstream uses it for.
    ///
    /// `NewCommentMap` hands a comment after `last` to `last` when it starts
    /// on the line `last` ends on or on the next one, and to the last node
    /// *visited* otherwise: `last` itself when it has no children. The same
    /// goes for the comments after the block, with the block in the place of
    /// `last`; one of those in the entry hides the comments inside.
    fn last_comment_of(
        &self,
        last: &Stmt,
        rbrace: Pos,
        map: Option<&CommentMap<'_>>,
    ) -> Option<Span> {
        if let Some(map) = map {
            let c = *entry(map, last)?.last()?;
            return (c.0 > last.end() && c.0 <= rbrace).then_some(c);
        }
        let leaf = is_leaf(last);
        let near = |c: &CommentGroup, line: i64| (line..=line + 1).contains(&self.line(c.pos()));
        if leaf {
            let close = self.line(rbrace);
            if self.comments_from(rbrace).iter().rev().any(|c| !near(c, close)) {
                return None;
            }
        }
        let end = self.line(last.end());
        self.comments_from(Pos(last.end().0 + 1))
            .iter()
            .take_while(|c| c.pos() < rbrace)
            .filter(|c| leaf || near(c, end))
            .last()
            .map(span)
    }

    /// `findLeadingAndTrailingWhitespaces`.
    fn whitespace(&mut self, name: Option<&str>, body: &Body<'a>, next: Option<&'a Stmt>) {
        let (Some(first), Some(last)) = (body.list.first(), body.list.last()) else {
            return;
        };
        let mut start_line = self.line(body.start);
        if start_line == body.end.map_or(0, |e| self.line(e)) {
            return;
        }

        // The comments above the block have no part in how the rest is
        // attached.
        let map = body
            .block
            .filter(|b| self.needs_map(first.pos(), b.lbrace, b.rbrace))
            .map(|b| {
                new_comment_map(self.fset, NodeRef::BlockStmt(b), self.comments_from(b.lbrace))
            });

        let mut opening = Pos(body.start.0 + 1);
        let mut leading: Option<Span> = None;
        for c in self.leading_comments(body, map.as_ref()) {
            // A comment on the line of the `{` is not a leading one. Upstream
            // asks this before it asks whether the comment is a leading one at
            // all: `{ stmt // c` moves `opening` past the statement.
            if self.line(c.1) == start_line {
                opening = c.1;
                continue;
            }
            if c.0 > first.pos() {
                break;
            }
            match leading {
                None => {
                    if self.line(c.0) - 1 != start_line {
                        self.add_error_range(opening, opening, c.0, REASON_BLOCK_START);
                    }
                }
                // `+ 1`, not `- 1`: upstream's comparison, true of any two
                // groups in source order.
                Some(l) => {
                    if !self.config.allow_separated_leading_comment
                        && self.line(c.0) + 1 != self.line(l.1)
                    {
                        self.add_error_range(opening, l.1, c.0, REASON_BLOCK_START);
                    }
                }
            }
            leading = Some(c);
        }

        let mut last_node_end = opening;
        if let Some(l) = leading {
            last_node_end = l.1;
            start_line = self.line(l.1);
        }
        if self.start_line(first) - 1 != start_line {
            self.add_error_range(opening, last_node_end, first.pos(), REASON_BLOCK_START);
        }

        match body.end {
            Some(rbrace) => self.block_end(name, last, rbrace, map.as_ref()),
            None => self.clause_end(last, next, start_line),
        }
    }

    fn block_end(
        &mut self,
        name: Option<&str>,
        last: &Stmt,
        rbrace: Pos,
        map: Option<&CommentMap<'_>>,
    ) {
        // An example function has to end with a comment.
        if name.is_some_and(|n| n.starts_with("Example")) {
            return;
        }
        // The end of `lastNode`, as a position and as `nodeEnd`'s line.
        let (mut end, mut end_line) = match self.last_comment_of(last, rbrace, map) {
            Some(c) => (c.1, self.line(c.1)),
            None => (last.end(), self.end_line(last)),
        };
        for c in self.comments_from(end).iter().take_while(|c| c.pos() < rbrace) {
            if self.line(c.pos()) - end_line > 1 {
                self.add_error_range(rbrace, end, c.pos(), REASON_BLOCK_END);
            }
            (end, end_line) = (c.end(), self.line(c.end()));
        }
        if !self.config.allow_trailing_comment
            && self.line(Pos(rbrace.0 + 1)) - 1 != self.end_line(last)
        {
            self.add_error_range(rbrace, end, rbrace, REASON_BLOCK_END);
        }
    }

    /// `ForceCaseTrailingWhitespaceLimit`: a clause of that many lines has to
    /// be followed by an empty one.
    fn clause_end(&mut self, last: &Stmt, next: Option<&Stmt>, start_line: i64) {
        let limit = self.config.force_case_trailing_whitespace;
        let Some(next) = next.filter(|_| limit != 0) else {
            return;
        };
        let closing = self
            .comments_from(Pos(last.end().0 + 1))
            .iter()
            .take_while(|c| c.end() < next.pos())
            .last();
        let (pos, end, end_line) = match closing {
            Some(c) => (c.pos(), c.end(), self.line(c.end())),
            None => (last.pos(), last.end(), self.end_line(last)),
        };
        if end_line - start_line >= limit && end_line + 1 == self.start_line(next) {
            self.add_error_range(pos, end, end, REASON_CASE_TOO_CUDDLY);
        }
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let options = pass.settings::<WslOptions>("wsl").cloned().unwrap_or_default();

    let mut reports: Vec<Report> = Vec::new();
    for file in pass.files() {
        let Some(pos_file) = pass.fset().file(file.pos()) else {
            continue;
        };
        // cgo's generated files are not `.go` files.
        if !pos_file.name().ends_with(".go") {
            continue;
        }
        if !file.decls.iter().any(|d| matches!(d, Decl::FuncDecl(f) if f.body.is_some())) {
            continue;
        }
        let comments = comments::scanned_file_comments(pass, file).unwrap_or_default();
        let mut w = Wsl {
            fset: pass.fset(),
            file: pos_file,
            config: &options,
            comments: &comments,
            reports: Vec::new(),
            by_pos: HashMap::new(),
        };
        for decl in &file.decls {
            if let Decl::FuncDecl(f) = decl {
                if let Some(body) = &f.body {
                    w.block_body(Some(&f.name.name), body);
                }
            }
        }
        reports.append(&mut w.reports);
    }

    for r in reports {
        pass.report(Diagnostic {
            pos: r.pos.0 as u32,
            message: r.reason.into(),
            suggested_fixes: vec![SuggestedFix {
                message: String::new(),
                text_edits: r
                    .ranges
                    .into_iter()
                    .map(|(from, to)| TextEdit {
                        pos: from.0 as u32,
                        end: to.0 as u32,
                        new_text: "\n".into(),
                        empty_non_nil: false,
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
        name: "wsl",
        doc: "add or remove empty lines",
        url: "https://github.com/bombsimon/wsl",
        run: run as RunFn,
        run_despite_errors: true,
        requires: vec![],
        fact_types: vec![],
    })
}
