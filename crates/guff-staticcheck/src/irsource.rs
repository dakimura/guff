//! `Source().Pos()` of a value in honnef's IR.
//!
//! go/ir keeps the AST node on every value and `report.Related` points at the
//! start of that node. guff-ssa follows go/ssa, where a position is a token
//! inside the node (the `(` of a call, the operator of a comparison) or absent
//! (`Extract`, constants, `MakeInterface`). [`Sources`] maps one to the other
//! with the package's syntax. It walks every file, so build it only once there
//! is something to report.

use std::collections::{HashMap, HashSet};

use guff::ast::{Decl, Expr, Ident, Spec, Stmt};
use guff::token::Token;
use guff::walk::{preorder, stmt_ref, NodeRef};
use guff_analysis::callcheck::flatten_ir_value;
use guff_analysis::code::{is_nil, object_of, unparen};
use guff_analysis::passes::buildir::BuildIrResult;
use guff_analysis::Pass;
use guff_ssa::arena::ArenaId;
use guff_ssa::function::Function;
use guff_ssa::ids::{BlockId, FuncId, InstrId, PackageId};
use guff_ssa::instr::{Extract, InstrData};
use guff_ssa::program::Program;
use guff_ssa::value::Value;
use guff_types::{ObjectId, OperandMode};

/// What the value first seen under an expression was made by.
#[derive(Clone, Copy)]
enum Made<'a> {
    /// The expression itself.
    By(u32),
    /// The operand: the expression is a conversion call.
    Converts { at: u32, arg: &'a Expr },
    /// The expression assigned to it: `x` in `x = f()` or `var x = f()`.
    Assigned(&'a Expr),
    /// A statement: `x` in `x++`, `x += y`, `for x := range y`, `x, y = f()`.
    Stmt(u32),
}

/// The destinations of `x, y = f()`, by position.
enum Tuple {
    /// Every `Extract` of an assignment has the statement as its source.
    Stmt(u32),
    /// Those of a `var x, y = f()` have the names.
    Names(Vec<u32>),
}

pub(crate) struct Sources<'a> {
    pass: &'a Pass<'a>,
    /// The position guff-ssa stamps → the start of the node.
    starts: HashMap<u32, u32>,
    /// The start of a multi-value expression → where its values went.
    tuples: HashMap<u32, Tuple>,
    /// Selector expression node id → its `Sel`.
    sels: HashMap<u32, u32>,
    /// The `Sel` of an addressable `x.f` → the start of `x.f`.
    fields: HashMap<u32, u32>,
    /// Expression node id → what made its value.
    made: HashMap<u32, Made<'a>>,
    /// Variable → its definitions in source order.
    defs: HashMap<ObjectId, Vec<(u32, Def<'a>)>>,
    /// The name in `x, y := …` → the start of the statement, the source of the
    /// variables it declares.
    declared: HashMap<u32, u32>,
    /// The name in `var x, y …` → the start of the specification, the source of
    /// the variables of the package that it declares.
    specs: HashMap<u32, u32>,
    /// The variable a type switch declares in a clause → the clause and the
    /// `x` of `x.(type)`.
    clause_vars: HashMap<ObjectId, (u32, &'a Expr)>,
    /// Variable → where it is given a value: the node id of the name and the
    /// value, if there is one of its own.
    writes: HashMap<ObjectId, Vec<(u32, Option<&'a Expr>)>>,
    /// The `nil`s of `case nil` in type switches.
    clause_nils: HashSet<u32>,
    /// The operator of a comparison → its left operand. For a switch with a tag,
    /// the start of each case → the tag.
    compared: HashMap<u32, &'a Expr>,
}

/// What a definition gives a variable.
#[derive(Clone, Copy)]
enum Def<'a> {
    Expr(&'a Expr),
    /// A nil or a zero, which has its source here: the assignment statement,
    /// or the name in a declaration without a value.
    Zero(u32),
}

fn pos_of(e: &Expr) -> u32 {
    e.pos().0 as u32
}

/// The first expression `v` is the value of: node id and position.
fn first_ref(func: &Function, v: Value) -> Option<(u32, u32)> {
    func.live_blocks().flat_map(|(_, b)| &b.instrs).find_map(|&id| match func.instrs.get(id) {
        InstrData::DebugRef(d) if d.x == v && d.expr_id != 0 => {
            Some((d.expr_id, func.pos(id).0 as u32))
        }
        _ => None,
    })
}

/// The package `f` is written in; a literal or an instance may have none itself.
fn orig_pkg(prog: &Program, f: &Function) -> Option<PackageId> {
    let f = f.top_level_origin.map_or(f, |origin| prog.functions.get(origin));
    f.pkg.or_else(|| orig_pkg(prog, prog.functions.get(f.parent?)))
}

impl<'a> Sources<'a> {
    pub(crate) fn new(pass: &'a Pass<'a>) -> Self {
        let mut s = Self {
            pass,
            starts: HashMap::new(),
            tuples: HashMap::new(),
            sels: HashMap::new(),
            fields: HashMap::new(),
            made: HashMap::new(),
            defs: HashMap::new(),
            declared: HashMap::new(),
            specs: HashMap::new(),
            clause_vars: HashMap::new(),
            writes: HashMap::new(),
            clause_nils: HashSet::new(),
            compared: HashMap::new(),
        };
        for file in pass.files() {
            preorder(NodeRef::File(file), |n| {
                s.node(n);
                true
            });
        }
        s
    }

    fn node(&mut self, n: NodeRef<'a>) {
        let mut start = |token: guff::Pos, at: guff::Pos| {
            self.starts.insert(token.0 as u32, at.0 as u32);
        };
        match n {
            NodeRef::CallExpr(c) => {
                start(c.lparen, c.pos());
                if let ([arg], true) = (c.args.as_slice(), self.is_type(&c.fun)) {
                    self.made.insert(c.id, Made::Converts { at: c.pos().0 as u32, arg });
                }
            }
            NodeRef::IndexExpr(x) => start(x.lbrack, x.x.pos()),
            NodeRef::SliceExpr(x) => start(x.lbrack, x.x.pos()),
            NodeRef::BinaryExpr(x) => {
                start(x.op_pos, x.x.pos());
                if matches!(x.op, Token::EQL | Token::NEQ) {
                    self.compared.insert(x.op_pos.0 as u32, &x.x);
                }
            }
            NodeRef::SwitchStmt(x) => {
                let Some(tag) = &x.tag else { return };
                for clause in &x.body.list {
                    let Stmt::CaseClause(cc) = clause else { continue };
                    self.compared.extend(cc.list.iter().map(|e| (pos_of(e), tag)));
                }
            }
            NodeRef::FuncType(x) => {
                for id in x.results.iter().flat_map(|r| &r.list).flat_map(|f| &f.names) {
                    self.define(id, Def::Zero(id.name_pos.0 as u32));
                }
            }
            NodeRef::TypeSwitchStmt(x) => {
                let tag = match x.assign.as_ref() {
                    Stmt::AssignStmt(a) => a.rhs.first().map(unparen),
                    _ => None,
                };
                for clause in &x.body.list {
                    let Stmt::CaseClause(cc) = clause else { continue };
                    let info = self.pass.types_info();
                    let obj = info.and_then(|i| i.implicits.get(&cc.id));
                    if let (Some(&obj), Some(Expr::TypeAssertExpr(ta))) = (obj, tag) {
                        self.clause_vars.insert(obj, (cc.case.0 as u32, &ta.x));
                        // guff-ssa has a type test at each `case`.
                        self.tuples.insert(cc.case.0 as u32, Tuple::Stmt(x.assign.pos().0 as u32));
                    }
                    let nils = cc.list.iter().filter(|e| is_nil(self.pass, unparen(e)));
                    self.clause_nils.extend(nils.map(pos_of));
                }
            }
            // `case y := <-c` takes the result of the select. A select with
            // nothing else is a plain receive.
            NodeRef::SelectStmt(x) if x.body.list.len() > 1 => {
                for clause in &x.body.list {
                    let Stmt::CommClause(cc) = clause else { continue };
                    let Some(Stmt::AssignStmt(a)) = cc.comm.as_deref() else { continue };
                    if let (Some(l), Some(Expr::UnaryExpr(recv))) = (a.lhs.first(), a.rhs.first().map(unparen)) {
                        self.made.insert(recv.id, Made::Stmt(pos_of(l)));
                    }
                }
            }
            NodeRef::TypeAssertExpr(x) => start(x.lparen, x.x.pos()),
            NodeRef::CompositeLit(x) => {
                start(x.lbrace, x.ty.as_ref().map_or(x.lbrace, |t| t.pos()));
            }
            NodeRef::SelectorExpr(x) => {
                let sel = x.sel.name_pos.0 as u32;
                self.sels.insert(x.id, sel);
                let info = self.pass.types_info();
                if info.and_then(|i| i.types.get(&x.id)).is_some_and(|tv| tv.mode == OperandMode::Variable) {
                    self.fields.insert(sel, x.x.pos().0 as u32);
                }
            }
            NodeRef::IncDecStmt(x) => {
                start(x.tok_pos, x.x.pos());
                self.made.insert(unparen(&x.x).id(), Made::Stmt(pos_of(&x.x)));
            }
            NodeRef::RangeStmt(x) => {
                for e in x.key.iter().chain(&x.value) {
                    self.made.insert(unparen(e).id(), Made::Stmt(x.for_.0 as u32));
                    if let Expr::Ident(id) = unparen(e) {
                        self.write(id, None);
                    }
                }
            }
            NodeRef::AssignStmt(x) => {
                let Some(first) = x.lhs.first() else { return };
                let at = pos_of(first);
                if x.tok == Some(Token::DEFINE) {
                    self.declared.extend(x.lhs.iter().map(|l| (pos_of(l), at)));
                }
                if !matches!(x.tok, Some(Token::ASSIGN | Token::DEFINE)) {
                    start(x.tok_pos, first.pos());
                    self.made.insert(unparen(first).id(), Made::Stmt(at));
                } else if x.lhs.len() == x.rhs.len() {
                    for (l, r) in x.lhs.iter().zip(&x.rhs) {
                        let l = unparen(l);
                        self.made.insert(l.id(), Made::Assigned(r));
                        if let Expr::Ident(id) = l {
                            self.define(id, self.def(r, at));
                            self.write(id, Some(r));
                        }
                    }
                } else {
                    for l in &x.lhs {
                        self.made.insert(unparen(l).id(), Made::Stmt(at));
                        if let Expr::Ident(id) = unparen(l) {
                            self.write(id, None);
                        }
                    }
                    if let [r] = x.rhs.as_slice() {
                        self.tuples.insert(pos_of(unparen(r)), Tuple::Stmt(at));
                    }
                }
            }
            NodeRef::ValueSpec(x) => {
                let at = x.names[0].name_pos.0 as u32;
                self.specs.extend(x.names.iter().map(|id| (id.name_pos.0 as u32, at)));
                if x.values.len() == x.names.len() {
                    for (id, r) in x.names.iter().zip(&x.values) {
                        self.made.insert(id.id, Made::Assigned(r));
                        self.define(id, self.def(r, at));
                        self.write(id, Some(r));
                    }
                } else if let [r] = x.values.as_slice() {
                    let names = x.names.iter().map(|id| id.name_pos.0 as u32).collect();
                    self.tuples.insert(pos_of(unparen(r)), Tuple::Names(names));
                    x.names.iter().for_each(|id| self.write(id, None));
                } else {
                    for id in &x.names {
                        self.define(id, Def::Zero(id.name_pos.0 as u32));
                    }
                }
            }
            _ => {}
        }
    }

    /// The value `r` in a definition that starts at `at`: the source of an
    /// untyped nil is the whole statement.
    fn def(&self, r: &'a Expr, at: u32) -> Def<'a> {
        if is_nil(self.pass, unparen(r)) {
            Def::Zero(at)
        } else {
            Def::Expr(r)
        }
    }

    /// Whether the comparison of `x` with nil at `pos`, in `fid`, is one go/ir
    /// does not have, or `x` may be the variable of a type switch: there `switch
    /// y := x.(type)` is an instruction of its own that yields the `y` of every
    /// clause, and `case nil` compares nothing.
    ///
    /// guff-ssa lowers the switch to tests of `x` like go/ssa, so a `y` that
    /// keeps the type of `x` *is* `x`. This follows the operand back through the
    /// assignments that reach it; a `y` of a concrete type is boxed anew when it
    /// is assigned to an interface, and so is not the value switched on.
    pub(crate) fn from_type_switch(&self, ir: &BuildIrResult, fid: FuncId, pos: u32, x: Value) -> bool {
        if self.clause_nils.contains(&pos) {
            return true;
        }
        let Some(&e) = self.compared.get(&pos) else { return false };
        let view = ir.view(fid);
        let func = view.func(ir.prog.functions.get(fid));
        let x = flatten_ir_value(func, x);
        // Every expression is evaluated, and every variable written, at the
        // `DebugRef` with the id of its node.
        let mut at: HashMap<u32, (BlockId, usize)> = HashMap::new();
        for (b, block) in func.live_blocks() {
            for (i, &id) in block.instrs.iter().enumerate() {
                if let InstrData::DebugRef(d) = func.instrs.get(id) {
                    at.entry(d.expr_id).or_insert((b, i));
                }
            }
        }
        let (mut seen, mut todo) = (HashSet::new(), vec![e]);
        while let Some(e) = todo.pop() {
            let e = unparen(e);
            if let Some(Made::Converts { arg, .. }) = self.made.get(&e.id()) {
                todo.push(arg);
                continue;
            }
            let Expr::Ident(id) = e else { continue };
            if !seen.insert(id.id) {
                continue;
            }
            let (Some(obj), Some(&read)) = (object_of(self.pass, id), at.get(&id.id)) else {
                continue;
            };
            let writes = self.writes.get(&obj).map_or(&[][..], Vec::as_slice);
            let tag = self.clause_vars.get(&obj).map(|&(_, tag)| tag);
            let (reaching, declared) =
                self.reaching(func, &at, read, writes, tag.map(|t| unparen(t).id()));
            if let Some(tag) = tag.filter(|_| declared) {
                let tag = ir.view_value(tag);
                if tag.is_some_and(|(f, v)| f == fid && flatten_ir_value(func, v) == x) {
                    return true;
                }
            }
            todo.extend(reaching);
        }
        false
    }

    /// The values that the `writes` of a variable reaching `read` give it, and
    /// whether one reaches it from its declaration, for which `declared` is the
    /// expression evaluated right before.
    fn reaching(
        &self,
        func: &Function,
        at: &HashMap<u32, (BlockId, usize)>,
        read: (BlockId, usize),
        writes: &[(u32, Option<&'a Expr>)],
        declared: Option<u32>,
    ) -> (Vec<&'a Expr>, bool) {
        let mut stops: HashMap<BlockId, Vec<(usize, Option<&'a Expr>, bool)>> = HashMap::new();
        for &(id, value) in writes {
            if let Some(&(b, i)) = at.get(&id) {
                stops.entry(b).or_default().push((i, value, false));
            }
        }
        if let Some(&(b, i)) = declared.and_then(|id| at.get(&id)) {
            stops.entry(b).or_default().push((i, None, true));
        }
        let (mut values, mut from_declaration) = (Vec::new(), false);
        let (mut seen, mut todo) = (HashSet::new(), vec![read]);
        while let Some((b, before)) = todo.pop() {
            let stop = stops.get(&b).into_iter().flatten().filter(|s| s.0 < before).max_by_key(|s| s.0);
            match stop {
                Some(&(_, value, declaration)) => {
                    values.extend(value);
                    from_declaration |= declaration;
                }
                None => {
                    let preds = &func.blocks.get(b).preds;
                    todo.extend(preds.iter().filter(|&&p| seen.insert(p)).map(|&p| (p, usize::MAX)));
                }
            }
        }
        (values, from_declaration)
    }

    fn write(&mut self, id: &Ident, value: Option<&'a Expr>) {
        if let Some(obj) = object_of(self.pass, id) {
            self.writes.entry(obj).or_default().push((id.id, value));
        }
    }

    fn define(&mut self, id: &'a Ident, value: Def<'a>) {
        if let Some(obj) = object_of(self.pass, id) {
            self.defs.entry(obj).or_default().push((id.name_pos.0 as u32, value));
        }
    }

    fn is_type(&self, e: &Expr) -> bool {
        let info = self.pass.types_info();
        info.and_then(|i| i.types.get(&unparen(e).id()))
            .is_some_and(|tv| tv.mode == OperandMode::TypeExpr)
    }

    fn is_const(&self, e: &Expr) -> bool {
        let info = self.pass.types_info();
        info.and_then(|i| i.types.get(&unparen(e).id())).is_some_and(|tv| tv.val.is_some())
    }

    /// The start of the node whose inner token is at `pos`.
    pub(crate) fn start(&self, pos: u32) -> u32 {
        self.starts.get(&pos).copied().unwrap_or(pos)
    }

    /// Where `v`, a value of `func` (`orig` or go/ir's view of it), comes from.
    /// `None` is a value without a source: a function or variable of another
    /// package, the variable of a range-over-func loop. `written` is the
    /// expression `v` was taken from, if known; constants are found through it.
    pub(crate) fn of_value(
        &self,
        prog: &Program,
        orig: &Function,
        func: &Function,
        v: Value,
        written: Option<&'a Expr>,
    ) -> Option<u32> {
        match v {
            // The loop's variable, handed over by the iterator.
            Value::Param(_) if orig.is_range_yield() => None,
            Value::Param(id) => {
                let obj = orig.params.get(id).object?;
                Some(obj.pos(&prog.object_arena) as u32)
            }
            Value::Function(fid) => {
                let f = prog.functions.get(fid);
                // An instance has the source of the generic function.
                let f = f.top_level_origin.map_or(f, |origin| prog.functions.get(origin));
                f.syntax_pos
                    .or_else(|| Some(f.decl_pos).filter(|p| p.is_valid() && f.parent.is_some()))
                    .map(|p| p.0 as u32)
            }
            Value::Instr(id) => {
                if let InstrData::Extract(e) = func.instrs.get(id) {
                    if let Some(at) = self.extract(func, e) {
                        return Some(at);
                    }
                }
                match func.instrs.get(id) {
                    InstrData::MakeClosure(mc) => {
                        let lit = prog.functions.get(mc.fn_);
                        if lit.synthetic.is_none() && lit.decl_pos.is_valid() {
                            return Some(lit.decl_pos.0 as u32);
                        }
                        // A method value, `x.m`.
                        let sel = first_ref(func, v).and_then(|(e, _)| self.sels.get(&e));
                        if let Some(at) = sel {
                            return Some(*at);
                        }
                    }
                    InstrData::Alloc(_) => {
                        // The cell of a parameter whose address is taken. (The
                        // cells that go/ir's view adds have their position.)
                        let refs = func.referrers.as_ref().and_then(|r| r.get(&v));
                        let refs = refs.filter(|_| id.index() < orig.instrs.len());
                        let param = refs.into_iter().flatten().find_map(|&r| match func.instrs.get(r) {
                            InstrData::Store(s) if s.addr == v => match s.val {
                                Value::Param(_) if !func.pos(r).is_valid() => Some(s.val),
                                _ => None,
                            },
                            _ => None,
                        });
                        if let Some(p) = param {
                            return self.of_value(prog, orig, func, p, None);
                        }
                        if let Some(at) = self.variable(func, id) {
                            return Some(at);
                        }
                    }
                    // It stands for the variable, like the cell.
                    InstrData::Phi(_) => {
                        if let Some(at) = self.variable(func, id) {
                            return Some(at);
                        }
                    }
                    _ => {}
                }
                // An element that a range loop hands over is made by the loop.
                let element = match func.instrs.get(id) {
                    InstrData::Index(_) => true,
                    InstrData::UnOp(u) => matches!(u.x, Value::Instr(a)
                        if matches!(func.instrs.get(a), InstrData::IndexAddr(_))),
                    _ => false,
                };
                if let (true, Some(Made::Stmt(at))) = (element, self.first_ref(func, v)) {
                    return Some(at);
                }
                let pos = func.pos(id);
                // `b.expr` reads an addressable expression through its address
                // and gives the load the expression; only `f().x` is a `Field`
                // of the selected name. guff-ssa has the name in both cases.
                if let InstrData::Field(_) | InstrData::UnOp(_) = func.instrs.get(id) {
                    if let Some(at) = self.fields.get(&(pos.0 as u32)) {
                        return Some(*at);
                    }
                }
                if pos.is_valid() {
                    return Some(self.start(pos.0 as u32));
                }
                self.first_ref(func, v)
                    .map(|made| self.made_at(made))
                    .or_else(|| written.map(|e| pos_of(unparen(e))))
            }
            Value::Const(_) => written.map(|e| self.constant(e)),
            // A variable of this package leads to its declaration; one of
            // another package has no source.
            Value::Global(id) => {
                let global = prog.globals.get(id);
                let obj = global.object.filter(|_| Some(global.pkg) == orig_pkg(prog, orig))?;
                let pos = obj.pos(&prog.object_arena) as u32;
                Some(self.specs.get(&pos).copied().unwrap_or(pos))
            }
            _ => written.map(|e| pos_of(unparen(e))),
        }
    }

    /// The source of the variable that the cell or φ `id` stands for, unless
    /// that is the name at its position.
    fn variable(&self, func: &Function, id: InstrId) -> Option<u32> {
        // The `y` of `switch y := x.(type)` is one variable per clause, all with
        // the position of the one name.
        first_ref(func, Value::Instr(id))
            .and_then(|(e, _)| self.pass.types_info()?.uses.get(&e))
            .and_then(|obj| self.clause_vars.get(obj))
            .map(|(at, _)| at)
            .or_else(|| self.declared.get(&(func.pos(id).0 as u32)))
            .copied()
    }

    fn extract(&self, func: &Function, e: &Extract) -> Option<u32> {
        let Value::Instr(tuple) = e.tuple else { return None };
        match self.tuples.get(&self.start(func.pos(tuple).0 as u32))? {
            Tuple::Stmt(at) => Some(*at),
            Tuple::Names(names) => names.get(e.index).copied(),
        }
    }

    /// The expression whose value a `MakeInterface` boxes.
    pub(crate) fn boxed(&self, func: &Function, mi: Value) -> Option<&'a Expr> {
        let mut e = match self.first_ref(func, mi)? {
            Made::Converts { arg, .. } => return Some(unparen(arg)),
            Made::Assigned(e) => unparen(e),
            Made::By(_) | Made::Stmt(_) => return None,
        };
        // `var x any = error(p)`: the box is the inner conversion's.
        while let Some(Made::Converts { arg, .. }) = self.made.get(&e.id()) {
            if !self.is_interface(e) {
                break;
            }
            e = unparen(arg);
        }
        Some(e)
    }

    /// The left operand of the comparison at `pos` if the comparison boxes it, as
    /// `T{} == err` does. The box has no expression of its own.
    pub(crate) fn boxed_by_comparison(&self, pos: u32) -> Option<&'a Expr> {
        let e = unparen(self.compared.get(&pos)?);
        (!self.is_interface(e)).then_some(e)
    }

    fn is_interface(&self, e: &Expr) -> bool {
        let (Some(info), Some(a)) = (self.pass.types_info(), &self.pass.pkg().type_artifacts) else {
            return false;
        };
        info.types.get(&e.id()).is_some_and(|tv| {
            guff_types::predicates::is_non_type_param_interface(&a.types, tv.typ)
        })
    }

    /// What made `v`, judging by the first expression it is the value of.
    fn first_ref(&self, func: &Function, v: Value) -> Option<Made<'a>> {
        let (e, at) = first_ref(func, v)?;
        Some(self.made.get(&e).copied().unwrap_or(Made::By(at)))
    }

    fn made_at(&self, made: Made<'a>) -> u32 {
        match made {
            Made::By(at) | Made::Stmt(at) | Made::Converts { at, .. } => at,
            Made::Assigned(e) => pos_of(unparen(e)),
        }
    }

    /// The source of the constant `e` evaluates to. A variable holding one
    /// leads back to where that was written, or to the variable's declaration
    /// if it is the zero it starts with.
    ///
    /// DEFERRED: guff-ssa interns constants, so which definition reaches `e` is
    /// lost; the last one above it in the source is taken.
    fn constant(&self, e: &'a Expr) -> u32 {
        let mut e = unparen(e);
        let mut before = u32::MAX;
        loop {
            let at = pos_of(e);
            before = before.min(at);
            if self.is_const(e) {
                return at;
            }
            // The zero in `*new(T)` or `p := new(T); *p` comes from the `new`.
            if let Expr::StarExpr(star) = e {
                e = unparen(&star.x);
                continue;
            }
            let Expr::Ident(id) = e else { return at };
            let def = object_of(self.pass, id)
                .and_then(|obj| self.defs.get(&obj))
                .and_then(|defs| defs.iter().rev().find(|(p, _)| *p < before));
            match def {
                Some((p, Def::Expr(value))) => {
                    before = *p;
                    e = unparen(value);
                }
                Some((_, Def::Zero(at))) => return *at,
                None => return at,
            }
        }
    }
}
