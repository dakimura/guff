//! Canonical AST formatting for revive `identical-*` rules.

use std::sync::Arc;

use guff::ast::{BlockStmt, Expr, Stmt};
use guff::position::FileSet;
use guff::printer::{Config, PrintNode};

/// `astutils.GoFmt`: `printer.Config{Tabwidth: 8}.Fprint` into a **fresh**
/// `token.FileSet`.
///
/// The empty file set is the interesting half. With no file registered, every
/// `Pos` resolves to the zero `Position`, so the printer sees no line
/// information and lays the node out canonically — which makes the comparison
/// blind to how the branch happened to be wrapped in the source. That is what
/// the `identical-*` rules want, and it is why they can afford to compare
/// printed text at all.
///
/// This replaced a hand-written renderer that walked a dozen statement kinds
/// and fell back to `{:?}` for the rest. Two ways that leaked: `if` dropped its
/// init statement and its `else`, so `if err := A(); err != nil` and
/// `if err := B(); err != nil` printed the same string — six false
/// `identical-branches` on gitea alone; and the `{:?}` fallback embedded node
/// positions, so two genuinely identical `for`/`range`/`switch` branches could
/// never compare equal.
fn go_fmt(node: PrintNode<'_>) -> String {
    let fset = Arc::new(FileSet::new());
    let mut buf = Vec::new();
    let cfg = Config {
        tabwidth: 8,
        ..Config::default()
    };
    match cfg.fprint(&mut buf, &fset, node) {
        Ok(()) => String::from_utf8_lossy(&buf).into_owned(),
        // A print into a `Vec` has no I/O to fail at, so this is the printer
        // itself giving up. Keep whatever it managed to write and prefix a byte
        // no Go source contains, so the result is still a description of *this*
        // node rather than one constant every failure collapses onto.
        Err(e) => format!("\u{0}unprintable:{e}:{}", String::from_utf8_lossy(&buf)),
    }
}

/// Returns a stable string representation of `stmts` for equality checks.
///
/// Upstream wraps the statement list in a synthetic `*ast.BlockStmt` before
/// hashing it. The braces are the same on both sides of every comparison, so
/// printing the list directly puts nodes in exactly the same equality classes
/// without the clone.
pub fn stmts_fmt(stmts: &[Stmt]) -> String {
    go_fmt(PrintNode::Stmts(stmts))
}

pub fn stmt_fmt(stmt: &Stmt) -> String {
    match stmt {
        // `identical-ifelseif-branches` compares `if` bodies against a trailing
        // `else` block, so a block reached as a statement has to render the
        // same way `block_fmt` renders it.
        Stmt::BlockStmt(b) => block_fmt(b),
        other => go_fmt(PrintNode::Stmt(other)),
    }
}

pub fn block_fmt(block: &BlockStmt) -> String {
    stmts_fmt(&block.list)
}

/// `astutils.GoFmt(expr)` through the real printer: binary spacing by
/// precedence (`something+10 <= 0`), function literals laid out over lines,
/// parentheses kept.
pub fn expr_gofmt(expr: &Expr) -> String {
    go_fmt(PrintNode::Expr(expr))
}
