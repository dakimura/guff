//! `range` — omit redundant `_` value in range loops.

use guff::ast::{RangeStmt, Stmt};
use guff::token::Token;
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::failure::Failure;
use crate::util::{is_blank_ident, render_node, src_line_at};

pub struct Checker<'a> {
    pass: &'a Pass<'a>,
    failures: Vec<Failure>,
}

impl<'a> Checker<'a> {
    pub fn new(pass: &'a Pass<'a>) -> Self {
        Self {
            pass,
            failures: Vec::new(),
        }
    }

    pub fn visit(&mut self, n: NodeRef<'_>) {
                    let NodeRef::RangeStmt(rs) = n else { return; };
                    check_range(self.pass, rs, &mut self.failures);
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut c = Checker::new(pass);
    for file in pass.files() {
        walk::inspect(NodeRef::File(file), |n| {
            if let Some(n) = n {
                c.visit(n);
            }
            true
        });
    }
    c.into_failures()
}


fn check_range(pass: &Pass<'_>, rs: &RangeStmt, failures: &mut Vec<Failure>) {
    let Some(value) = &rs.value else {
        return;
    };
    if !is_blank_ident(value) {
        return;
    }
    let key = rs.key.as_ref().map(|k| render_node(pass, k)).unwrap_or_default();
    let tok = match rs.tok {
        Some(Token::DEFINE) => ":=",
        _ => "=",
    };
    failures.push(Failure {
        rule: "range",
        pos: value.pos().0 as u32,
        message: format!(
            "should omit 2nd value from range; this loop is equivalent to `for {key} {tok} range ...`"
        ),
        replacement_line: header_without_value(pass, rs),
        ..Failure::default()
    });
}

/// The loop's first line without its second variable: upstream's
/// `firstLineOf(file, &newRS, rs)`, the printed statement's first line after
/// the source line's indentation.
///
/// Upstream replaces the source line with it whatever else is on that line, so
/// `for i, _ := range s { f() }` loses its body and `L: for i, _ := …` its
/// label, and the file no longer parses. guff keeps the finding and offers no
/// fix there: the printed line has to account for everything on the source
/// line but a trailing comment.
fn header_without_value(pass: &Pass<'_>, rs: &RangeStmt) -> Option<String> {
    let (key, value) = (rs.key.as_ref()?, rs.value.as_ref()?);
    let file = pass.fset().file(rs.for_)?;
    // Physical lines: `//line` renumbers the others.
    let line_no = file.line_for(rs.for_, false);
    if file.line_for(value.end(), false) != line_no {
        return None;
    }
    let line = src_line_at(pass, rs.for_.0 as u32)?;
    let start = file.line_start(line_no as usize).0;
    let before = line.get(..usize::try_from(key.end().0 - start).ok()?)?;
    let after = line.get(usize::try_from(value.end().0 - start).ok()?..)?;

    let mut without = rs.clone();
    without.value = None;
    without.body.list.clear();
    let text = guff_analysis::code::stmt_text(pass, &Stmt::RangeStmt(Box::new(without)))?;
    let printed = text.lines().next()?;

    // go/printer moves spaces and drops redundant parentheses.
    let bare = |s: &str| s.replace(|c: char| c.is_ascii_whitespace() || c == '(' || c == ')', "");
    let source = bare(before) + &bare(after);
    let rest = source.strip_prefix(&bare(printed))?;
    if !rest.is_empty() && !rest.starts_with("//") {
        return None;
    }
    let indent = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
    Some(format!("{indent}{printed}"))
}
