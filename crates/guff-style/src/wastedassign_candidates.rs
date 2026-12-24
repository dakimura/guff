//! Which functions [`crate::wastedassign`] needs SSA for.
//!
//! Upstream builds the whole package and asks go/ssa about every `Store`.
//! Building is nearly all of the analyzer's cost, and almost every store is
//! read in a way the syntax already shows. This module lists the stores of each
//! `FuncDecl` and keeps the function only if one of them might be reported.
//!
//! It must never drop a function that has a report. A store is ruled out by one
//! of two arguments:
//!
//! - **`check_func` would drop it.** The next mention of the variable below it
//!   is a read that no enclosing block's `return`/`break`/`continue` cuts off,
//!   which implies `ast_value_is_read_before_redef`; or a literal captures the
//!   variable. See [`Scan::read_below`].
//! - **The SSA would call it read.** Control flow leads from the store to a
//!   read of the variable with no other store on the way. See
//!   [`Scan::flows_to_read`]. Everything it is unsure about counts as "no".
//!   (guff-ssa leaves out some code of generic functions, such as the body of a
//!   `range` over a type parameter. go/ssa does not, so the syntax is right
//!   about the reads in there.)
//!
//! The stores listed are the ones guff-ssa gives both a position and the
//! address of a named local; the position is always the identifier's. No other
//! store can be reported: a parameter's spill, a type switch's variable and a
//! go1.22 loop variable's copy have no position, and a `return` that stores
//! into named results loads them right back.

use std::collections::HashSet;

use guff::ast::{BlockStmt, Decl, Expr, ForStmt, FuncDecl, FuncType, Ident, RangeStmt, Stmt};
use guff::commentmap::node_end;
use guff::token::Token;
use guff::walk::{preorder, NodeRef};
use guff_analysis::Pass;
use guff_types::object::var::VarKind;
use guff_types::{Info, ObjectArena, ObjectData, ObjectId, TypeArena, TypeData};

use crate::wastedassign::unparen;

/// The functions with a store that might be reported, by the node id of their
/// name.
pub(crate) fn candidate_decls(pass: &Pass<'_>) -> HashSet<u32> {
    let mut out = HashSet::new();
    let (Some(info), Some(arenas)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref()) else {
        return out;
    };
    let mut buf = Vec::new();
    for file in pass.files() {
        let imports_unsafe = file.imports.iter().any(|i| i.path.value.contains("unsafe"));
        for decl in &file.decls {
            let Decl::FuncDecl(fd) = decl else {
                continue;
            };
            // go/ssa builds no function for `func _`.
            if fd.body.is_none() || fd.name.name == "_" {
                continue;
            }
            let mut scan = Scan::new(&arenas.types, &arenas.objects, info, std::mem::take(&mut buf), !imports_unsafe);
            scan.walk(fd);
            if scan.may_waste() {
                out.insert(fd.name.id);
            }
            buf = scan.mentions;
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Declared,
    /// The `x` of `x = …`, `x += …`, `x++` or `for x = range`.
    Stored,
    /// The same where the old value is read first: `x++`, `x += …`,
    /// `x = f(x)`.
    ReadStored,
    Used,
    /// Inside the argument of `len` or `cap`. `len(x.array)` is a constant and
    /// reads nothing.
    Measured,
    /// A `return` without operands, which reads every named result.
    BareReturn,
}

/// One appearance of an object.
struct Mention {
    obj: ObjectId,
    pos: u32,
    kind: Kind,
    /// Start of the innermost `FuncLit` whose body is around it, 0 outside any.
    lit: u32,
}

struct StoreSite<'a> {
    id: &'a Ident,
    /// Position range of the right-hand sides, if any.
    rhs: (u32, u32),
    /// Where the statement's operands end. Mentions between the store's
    /// position and here are evaluated before it.
    operands_end: u32,
    /// The statement reads the old value whatever its operands are.
    reads_old: bool,
    /// End of the innermost block around the store that ends in a `return` or
    /// a branch. Reads below it may be out of reach.
    cut: u32,
    /// Innermost [`Frame`] around the store.
    frame: usize,
}

/// A construct control flow leaves in a way of its own.
struct Frame<'a> {
    parent: Option<usize>,
    end: u32,
    cut: u32,
    kind: FrameKind<'a>,
}

enum FrameKind<'a> {
    /// A block, or the body of a `case`.
    List(&'a [Stmt]),
    For(&'a ForStmt),
    Range(&'a RangeStmt),
    /// `switch` and `select`: what an unlabelled `break` leaves.
    Switch,
    /// `body` is where the body starts: the signature is evaluated outside.
    Func { results: Vec<ObjectId>, lit: u32, body: u32 },
}

/// What a stretch of code does first to a variable.
enum Met {
    Nothing,
    Read,
    Store,
    /// Something else, or not clear when.
    Unsure,
}

/// How control leaves a statement list.
enum Exit {
    Falls,
    Break,
    Continue,
    Unknown,
}

struct Scan<'a, 'p> {
    types: &'p TypeArena,
    objects: &'p ObjectArena,
    info: &'p Info,
    /// Sorted by object, then position, once the walk is over.
    mentions: Vec<Mention>,
    stores: Vec<StoreSite<'a>>,
    /// Every definition, whatever it defines: (name, position, object).
    names: Vec<(&'a str, u32, ObjectId)>,
    frames: Vec<Frame<'a>>,
    top: Option<usize>,
    /// Position ranges of the `for` post statements.
    posts: Vec<(u32, u32)>,
    /// End of the last `len` or `cap` argument seen.
    measured_end: u32,
    /// Off where `unsafe` is imported: `unsafe.Sizeof(x)` mentions `x` and
    /// reads nothing.
    follow_flow: bool,
}

impl<'a, 'p> Scan<'a, 'p> {
    fn new(
        types: &'p TypeArena,
        objects: &'p ObjectArena,
        info: &'p Info,
        mut mentions: Vec<Mention>,
        follow_flow: bool,
    ) -> Self {
        mentions.clear();
        Scan {
            types,
            objects,
            info,
            mentions,
            stores: Vec::new(),
            names: Vec::new(),
            frames: Vec::new(),
            top: None,
            posts: Vec::new(),
            measured_end: 0,
            follow_flow,
        }
    }

    /// Leaves the frames that end at or before `pos`. The walk follows source
    /// order, so those are done with.
    fn leave_ended(&mut self, pos: u32) {
        while let Some(top) = self.top {
            if self.frames[top].end > pos {
                break;
            }
            self.top = self.frames[top].parent;
        }
    }

    fn push(&mut self, pos: u32, end: u32, ends_block: bool, kind: FrameKind<'a>) {
        self.leave_ended(pos);
        let cut = match self.top {
            _ if ends_block => end,
            Some(top) => self.frames[top].cut,
            None => u32::MAX,
        };
        self.frames.push(Frame { parent: self.top, end, cut, kind });
        self.top = Some(self.frames.len() - 1);
    }

    fn push_func(&mut self, pos: u32, block: &BlockStmt, ty: &FuncType, lit: u32) {
        let results = ty
            .results
            .iter()
            .flat_map(|r| &r.list)
            .flat_map(|f| &f.names)
            .filter_map(|id| object_of(self.info, id))
            .collect();
        let body = block.pos().0 as u32;
        self.push(pos, block.end().0 as u32, false, FrameKind::Func { results, lit, body });
    }

    fn store(&mut self, e: &'a Expr, rhs: (u32, u32), operands_end: u32, reads_old: bool) {
        if let Expr::Ident(id) = unparen(e) {
            self.store_ident(id, rhs, operands_end, reads_old);
        }
    }

    fn store_ident(&mut self, id: &'a Ident, rhs: (u32, u32), operands_end: u32, reads_old: bool) {
        // `_` has an object in `_ := …`, but no location.
        if id.name == "_" {
            return;
        }
        self.leave_ended(id.name_pos.0 as u32);
        let Some(frame) = self.top else {
            return;
        };
        let cut = self.frames[frame].cut;
        self.stores.push(StoreSite { id, rhs, operands_end, reads_old, cut, frame });
    }

    /// The innermost function whose body is around `pos`, the current position:
    /// its named results and [`Mention::lit`].
    fn func(&self, pos: u32) -> Option<(&[ObjectId], u32)> {
        let mut at = self.top;
        while let Some(i) = at {
            if let FrameKind::Func { results, lit, body } = &self.frames[i].kind {
                if pos >= *body {
                    return Some((results, *lit));
                }
            }
            at = self.frames[i].parent;
        }
        None
    }

    fn walk(&mut self, fd: &'a FuncDecl) {
        let Some(body) = &fd.body else {
            return;
        };
        // From 0, so that the receiver and the name are inside too.
        self.push_func(0, body, &fd.ty, 0);
        preorder(NodeRef::FuncDecl(fd), |n| {
            self.visit(n);
            true
        });
    }

    fn visit(&mut self, n: NodeRef<'a>) {
        match n {
            NodeRef::BlockStmt(b)
                if matches!(b.list.first(), Some(Stmt::CaseClause(_) | Stmt::CommClause(_))) =>
            {
                // The clauses do not follow one another; each is a list.
            }
            NodeRef::BlockStmt(b) => {
                let ends = matches!(b.list.last(), Some(Stmt::ReturnStmt(_) | Stmt::BranchStmt(_)));
                self.push(b.pos().0 as u32, b.end().0 as u32, ends, FrameKind::List(&b.list));
            }
            NodeRef::CaseClause(c) => {
                self.push(c.case.0 as u32, node_end(n).0 as u32, false, FrameKind::List(&c.body));
            }
            NodeRef::CommClause(c) => {
                self.push(c.case.0 as u32, node_end(n).0 as u32, false, FrameKind::List(&c.body));
            }
            NodeRef::SwitchStmt(s) => {
                self.push(s.switch.0 as u32, s.body.end().0 as u32, false, FrameKind::Switch);
            }
            NodeRef::TypeSwitchStmt(s) => {
                self.push(s.switch.0 as u32, s.body.end().0 as u32, false, FrameKind::Switch);
            }
            NodeRef::SelectStmt(s) => {
                self.push(s.select_.0 as u32, s.body.end().0 as u32, false, FrameKind::Switch);
            }
            NodeRef::ForStmt(f) => {
                self.push(f.for_.0 as u32, f.body.end().0 as u32, false, FrameKind::For(f));
                self.posts.extend(f.post.as_deref().map(|p| (p.pos().0 as u32, p.end().0 as u32)));
            }
            NodeRef::RangeStmt(r) => {
                self.push(r.for_.0 as u32, r.body.end().0 as u32, false, FrameKind::Range(r));
                let body = r.body.pos().0 as u32;
                for e in [&r.key, &r.value].into_iter().flatten() {
                    self.store(e, (0, 0), body, false);
                }
            }
            NodeRef::FuncLit(fl) => {
                let pos = fl.ty.pos().0 as u32;
                self.push_func(pos, &fl.body, &fl.ty, pos);
            }
            NodeRef::AssignStmt(a) => {
                let rhs = expr_range(&a.rhs);
                let compound = !matches!(a.tok, Some(Token::ASSIGN | Token::DEFINE));
                for lhs in &a.lhs {
                    self.store(lhs, rhs, rhs.1, compound);
                }
            }
            NodeRef::IncDecStmt(inc) => self.store(&inc.x, (0, 0), 0, true),
            NodeRef::ValueSpec(vs) if !vs.values.is_empty() => {
                let rhs = expr_range(&vs.values);
                for id in &vs.names {
                    self.store_ident(id, rhs, rhs.1, false);
                }
            }
            NodeRef::ReturnStmt(r) if r.results.is_empty() => {
                let pos = r.return_.0 as u32;
                self.leave_ended(pos);
                if let Some((results, lit)) = self.func(pos) {
                    let bare: Vec<Mention> = results
                        .iter()
                        .map(|&obj| Mention { obj, pos, kind: Kind::BareReturn, lit })
                        .collect();
                    self.mentions.extend(bare);
                }
            }
            NodeRef::CallExpr(c) => {
                // An argument that is just a variable is `has_constant_len`'s.
                if let (Expr::Ident(f), [arg]) = (unparen(&c.fun), c.args.as_slice()) {
                    if matches!(f.name.as_str(), "len" | "cap") && !matches!(unparen(arg), Expr::Ident(_)) {
                        self.measured_end = self.measured_end.max(arg.end().0 as u32);
                    }
                }
            }
            NodeRef::Ident(id) => {
                let (obj, kind) = match self.info.defs.get(&id.id) {
                    Some(Some(obj)) => (*obj, Kind::Declared),
                    Some(None) => return,
                    None => match self.info.uses.get(&id.id) {
                        Some(obj) if (id.name_pos.0 as u32) < self.measured_end => (*obj, Kind::Measured),
                        Some(obj) => (*obj, Kind::Used),
                        None => return,
                    },
                };
                let pos = id.name_pos.0 as u32;
                self.leave_ended(pos);
                let lit = self.func(pos).map_or(0, |(_, lit)| lit);
                if kind == Kind::Declared {
                    self.names.push((id.name.as_str(), pos, obj));
                }
                self.mentions.push(Mention { obj, pos, kind, lit });
            }
            _ => {}
        }
    }

    /// Whether some store might be reported. Consumes the walk's results.
    fn may_waste(&mut self) -> bool {
        self.mentions.sort_unstable_by_key(|m| (m.obj, m.pos));
        self.names.sort_unstable();
        let sites: Vec<(usize, usize)> = (0..self.stores.len())
            .filter_map(|i| {
                let id = self.stores[i].id;
                let obj = object_of(self.info, id)?;
                Some((i, self.index_of(obj, id.name_pos.0 as u32)))
            })
            .collect();
        for &(i, at) in &sites {
            let s = &self.stores[i];
            let reads = s.reads_old || {
                let from = self.index_of(self.mentions[at].obj, s.rhs.0);
                self.mentions[from..]
                    .first()
                    .is_some_and(|m| {
                        m.obj == self.mentions[at].obj && m.pos < s.rhs.1 && m.kind == Kind::Used
                    })
            };
            if self.mentions[at].kind == Kind::Used {
                self.mentions[at].kind = if reads { Kind::ReadStored } else { Kind::Stored };
            }
        }
        let mut follow_flow = None;
        sites.iter().any(|&(i, at)| {
            let s = &self.stores[i];
            !(self.is_package_var(self.mentions[at].obj)
                || self.read_below(s, at)
                || *follow_flow.get_or_insert_with(|| self.follow_flow && !self.may_have_dead_code())
                    && self.flows_to_read(s, at))
        })
    }

    /// Whether a statement may be out of reach of the one before it. Its reads
    /// are then no reads at all, and [`Scan::flows_to_read`] would count them.
    fn may_have_dead_code(&self) -> bool {
        self.frames.iter().any(|f| {
            matches!(f.kind, FrameKind::List([before_last @ .., _]) if !falls_through(before_last))
        })
    }

    /// Index of the first mention of `obj` at or after `pos`.
    fn index_of(&self, obj: ObjectId, pos: u32) -> usize {
        self.mentions.partition_point(|m| (m.obj, m.pos) < (obj, pos))
    }

    fn is_package_var(&self, obj: ObjectId) -> bool {
        matches!(self.objects.get(obj), ObjectData::Var(v) if v.kind() == VarKind::Package)
    }

    /// Whether `check_func` is certain to drop this store, whatever the SSA
    /// says of it.
    ///
    /// `check_func` finds the variable by *name* (`local_obj_for_alloc`: the
    /// closest definition above the store), so under a shadowing declaration
    /// that has gone out of scope it asks about the wrong variable, and nothing
    /// is certain.
    ///
    /// Otherwise it drops the store when `ast_value_is_read_before_redef`
    /// holds. A read above [`StoreSite::cut`] that is the next mention (the
    /// right-hand side of the same assignment aside) implies that: every range
    /// in `unreachable_use_ranges` starts at the end of a block that ends in a
    /// `return` or a branch, so none covers the read, and the next definition,
    /// whichever of them count, comes after it.
    fn read_below(&self, s: &StoreSite<'_>, at: usize) -> bool {
        let is_use = |m: &Mention| matches!(m.kind, Kind::Used | Kind::Measured);
        let Mention { obj, pos, .. } = self.mentions[at];
        let first = self.index_of(obj, 0);
        let mut of_obj = self.mentions[first..].iter().take_while(|m| m.obj == obj);
        let Some(declared) = of_obj.clone().find(|m| m.kind == Kind::Declared) else {
            // A type switch's variable: see [`Scan::is_declared`].
            return false;
        };
        let above = self.names.partition_point(|&(n, p, _)| (n, p) <= (s.id.name.as_str(), pos));
        if above == 0 || self.names[above - 1].2 != obj {
            return false;
        }
        // Captured by a literal it is not declared in.
        if of_obj.any(|m| m.lit > declared.pos) {
            return true;
        }
        self.mentions[at + 1..]
            .iter()
            .take_while(|m| m.obj == obj)
            .find(|m| !(is_use(m) && m.pos >= s.rhs.0 && m.pos < s.rhs.1))
            .is_some_and(|m| is_use(m) && m.pos < s.cut)
    }

    /// The first mention of `obj` in `[from, to)`.
    fn first_in(&self, obj: ObjectId, from: u32, to: u32) -> Option<&Mention> {
        self.mentions.get(self.index_of(obj, from)).filter(|m| m.obj == obj && m.pos < to)
    }

    /// What running the code in `[from, to)` from its start meets first.
    fn meets(&self, obj: ObjectId, from: u32, to: u32) -> Met {
        let Some(m) = self.first_in(obj, from, to) else {
            return Met::Nothing;
        };
        // A post statement stands above the loop's body and runs after it, if
        // at all. (A post statement asked about by itself is fine.)
        if self.posts.iter().any(|&(start, end)| from < start && start <= m.pos && m.pos < end) {
            return Met::Unsure;
        }
        match m.kind {
            Kind::Used | Kind::ReadStored | Kind::BareReturn => Met::Read,
            Kind::Stored => Met::Store,
            Kind::Declared | Kind::Measured => Met::Unsure,
        }
    }

    /// Whether control can go from the store to a read of its variable without
    /// passing another store to it, which is what makes the SSA walk answer
    /// "not wasted".
    ///
    /// Follows the statements after the store outwards through the enclosing
    /// constructs. Within a stretch that is reached from its start, the first
    /// mention in source order is reached with no other mention before it: that
    /// takes a function without dead code, and [`Scan::meets`] for the one
    /// statement that does not run where it stands. So the answer is what the
    /// first stretch with a mention says.
    fn flows_to_read(&self, s: &StoreSite<'_>, at: usize) -> bool {
        let Mention { obj, pos, .. } = self.mentions[at];
        if self.has_constant_len(obj) || !self.is_declared(obj) {
            return false;
        }
        // `x, x = 1, 2` stores twice, the first time for nothing.
        let own_mentions = self.mentions[at + 1..].iter().take_while(|m| m.obj == obj && m.pos < s.operands_end);
        if own_mentions.into_iter().any(|m| matches!(m.kind, Kind::Stored | Kind::ReadStored)) {
            return false;
        }
        // Where the current stretch starts, and the position that picks the
        // statement it starts in.
        let mut from = s.operands_end.max(pos + 1);
        let mut inside = pos;
        // Whether `from` is still in the store's own statement.
        let mut own = true;
        let mut leaving = Exit::Falls;
        let mut frame = Some(s.frame);
        while let Some(i) = frame {
            let f = &self.frames[i];
            frame = f.parent;
            match &f.kind {
                FrameKind::Func { .. } => return false,
                FrameKind::List(stmts) => {
                    if !matches!(leaving, Exit::Falls) {
                        continue;
                    }
                    let mut next = stmts.partition_point(|st| (st.pos().0 as u32) <= inside);
                    if next > 0 {
                        if own {
                            // The rest of the statement, then what follows it.
                            next -= 1;
                        } else {
                            from = stmts[next - 1].end().0 as u32;
                        }
                    }
                    let mut to = from;
                    for st in &stmts[next..] {
                        to = st.end().0 as u32;
                        leaving = exit_of(st);
                        if !matches!(leaving, Exit::Falls) {
                            break;
                        }
                    }
                    match self.meets(obj, from, to) {
                        Met::Read => return true,
                        Met::Store | Met::Unsure => return false,
                        Met::Nothing => {}
                    }
                    own = false;
                    inside = f.end - 1;
                }
                FrameKind::Switch => {
                    if matches!(leaving, Exit::Break) {
                        leaving = Exit::Falls;
                    }
                }
                FrameKind::For(fs) => {
                    let body = fs.body.pos().0 as u32;
                    let post = fs.post.as_deref().map(|p| (p.pos().0 as u32, p.end().0 as u32));
                    let cond = fs.cond.as_ref().map(|c| (c.pos().0 as u32, c.end().0 as u32));
                    if own && pos < body {
                        // In the header: the rest of the store's statement,
                        // the condition, the body and, after an init, the post.
                        let in_post = post.is_some_and(|p| pos >= p.0);
                        let header = if in_post { post } else { fs.init.as_deref().map(|s| (0, s.end().0 as u32)) };
                        let rest = header.map(|h| (from, h.1));
                        let reaches_post = matches!(exit_of_block(&fs.body), Exit::Falls | Exit::Continue);
                        let post = post.filter(|_| !in_post && reaches_post);
                        for (start, end) in [rest, cond, Some((body, f.end)), post].into_iter().flatten() {
                            match self.meets(obj, start, end) {
                                Met::Read => return true,
                                // The condition may still end the loop first.
                                Met::Store if start >= body || Some((start, end)) == post => break,
                                Met::Store | Met::Unsure => return false,
                                Met::Nothing => {}
                            }
                        }
                        if cond.is_none() {
                            return false;
                        }
                        own = false;
                        continue;
                    }
                    if matches!(leaving, Exit::Break) {
                        leaving = Exit::Falls;
                        continue;
                    }
                    for (start, end) in [post, cond].into_iter().flatten() {
                        match self.meets(obj, start, end) {
                            Met::Read => return true,
                            Met::Store | Met::Unsure => return false,
                            Met::Nothing => {}
                        }
                    }
                    match self.meets(obj, body, f.end) {
                        Met::Read => return true,
                        // Among others, declared inside: gone by the next
                        // iteration.
                        Met::Unsure => return false,
                        // The next iteration stores first; there may be none.
                        Met::Store | Met::Nothing => {}
                    }
                    if cond.is_none() {
                        return false;
                    }
                    leaving = Exit::Falls;
                }
                FrameKind::Range(r) => {
                    let body = r.body.pos().0 as u32;
                    if own && pos < body {
                        // The body runs next, and what follows the loop only
                        // if the body lets it.
                        if self.first_in(obj, body, f.end).is_none()
                            && matches!(exit_of_block(&r.body), Exit::Unknown)
                        {
                            return false;
                        }
                        continue;
                    }
                    if !matches!(leaving, Exit::Break) {
                        // The key and value are stored only if there is a next
                        // iteration, and then before anything in the body.
                        let header = self.first_in(obj, r.for_.0 as u32, r.x.pos().0 as u32);
                        if header.is_none() {
                            match self.meets(obj, body, f.end) {
                                Met::Read => return true,
                                Met::Unsure => return false,
                                Met::Store | Met::Nothing => {}
                            }
                        }
                    }
                    leaving = Exit::Falls;
                }
            }
            if matches!(leaving, Exit::Unknown) {
                return false;
            }
        }
        false
    }

    /// Whether an identifier declares `obj`. None does for a type switch's
    /// variable: each clause has an object of its own, set on the way into the
    /// clause. A loop around the switch does not carry the value to the reads
    /// in the next iteration, and no mention says so.
    fn is_declared(&self, obj: ObjectId) -> bool {
        self.mentions[self.index_of(obj, 0)..]
            .iter()
            .take_while(|m| m.obj == obj)
            .any(|m| m.kind == Kind::Declared)
    }

    /// Whether `len(obj)` is a constant, and so mentions the variable without
    /// reading it: an array, or a pointer to one.
    fn has_constant_len(&self, obj: ObjectId) -> bool {
        let types = self.types;
        let Some(typ) = obj.typ(self.objects) else {
            return true;
        };
        match types.get(typ.underlying(types)) {
            TypeData::Array(_) => true,
            TypeData::Pointer(p) => {
                matches!(types.get(p.elem().underlying(types)), TypeData::Array(_))
            }
            _ => false,
        }
    }
}

/// How control leaves `st`: [`Exit::Falls`] if it can run off the end.
fn exit_of(st: &Stmt) -> Exit {
    let falls = match st {
        Stmt::ReturnStmt(_) => false,
        Stmt::BranchStmt(b) => {
            return match b.tok {
                Token::BREAK if b.label.is_none() => Exit::Break,
                Token::CONTINUE if b.label.is_none() => Exit::Continue,
                _ => Exit::Unknown,
            }
        }
        Stmt::ExprStmt(e) => !is_panic(&e.x),
        Stmt::BlockStmt(b) => return exit_of_block(b),
        Stmt::LabeledStmt(l) => return exit_of(&l.stmt),
        Stmt::IfStmt(i) => match i.else_.as_deref() {
            None => true,
            Some(e) => falls_through(&i.body.list) || matches!(exit_of(e), Exit::Falls),
        },
        Stmt::ForStmt(f) => f.cond.is_some(),
        Stmt::SwitchStmt(s) => switch_falls(&s.body, true),
        Stmt::TypeSwitchStmt(s) => switch_falls(&s.body, true),
        Stmt::SelectStmt(s) => switch_falls(&s.body, false),
        _ => true,
    };
    if falls {
        Exit::Falls
    } else {
        Exit::Unknown
    }
}

fn exit_of_block(b: &BlockStmt) -> Exit {
    b.list
        .iter()
        .map(exit_of)
        .find(|e| !matches!(e, Exit::Falls))
        .unwrap_or(Exit::Falls)
}

fn falls_through(list: &[Stmt]) -> bool {
    list.iter().all(|st| matches!(exit_of(st), Exit::Falls))
}

/// `may_skip`: with no `default`, control can pass by every clause.
fn switch_falls(body: &BlockStmt, may_skip: bool) -> bool {
    let mut has_default = false;
    for clause in &body.list {
        let (is_default, list) = match clause {
            Stmt::CaseClause(c) => (c.list.is_empty(), &c.body),
            Stmt::CommClause(c) => (false, &c.body),
            _ => continue,
        };
        has_default |= is_default;
        // An unlabelled `break` leaves the switch and nothing more.
        let exit = list.iter().map(exit_of).find(|e| !matches!(e, Exit::Falls));
        if matches!(exit, None | Some(Exit::Break)) {
            return true;
        }
    }
    may_skip && !has_default
}

fn is_panic(e: &Expr) -> bool {
    matches!(unparen(e), Expr::CallExpr(c)
        if matches!(unparen(&c.fun), Expr::Ident(id) if id.name == "panic"))
}

fn expr_range(list: &[Expr]) -> (u32, u32) {
    match (list.first(), list.last()) {
        (Some(first), Some(last)) => (first.pos().0 as u32, last.end().0 as u32),
        _ => (0, 0),
    }
}

fn object_of(info: &Info, id: &Ident) -> Option<ObjectId> {
    match info.defs.get(&id.id) {
        Some(def) => *def,
        None => info.uses.get(&id.id).copied(),
    }
}
