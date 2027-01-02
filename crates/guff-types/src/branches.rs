//! Port of `cmd/compile/internal/syntax/branches.go` — what the compiler says
//! about `break`, `continue`, `fallthrough`, `goto` and labels.
//!
//! The compiler's parser checks each function body when it has read it, and
//! types2 does not check branches again (`IgnoreBranchErrors`). So these errors
//! come before every type error, in the order the bodies end
//! ([`Checker::report_branches`]), and the words are not go/types'
//! (`labels.rs` and `stmt.rs`).

use guff::ast::{BlockStmt, BranchStmt, Decl, Spec, Stmt};
use guff::token::Token;
use guff::walk::{walk, NodeRef, Visitor};
use guff::Pos;
use guff_types_errors::Code;

use crate::api::TypeCheckError;
use crate::check::Checker;
use crate::exprstring::expr_string;
use crate::hash::HashMap;

/// A label declaration. `block` and `lstmt` are told apart by position: a block
/// by its start, a labeled statement by its label.
struct Label<'a> {
    /// The start of the block containing the declaration.
    block: u32,
    pos: u32,
    stmt: &'a Stmt,
    used: bool,
}

struct Block<'a> {
    parent: Option<&'a Block<'a>>,
    start: u32,
    /// The label of the statement associated with this block, or 0.
    lstmt: u32,
}

impl Block<'_> {
    fn any(&self, f: &dyn Fn(&Block) -> bool) -> bool {
        f(self) || self.parent.is_some_and(|p| p.any(f))
    }
}

/// The statement an unlabeled `break` leaves.
#[derive(Clone, Copy, PartialEq)]
enum Breaks {
    None,
    Loop,
    Switch { clauses: usize },
    TypeSwitch,
    Select,
}

#[derive(Clone, Copy)]
struct Targets {
    breaks: Breaks,
    continues: bool,
    /// The index of the immediately enclosing case of a switch.
    case: Option<usize>,
}

/// The `goto`s of a block whose label was not seen yet.
#[derive(Default)]
struct Gotos<'a> {
    fwd: Vec<&'a BranchStmt>,
    /// The last variable declaration, if any: its position and name.
    var: Option<(u32, String)>,
    /// The `goto`s before it. They may still jump out of the block and be ok.
    bad: Vec<&'a BranchStmt>,
}

impl Gotos<'_> {
    fn record_var_decl(&mut self, pos: Pos, name: String) {
        self.var = Some((pos.0 as u32, name));
        self.bad.clone_from(&self.fwd);
    }
}

struct LabelScope<'a> {
    labels: HashMap<&'a str, Label<'a>>,
    errors: Vec<TypeCheckError>,
}

fn pos_of(b: &BranchStmt) -> u32 {
    b.label.as_ref().map_or(b.tok_pos, |l| l.pos()).0 as u32
}

/// The errors for the branches of `body`. Equivalent to `checkBranches`.
fn check_branches(body: &BlockStmt) -> Vec<TypeCheckError> {
    let mut ls = LabelScope { labels: HashMap::default(), errors: Vec::new() };
    let ctxt = Targets { breaks: Breaks::None, continues: false, case: None };
    let fwd = ls.block_branches(None, ctxt, 0, body.lbrace, &body.list);

    // If there are any forward gotos left, no matching label was
    // found for them. Either those labels were never defined, or
    // they are inside blocks and not reachable from the gotos.
    for s in fwd {
        let Some(label) = &s.label else { continue };
        let name = label.name.as_str();
        if let Some(l) = ls.labels.get_mut(name) {
            l.used = true; // avoid "defined and not used" error
            let at = l.block;
            let msg = format!("goto {name} jumps into block starting");
            ls.error(pos_of(s), Code::JumpIntoBlock, msg, at);
        } else {
            ls.error(pos_of(s), Code::UndeclaredLabel, format!("label {name} not defined"), 0);
        }
    }

    // spec: "It is illegal to define a label that is never used."
    let mut unused: Vec<(u32, &str)> =
        ls.labels.iter().filter(|(_, l)| !l.used).map(|(name, l)| (l.pos, *name)).collect();
    unused.sort_unstable();
    for (pos, name) in unused {
        ls.error(pos, Code::UnusedLabel, format!("label {name} defined and not used"), 0);
    }

    ls.errors
}

/// The errors of every function body in a file, with where the body ends.
struct Bodies(Vec<(Pos, Vec<TypeCheckError>)>);

impl<'a> Visitor<'a> for Bodies {
    fn enter(&mut self, node: NodeRef<'a>) -> bool {
        let body = match node {
            NodeRef::FuncDecl(d) => d.body.as_ref(),
            NodeRef::FuncLit(f) => Some(&f.body),
            _ => None,
        };
        if let Some(body) = body {
            self.0.push((body.rbrace, check_branches(body)));
        }
        true
    }
}

impl Checker {
    /// Note whether `body` has a branch error. Bodies are checked out of order,
    /// and one the checker never gets to has its errors too, so
    /// [`Checker::report_branches`] does the reporting.
    pub(crate) fn note_branches(&mut self, body: &BlockStmt) {
        self.branch_errors = self.branch_errors || !check_branches(body).is_empty();
    }

    /// Put the errors for branches before all others, as the parser has them:
    /// by file, then in the order the bodies end. In a package without errors
    /// every body was checked, so there is nothing to look for.
    pub(crate) fn report_branches(&mut self) {
        if self.conf.go_types_positions
            || self.ignore_func_bodies
            || (self.errors.is_empty() && !self.branch_errors)
        {
            return;
        }
        let mut errors: Vec<TypeCheckError> = Vec::new();
        for file in &self.files {
            let mut bodies = Bodies(Vec::new());
            walk(&mut bodies, NodeRef::File(file));
            bodies.0.sort_by_key(|(end, _)| end.0);
            errors.extend(bodies.0.into_iter().flat_map(|(_, errors)| errors));
        }
        errors.append(&mut self.errors);
        self.errors = errors;
    }
}

impl<'a> LabelScope<'a> {
    fn error(&mut self, pos: u32, code: Code, msg: String, at: u32) {
        self.errors.push(TypeCheckError { pos, code, msg, at, at_line: false });
    }

    /// Whether `name` is declared in `b` or a block around it.
    fn has_goto_target(&mut self, b: &Block, name: &str) -> bool {
        let Some(l) = self.labels.get_mut(name) else {
            return false;
        };
        l.used = true; // even if it's not a valid target
        let block = l.block;
        b.any(&|b| b.start == block)
    }

    /// The statement labeled `name`, `Some(None)` when it is not around `b`,
    /// `None` when there is no such label.
    fn enclosing_target(&mut self, b: &Block, name: &str) -> Option<Option<&'a Stmt>> {
        let l = self.labels.get_mut(name)?;
        l.used = true; // even if it's not a valid target
        let (pos, stmt) = (l.pos, l.stmt);
        Some(b.any(&|b| b.lstmt == pos).then_some(stmt))
    }

    fn block_branches(
        &mut self,
        parent: Option<&Block>,
        ctxt: Targets,
        lstmt: u32,
        start: Pos,
        body: &'a [Stmt],
    ) -> Vec<&'a BranchStmt> {
        let b = Block { parent, start: start.0 as u32, lstmt };
        let mut gotos = Gotos::default();
        // A fallthrough statement counts as last statement in a statement
        // list even if there are trailing empty statements; remove them.
        let len = body.iter().rposition(|s| !matches!(s, Stmt::EmptyStmt(_))).map_or(0, |i| i + 1);
        for (i, stmt) in body[..len].iter().enumerate() {
            self.stmt_branches(&b, ctxt, &mut gotos, i + 1 == len, stmt);
        }
        gotos.fwd
    }

    fn stmt_branches(
        &mut self,
        b: &Block,
        ctxt: Targets,
        gotos: &mut Gotos<'a>,
        last: bool,
        mut stmt: &'a Stmt,
    ) {
        let mut lstmt = 0;
        while let Stmt::LabeledStmt(s) = stmt {
            // declare non-blank label
            if s.label.name != "_" {
                self.declare_label(b, gotos, s);
                lstmt = s.label.pos().0 as u32;
            }
            stmt = &s.stmt;
        }

        let inner = Targets { case: None, ..ctxt };
        // Unresolved forward gotos from the inner block become forward gotos
        // for the current block.
        let mut inner_block = |ctxt, start, body: &'a [Stmt]| {
            let fwd = self.block_branches(Some(b), ctxt, lstmt, start, body);
            gotos.fwd.extend(fwd);
        };
        match stmt {
            Stmt::DeclStmt(d) => {
                let Decl::GenDecl(d) = &d.decl else { return };
                if d.tok != Some(Token::VAR) {
                    return;
                }
                // the first VarDecl will do
                if let Some(Spec::ValueSpec(v)) = d.specs.first() {
                    if let Some(name) = v.names.first() {
                        gotos.record_var_decl(name.pos(), name.name.clone());
                    }
                }
            }
            Stmt::AssignStmt(s) if s.tok == Some(Token::DEFINE) => {
                let names: Vec<String> = s.lhs.iter().map(expr_string).collect();
                gotos.record_var_decl(s.tok_pos, names.join(", "));
            }
            Stmt::BranchStmt(s) if s.label.is_none() => self.unlabeled(ctxt, last, s),
            Stmt::BranchStmt(s) => self.labeled(b, gotos, s),

            Stmt::BlockStmt(s) => inner_block(inner, s.lbrace, &s.list),
            Stmt::IfStmt(s) => {
                inner_block(inner, s.body.lbrace, &s.body.list);
                if let Some(e) = &s.else_ {
                    inner_block(inner, e.pos(), std::slice::from_ref(&**e));
                }
            }
            Stmt::ForStmt(s) => {
                let inner = Targets { breaks: Breaks::Loop, continues: true, case: None };
                inner_block(inner, s.body.lbrace, &s.body.list);
            }
            Stmt::RangeStmt(s) => {
                let inner = Targets { breaks: Breaks::Loop, continues: true, case: None };
                inner_block(inner, s.body.lbrace, &s.body.list);
            }
            Stmt::SwitchStmt(_) | Stmt::TypeSwitchStmt(_) | Stmt::SelectStmt(_) => {
                let (breaks, clauses) = match stmt {
                    Stmt::SwitchStmt(s) => {
                        (Breaks::Switch { clauses: s.body.list.len() }, &s.body.list)
                    }
                    Stmt::TypeSwitchStmt(s) => (Breaks::TypeSwitch, &s.body.list),
                    Stmt::SelectStmt(s) => (Breaks::Select, &s.body.list),
                    _ => unreachable!("matched above"),
                };
                for (i, c) in clauses.iter().enumerate() {
                    let inner = Targets { breaks, case: Some(i), ..ctxt };
                    match c {
                        Stmt::CaseClause(c) => inner_block(inner, c.case, &c.body),
                        Stmt::CommClause(c) => inner_block(inner, c.case, &c.body),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn declare_label(&mut self, b: &Block, gotos: &mut Gotos<'a>, s: &'a guff::ast::LabeledStmt) {
        let name = s.label.name.as_str();
        let pos = s.label.pos().0 as u32;
        if let Some(alt) = self.labels.get(name).map(|l| l.pos) {
            self.error(pos, Code::DuplicateLabel, format!("label {name} already defined"), alt);
        } else {
            self.labels.insert(name, Label { block: b.start, pos, stmt: &s.stmt, used: false });
        }
        // resolve matching forward gotos
        let (matching, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut gotos.fwd)
            .into_iter()
            .partition(|g| g.label.as_ref().is_some_and(|l| l.name == name));
        gotos.fwd = rest;
        for g in matching {
            self.labels.get_mut(name).expect("declared above").used = true;
            let Some((at, var)) = &gotos.var else { continue };
            if gotos.bad.iter().any(|bad| std::ptr::eq(*bad, g)) {
                let msg = format!("goto {name} jumps over declaration of {var}");
                self.error(pos_of(g), Code::JumpOverDecl, msg, *at);
            }
        }
    }

    fn unlabeled(&mut self, ctxt: Targets, last: bool, s: &BranchStmt) {
        let (code, msg) = match s.tok {
            Token::BREAK if ctxt.breaks == Breaks::None => {
                (Code::MisplacedBreak, "break is not in a loop, switch, or select")
            }
            Token::CONTINUE if !ctxt.continues => {
                (Code::MisplacedContinue, "continue is not in a loop")
            }
            Token::FALLTHROUGH => {
                let msg = match (ctxt.breaks, ctxt.case) {
                    (Breaks::TypeSwitch, _) => "cannot fallthrough in type switch",
                    (Breaks::Switch { clauses }, Some(i)) if last => {
                        if i + 1 != clauses {
                            return; // fallthrough ok
                        }
                        "cannot fallthrough final case in switch"
                    }
                    _ => "fallthrough statement out of place",
                };
                (Code::MisplacedFallthrough, msg)
            }
            _ => return,
        };
        self.error(s.tok_pos.0 as u32, code, msg.to_string(), 0);
    }

    fn labeled(&mut self, b: &Block, gotos: &mut Gotos<'a>, s: &'a BranchStmt) {
        let Some(label) = &s.label else { return };
        let name = label.name.as_str();
        let (word, valid) = match s.tok {
            Token::GOTO => {
                if !self.has_goto_target(b, name) {
                    // label may be declared later
                    gotos.fwd.push(s);
                }
                return;
            }
            Token::BREAK => {
                let target = self.enclosing_target(b, name);
                let ok = matches!(
                    target,
                    Some(Some(
                        Stmt::SwitchStmt(_)
                            | Stmt::TypeSwitchStmt(_)
                            | Stmt::SelectStmt(_)
                            | Stmt::ForStmt(_)
                            | Stmt::RangeStmt(_)
                    ))
                );
                ("break", target.map(|_| ok))
            }
            Token::CONTINUE => {
                let target = self.enclosing_target(b, name);
                let ok = matches!(target, Some(Some(Stmt::ForStmt(_) | Stmt::RangeStmt(_))));
                ("continue", target.map(|_| ok))
            }
            _ => return,
        };
        let msg = match valid {
            Some(true) => return,
            Some(false) => format!("invalid {word} label {name}"),
            None => format!("{word} label not defined: {name}"),
        };
        self.error(pos_of(s), Code::MisplacedLabel, msg, 0);
    }
}
