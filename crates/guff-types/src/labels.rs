//! Port of go/types' `labels.go` — the label-checking 2nd pass over a function
//! body.
//!
//! Reports `DuplicateLabel`, `UnusedLabel`, `UndeclaredLabel`, `JumpOverDecl`
//! and `JumpIntoBlock` (a `goto` past a variable declaration or into a block),
//! and `MisplacedLabel` (a labeled `break`/`continue` whose target is not an
//! appropriate enclosing statement).
//!
//! The compiler does not run this pass: its parser checks branches, in other
//! words (`branches.rs`).
//!
//! There is no `Label` object kind here, so labels are tracked by name, and
//! `recordDef`/`recordUse` are left out.

use guff::ast::{BlockStmt, BranchStmt, Decl, LabeledStmt, Stmt};
use guff::token::Token;
use guff_types_errors::Code;

use crate::check::Checker;
use crate::hash::HashMap;

/// A label declaration (go/types' `Label`).
struct Label {
    pos: u32,
    used: bool,
}

/// The labels of a block and its enclosing blocks.
struct Block<'p, 'a> {
    parent: Option<&'p Block<'p, 'a>>,
    /// The labeled statement this block belongs to.
    lstmt: Option<&'a LabeledStmt>,
    /// The labels declared in this block.
    labels: Vec<&'a str>,
}

impl<'a> Block<'_, 'a> {
    /// Whether this or an enclosing block declares `name`.
    fn has_goto_target(&self, name: &str) -> bool {
        self.labels.contains(&name) || self.parent.is_some_and(|p| p.has_goto_target(name))
    }

    /// The innermost enclosing statement labeled `name`.
    fn enclosing_target(&self, name: &str) -> Option<&'a LabeledStmt> {
        match self.lstmt {
            Some(t) if t.label.name == name => Some(t),
            _ => self.parent.and_then(|p| p.enclosing_target(name)),
        }
    }
}

/// The jumps of a block whose label was not seen yet.
#[derive(Default)]
struct Jumps<'a> {
    fwd: Vec<&'a BranchStmt>,
    /// The last variable declaration (0: none), and the jumps before it.
    var_decl_pos: u32,
    bad: Vec<&'a BranchStmt>,
}

impl Jumps<'_> {
    /// Jumps over a variable declaration are possibly invalid (they may still
    /// jump out of the block and be ok).
    fn record_var_decl(&mut self, pos: u32) {
        self.var_decl_pos = pos;
        self.bad.clone_from(&self.fwd);
    }

    fn jumps_over_var_decl(&self, jmp: &BranchStmt) -> bool {
        self.var_decl_pos != 0 && self.bad.iter().any(|b| std::ptr::eq(*b, jmp))
    }
}

type Labels<'a> = HashMap<&'a str, Label>;

impl Checker {
    /// Check correct label use in `body`. Equivalent to `Checker.labels`.
    pub(crate) fn labels(&mut self, body: &BlockStmt) {
        let mut all: Labels = HashMap::default();
        let fwd_jumps = self.block_branches(&mut all, None, None, &body.list);

        // If there are any forward jumps left, no label was found for
        // the corresponding goto statements. Either those labels were
        // never defined, or they are inside blocks and not reachable
        // for the respective gotos.
        for jmp in fwd_jumps {
            let Some(label) = &jmp.label else { continue };
            let pos = label.pos().0 as u32;
            let name = &label.name;
            if let Some(alt) = all.get_mut(name.as_str()) {
                alt.used = true; // avoid another error
                self.error(pos, Code::JumpIntoBlock, format!("goto {name} jumps into block"));
            } else {
                self.error(pos, Code::UndeclaredLabel, format!("label {name} not declared"));
            }
        }

        // spec: "It is illegal to define a label that is never used."
        let mut unused: Vec<(u32, &str)> =
            all.iter().filter(|(_, l)| !l.used).map(|(name, l)| (l.pos, *name)).collect();
        unused.sort_unstable();
        for (pos, name) in unused {
            self.error(pos, Code::UnusedLabel, format!("label {name} declared and not used"));
        }
    }

    /// Process a block's statement list and return its outgoing forward jumps.
    fn block_branches<'a>(
        &mut self,
        all: &mut Labels<'a>,
        parent: Option<&Block<'_, 'a>>,
        lstmt: Option<&'a LabeledStmt>,
        list: &'a [Stmt],
    ) -> Vec<&'a BranchStmt> {
        let mut b = Block { parent, lstmt, labels: Vec::new() };
        let mut jumps = Jumps::default();
        for s in list {
            self.stmt_branches(all, &mut b, &mut jumps, None, s);
        }
        jumps.fwd
    }

    fn stmt_branches<'a>(
        &mut self,
        all: &mut Labels<'a>,
        b: &mut Block<'_, 'a>,
        jumps: &mut Jumps<'a>,
        lstmt: Option<&'a LabeledStmt>,
        s: &'a Stmt,
    ) {
        // Unresolved forward jumps inside a nested block become forward jumps
        // in the current block.
        let mut nested = |c: &mut Checker, lstmt, list: &'a [Stmt]| {
            let fwd = c.block_branches(all, Some(&*b), lstmt, list);
            jumps.fwd.extend(fwd);
        };
        match s {
            Stmt::DeclStmt(d) => {
                if let Decl::GenDecl(d) = &d.decl {
                    if d.tok == Some(Token::VAR) {
                        jumps.record_var_decl(d.tok_pos.0 as u32);
                    }
                }
            }

            Stmt::LabeledStmt(s) => {
                let name = s.label.name.as_str();
                let mut lstmt = lstmt;
                // declare non-blank label
                if name != "_" {
                    let pos = s.label.pos().0 as u32;
                    let alt = all.get(name).map(|alt| alt.pos);
                    if let Some(alt) = alt {
                        self.error_with_parts(
                            pos,
                            Code::DuplicateLabel,
                            format!("label {name} already declared"),
                            &[(alt, format!("other declaration of {name}"))],
                        );
                        // ok to continue
                    } else {
                        all.insert(name, Label { pos, used: false });
                        b.labels.push(name);
                    }
                    // resolve matching forward jumps and remove them
                    let (matching, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut jumps.fwd)
                        .into_iter()
                        .partition(|jmp| jmp.label.as_ref().is_some_and(|l| l.name == name));
                    jumps.fwd = rest;
                    if !matching.is_empty() && alt.is_none() {
                        all.get_mut(name).expect("inserted above").used = true;
                    }
                    for jmp in matching {
                        if jumps.jumps_over_var_decl(jmp) {
                            self.error_at_line(
                                jmp.label.as_ref().expect("matched by label").pos().0 as u32,
                                Code::JumpOverDecl,
                                format!("goto {name} jumps over variable declaration"),
                                jumps.var_decl_pos,
                            );
                        }
                    }
                    lstmt = Some(s);
                }
                self.stmt_branches(all, b, jumps, lstmt, &s.stmt);
            }

            Stmt::BranchStmt(s) => {
                let Some(label) = &s.label else {
                    return; // checked in the 1st pass (`stmt`)
                };
                let name = label.name.as_str();
                let pos = label.pos().0 as u32;
                let target = |b: &Block<'_, 'a>| b.enclosing_target(name).map(|t| &*t.stmt);
                match s.tok {
                    Token::BREAK => {
                        let valid = matches!(
                            target(b),
                            Some(
                                Stmt::SwitchStmt(_)
                                    | Stmt::TypeSwitchStmt(_)
                                    | Stmt::SelectStmt(_)
                                    | Stmt::ForStmt(_)
                                    | Stmt::RangeStmt(_)
                            )
                        );
                        if !valid {
                            self.error(pos, Code::MisplacedLabel, format!("invalid break label {name}"));
                            return;
                        }
                    }
                    Token::CONTINUE => {
                        if !matches!(target(b), Some(Stmt::ForStmt(_) | Stmt::RangeStmt(_))) {
                            self.error(pos, Code::MisplacedLabel, format!("invalid continue label {name}"));
                            return;
                        }
                    }
                    Token::GOTO => {
                        if !b.has_goto_target(name) {
                            // label may be declared later
                            jumps.fwd.push(s);
                            return;
                        }
                    }
                    _ => return,
                }
                if let Some(l) = all.get_mut(name) {
                    l.used = true;
                }
            }

            Stmt::AssignStmt(s) => {
                if s.tok == Some(Token::DEFINE) {
                    jumps.record_var_decl(s.lhs.first().map_or(s.tok_pos, |x| x.pos()).0 as u32);
                }
            }

            Stmt::BlockStmt(s) => nested(self, lstmt, &s.list),
            Stmt::IfStmt(s) => {
                nested(self, lstmt, &s.body.list);
                if let Some(e) = &s.else_ {
                    self.stmt_branches(all, b, jumps, lstmt, e);
                }
            }
            Stmt::CaseClause(s) => nested(self, None, &s.body),
            Stmt::SwitchStmt(s) => nested(self, lstmt, &s.body.list),
            Stmt::TypeSwitchStmt(s) => nested(self, lstmt, &s.body.list),
            Stmt::CommClause(s) => nested(self, None, &s.body),
            Stmt::SelectStmt(s) => nested(self, lstmt, &s.body.list),
            Stmt::ForStmt(s) => nested(self, lstmt, &s.body.list),
            Stmt::RangeStmt(s) => nested(self, lstmt, &s.body.list),
            _ => {}
        }
    }
}
