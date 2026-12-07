//! Port of [`github.com/alexkohler/prealloc`](https://github.com/alexkohler/prealloc)
//! v1.1.0 (golangci-lint wrapper in `pkg/golinters/prealloc`).
//!
//! Defaults match golangci-lint: `simple=true`, `range-loops=true`, `for-loops=false`.
//!
//! The visitor is a statement-order walk that mirrors upstream's `ast.Walk`
//! exactly, because the decision to report is carried in mutable per-declaration
//! state (`exclude` / `hasReturn` / `level` / `detached`) that is only sound if
//! nodes are visited in the same order. An earlier approximation that just
//! looked for `append` inside range bodies reported four grafana slices that
//! upstream skips: a slice appended one block deeper than its declaration, a
//! range over a channel, and two ranges over `iter.Seq2` functions.
//!
//! Capacity expressions are built as [`Cap`] rather than as AST nodes, and
//! rendered with go/printer's binary-operator spacing rules so the message text
//! matches golangci-lint's.
//!

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::OnceLock;

use guff::ast::{
    AssignStmt, BlockStmt, CallExpr, Decl, Expr, ForStmt, GenDecl, RangeStmt, Spec, Stmt,
};
use guff::token::Token;
use guff_analysis::passes::inspect;
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_types::arena::TypeData;
use guff_types::TypeId;

use crate::options::PreallocOptions;

// ---------------------------------------------------------------------------
// Capacity expressions
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Op {
    Add,
    Sub,
    Mul,
    Quo,
}

impl Op {
    fn prec(self) -> u8 {
        match self {
            Op::Add | Op::Sub => 4,
            Op::Mul | Op::Quo => 5,
        }
    }

    fn text(self) -> &'static str {
        match self {
            Op::Add => "+",
            Op::Sub => "-",
            Op::Mul => "*",
            Op::Quo => "/",
        }
    }
}

/// An expression lifted verbatim out of the source.
#[derive(Debug)]
struct Leaf {
    /// Rendered Go source, used in the diagnostic message.
    ///
    /// Rendered at depth 1, which is right when the leaf *is* the capacity and
    /// wrong when it ends up nested under an operator of lower precedence —
    /// `go/printer` drops the blanks around a `/` inside a `+`, and the leaf
    /// cannot know that at construction. [`Self::expr`] is re-rendered at the
    /// depth it turns out to sit at; `text` stays as the identity used for
    /// comparison and for `subs`.
    text: String,
    /// The expression this leaf was built from, when there was one.
    expr: Option<Expr>,
    /// Identifier names reachable per upstream's `hasVarReference` (which skips
    /// selector fields, callee names, and composite-literal keys).
    refs: HashSet<String>,
    /// Rendered text of every sub-expression, used for `hasAny` against the
    /// loop variables.
    subs: HashSet<String>,
    /// Constant value per upstream's `intValue`, if any.
    int: Option<i64>,
}

#[derive(Clone, Debug)]
enum Cap {
    Int(i64),
    Leaf(Rc<Leaf>),
    Bin(Rc<Cap>, Op, Rc<Cap>),
    Neg(Rc<Cap>),
    Len(Rc<Cap>),
    /// `min(…)` / `max(…)`, built by [`for_loop_upper_bound`] when a three-clause
    /// loop bounds its counter with `&&` / `||`.
    Call(&'static str, Vec<Cap>),
}

impl Cap {
    fn int_value(&self) -> Option<i64> {
        match self {
            Cap::Int(n) => Some(*n),
            Cap::Leaf(l) => l.int,
            Cap::Neg(x) => x.int_value().map(|n| -n),
            _ => None,
        }
    }

    fn refs_name(&self, name: &str) -> bool {
        match self {
            Cap::Int(_) => false,
            Cap::Leaf(l) => l.refs.contains(name),
            Cap::Bin(x, _, y) => x.refs_name(name) || y.refs_name(name),
            Cap::Neg(x) | Cap::Len(x) => x.refs_name(name),
            Cap::Call(_, args) => args.iter().any(|a| a.refs_name(name)),
        }
    }

    fn mentions_any(&self, texts: &[String]) -> bool {
        match self {
            Cap::Int(_) => false,
            Cap::Leaf(l) => texts.iter().any(|t| l.subs.contains(t)),
            Cap::Bin(x, _, y) => x.mentions_any(texts) || y.mentions_any(texts),
            Cap::Neg(x) | Cap::Len(x) => x.mentions_any(texts),
            Cap::Call(_, args) => args.iter().any(|a| a.mentions_any(texts)),
        }
    }
}

fn cap_int(n: i64) -> Option<Cap> {
    Some(Cap::Int(n))
}

/// `addIntExpr`.
fn add_cap(x: Option<Cap>, y: Option<Cap>) -> Option<Cap> {
    let (x, y) = (x?, y?);
    let (xi, yi) = (x.int_value(), y.int_value());
    if let (Some(a), Some(b)) = (xi, yi) {
        return cap_int(a + b);
    }
    if let Some(a) = xi {
        if a == 0 {
            return Some(y);
        }
        if a < 0 {
            return Some(Cap::Bin(Rc::new(y), Op::Sub, Rc::new(Cap::Int(-a))));
        }
    }
    if let Some(b) = yi {
        if b == 0 {
            return Some(x);
        }
        if b < 0 {
            return Some(Cap::Bin(Rc::new(x), Op::Sub, Rc::new(Cap::Int(-b))));
        }
    }
    if let Cap::Neg(inner) = &y {
        return Some(Cap::Bin(Rc::new(x), Op::Sub, inner.clone()));
    }
    Some(Cap::Bin(Rc::new(x), Op::Add, Rc::new(y)))
}

/// `subIntExpr`.
fn sub_cap(x: Option<Cap>, y: Option<Cap>) -> Option<Cap> {
    let y = y?;
    if let Some(Cap::Bin(lhs, Op::Add, rhs)) = x.as_ref() {
        if cap_eq(rhs, &y) {
            return Some((**lhs).clone());
        }
        if cap_eq(lhs, &y) {
            return Some((**rhs).clone());
        }
    }
    let neg = match &y {
        Cap::Neg(inner) => (**inner).clone(),
        other => Cap::Neg(Rc::new(other.clone())),
    };
    add_cap(x, Some(neg))
}

/// `incIntExpr`.
fn inc_cap(x: Option<Cap>) -> Option<Cap> {
    let x = x?;
    if let Some(n) = x.int_value() {
        return cap_int(n + 1);
    }
    if let Cap::Bin(lhs, Op::Sub, rhs) = &x {
        if rhs.int_value() == Some(1) {
            return Some((**lhs).clone());
        }
    }
    Some(Cap::Bin(Rc::new(x), Op::Add, Rc::new(Cap::Int(1))))
}

/// `divIntExpr`. The `bool` is upstream's `rounded` flag: an integer division
/// that may truncate, so the caller adds one to the capacity.
fn div_cap(x: Option<Cap>, y: Option<Cap>) -> (Option<Cap>, bool) {
    let (Some(x), Some(y)) = (x, y) else {
        return (None, false);
    };
    let (xi, yi) = (x.int_value(), y.int_value());
    if let (Some(a), Some(b)) = (xi, yi) {
        if b == 0 {
            return (None, false);
        }
        return (cap_int(a / b), a % b != 0);
    }
    if yi == Some(0) {
        return (None, false);
    }
    if xi == Some(0) || yi == Some(1) {
        return (Some(x), false);
    }
    (Some(Cap::Bin(Rc::new(x), Op::Quo, Rc::new(y))), true)
}

/// `mulIntExpr`.
fn mul_cap(x: Option<Cap>, y: Option<Cap>) -> Option<Cap> {
    let (x, y) = (x?, y?);
    let (xi, yi) = (x.int_value(), y.int_value());
    if let (Some(a), Some(b)) = (xi, yi) {
        return cap_int(a * b);
    }
    if let Some(a) = xi {
        if a == 0 {
            return cap_int(0);
        }
        if a == 1 {
            return Some(y);
        }
    }
    if let Some(b) = yi {
        if b == 0 {
            return cap_int(0);
        }
        if b == 1 {
            return Some(x);
        }
    }
    Some(Cap::Bin(Rc::new(x), Op::Mul, Rc::new(y)))
}

/// Structural equality, standing in for upstream's `exprEqual`.
fn cap_eq(a: &Cap, b: &Cap) -> bool {
    match (a, b) {
        (Cap::Int(x), Cap::Int(y)) => x == y,
        (Cap::Leaf(x), Cap::Leaf(y)) => x.text == y.text,
        // `intExpr(n)` is a `*ast.BasicLit`, and `basicLitEqual` compares it
        // with a source literal by kind and spelling: `i <= n/2` from `i := 1`
        // cancels to `n / 2`.
        (Cap::Int(n), Cap::Leaf(l)) | (Cap::Leaf(l), Cap::Int(n)) => {
            matches!(&l.expr, Some(Expr::BasicLit(lit)) if lit.kind == Some(Token::INT) && lit.value == n.to_string())
        }
        (Cap::Bin(ax, ao, ay), Cap::Bin(bx, bo, by)) => {
            ao == bo
                && ((cap_eq(ax, bx) && cap_eq(ay, by))
                    // ADD and MUL are commutative (upstream `binaryExprEqual`).
                    || (matches!(ao, Op::Add | Op::Mul)
                        && cap_eq(ax, by)
                        && cap_eq(ay, bx)))
        }
        (Cap::Neg(x), Cap::Neg(y)) | (Cap::Len(x), Cap::Len(y)) => cap_eq(x, y),
        (Cap::Call(af, ax), Cap::Call(bf, bx)) => {
            af == bf && ax.len() == bx.len() && ax.iter().zip(bx).all(|(a, b)| cap_eq(a, b))
        }
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// Rendering (go/printer spacing rules)
// ---------------------------------------------------------------------------

/// `go/printer.walkBinary` — whether the tree contains precedence-4 and/or
/// precedence-5 operators below `cap`, stopping where parentheses are inserted.
///
/// The third value is `maxProblem`: `x - -y` keeps its blanks so it does not
/// read as a decrement (a [`Cap::Neg`] is always a unary minus).
fn walk_binary(x: &Cap, op: Op, y: &Cap, self_op: Op) -> (bool, bool, u8) {
    let mut has4 = self_op.prec() == 4;
    let mut has5 = self_op.prec() == 5;
    let mut problem = 0;
    let _ = op;
    match x {
        Cap::Bin(lx, lo, ly) if lo.prec() >= self_op.prec() => {
            let (a, b, m) = walk_binary(lx, *lo, ly, *lo);
            has4 |= a;
            has5 |= b;
            problem = problem.max(m);
        }
        // An operator `leaf` does not lift (`|`, `%`, `<<`, …) is still a
        // binary expression to go/printer.
        Cap::Leaf(l) => {
            if let Some(Expr::BinaryExpr(lb)) = &l.expr {
                if lb.op.precedence() as u8 >= self_op.prec() {
                    let (a, b, m) = expr_walk_binary(lb);
                    has4 |= a;
                    has5 |= b;
                    problem = problem.max(m as u8);
                }
            }
        }
        _ => {}
    }
    match y {
        Cap::Bin(rx, ro, ry) if ro.prec() > self_op.prec() => {
            let (a, b, m) = walk_binary(rx, *ro, ry, *ro);
            has4 |= a;
            has5 |= b;
            problem = problem.max(m);
        }
        Cap::Neg(_) if self_op == Op::Sub => problem = problem.max(4),
        Cap::Leaf(l) => match &l.expr {
            Some(Expr::BinaryExpr(rb)) if rb.op.precedence() as u8 > self_op.prec() => {
                let (a, b, m) = expr_walk_binary(rb);
                has4 |= a;
                has5 |= b;
                problem = problem.max(m as u8);
            }
            // `n / *step` must not open a comment; `a + +b` must not read as
            // an increment.
            Some(Expr::StarExpr(_)) if self_op == Op::Quo => problem = 5,
            Some(Expr::UnaryExpr(u)) if u.op == Token::ADD && self_op == Op::Add => {
                problem = problem.max(4)
            }
            _ => {}
        },
        _ => {}
    }
    (has4, has5, problem)
}

/// `go/printer.cutoff`.
fn cutoff(x: &Cap, op: Op, y: &Cap, depth: u32) -> u8 {
    let (has4, has5, problem) = walk_binary(x, op, y, op);
    if problem > 0 {
        return problem + 1;
    }
    if has4 && has5 {
        return if depth == 1 { 5 } else { 4 };
    }
    if depth == 1 {
        return 6;
    }
    4
}

fn render(cap: &Cap) -> String {
    let mut out = String::new();
    render1(cap, 0, 1, &mut out);
    out
}

fn render1(cap: &Cap, prec1: u8, depth: u32, out: &mut String) {
    match cap {
        Cap::Int(n) => out.push_str(&n.to_string()),
        Cap::Leaf(l) => match &l.expr {
            // `binaryExpr`'s `prec < prec1` parentheses: `2 * (n | m)`.
            Some(e @ Expr::BinaryExpr(b)) if (b.op.precedence() as u8) < prec1 => {
                out.push('(');
                render_expr1(e, reduce_depth(depth as i32), out);
                out.push(')');
            }
            Some(e) => render_expr1(e, depth as i32, out),
            None => out.push_str(&l.text),
        },
        // go/printer passes a call's depth on to its arguments, one deeper
        // when there is more than one: `min(n-1, m)`, `len(s)`.
        Cap::Len(x) => {
            out.push_str("len(");
            render1(x, 0, depth, out);
            out.push(')');
        }
        Cap::Call(fun, args) => {
            out.push_str(fun);
            out.push('(');
            let adepth = if args.len() > 1 { depth + 1 } else { depth };
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                render1(a, 0, adepth, out);
            }
            out.push(')');
        }
        Cap::Neg(x) => {
            out.push('-');
            // Unary operands print at precedence 6, at the same depth. The
            // printer never lets two `-` tokens touch: `- -n`.
            let mut inner = String::new();
            render1(x, 6, depth, &mut inner);
            if inner.starts_with('-') {
                out.push(' ');
            }
            out.push_str(&inner);
        }
        Cap::Bin(x, op, y) => {
            let prec = op.prec();
            if prec < prec1 {
                out.push('(');
                render1(cap, 0, depth.saturating_sub(1).max(1), out);
                out.push(')');
                return;
            }
            let print_blank = prec < cutoff(x, *op, y, depth);
            // `diffPrec`: an operand of the same precedence keeps the depth.
            let ldepth = match x.as_ref() {
                Cap::Bin(_, lop, _) if lop.prec() == prec => depth,
                Cap::Leaf(l)
                    if matches!(&l.expr, Some(Expr::BinaryExpr(b)) if b.op.precedence() as u8 == prec) =>
                {
                    depth
                }
                _ => depth + 1,
            };
            render1(x, prec, ldepth, out);
            if print_blank {
                out.push(' ');
            }
            out.push_str(op.text());
            if print_blank {
                out.push(' ');
            }
            render1(y, prec + 1, depth + 1, out);
        }
    }
}

// ---------------------------------------------------------------------------
// Source expression helpers
// ---------------------------------------------------------------------------

fn unparen(e: &Expr) -> &Expr {
    match e {
        Expr::ParenExpr(p) => unparen(&p.x),
        other => other,
    }
}

/// `go/printer.walkBinary`, over the AST rather than over a [`Cap`].
fn expr_walk_binary(b: &guff::ast::BinaryExpr) -> (bool, bool, i32) {
    let prec = b.op.precedence();
    let mut has4 = prec == 4;
    let mut has5 = prec == 5;
    let mut max_problem = 0;

    if let Expr::BinaryExpr(l) = &*b.x {
        // A lower-precedence left operand gets parentheses, and upstream then
        // treats it as a ParenExpr and stops.
        if l.op.precedence() >= prec {
            let (a, c, m) = expr_walk_binary(l);
            has4 |= a;
            has5 |= c;
            max_problem = max_problem.max(m);
        }
    }
    match &*b.y {
        Expr::BinaryExpr(r) if r.op.precedence() > prec => {
            let (a, c, m) = expr_walk_binary(r);
            has4 |= a;
            has5 |= c;
            max_problem = max_problem.max(m);
        }
        Expr::StarExpr(_) if b.op == Token::QUO => max_problem = 5,
        Expr::UnaryExpr(u) => {
            // `/*` would open a comment, `&&` and `&^` would read as one
            // operator, `++`/`--` as an increment.
            match (token_text(b.op), token_text(u.op)) {
                ("/", "*") | ("&", "&") | ("&", "^") => max_problem = 5,
                ("+", "+") | ("-", "-") => max_problem = max_problem.max(4),
                _ => {}
            }
        }
        _ => {}
    }
    (has4, has5, max_problem)
}

/// `go/printer.cutoff`.
fn expr_cutoff(b: &guff::ast::BinaryExpr, depth: i32) -> i32 {
    let (has4, has5, problem) = expr_walk_binary(b);
    if problem > 0 {
        return problem + 1;
    }
    if has4 && has5 {
        return if depth == 1 { 5 } else { 4 };
    }
    if depth == 1 {
        return 6;
    }
    4
}

fn render_expr(e: &Expr) -> String {
    let mut out = String::new();
    render_expr1(e, 1, &mut out);
    out
}

/// Renders like `go/printer` does, which for a binary expression means the
/// blanks depend on how deeply it nests and on what precedences appear beneath
/// it: `len(a)/2 + len(b)`, not `len(a) / 2 + len(b)`. The `Cap` renderer in
/// this file already followed that rule; a capacity that stays an opaque leaf
/// went through here instead and always printed blanks, which is dapr's
/// `pkg/runtime/hotreload/differ` — one finding, spelled two ways.
fn render_expr1(e: &Expr, depth: i32, out: &mut String) {
    if let Expr::BinaryExpr(b) = e {
        let prec = b.op.precedence();
        let blank = prec < expr_cutoff(b, depth);
        let ldepth = match &*b.x {
            Expr::BinaryExpr(l) if l.op.precedence() == prec => depth,
            _ => depth + 1,
        };
        render_expr1(&b.x, ldepth, out);
        if blank {
            out.push(' ');
        }
        out.push_str(token_text(b.op));
        if blank {
            out.push(' ');
        }
        render_expr1(&b.y, depth + 1, out);
        return;
    }
    out.push_str(&render_expr_atom(e, depth));
}

/// `go/printer.reduceDepth`.
fn reduce_depth(depth: i32) -> i32 {
    (depth - 1).max(1)
}

fn render_expr_at(e: &Expr, depth: i32) -> String {
    let mut out = String::new();
    render_expr1(e, depth, &mut out);
    out
}

/// The non-binary nodes, with the depth go/printer hands their operands:
/// unchanged for a unary operand, a selector base and a lone call argument,
/// one deeper for several call arguments and for an index, one shallower
/// inside parentheses. (`s[j+1]`, `min(n*2+1, m)`, `(n+m)*2`.)
fn render_expr_atom(e: &Expr, depth: i32) -> String {
    match e {
        Expr::Ident(id) => id.name.clone(),
        Expr::BasicLit(l) => l.value.clone(),
        Expr::ParenExpr(p) => format!("({})", render_expr_at(&p.x, reduce_depth(depth))),
        Expr::UnaryExpr(u) => {
            let op = token_text(u.op);
            let x = render_expr_at(&u.x, depth);
            // `mayCombine`: `- -n`, `+ +n`.
            let sep = if (op == "-" || op == "+") && x.starts_with(op) { " " } else { "" };
            format!("{op}{sep}{x}")
        }
        Expr::BinaryExpr(_) => {
            let mut out = String::new();
            render_expr1(e, 1, &mut out);
            out
        }
        Expr::SelectorExpr(s) => format!("{}.{}", render_expr_at(&s.x, depth), s.sel.name),
        Expr::StarExpr(s) => format!("*{}", render_expr(&s.x)),
        Expr::IndexExpr(i) => {
            format!("{}[{}]", render_expr(&i.x), render_expr_at(&i.index, depth + 1))
        }
        Expr::SliceExpr(s) => {
            let low = s.low.as_ref().map(|e| render_expr(e)).unwrap_or_default();
            let high = s.high.as_ref().map(|e| render_expr(e)).unwrap_or_default();
            format!("{}[{low}:{high}]", render_expr(&s.x))
        }
        Expr::CallExpr(c) => {
            let depth = if c.args.len() > 1 { depth + 1 } else { depth };
            let mut s = render_expr_at(&c.fun, depth);
            s.push('(');
            for (i, a) in c.args.iter().enumerate() {
                if i > 0 {
                    s.push_str(", ");
                }
                s.push_str(&render_expr_at(a, depth));
            }
            if c.ellipsis.is_valid() {
                s.push_str("...");
            }
            s.push(')');
            s
        }
        Expr::ArrayType(a) => match &a.len {
            Some(l) => format!("[{}]{}", render_expr(l), render_expr(&a.elt)),
            None => format!("[]{}", render_expr(&a.elt)),
        },
        Expr::MapType(m) => format!("map[{}]{}", render_expr(&m.key), render_expr(&m.value)),
        Expr::CompositeLit(c) => {
            let ty = c.ty.as_ref().map(|t| render_expr(t)).unwrap_or_default();
            let elts: Vec<String> = c.elts.iter().map(render_expr).collect();
            format!("{ty}{{{}}}", elts.join(", "))
        }
        Expr::KeyValueExpr(kv) => format!("{}: {}", render_expr(&kv.key), render_expr(&kv.value)),
        Expr::TypeAssertExpr(t) => match &t.ty {
            Some(ty) => format!("{}.({})", render_expr(&t.x), render_expr(ty)),
            None => format!("{}.(type)", render_expr(&t.x)),
        },
        _ => String::new(),
    }
}

fn token_text(t: Token) -> &'static str {
    match t {
        Token::ADD => "+",
        Token::SUB => "-",
        Token::MUL => "*",
        Token::QUO => "/",
        Token::REM => "%",
        Token::AND => "&",
        Token::OR => "|",
        Token::XOR => "^",
        Token::SHL => "<<",
        Token::SHR => ">>",
        Token::LAND => "&&",
        Token::LOR => "||",
        Token::ARROW => "<-",
        Token::NOT => "!",
        Token::EQL => "==",
        Token::NEQ => "!=",
        Token::LSS => "<",
        Token::LEQ => "<=",
        Token::GTR => ">",
        Token::GEQ => ">=",
        _ => "?",
    }
}

const INT_CONVERSIONS: &[&str] = &[
    "byte", "rune", "int", "int8", "int16", "int32", "int64", "uint", "uint8", "uint16", "uint32",
    "uint64", "uintptr",
];

/// `intValue`.
fn expr_int_value(e: &Expr) -> Option<i64> {
    let mut expr = e;
    let mut negate = false;
    loop {
        match expr {
            Expr::UnaryExpr(u) if u.op == Token::SUB => {
                negate = !negate;
                expr = &u.x;
            }
            Expr::CallExpr(c) if c.args.len() == 1 => {
                let Expr::Ident(id) = unparen(&c.fun) else {
                    break;
                };
                if !INT_CONVERSIONS.contains(&id.name.as_str()) {
                    break;
                }
                expr = &c.args[0];
            }
            _ => break,
        }
    }
    let Expr::BasicLit(lit) = expr else {
        return None;
    };
    if lit.kind != Some(Token::INT) {
        return None;
    }
    let n: i64 = lit.value.parse().ok()?;
    Some(if negate { -n } else { n })
}

/// `hasVarReference`: identifiers that name a variable, skipping selector
/// fields, callee names, and composite-literal keys.
fn collect_refs(e: &Expr, out: &mut HashSet<String>) {
    match e {
        Expr::Ident(id) => {
            out.insert(id.name.clone());
        }
        Expr::SelectorExpr(s) => collect_refs(&s.x, out),
        Expr::CallExpr(c) => {
            for a in &c.args {
                collect_refs(a, out);
            }
        }
        Expr::KeyValueExpr(kv) => collect_refs(&kv.value, out),
        Expr::ParenExpr(p) => collect_refs(&p.x, out),
        Expr::UnaryExpr(u) => collect_refs(&u.x, out),
        Expr::StarExpr(s) => collect_refs(&s.x, out),
        Expr::BinaryExpr(b) => {
            collect_refs(&b.x, out);
            collect_refs(&b.y, out);
        }
        Expr::IndexExpr(i) => {
            collect_refs(&i.x, out);
            collect_refs(&i.index, out);
        }
        Expr::SliceExpr(s) => {
            collect_refs(&s.x, out);
            for e in [&s.low, &s.high, &s.max].into_iter().flatten() {
                collect_refs(e, out);
            }
        }
        Expr::CompositeLit(c) => {
            for e in &c.elts {
                collect_refs(e, out);
            }
        }
        Expr::TypeAssertExpr(t) => collect_refs(&t.x, out),
        _ => {}
    }
}

/// Rendered text of every sub-expression, for `hasAny`.
fn collect_subs(e: &Expr, out: &mut HashSet<String>) {
    out.insert(render_expr(e));
    match e {
        Expr::ParenExpr(p) => collect_subs(&p.x, out),
        Expr::UnaryExpr(u) => collect_subs(&u.x, out),
        Expr::StarExpr(s) => collect_subs(&s.x, out),
        Expr::SelectorExpr(s) => collect_subs(&s.x, out),
        Expr::BinaryExpr(b) => {
            collect_subs(&b.x, out);
            collect_subs(&b.y, out);
        }
        Expr::CallExpr(c) => {
            collect_subs(&c.fun, out);
            for a in &c.args {
                collect_subs(a, out);
            }
        }
        Expr::IndexExpr(i) => {
            collect_subs(&i.x, out);
            collect_subs(&i.index, out);
        }
        Expr::SliceExpr(s) => {
            collect_subs(&s.x, out);
            for e in [&s.low, &s.high, &s.max].into_iter().flatten() {
                collect_subs(e, out);
            }
        }
        Expr::CompositeLit(c) => {
            for e in &c.elts {
                collect_subs(e, out);
            }
        }
        Expr::KeyValueExpr(kv) => {
            collect_subs(&kv.key, out);
            collect_subs(&kv.value, out);
        }
        Expr::TypeAssertExpr(t) => collect_subs(&t.x, out),
        _ => {}
    }
}

/// Lift a source expression into a [`Cap`].
///
/// Upstream's arithmetic helpers (`addIntExpr`, `subIntExpr`, `incIntExpr`,
/// `forLoopUpperBound`'s min/max fold) type-switch on the *source* AST as well
/// as on the nodes they build: `-1` is a `*ast.UnaryExpr`, `n-1` and `m+n` are
/// `*ast.BinaryExpr`, `min(n, 5)` is a `*ast.CallExpr` whose arguments the fold
/// appends to. Keeping those opaque printed `n - -1`, `n - 1 + 1 - m`,
/// `m + n - m` and `min(m, min(n, 5))` where upstream prints `n + 1`, `n - m`,
/// `n` and `min(n, 5, m)`. A `ParenExpr` stays opaque, as it does upstream (no
/// helper looks through one).
fn leaf(e: &Expr) -> Cap {
    match e {
        Expr::UnaryExpr(u) if u.op == Token::SUB => return Cap::Neg(Rc::new(leaf(&u.x))),
        Expr::BinaryExpr(b) => {
            let op = match b.op {
                Token::ADD => Some(Op::Add),
                Token::SUB => Some(Op::Sub),
                Token::MUL => Some(Op::Mul),
                Token::QUO => Some(Op::Quo),
                _ => None,
            };
            if let Some(op) = op {
                return Cap::Bin(Rc::new(leaf(&b.x)), op, Rc::new(leaf(&b.y)));
            }
        }
        Expr::CallExpr(c) if !c.ellipsis.is_valid() => {
            if let Expr::Ident(id) = &*c.fun {
                match id.name.as_str() {
                    "len" if c.args.len() == 1 => return Cap::Len(Rc::new(leaf(&c.args[0]))),
                    "min" | "max" if !c.args.is_empty() => {
                        let fun = if id.name == "min" { "min" } else { "max" };
                        return Cap::Call(fun, c.args.iter().map(leaf).collect());
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    opaque(e)
}

fn opaque(e: &Expr) -> Cap {
    let mut refs = HashSet::new();
    collect_refs(e, &mut refs);
    let mut subs = HashSet::new();
    collect_subs(e, &mut subs);
    Cap::Leaf(Rc::new(Leaf {
        text: render_expr(e),
        expr: Some(e.clone()),
        refs,
        subs,
        int: expr_int_value(e),
    }))
}

/// `hasCall` — any call other than a type conversion, `len`/`cap`/`real`/
/// `imag`/`min`/`max`/`complex`, or an argument-less method.
fn has_call(e: &Expr) -> bool {
    let mut found = false;
    fn walk(e: &Expr, found: &mut bool) {
        if *found {
            return;
        }
        if let Expr::CallExpr(c) = e {
            let cheap = match unparen(&c.fun) {
                Expr::ArrayType(_) | Expr::MapType(_) => true,
                Expr::Ident(id) => match id.name.as_str() {
                    "bool" | "error" | "string" | "any" | "byte" | "rune" | "int" | "int8"
                    | "int16" | "int32" | "int64" | "uint" | "uint8" | "uint16" | "uint32"
                    | "uint64" | "uintptr" | "float32" | "float64" | "complex64" | "complex128" => {
                        c.args.len() == 1
                    }
                    "len" | "cap" | "real" | "imag" | "min" | "max" | "complex" => true,
                    _ => false,
                },
                Expr::SelectorExpr(_) => c.args.is_empty(),
                _ => false,
            };
            if !cheap {
                *found = true;
                return;
            }
        }
        for_each_child(e, &mut |c| walk(c, found));
    }
    walk(e, &mut found);
    found
}

fn children(e: &Expr) -> Vec<&Expr> {
    let mut out = Vec::new();
    for_each_child(e, &mut |c| out.push(c));
    out
}

fn for_each_child<'e>(e: &'e Expr, f: &mut dyn FnMut(&'e Expr)) {
    match e {
        Expr::ParenExpr(p) => f(&p.x),
        Expr::UnaryExpr(u) => f(&u.x),
        Expr::StarExpr(s) => f(&s.x),
        Expr::SelectorExpr(s) => f(&s.x),
        Expr::BinaryExpr(b) => {
            f(&b.x);
            f(&b.y);
        }
        Expr::CallExpr(c) => {
            f(&c.fun);
            for a in &c.args {
                f(a);
            }
        }
        Expr::IndexExpr(i) => {
            f(&i.x);
            f(&i.index);
        }
        Expr::SliceExpr(s) => {
            f(&s.x);
            for e in [&s.low, &s.high, &s.max].into_iter().flatten() {
                f(e);
            }
        }
        Expr::CompositeLit(c) => {
            for e in &c.elts {
                f(e);
            }
        }
        Expr::KeyValueExpr(kv) => {
            f(&kv.key);
            f(&kv.value);
        }
        Expr::TypeAssertExpr(t) => f(&t.x),
        _ => {}
    }
}

fn expr_mentions_any(e: &Expr, texts: &[String]) -> bool {
    if texts.is_empty() {
        return false;
    }
    let mut subs = HashSet::new();
    collect_subs(e, &mut subs);
    texts.iter().any(|t| subs.contains(t))
}

fn is_ident_named(e: &Expr, name: &str) -> bool {
    matches!(e, Expr::Ident(id) if id.name == name)
}

/// `hasAny` over a statement — used for the `init` clause of a three-clause
/// `for`, which upstream walks as a whole node.
fn stmt_mentions_any(stmt: &Stmt, texts: &[String]) -> bool {
    if texts.is_empty() {
        return false;
    }
    match stmt {
        Stmt::AssignStmt(a) => a
            .lhs
            .iter()
            .chain(&a.rhs)
            .any(|e| expr_mentions_any(e, texts)),
        Stmt::ExprStmt(e) => expr_mentions_any(&e.x, texts),
        Stmt::IncDecStmt(i) => expr_mentions_any(&i.x, texts),
        Stmt::DeclStmt(d) => {
            let Decl::GenDecl(g) = &d.decl else {
                return false;
            };
            g.specs.iter().any(|spec| match spec {
                Spec::ValueSpec(v) => v.values.iter().any(|e| expr_mentions_any(e, texts)),
                _ => false,
            })
        }
        _ => false,
    }
}

/// `forLoopUpperBound` — pull the bound on `name` out of a `for` condition,
/// together with the comparison operator *as seen from the counter* (an operand
/// on the right flips it). `&&` / `||` over two bounds with the same operator
/// fold into `min(…)` / `max(…)`.
fn for_loop_upper_bound(e: &Expr, name: &str) -> (Option<Cap>, Option<Token>) {
    let Expr::BinaryExpr(bin) = e else {
        return (None, None);
    };
    match bin.op {
        Token::LAND | Token::LOR => {
            let (Some(x_cap), Some(x_op)) = for_loop_upper_bound(&bin.x, name) else {
                return (None, None);
            };
            let (Some(y_cap), Some(y_op)) = for_loop_upper_bound(&bin.y, name) else {
                return (None, None);
            };
            if x_op != y_op {
                return (None, None);
            }
            let fun = if bin.op == Token::LAND { "min" } else { "max" };
            // Flatten a nested fold instead of nesting `min(min(a, b), c)`.
            if let Cap::Call(f, mut args) = x_cap.clone() {
                if f == fun {
                    args.push(y_cap);
                    return (Some(Cap::Call(fun, args)), Some(x_op));
                }
            }
            if let Cap::Call(f, mut args) = y_cap.clone() {
                if f == fun {
                    args.push(x_cap);
                    return (Some(Cap::Call(fun, args)), Some(y_op));
                }
            }
            (Some(Cap::Call(fun, vec![x_cap, y_cap])), Some(x_op))
        }
        Token::LSS | Token::GTR | Token::LEQ | Token::GEQ | Token::NEQ => {
            if is_ident_named(&bin.x, name) {
                if has_call(&bin.y) {
                    return (None, None);
                }
                return (Some(leaf(&bin.y)), Some(bin.op));
            }
            if is_ident_named(&bin.y, name) {
                if has_call(&bin.x) {
                    return (None, None);
                }
                let op = match bin.op {
                    Token::LSS => Token::GTR,
                    Token::GTR => Token::LSS,
                    Token::LEQ => Token::GEQ,
                    Token::GEQ => Token::LEQ,
                    other => other,
                };
                return (Some(leaf(&bin.x)), Some(op));
            }
            (None, None)
        }
        _ => (None, None),
    }
}

fn is_append_call(c: &CallExpr) -> bool {
    matches!(unparen(&c.fun), Expr::Ident(id) if id.name == "append")
}

// ---------------------------------------------------------------------------
// Visitor
// ---------------------------------------------------------------------------

struct SliceDecl {
    name: String,
    pos: u32,
    level: i32,
    len_expr: Option<Cap>,
    exclude: bool,
    has_return: bool,
    assigning: bool,
    detached: bool,
}

struct SliceAppend {
    index: usize,
    count: Option<Cap>,
}

struct Visitor<'a, 'p> {
    pass: &'a Pass<'p>,
    options: PreallocOptions,
    decls: Vec<SliceDecl>,
    appends: Vec<Option<SliceAppend>>,
    loop_vars: Vec<String>,
    level: i32,
    has_return: bool,
    has_goto: bool,
    has_branch: bool,
    pending: Vec<(u32, String)>,
}

impl<'a, 'p> Visitor<'a, 'p> {
    fn type_of(&self, e: &Expr) -> Option<TypeId> {
        self.pass.types_info()?.types.get(&e.id()).map(|tv| tv.typ)
    }

    fn underlying(&self, e: &Expr) -> Option<(TypeId, TypeId)> {
        let t = self.type_of(e)?;
        let a = self.pass.pkg().type_artifacts.as_ref()?;
        Some((t, t.underlying(&a.types)))
    }

    fn is_slice_or_array_type_expr(&self, ty: &Expr) -> bool {
        let Some((_, u)) = self.underlying(ty) else {
            // Fall back to syntax when the checker has no type for the node.
            return matches!(ty, Expr::ArrayType(_));
        };
        let Some(a) = self.pass.pkg().type_artifacts.as_ref() else {
            return false;
        };
        matches!(a.types.get(u), TypeData::Array(_) | TypeData::Slice(_))
    }

    // -- declarations -------------------------------------------------------

    /// `isCreateArray`.
    fn create_array(&self, e: &Expr) -> Option<Cap> {
        match e {
            Expr::CompositeLit(cl) => {
                let (_, u) = self.underlying(e)?;
                let a = self.pass.pkg().type_artifacts.as_ref()?;
                match a.types.get(u) {
                    TypeData::Array(_) | TypeData::Slice(_) => Some(Cap::Int(cl.elts.len() as i64)),
                    _ => None,
                }
            }
            Expr::CallExpr(c) => match c.args.len() {
                1 => {
                    // `[]T(nil)`
                    if !matches!(unparen(&c.args[0]), Expr::Ident(id) if id.name == "nil") {
                        return None;
                    }
                    let (_, u) = self.underlying(&c.fun)?;
                    let a = self.pass.pkg().type_artifacts.as_ref()?;
                    matches!(a.types.get(u), TypeData::Slice(_)).then_some(Cap::Int(0))
                }
                2 => {
                    // `make([]T, n)`
                    matches!(unparen(&c.fun), Expr::Ident(id) if id.name == "make")
                        .then(|| leaf(&c.args[1]))
                }
                _ => None,
            },
            _ => None,
        }
    }

    fn find_decl(&self, name: &str) -> Option<usize> {
        self.decls.iter().rposition(|d| d.name == name)
    }

    // -- statements ---------------------------------------------------------

    fn walk_block(&mut self, b: &BlockStmt) {
        let decl_idx = self.decls.len();
        let append_idx = self.appends.len();
        self.level += 1;
        for stmt in &b.list {
            self.walk_stmt(stmt);
        }
        self.level -= 1;

        for i in decl_idx..self.decls.len() {
            if self.decls[i].exclude || self.has_goto {
                continue;
            }
            let mut cap_expr = self.decls[i].len_expr.clone();
            let mut any = false;
            for j in append_idx..self.appends.len() {
                let Some(app) = &self.appends[j] else {
                    continue;
                };
                if app.index != i {
                    continue;
                }
                any = true;
                cap_expr = add_cap(cap_expr, app.count.clone());
            }
            if !any {
                continue;
            }
            if let Some(v) = cap_expr.as_ref().and_then(|c| c.int_value()) {
                if v <= 0 {
                    continue;
                }
            }
            let name = &self.decls[i].name;
            let message = match cap_expr.as_ref() {
                Some(c) => format!("Consider preallocating {name} with capacity {}", render(c)),
                None => format!("Consider preallocating {name}"),
            };
            self.pending.push((self.decls[i].pos, message));
        }

        // Discard declarations (and their appends) leaving scope.
        self.decls.truncate(decl_idx);
        let mut keep = append_idx;
        for i in append_idx..self.appends.len() {
            if let Some(app) = &self.appends[i] {
                if app.index >= decl_idx {
                    self.appends[i] = None;
                } else {
                    keep = i + 1;
                }
            }
        }
        self.appends.truncate(keep);
    }

    fn walk_value_spec(&mut self, vs: &guff::ast::ValueSpec) {
        let is_slice = vs
            .ty
            .as_ref()
            .is_some_and(|t| self.is_slice_or_array_type_expr(t));
        for (i, name) in vs.names.iter().enumerate() {
            let len_expr = match vs.values.get(i) {
                None => {
                    if !is_slice {
                        continue;
                    }
                    Cap::Int(0)
                }
                Some(v) => match self.create_array(v) {
                    Some(c) => c,
                    None => {
                        if !matches!(unparen(v), Expr::Ident(id) if id.name == "nil") {
                            continue;
                        }
                        Cap::Int(0)
                    }
                },
            };
            self.decls.push(SliceDecl {
                name: name.name.clone(),
                // Upstream reports at `s.Pos()` — the spec's first name, for
                // every name in `var x, y []int`.
                pos: vs.names[0].name_pos.0 as u32,
                level: self.level,
                len_expr: Some(len_expr),
                exclude: false,
                has_return: false,
                assigning: false,
                detached: false,
            });
        }
        for v in &vs.values {
            self.walk_expr(v);
        }
    }

    fn walk_assign(&mut self, s: &AssignStmt) {
        if !self.loop_vars.is_empty() {
            if s.lhs.len() == s.rhs.len() {
                for (lhs, rhs) in s.lhs.iter().zip(s.rhs.iter()) {
                    if expr_mentions_any(rhs, &self.loop_vars) {
                        self.loop_vars.push(render_expr(lhs));
                    }
                }
            } else if s.rhs.len() == 1 && expr_mentions_any(&s.rhs[0], &self.loop_vars) {
                for lhs in &s.lhs {
                    self.loop_vars.push(render_expr(lhs));
                }
            }
        }
        if s.lhs.len() != s.rhs.len() {
            // Upstream returns nil: children are not walked.
            return;
        }
        for (i, lhs) in s.lhs.iter().enumerate() {
            let Expr::Ident(ident) = lhs else { continue };
            // `s.Pos()` upstream: the first left-hand side, for every name.
            let pos = s.lhs[0].pos().0 as u32;
            if let Some(len_expr) = self.create_array(&s.rhs[i]) {
                self.decls.push(SliceDecl {
                    name: ident.name.clone(),
                    pos,
                    level: self.level,
                    len_expr: Some(len_expr),
                    exclude: false,
                    has_return: false,
                    assigning: false,
                    detached: false,
                });
                continue;
            }
            let Some(idx) = self.find_decl(&ident.name) else {
                continue;
            };
            match unparen(&s.rhs[i]) {
                Expr::Ident(id) if id.name == "nil" && s.tok == Some(Token::ASSIGN) => {
                    self.decls.push(SliceDecl {
                        name: ident.name.clone(),
                        pos,
                        level: self.level,
                        len_expr: Some(Cap::Int(0)),
                        exclude: false,
                        has_return: false,
                        assigning: false,
                        detached: false,
                    });
                    continue;
                }
                Expr::CallExpr(c)
                    if c.args.len() >= 2
                        && !self.decls[idx].has_return
                        && self.decls[idx].level == self.level
                        && is_append_call(c)
                        && matches!(unparen(&c.args[0]), Expr::Ident(a) if a.name == ident.name) =>
                {
                    self.decls[idx].assigning = true;
                    continue;
                }
                _ => {}
            }
            self.decls[idx].exclude = true;
        }
        for e in &s.lhs {
            self.walk_expr(e);
        }
        for e in &s.rhs {
            self.walk_expr(e);
        }
    }

    /// `appendCount`.
    fn append_count(&self, c: &CallExpr) -> Option<Cap> {
        if c.ellipsis.is_valid() {
            return self.slice_length(c.args.get(1)?);
        }
        Some(Cap::Int(c.args.len() as i64 - 1))
    }

    /// `sliceLength`.
    fn slice_length(&self, e: &Expr) -> Option<Cap> {
        let mut expr = e;
        if let Expr::CallExpr(c) = unparen(e) {
            if c.args.len() == 1 {
                if matches!(unparen(&c.fun), Expr::ArrayType(_)) {
                    expr = &c.args[0];
                }
            } else if c.args.len() >= 2 && is_append_call(c) {
                return add_cap(self.slice_length(&c.args[0]), self.append_count(c));
            }
        }
        let (_, u) = self.underlying(expr)?;
        let a = self.pass.pkg().type_artifacts.as_ref()?;
        match a.types.get(u) {
            TypeData::Array(_) | TypeData::Slice(_) => {
                if let Expr::CompositeLit(lit) = unparen(expr) {
                    return Some(Cap::Int(lit.elts.len() as i64));
                }
            }
            TypeData::Basic(_) => {
                if !guff_types::predicates::is_string(&a.types, u) {
                    return None;
                }
                if let Expr::BasicLit(lit) = unparen(expr) {
                    if lit.kind == Some(Token::STRING) {
                        return Some(Cap::Int(unquote_len(&lit.value)? as i64));
                    }
                }
            }
            _ => return None,
        }
        if has_call(expr) {
            return None;
        }
        if let Expr::SliceExpr(s) = unparen(expr) {
            let high = match &s.high {
                Some(h) => leaf(h),
                None => Cap::Len(Rc::new(leaf(&s.x))),
            };
            return match &s.low {
                Some(l) => sub_cap(Some(high), Some(leaf(l))),
                None => Some(high),
            };
        }
        Some(Cap::Len(Rc::new(leaf(expr))))
    }

    fn walk_call(&mut self, c: &CallExpr) {
        if is_append_call(c) && c.args.len() >= 2 {
            if let Expr::Ident(target) = unparen(&c.args[0]) {
                if let Some(idx) = self.find_decl(&target.name) {
                    if !self.decls[idx].exclude {
                        if self.decls[idx].has_return
                            || self.decls[idx].level != self.level
                            || self.decls[idx].detached
                        {
                            self.decls[idx].exclude = true;
                        } else {
                            let count = self.append_count(c);
                            let bad = count.as_ref().is_some_and(|cnt| {
                                cnt.mentions_any(&self.loop_vars)
                                    || cnt.refs_name(&self.decls[idx].name)
                            });
                            if bad {
                                self.decls[idx].exclude = true;
                            } else {
                                if self.decls[idx].assigning {
                                    self.decls[idx].assigning = false;
                                } else {
                                    self.decls[idx].detached = true;
                                }
                                self.appends.push(Some(SliceAppend { index: idx, count }));
                            }
                        }
                    }
                }
            }
        }
        self.walk_expr(&c.fun);
        for a in &c.args {
            self.walk_expr(a);
        }
    }

    fn walk_expr(&mut self, e: &Expr) {
        match e {
            Expr::CallExpr(c) => self.walk_call(c),
            Expr::FuncLit(f) => {
                let was_return = self.has_return;
                let was_goto = self.has_goto;
                self.has_return = false;
                self.walk_block(&f.body);
                self.has_return = was_return;
                self.has_goto = was_goto;
            }
            other => {
                for k in children(other) {
                    self.walk_expr(k);
                }
            }
        }
    }

    /// `rangeLoopCount` — `(count, supported)`.
    fn range_loop_count(&self, s: &RangeStmt) -> (Option<Cap>, bool) {
        let mut x = &s.x;
        if expr_mentions_any(x, &self.loop_vars) {
            return (None, false);
        }
        if let Expr::CallExpr(c) = unparen(x) {
            if c.args.len() == 1 {
                if matches!(unparen(&c.fun), Expr::ArrayType(_)) {
                    x = &c.args[0];
                }
            } else if c.args.len() >= 2 && is_append_call(c) {
                return (
                    add_cap(self.slice_length(&c.args[0]), self.append_count(c)),
                    true,
                );
            }
        }

        let Some((_, u)) = self.underlying(x) else {
            return (None, true);
        };
        let Some(a) = self.pass.pkg().type_artifacts.as_ref() else {
            return (None, true);
        };
        let mut basic_is_integer = false;
        match a.types.get(u) {
            TypeData::Chan(_) | TypeData::Signature(_) => return (None, false),
            TypeData::Array(arr) => {
                if matches!(unparen(&s.x), Expr::CompositeLit(_)) && arr.len() >= 0 {
                    return (Some(Cap::Int(arr.len())), true);
                }
            }
            TypeData::Slice(_) => {
                if let Expr::CompositeLit(lit) = unparen(&s.x) {
                    return (Some(Cap::Int(lit.elts.len() as i64)), true);
                }
            }
            TypeData::Map(_) => {
                if let Expr::CompositeLit(lit) = unparen(x) {
                    return (Some(Cap::Int(lit.elts.len() as i64)), true);
                }
            }
            TypeData::Pointer(p) => {
                let pe = p.elem().underlying(&a.types);
                let TypeData::Array(arr) = a.types.get(pe) else {
                    return (None, true);
                };
                if let Expr::UnaryExpr(un) = unparen(x) {
                    if un.op == Token::AND
                        && matches!(unparen(&un.x), Expr::CompositeLit(_))
                        && arr.len() >= 0
                    {
                        return (Some(Cap::Int(arr.len())), true);
                    }
                }
            }
            TypeData::Basic(_) => {
                if guff_types::predicates::is_string(&a.types, u) {
                    if let Expr::BasicLit(lit) = unparen(x) {
                        if lit.kind == Some(Token::STRING) {
                            if let Some(n) = unquote_len(&lit.value) {
                                return (Some(Cap::Int(n as i64)), true);
                            }
                        }
                    }
                } else if guff_types::predicates::is_integer(&a.types, u) {
                    basic_is_integer = true;
                } else {
                    return (None, true);
                }
            }
            _ => return (None, true),
        }

        if has_call(x) {
            return (None, true);
        }
        if basic_is_integer {
            // `for i := range n` — the bound is the value itself.
            return (Some(leaf(x)), true);
        }
        if let Expr::SliceExpr(sl) = unparen(x) {
            let high = match &sl.high {
                Some(h) => leaf(h),
                None => Cap::Len(Rc::new(leaf(&sl.x))),
            };
            return match &sl.low {
                Some(l) => (sub_cap(Some(high), Some(leaf(l))), true),
                None => (Some(high), true),
            };
        }
        (Some(Cap::Len(Rc::new(leaf(x)))), true)
    }

    fn walk_range(&mut self, s: &RangeStmt) {
        if self.decls.is_empty() {
            self.walk_stmt_children_of_range(s);
            return;
        }
        let append_idx = self.appends.len();
        let had_branch = self.has_branch;
        self.has_branch = false;
        self.level -= 1;
        let vars_idx = self.loop_vars.len();
        if let Some(k) = &s.key {
            self.loop_vars.push(render_expr(k));
        }
        if let Some(v) = &s.value {
            self.loop_vars.push(render_expr(v));
        }
        self.walk_block(&s.body);
        self.level += 1;
        self.loop_vars.truncate(vars_idx);

        let mut exclude =
            !self.options.range_loops || self.has_return || self.has_goto || self.has_branch;
        let mut loop_count = None;
        if !exclude {
            let (count, ok) = self.range_loop_count(s);
            loop_count = count;
            exclude = !ok;
        }
        self.finish_loop(append_idx, exclude, loop_count);
        self.has_branch = had_branch;
    }

    /// Upstream keeps walking the range's children when there are no slice
    /// declarations yet (`return v`), so nested declarations are still seen.
    fn walk_stmt_children_of_range(&mut self, s: &RangeStmt) {
        if let Some(k) = &s.key {
            self.walk_expr(k);
        }
        if let Some(v) = &s.value {
            self.walk_expr(v);
        }
        self.walk_expr(&s.x);
        self.walk_block(&s.body);
    }

    fn finish_loop(&mut self, append_idx: usize, exclude: bool, loop_count: Option<Cap>) {
        if exclude {
            for i in append_idx..self.appends.len() {
                if let Some(app) = &self.appends[i] {
                    let idx = app.index;
                    self.decls[idx].exclude = true;
                }
            }
            return;
        }
        for i in 0..self.decls.len() {
            if self.decls[i].exclude {
                continue;
            }
            let mut prev: Option<usize> = None;
            for j in (append_idx..self.appends.len()).rev() {
                let Some(app) = &self.appends[j] else {
                    continue;
                };
                if app.index != i {
                    continue;
                }
                match prev {
                    None => match loop_count.as_ref() {
                        None => {
                            if let Some(a) = self.appends[j].as_mut() {
                                a.count = None;
                            }
                        }
                        Some(lc) => {
                            if lc.refs_name(&self.decls[i].name) {
                                self.decls[i].exclude = true;
                                break;
                            }
                        }
                    },
                    Some(p) => {
                        let merged = add_cap(
                            self.appends[j].as_ref().and_then(|a| a.count.clone()),
                            self.appends[p].as_ref().and_then(|a| a.count.clone()),
                        );
                        if let Some(a) = self.appends[j].as_mut() {
                            a.count = merged;
                        }
                        self.appends[p] = None;
                    }
                }
                prev = Some(j);
            }
            if let Some(p) = prev {
                let merged = mul_cap(
                    self.appends[p].as_ref().and_then(|a| a.count.clone()),
                    loop_count.clone(),
                );
                if let Some(a) = self.appends[p].as_mut() {
                    a.count = merged;
                }
            }
        }
    }

    /// `forLoopCount` — the trip count of a three-clause `for`, or `None` when
    /// it cannot be derived. The `bool` is upstream's second return value:
    /// `false` means "give up on this loop entirely" (exclude every slice
    /// appended inside it), while `true` with a `None` count means "the count is
    /// indeterminate", which downgrades the appends to a capacity-less report.
    fn for_loop_count(&self, s: &ForStmt) -> (Option<Cap>, bool) {
        let (Some(init), Some(cond), Some(post)) = (&s.init, &s.cond, &s.post) else {
            return (None, false);
        };
        if stmt_mentions_any(init, &self.loop_vars) || expr_mentions_any(cond, &self.loop_vars) {
            return (None, false);
        }
        let Stmt::AssignStmt(init_assign) = init.as_ref() else {
            return (None, true);
        };
        if init_assign.lhs.len() != init_assign.rhs.len() {
            return (None, true);
        }

        for (i, lhs) in init_assign.lhs.iter().enumerate() {
            let Expr::Ident(counter) = lhs else {
                continue;
            };
            let name = counter.name.as_str();

            // Recover the per-iteration step from the post statement, and
            // whether the loop counts down.
            let mut reverse = false;
            let mut step: Option<Cap> = None;
            match post.as_ref() {
                Stmt::IncDecStmt(inc) => {
                    if is_ident_named(&inc.x, name) {
                        reverse = inc.tok == Token::DEC;
                        step = Some(Cap::Int(1));
                    }
                }
                Stmt::AssignStmt(a) => {
                    if a.lhs.len() != a.rhs.len() {
                        return (None, true);
                    }
                    for (j, l) in a.lhs.iter().enumerate() {
                        if !is_ident_named(l, name) {
                            continue;
                        }
                        match a.tok {
                            Some(Token::AddAssign) | Some(Token::SubAssign) => {
                                step = Some(leaf(&a.rhs[j]));
                                reverse = a.tok == Some(Token::SubAssign);
                            }
                            Some(Token::ASSIGN) => {
                                let Expr::BinaryExpr(b) = &a.rhs[j] else {
                                    return (None, false);
                                };
                                // Upstream compares the *assignment* token to
                                // `token.SUB` here, which is never true — so
                                // only `i = i + k` shapes are recognised, and
                                // `reverse` stays false.
                                if b.op == Token::ADD {
                                    if is_ident_named(&b.x, name) {
                                        step = Some(leaf(&b.y));
                                    } else if is_ident_named(&b.y, name) {
                                        step = Some(leaf(&b.x));
                                    }
                                }
                            }
                            _ => return (None, false),
                        }
                        if step.is_some() {
                            break;
                        }
                    }
                }
                _ => {}
            }

            let Some(step) = step else {
                continue;
            };

            let lower_expr = &init_assign.rhs[i];
            if has_call(lower_expr) {
                continue;
            }
            let mut lower = Some(leaf(lower_expr));

            let (mut upper, op) = for_loop_upper_bound(cond, name);
            if !reverse {
                if matches!(op, Some(Token::GTR) | Some(Token::GEQ)) {
                    return (None, false);
                }
            } else {
                if matches!(op, Some(Token::LSS) | Some(Token::LEQ)) {
                    return (None, false);
                }
                std::mem::swap(&mut lower, &mut upper);
            }
            if matches!(op, Some(Token::LEQ) | Some(Token::GEQ)) {
                upper = inc_cap(upper);
            }

            let (count, rounded) = div_cap(sub_cap(upper, lower), Some(step));
            let count = if rounded {
                // Extra capacity in case a non-unit step rounds down.
                inc_cap(count)
            } else {
                count
            };
            return (count, true);
        }

        (None, true)
    }

    fn walk_for(&mut self, s: &ForStmt) {
        if self.decls.is_empty() {
            if let Some(init) = &s.init {
                self.walk_stmt(init);
            }
            if let Some(cond) = &s.cond {
                self.walk_expr(cond);
            }
            if let Some(post) = &s.post {
                self.walk_stmt(post);
            }
            self.walk_block(&s.body);
            return;
        }
        let append_idx = self.appends.len();
        let had_branch = self.has_branch;
        self.has_branch = false;
        self.level -= 1;
        let vars_idx = self.loop_vars.len();
        if let Some(Stmt::AssignStmt(a)) = s.init.as_deref() {
            for lhs in &a.lhs {
                self.loop_vars.push(render_expr(lhs));
            }
        }
        self.walk_block(&s.body);
        self.level += 1;
        self.loop_vars.truncate(vars_idx);

        let mut exclude =
            !self.options.for_loops || self.has_return || self.has_goto || self.has_branch;
        let mut loop_count = None;
        if !exclude {
            let (count, ok) = self.for_loop_count(s);
            loop_count = count;
            exclude = !ok;
        }
        self.finish_loop(append_idx, exclude, loop_count);
        self.has_branch = had_branch;
    }

    fn walk_case_bodies(&mut self, body: &BlockStmt) {
        let had_branch = self.has_branch;
        self.has_branch = false;
        self.walk_block(body);
        self.has_branch = had_branch;
    }

    fn walk_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::BlockStmt(b) => self.walk_block(b),
            Stmt::DeclStmt(d) => {
                if let Decl::GenDecl(g) = &d.decl {
                    self.walk_gendecl(g);
                }
            }
            Stmt::AssignStmt(a) => self.walk_assign(a),
            Stmt::RangeStmt(r) => self.walk_range(r),
            Stmt::ForStmt(f) => self.walk_for(f),
            Stmt::SwitchStmt(s) => self.walk_case_bodies(&s.body),
            Stmt::TypeSwitchStmt(s) => self.walk_case_bodies(&s.body),
            Stmt::SelectStmt(s) => self.walk_case_bodies(&s.body),
            Stmt::ReturnStmt(r) => {
                if self.options.simple {
                    self.has_return = true;
                    for i in 0..self.appends.len() {
                        if let Some(app) = &self.appends[i] {
                            let idx = app.index;
                            self.decls[idx].has_return = true;
                        }
                    }
                    for e in &r.results {
                        self.walk_expr(e);
                    }
                }
            }
            Stmt::BranchStmt(b) => {
                if self.options.simple {
                    match b.tok {
                        Token::GOTO => self.has_goto = true,
                        Token::BREAK | Token::CONTINUE | Token::FALLTHROUGH => {
                            if b.label.is_some() {
                                self.has_goto = true;
                            } else {
                                self.has_branch = true;
                            }
                        }
                        _ => {}
                    }
                }
            }
            Stmt::IfStmt(i) => {
                if let Some(init) = &i.init {
                    self.walk_stmt(init);
                }
                self.walk_expr(&i.cond);
                self.walk_block(&i.body);
                if let Some(e) = &i.else_ {
                    self.walk_stmt(e);
                }
            }
            Stmt::LabeledStmt(l) => self.walk_stmt(&l.stmt),
            Stmt::ExprStmt(e) => self.walk_expr(&e.x),
            Stmt::IncDecStmt(i) => self.walk_expr(&i.x),
            Stmt::SendStmt(s) => {
                self.walk_expr(&s.chan_);
                self.walk_expr(&s.value);
            }
            Stmt::GoStmt(g) => self.walk_call(&g.call),
            Stmt::DeferStmt(d) => self.walk_call(&d.call),
            Stmt::CaseClause(c) => {
                for e in &c.list {
                    self.walk_expr(e);
                }
                for s in &c.body {
                    self.walk_stmt(s);
                }
            }
            Stmt::CommClause(c) => {
                if let Some(comm) = &c.comm {
                    self.walk_stmt(comm);
                }
                for s in &c.body {
                    self.walk_stmt(s);
                }
            }
            _ => {}
        }
    }

    fn walk_gendecl(&mut self, g: &GenDecl) {
        if g.tok != Some(Token::VAR) {
            return;
        }
        for spec in &g.specs {
            if let Spec::ValueSpec(vs) = spec {
                self.walk_value_spec(vs);
            }
        }
    }

    fn walk_func_body(&mut self, body: &BlockStmt) {
        self.level = 0;
        self.has_return = false;
        self.has_goto = false;
        self.walk_block(body);
    }
}

/// Length of a Go string literal's value, as `strconv.Unquote` + `len` would
/// report. Falls back to `None` for escapes we do not decode.
fn unquote_len(lit: &str) -> Option<usize> {
    let bytes = lit.as_bytes();
    if bytes.len() < 2 {
        return None;
    }
    let (open, close) = (bytes[0], bytes[bytes.len() - 1]);
    let inner = &lit[1..lit.len() - 1];
    if open == b'`' && close == b'`' {
        return Some(inner.len());
    }
    if open != b'"' || close != b'"' {
        return None;
    }
    if inner.contains('\\') {
        return None;
    }
    Some(inner.len())
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "prealloc requires inspect analyzer".to_string())?;

    let options = pass
        .settings::<PreallocOptions>("prealloc")
        .copied()
        .unwrap_or_default();

    // One visitor for the whole package, as upstream's `Check` does. A
    // package-level `var x = []T{…}` is never truncated (it is not inside a
    // BlockStmt), so it keeps `sliceDeclarations` non-empty for every later
    // file — which is what makes `walkRange` track loop variables there at all.
    // Per-file visitors dropped that and re-reported grafana's
    // `cloudmigrationimpl` slices, whose inner loop bound references the outer
    // loop's variable.
    let mut v = Visitor {
        pass,
        options,
        decls: Vec::new(),
        appends: Vec::new(),
        loop_vars: Vec::new(),
        level: 0,
        has_return: false,
        has_goto: false,
        has_branch: false,
        pending: Vec::new(),
    };
    for file in pass.files() {
        for decl in &file.decls {
            match decl {
                Decl::FuncDecl(f) => {
                    if let Some(body) = &f.body {
                        v.walk_func_body(body);
                    }
                }
                Decl::GenDecl(g) => v.walk_gendecl(g),
                _ => {}
            }
        }
    }
    let pending = std::mem::take(&mut v.pending);

    for (pos, message) in pending {
        pass.reportf(pos, message);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "prealloc",
        doc: "Find slice declarations that could potentially be pre-allocated",
        url: "https://github.com/alexkohler/prealloc",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_go_printer_spacing() {
        let len_a = Cap::Len(Rc::new(Cap::Int(1)));
        let sum = Cap::Bin(Rc::new(Cap::Int(1)), Op::Add, Rc::new(len_a.clone()));
        assert_eq!(render(&sum), "1 + len(1)");
        let prod = Cap::Bin(Rc::new(Cap::Int(2)), Op::Mul, Rc::new(len_a.clone()));
        assert_eq!(render(&prod), "2 * len(1)");
        // A multiplication nested under an addition loses its blanks.
        let mixed = Cap::Bin(Rc::new(Cap::Int(1)), Op::Add, Rc::new(prod));
        assert_eq!(render(&mixed), "1 + 2*len(1)");
    }

    #[test]
    fn folds_constants() {
        assert_eq!(
            add_cap(cap_int(2), cap_int(3)).and_then(|c| c.int_value()),
            Some(5)
        );
        assert_eq!(
            mul_cap(cap_int(1), Some(Cap::Len(Rc::new(Cap::Int(0)))))
                .map(|c| render(&c))
                .as_deref(),
            Some("len(0)")
        );
    }
}
