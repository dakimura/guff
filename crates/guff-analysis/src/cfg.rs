//! Port of `golang.org/x/tools/go/cfg` (x/tools v0.52.0, the version
//! golangci-lint 2.15.0 pins): `cfg.go` and `builder.go`.
//!
//! A [`Cfg`] is the intraprocedural control-flow graph `cfg.New` builds for one
//! function body: blocks of statements, expressions and `ValueSpec`s, with
//! successor edges, a reachability bit and the block *kind* that records which
//! statement gave rise to the block. Analyzers that walk upstream's CFG — and
//! that prune or follow edges by [`BlockKind`], as `spancheck` does — need the
//! same block boundaries, the same kinds and the same node lists, so this is a
//! line-for-line port rather than a structural approximation (compare
//! `passes::facts::ctrlflow`, which only answers the no-return predicate).
//!
//! `mayReturn` is the caller's: `ctrlflow` passes `callMayReturn`, which is
//! [`crate::passes::facts::ctrlflow::CtrlFlowResult::call_never_returns`]
//! negated.

use std::collections::HashMap;

use guff::ast::{
    BlockStmt, BranchStmt, CallExpr, Decl, Expr, ForStmt, Ident, RangeStmt, ReturnStmt,
    SelectStmt, Spec, Stmt, SwitchStmt, TypeSwitchStmt, ValueSpec,
};
use guff::position::Pos;
use guff::token::Token;
use guff::walk::{expr_ref, stmt_ref, NodeRef};

/// `cfg.BlockKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockKind {
    Invalid,
    Unreachable,
    Body,
    ForBody,
    ForDone,
    ForLoop,
    ForPost,
    IfDone,
    IfElse,
    IfThen,
    Label,
    RangeBody,
    RangeDone,
    RangeLoop,
    SelectCaseBody,
    SelectDone,
    SelectAfterCase,
    SwitchCaseBody,
    SwitchDone,
    SwitchNextCase,
}

/// One element of `Block.Nodes`: a statement, an expression, a `ValueSpec`,
/// or the `ReturnStmt` `cfg.New` synthesizes when control falls off the end of
/// the body (`&ast.ReturnStmt{Return: body.End() - 1}`, which has no node of
/// its own in the source tree).
#[derive(Clone, Copy)]
pub enum CfgNode<'a> {
    Stmt(&'a Stmt),
    Expr(&'a Expr),
    ValueSpec(&'a ValueSpec),
    ImplicitReturn(Pos),
}

impl<'a> CfgNode<'a> {
    /// The node as a walkable [`NodeRef`]; `None` for the synthesized return,
    /// which has no children an inspection could visit.
    pub fn node_ref(self) -> Option<NodeRef<'a>> {
        match self {
            CfgNode::Stmt(s) => Some(stmt_ref(s)),
            CfgNode::Expr(e) => Some(expr_ref(e)),
            CfgNode::ValueSpec(v) => Some(NodeRef::ValueSpec(v)),
            CfgNode::ImplicitReturn(_) => None,
        }
    }
}

/// A `return` ending a block: `Block.Return()`.
#[derive(Clone, Copy)]
pub struct ReturnRef<'a> {
    /// `ReturnStmt.Return` — the keyword, or the closing brace for the
    /// synthesized return.
    pub pos: Pos,
    /// `ReturnStmt.Results` (empty for the synthesized return).
    pub results: &'a [Expr],
}

/// `cfg.Block`. Successors are indices into [`Cfg::blocks`].
pub struct Block<'a> {
    pub nodes: Vec<CfgNode<'a>>,
    pub succs: Vec<usize>,
    pub index: usize,
    pub live: bool,
    returns: bool,
    pub kind: BlockKind,
    /// The statement that gave rise to this block (`Block.Stmt`).
    pub stmt: Option<NodeRef<'a>>,
}

impl<'a> Block<'a> {
    /// `Block.Return`: the `return` that is this block's last node, if any.
    pub fn return_stmt(&self) -> Option<ReturnRef<'a>> {
        match self.nodes.last()? {
            CfgNode::Stmt(Stmt::ReturnStmt(ReturnStmt { return_, results })) => Some(ReturnRef {
                pos: *return_,
                results: results.as_slice(),
            }),
            CfgNode::ImplicitReturn(pos) => Some(ReturnRef {
                pos: *pos,
                results: &[],
            }),
            _ => None,
        }
    }
}

/// `cfg.CFG`. `blocks[0]` is the entry.
pub struct Cfg<'a> {
    pub blocks: Vec<Block<'a>>,
    noreturn: bool,
}

impl Cfg<'_> {
    /// `CFG.NoReturn`: the body lacks a reachable return statement.
    pub fn no_return(&self) -> bool {
        self.noreturn
    }
}

/// `cfg.New`.
pub fn new<'a>(body: &'a BlockStmt, may_return: &mut dyn FnMut(&'a CallExpr) -> bool) -> Cfg<'a> {
    let mut b = Builder {
        blocks: Vec::new(),
        may_return,
        current: None,
        lblocks: HashMap::new(),
        targets: Vec::new(),
    };
    b.current = Some(b.new_block(BlockKind::Body, Some(NodeRef::BlockStmt(body))));
    b.stmt_list(&body.list, None);

    // Compute liveness (reachability from entry point), breadth-first.
    let mut q = vec![0usize];
    while let Some(i) = q.pop() {
        if !b.blocks[i].live {
            b.blocks[i].live = true;
            q.extend(b.blocks[i].succs.iter().copied());
        }
    }

    // Does control fall off the end of the function's body?
    // Make implicit return explicit.
    if let Some(cur) = b.current {
        if b.blocks[cur].live {
            b.blocks[cur].returns = true;
            b.blocks[cur].nodes.push(CfgNode::ImplicitReturn(body.rbrace));
        }
    }

    let noreturn = !b.blocks.iter().any(|bl| bl.live && bl.returns);
    Cfg {
        blocks: b.blocks,
        noreturn,
    }
}

/// Destinations associated with unlabeled for/switch/select stmts.
#[derive(Default, Clone, Copy)]
struct Targets {
    break_: Option<usize>,
    continue_: Option<usize>,
    fallthrough: Option<usize>,
}

/// Destinations associated with a labeled block.
struct LBlock {
    goto: usize,
    break_: Option<usize>,
    continue_: Option<usize>,
}

struct Builder<'a, 'm> {
    blocks: Vec<Block<'a>>,
    may_return: &'m mut dyn FnMut(&'a CallExpr) -> bool,
    current: Option<usize>,
    lblocks: HashMap<&'a str, LBlock>,
    /// Innermost last (upstream's linked `targets` stack).
    targets: Vec<Targets>,
}

impl<'a> Builder<'a, '_> {
    /// `stmt(s)` — with the statement's label, which upstream threads through
    /// a `goto start` tail call.
    fn stmt(&mut self, s: &'a Stmt) {
        self.stmt_labeled(s, None);
    }

    fn stmt_labeled(&mut self, s: &'a Stmt, label: Option<&'a str>) {
        match s {
            Stmt::BadStmt(_)
            | Stmt::SendStmt(_)
            | Stmt::IncDecStmt(_)
            | Stmt::GoStmt(_)
            | Stmt::EmptyStmt(_)
            | Stmt::AssignStmt(_) => self.add(CfgNode::Stmt(s)),

            Stmt::DeferStmt(_) => {
                self.add(CfgNode::Stmt(s));
                // Assume conservatively that this behaves like
                // `defer func() { recover() }`.
                if let Some(c) = self.current {
                    self.blocks[c].returns = true;
                }
            }

            Stmt::ExprStmt(es) => {
                self.add(CfgNode::Stmt(s));
                if let Expr::CallExpr(call) = &es.x {
                    if !(self.may_return)(call) {
                        // Calls to panic, os.Exit, etc, never return.
                        self.current = Some(self.new_block(BlockKind::Unreachable, Some(stmt_ref(s))));
                    }
                }
            }

            Stmt::DeclStmt(d) => {
                // Treat each var ValueSpec as a separate statement.
                if let Decl::GenDecl(g) = &d.decl {
                    if g.tok == Some(Token::VAR) {
                        for spec in &g.specs {
                            if let Spec::ValueSpec(vs) = spec {
                                self.add(CfgNode::ValueSpec(vs));
                            }
                        }
                    }
                }
            }

            Stmt::LabeledStmt(ls) => {
                let name = ls.label.name.as_str();
                let goto = self.labeled_block(&ls.label, Some(s));
                self.jump(goto);
                self.current = Some(goto);
                self.stmt_labeled(&ls.stmt, Some(name));
            }

            Stmt::ReturnStmt(_) => {
                if let Some(c) = self.current {
                    self.blocks[c].returns = true;
                }
                self.add(CfgNode::Stmt(s));
                self.current = Some(self.new_block(BlockKind::Unreachable, Some(stmt_ref(s))));
            }

            Stmt::BranchStmt(br) => self.branch_stmt(br, s),

            Stmt::BlockStmt(bs) => self.stmt_list(&bs.list, None),

            Stmt::IfStmt(is) => {
                if let Some(init) = &is.init {
                    self.stmt(init);
                }
                let then = self.new_block(BlockKind::IfThen, Some(stmt_ref(s)));
                let done = self.new_block(BlockKind::IfDone, Some(stmt_ref(s)));
                let else_ = if is.else_.is_some() {
                    self.new_block(BlockKind::IfElse, Some(stmt_ref(s)))
                } else {
                    done
                };
                self.add(CfgNode::Expr(&is.cond));
                self.ifelse(then, else_);
                self.current = Some(then);
                self.stmt_list(&is.body.list, None);
                self.jump(done);

                if let Some(e) = &is.else_ {
                    self.current = Some(else_);
                    self.stmt(e);
                    self.jump(done);
                }

                self.current = Some(done);
            }

            Stmt::SwitchStmt(ss) => self.switch_stmt(ss, s, label),
            Stmt::TypeSwitchStmt(ts) => self.type_switch_stmt(ts, s, label),
            Stmt::SelectStmt(ss) => self.select_stmt(ss, s, label),
            Stmt::ForStmt(fs) => self.for_stmt(fs, s, label),
            Stmt::RangeStmt(rs) => self.range_stmt(rs, s, label),

            // Upstream panics ("unexpected statement kind"): a clause only
            // ever appears inside a switch/select body, which is handled
            // above.
            Stmt::CaseClause(_) | Stmt::CommClause(_) => {}
        }
    }

    fn stmt_list(&mut self, list: &'a [Stmt], _label: Option<&'a str>) {
        for s in list {
            self.stmt(s);
        }
    }

    fn branch_stmt(&mut self, br: &'a BranchStmt, s: &'a Stmt) {
        let mut block = None;
        match br.tok {
            Token::BREAK => {
                if let Some(l) = &br.label {
                    self.labeled_block(l, None);
                    block = self.lblocks.get(l.name.as_str()).and_then(|lb| lb.break_);
                } else {
                    block = self.targets.iter().rev().find_map(|t| t.break_);
                }
            }
            Token::CONTINUE => {
                if let Some(l) = &br.label {
                    self.labeled_block(l, None);
                    block = self.lblocks.get(l.name.as_str()).and_then(|lb| lb.continue_);
                } else {
                    block = self.targets.iter().rev().find_map(|t| t.continue_);
                }
            }
            Token::FALLTHROUGH => {
                block = self.targets.iter().rev().find_map(|t| t.fallthrough);
            }
            Token::GOTO => {
                if let Some(l) = &br.label {
                    block = Some(self.labeled_block(l, None));
                }
            }
            _ => {}
        }
        let block = match block {
            Some(b) => b,
            // ill-typed (e.g. undefined label)
            None => self.new_block(BlockKind::Unreachable, Some(stmt_ref(s))),
        };
        self.jump(block);
        self.current = Some(self.new_block(BlockKind::Unreachable, Some(stmt_ref(s))));
    }

    fn switch_stmt(&mut self, ss: &'a SwitchStmt, s: &'a Stmt, label: Option<&'a str>) {
        if let Some(init) = &ss.init {
            self.stmt(init);
        }
        if let Some(tag) = &ss.tag {
            self.add(CfgNode::Expr(tag));
        }
        let done = self.new_block(BlockKind::SwitchDone, Some(stmt_ref(s)));
        if let Some(l) = label {
            self.set_label_break(l, done);
        }
        // We pull the default case (if present) down to the end. But each
        // fallthrough label must point to the next body block in source
        // order, so we preallocate a body block (fallthru) for the next case.
        let mut default_body: Option<&'a [Stmt]> = None;
        let mut default_fallthrough = None;
        let mut fallthru: Option<usize> = None;
        let mut default_block = None;
        let clauses = &ss.body.list;
        let ncases = clauses.len();
        for (i, clause) in clauses.iter().enumerate() {
            let body = match fallthru {
                Some(b) => b,
                None => self.new_block(BlockKind::SwitchCaseBody, Some(stmt_ref(clause))), // first case only
            };

            // Preallocate body block for the next case.
            fallthru = Some(done);
            if i + 1 < ncases {
                fallthru = Some(self.new_block(BlockKind::SwitchCaseBody, Some(stmt_ref(&clauses[i + 1]))));
            }

            let Stmt::CaseClause(cc) = clause else {
                continue;
            };
            if cc.list.is_empty() {
                // Default case.
                default_body = Some(&cc.body);
                default_fallthrough = fallthru;
                default_block = Some(body);
                continue;
            }

            let mut next_cond = None;
            for cond in &cc.list {
                let nc = self.new_block(BlockKind::SwitchNextCase, Some(stmt_ref(clause)));
                next_cond = Some(nc);
                self.add(CfgNode::Expr(cond)); // one half of the tag==cond condition
                self.ifelse(body, nc);
                self.current = Some(nc);
            }
            self.current = Some(body);
            self.targets.push(Targets {
                break_: Some(done),
                continue_: None,
                fallthrough: fallthru,
            });
            self.stmt_list(&cc.body, None);
            self.targets.pop();
            self.jump(done);
            self.current = next_cond;
        }
        if let Some(db) = default_block {
            self.jump(db);
            self.current = Some(db);
            self.targets.push(Targets {
                break_: Some(done),
                continue_: None,
                fallthrough: default_fallthrough,
            });
            self.stmt_list(default_body.unwrap_or(&[]), None);
            self.targets.pop();
        }
        self.jump(done);
        self.current = Some(done);
    }

    fn type_switch_stmt(&mut self, ts: &'a TypeSwitchStmt, s: &'a Stmt, label: Option<&'a str>) {
        if let Some(init) = &ts.init {
            self.stmt(init);
        }
        self.add(CfgNode::Stmt(&ts.assign));

        let done = self.new_block(BlockKind::SwitchDone, Some(stmt_ref(s)));
        if let Some(l) = label {
            self.set_label_break(l, done);
        }
        let mut default_: Option<&'a [Stmt]> = None;
        for clause in &ts.body.list {
            let Stmt::CaseClause(cc) = clause else {
                continue;
            };
            if cc.list.is_empty() {
                default_ = Some(&cc.body);
                continue;
            }
            let body = self.new_block(BlockKind::SwitchCaseBody, Some(stmt_ref(clause)));
            let mut next = None;
            for _casetype in &cc.list {
                let n = self.new_block(BlockKind::SwitchNextCase, Some(stmt_ref(clause)));
                next = Some(n);
                // casetype is a type, so don't call b.add(casetype).
                self.ifelse(body, n);
                self.current = Some(n);
            }
            self.current = Some(body);
            self.type_case_body(&cc.body, done);
            self.current = next;
        }
        if let Some(body) = default_ {
            self.type_case_body(body, done);
        } else {
            self.jump(done);
        }
        self.current = Some(done);
    }

    fn type_case_body(&mut self, body: &'a [Stmt], done: usize) {
        self.targets.push(Targets {
            break_: Some(done),
            ..Targets::default()
        });
        self.stmt_list(body, None);
        self.targets.pop();
        self.jump(done);
    }

    fn select_stmt(&mut self, ss: &'a SelectStmt, s: &'a Stmt, label: Option<&'a str>) {
        // First evaluate channel expressions.
        for clause in &ss.body.list {
            if let Stmt::CommClause(cc) = clause {
                if let Some(comm) = &cc.comm {
                    self.stmt(comm);
                }
            }
        }

        let done = self.new_block(BlockKind::SelectDone, Some(stmt_ref(s)));
        if let Some(l) = label {
            self.set_label_break(l, done);
        }

        let mut default_body: Option<&'a [Stmt]> = None;
        for clause in &ss.body.list {
            let Stmt::CommClause(cc) = clause else {
                continue;
            };
            let Some(comm) = &cc.comm else {
                default_body = Some(&cc.body);
                continue;
            };
            let body = self.new_block(BlockKind::SelectCaseBody, Some(stmt_ref(clause)));
            let next = self.new_block(BlockKind::SelectAfterCase, Some(stmt_ref(clause)));
            self.ifelse(body, next);
            self.current = Some(body);
            self.targets.push(Targets {
                break_: Some(done),
                ..Targets::default()
            });
            match comm.as_ref() {
                Stmt::ExprStmt(_) => {} // <-ch
                Stmt::AssignStmt(a) => {
                    // x := <-states[state].Chan
                    if let Some(lhs) = a.lhs.first() {
                        self.add(CfgNode::Expr(lhs));
                    }
                }
                _ => {}
            }
            self.stmt_list(&cc.body, None);
            self.targets.pop();
            self.jump(done);
            self.current = Some(next);
        }
        if let Some(body) = default_body {
            self.targets.push(Targets {
                break_: Some(done),
                ..Targets::default()
            });
            self.stmt_list(body, None);
            self.targets.pop();
            self.jump(done);
        }
        self.current = Some(done);
    }

    fn for_stmt(&mut self, fs: &'a ForStmt, s: &'a Stmt, label: Option<&'a str>) {
        if let Some(init) = &fs.init {
            self.stmt(init);
        }
        let body = self.new_block(BlockKind::ForBody, Some(stmt_ref(s)));
        let done = self.new_block(BlockKind::ForDone, Some(stmt_ref(s))); // target of 'break'
        let mut loop_ = body; // target of back-edge
        if fs.cond.is_some() {
            loop_ = self.new_block(BlockKind::ForLoop, Some(stmt_ref(s)));
        }
        let mut cont = loop_; // target of 'continue'
        if fs.post.is_some() {
            cont = self.new_block(BlockKind::ForPost, Some(stmt_ref(s)));
        }
        if let Some(l) = label {
            self.set_label_break(l, done);
            if let Some(lb) = self.lblocks.get_mut(l) {
                lb.continue_ = Some(cont);
            }
        }
        self.jump(loop_);
        self.current = Some(loop_);
        if loop_ != body {
            if let Some(cond) = &fs.cond {
                self.add(CfgNode::Expr(cond));
            }
            self.ifelse(body, done);
            self.current = Some(body);
        }
        self.targets.push(Targets {
            break_: Some(done),
            continue_: Some(cont),
            fallthrough: None,
        });
        self.stmt_list(&fs.body.list, None);
        self.targets.pop();
        self.jump(cont);

        if let Some(post) = &fs.post {
            self.current = Some(cont);
            self.stmt(post);
            self.jump(loop_); // back-edge
        }
        self.current = Some(done);
    }

    fn range_stmt(&mut self, rs: &'a RangeStmt, s: &'a Stmt, label: Option<&'a str>) {
        self.add(CfgNode::Expr(&rs.x));
        if let Some(k) = &rs.key {
            self.add(CfgNode::Expr(k));
        }
        if let Some(v) = &rs.value {
            self.add(CfgNode::Expr(v));
        }

        let loop_ = self.new_block(BlockKind::RangeLoop, Some(stmt_ref(s)));
        self.jump(loop_);
        self.current = Some(loop_);

        let body = self.new_block(BlockKind::RangeBody, Some(stmt_ref(s)));
        let done = self.new_block(BlockKind::RangeDone, Some(stmt_ref(s)));
        self.ifelse(body, done);
        self.current = Some(body);

        if let Some(l) = label {
            self.set_label_break(l, done);
            if let Some(lb) = self.lblocks.get_mut(l) {
                lb.continue_ = Some(loop_);
            }
        }
        self.targets.push(Targets {
            break_: Some(done),
            continue_: Some(loop_),
            fallthrough: None,
        });
        self.stmt_list(&rs.body.list, None);
        self.targets.pop();
        self.jump(loop_); // back-edge
        self.current = Some(done);
    }

    // -------- helpers --------

    fn set_label_break(&mut self, label: &str, done: usize) {
        if let Some(lb) = self.lblocks.get_mut(label) {
            lb.break_ = Some(done);
        }
    }

    /// `labeledBlock`: the branch target associated with the label, created
    /// if needed. Returns its `_goto` block.
    fn labeled_block(&mut self, label: &'a Ident, stmt: Option<&'a Stmt>) -> usize {
        let goto = match self.lblocks.get(label.name.as_str()) {
            Some(lb) => lb.goto,
            None => {
                let goto = self.new_block(BlockKind::Label, None);
                self.lblocks.insert(
                    label.name.as_str(),
                    LBlock {
                        goto,
                        break_: None,
                        continue_: None,
                    },
                );
                goto
            }
        };
        // Fill in the label later (in case of forward goto).
        // Stmt may be set already if labels are duplicated (ill-typed).
        if let Some(s) = stmt {
            if self.blocks[goto].stmt.is_none() {
                self.blocks[goto].stmt = Some(stmt_ref(s));
            }
        }
        goto
    }

    fn new_block(&mut self, kind: BlockKind, stmt: Option<NodeRef<'a>>) -> usize {
        let index = self.blocks.len();
        self.blocks.push(Block {
            nodes: Vec::new(),
            succs: Vec::new(),
            index,
            live: false,
            returns: false,
            kind,
            stmt,
        });
        index
    }

    fn add(&mut self, n: CfgNode<'a>) {
        if let Some(c) = self.current {
            self.blocks[c].nodes.push(n);
        }
    }

    /// Adds an edge from the current block to the target block, and sets
    /// `current` to none.
    fn jump(&mut self, target: usize) {
        if let Some(c) = self.current.take() {
            self.blocks[c].succs.push(target);
        }
    }

    /// Emits edges from the current block to the `t` and `f` blocks, and sets
    /// `current` to none.
    fn ifelse(&mut self, t: usize, f: usize) {
        if let Some(c) = self.current.take() {
            self.blocks[c].succs.push(t);
            self.blocks[c].succs.push(f);
        }
    }
}
