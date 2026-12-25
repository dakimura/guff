//! honnef's view of a function's def-use graph.
//!
//! `buildir` builds one IR per package and every linter that wants SSA reads
//! it, most of them ports of go/ssa code. staticcheck's checks were written
//! against honnef's `go/ir`, whose `lift` (go/ir v0.8.2 lift.go) differs from
//! go/ssa's in ways that decide whether a value *has a use*:
//!
//! 1. **Partial lifting** (`liftable`). go/ssa lifts an `Alloc` or leaves it
//!    alone. go/ir splits one that is loaded and stored for a while and
//!    escapes later (`use(&x)`, a closure capturing `x`): up to the escape it
//!    is lifted, there the current value is copied into a second `Alloc`. In
//!    `x := f(); x = g(); use(&x)` the first value then has no use, while in
//!    go/ssa's IR it is the operand of a `Store`.
//! 2. **Useless φs** (`simplifyPhis`). A φ whose edges are all one value (or
//!    the φ itself) is replaced by that value: in `for { x = x }` the `x` read
//!    in the loop *is* the `x` from before it, with that value's uses. The φ
//!    stays behind as one of them, even if nothing ever read it; `lift` notes
//!    those it drops in [`LiftNotes::useless_phi_uses`].
//! 3. **Blank stores**. `_ = x` is a use in go/ir and nothing at all in
//!    go/ssa. The builder leaves a [`DebugRef`] marked `blank_store`. The `x`
//!    of a `_ = &x` escapes there; `lift` keeps a second body for the view of
//!    such a function, [`LiftNotes::blank_cells_kept`].
//!
//! [`IrView`] answers use questions as go/ir would without touching the shared
//! IR: a function that needs a split gets a lifted copy, everything else is a
//! small table over the original. Instruction ids of the original stay valid
//! in the copy.

use crate::arena::ArenaId;
use crate::dom::DomFrontier;
use crate::function::{Function, LiftNotes};
use crate::hash::{HashMap, HashSet};
use crate::ids::{BlockId, ConstId, FuncId, InstrId};
use crate::instr::{Alloc, DebugRef, InstrData, Phi, Store, UnOp};
use crate::program::Program;
use crate::value::Value;
use guff::ast::Expr;
use guff::token::Token;
use guff_constant::Value as ConstantValue;
use guff_types::TypeId;

/// See the module documentation.
pub struct IrView {
    /// The function after go/ir's lifting, when that differs from go/ssa's.
    split: Option<Box<Function>>,
    /// Expression node id → value and whether that is its address, for `split`
    /// only.
    exprs: HashMap<u32, (Value, bool)>,
    /// Useless φ → the value go/ir replaces it with, fully resolved.
    replaced: HashMap<InstrId, Value>,
}

impl IrView {
    pub fn build(prog: &Program, fid: FuncId) -> Self {
        let orig = prog.functions.get(fid);
        let kept = orig.lift_notes.as_ref().and_then(|n| n.blank_cells_kept.as_deref());
        let mut split: Option<Box<Function>> = kept.map(|f| Box::new(copy_body(f)));
        // `for lift(f) {}`: a split leaves an Alloc that later rounds may
        // split again. Every round lifts at least one Alloc completely.
        let mut first = true;
        let mut consts = Consts { prog, zeros: Vec::new() };
        loop {
            let plan = Plan::of(split.as_deref().unwrap_or(orig), first);
            if plan.lift.is_empty() {
                if first {
                    first = false;
                    continue;
                }
                break;
            }
            first = false;
            let mut f = split.unwrap_or_else(|| Box::new(copy_body(orig)));
            plan.apply(&mut consts, orig, &mut f);
            split = Some(f);
        }
        let mut exprs = HashMap::default();
        if let Some(f) = &split {
            for (_, block) in f.live_blocks() {
                for &id in &block.instrs {
                    if let InstrData::DebugRef(dr) = f.instrs.get(id) {
                        if dr.expr_id != 0 {
                            exprs.entry(dr.expr_id).or_insert((dr.x, dr.is_addr));
                        }
                    }
                }
            }
        }
        let f = split.as_deref().unwrap_or(orig);
        let replaced = useless_phis(&consts, f, lifted_phis(f));
        Self { split, exprs, replaced }
    }

    /// The function the view describes: the split copy, or `orig`, which has
    /// to be the function the view was built from.
    pub fn func<'a>(&'a self, orig: &'a Function) -> &'a Function {
        self.split.as_deref().unwrap_or(orig)
    }

    /// Whether go/ir's lifting gives another function than go/ssa's, so expressions
    /// have to be resolved with [`Self::value_for_expr`] instead of the
    /// package-wide index.
    pub fn is_split(&self) -> bool {
        self.split.is_some()
    }

    /// `fn.ValueForExpr(e)` in the split copy.
    pub fn value_for_expr(&self, e: &Expr) -> Option<Value> {
        let mut e = e;
        while let Expr::ParenExpr(p) = e {
            e = &p.x;
        }
        self.value_for_id(e.id()).map(|(v, _)| v)
    }

    /// [`Self::value_for_expr`] by node id, with `isAddr`.
    pub fn value_for_id(&self, id: u32) -> Option<(Value, bool)> {
        self.exprs.get(&id).copied()
    }

    /// The value go/ir has where guff's IR has `v`.
    pub fn resolve(&self, v: Value) -> Value {
        match v {
            Value::Instr(id) => self.replaced.get(&id).copied().unwrap_or(v),
            _ => v,
        }
    }

    /// `len(*v.Referrers()) != 0`.
    pub fn has_referrer(&self, orig: &Function, v: Value) -> bool {
        let f = self.func(orig);
        f.lift_notes.as_ref().is_some_and(|n| n.useless_phi_uses.contains(&v))
            || refs(f, v).iter().any(|&r| match f.instrs.get(r) {
                InstrData::DebugRef(d) => d.blank_store,
                _ => true,
            })
    }
}

/// Whether instruction `r` of the original function is in every view of it, with
/// the operands it has: it is not one lifting removes, nor a φ. A value with
/// such a referrer has a use, and no view needs to be built to say so.
///
/// Nothing is said of a function with a `_ = &x`: there the view may read `x`
/// from memory where the original has the value stored to it.
pub fn survives(orig: &Function, r: InstrId) -> bool {
    if orig.lift_notes.as_ref().is_some_and(|n| n.blank_cells_kept.is_some()) {
        return false;
    }
    match orig.instrs.get(r) {
        InstrData::Phi(_) => false,
        InstrData::DebugRef(d) => d.blank_store,
        InstrData::Store(s) => !is_alloc(orig, s.addr),
        InstrData::UnOp(u) if u.op == Token::MUL => !is_alloc(orig, u.x),
        _ => true,
    }
}

/// Whether `v` has a use by [`survives`] alone. Never true of a value that a
/// view may replace by another one: a φ, a load or an Alloc.
pub fn plainly_used(orig: &Function, v: Value) -> bool {
    let fixed = match v {
        Value::Instr(id) => match orig.instrs.get(id) {
            InstrData::Phi(_) | InstrData::Alloc(_) => false,
            InstrData::UnOp(u) => u.op != Token::MUL,
            _ => true,
        },
        _ => true,
    };
    fixed && refs(orig, v).iter().any(|&r| survives(orig, r))
}

fn is_alloc(f: &Function, v: Value) -> bool {
    matches!(v, Value::Instr(id) if matches!(f.instrs.get(id), InstrData::Alloc(_)))
}

fn refs(f: &Function, v: Value) -> &[InstrId] {
    f.referrers
        .as_ref()
        .and_then(|r| r.get(&v))
        .map_or(&[], Vec::as_slice)
}

/// A copy of what lifting and its readers need of `f`.
pub(crate) fn copy_body(f: &Function) -> Function {
    let mut c = Function::new(f.name.clone(), f.parent, f.pkg);
    c.signature = f.signature;
    c.object = f.object;
    c.instrs = f.instrs.clone();
    c.blocks = f.blocks.clone();
    c.named_results = f.named_results.clone();
    c.has_recover = f.has_recover;
    c.lift_notes = f.lift_notes.as_ref().filter(|n| !n.useless_phi_uses.is_empty()).map(|n| {
        Box::new(LiftNotes { useless_phi_uses: n.useless_phi_uses.clone(), ..Default::default() })
    });
    c.instr_pos = f.instr_pos.clone();
    c.referrers = f.referrers.clone();
    c
}

/// One `lift` round: which Allocs to lift, and how to split them first.
#[derive(Default)]
struct Plan {
    lift: Vec<InstrId>,
    splits: Vec<Split>,
}

/// How one partially liftable Alloc is split. (Go: `liftInstructions`)
struct Split {
    alloc: InstrId,
    /// From this instruction index on, the block uses the new Alloc.
    rename_from: Vec<(BlockId, usize)>,
    /// Blocks and instruction indices before which the current value is
    /// copied from the old Alloc to the new one.
    copies: Vec<(BlockId, usize)>,
}

/// (Go: `liftableBlockDesc`)
#[derive(Clone, Default)]
struct BlockDesc {
    unliftable: bool,
    store_in_preds: bool,
    last_liftable: Option<usize>,
    first_unliftable: usize,
}

impl Plan {
    /// `first` is go/ir's first round, in which the variables the shared IR
    /// has already lifted are still in memory; see [`is_escape`].
    fn of(f: &Function, first: bool) -> Self {
        let mut plan = Self::default();
        if f.referrers.is_none() {
            return plan;
        }
        // (Go: "Don't lift result values in functions that defer calls that
        // may recover from panic." — `lift` in this crate has the same guard.)
        let mut allocs = Vec::new();
        for (_, block) in f.live_blocks() {
            for &id in &block.instrs {
                match f.instrs.get(id) {
                    InstrData::Alloc(_) if may_lift(f, id, first) => allocs.push(id),
                    _ => {}
                }
            }
        }
        if f.has_recover {
            allocs.retain(|&id| !f.named_results.contains(&Value::Instr(id)));
        }
        if allocs.is_empty() {
            return plan;
        }
        let mut at: Vec<Option<(BlockId, u32)>> = vec![None; f.instrs.len()];
        for (b, block) in f.live_blocks() {
            for (i, &id) in block.instrs.iter().enumerate() {
                at[id.index()] = Some((b, i as u32));
            }
        }
        for id in allocs {
            match liftable(f, &at, id, first) {
                Liftable::No => {}
                Liftable::Whole => plan.lift.push(id),
                Liftable::Split(s) => {
                    plan.lift.push(id);
                    plan.splits.push(s);
                }
            }
        }
        plan
    }

    /// `f` is the copy of `orig` made so far.
    fn apply(self, consts: &mut Consts, orig: &Function, f: &mut Function) {
        let prog = consts.prog;
        // Rename first, over the instruction indices the plan was made with.
        let mut new_allocs = Vec::new();
        for s in &self.splits {
            let InstrData::Alloc(a) = f.instrs.get(s.alloc) else {
                unreachable!("split of a non-Alloc")
            };
            let typ = a.typ;
            let pos = cell_pos(prog, orig, f, s.alloc);
            let new = f.instrs.alloc(InstrData::Alloc(Alloc {
                typ,
                heap: true,
                comment: "split alloc".into(),
                index: -1,
            }));
            f.set_pos(new, pos);
            for &(b, from) in &s.rename_from {
                for i in from..f.blocks.get(b).instrs.len() {
                    let id = f.blocks.get(b).instrs[i];
                    f.instrs.get_mut(id).for_each_operand_mut(|v| {
                        if *v == Value::Instr(s.alloc) {
                            *v = Value::Instr(new);
                        }
                    });
                }
            }
            new_allocs.push((new, typ));
        }
        // Then insert, block by block.
        let mut insert: HashMap<BlockId, Vec<(usize, InstrId)>> = HashMap::default();
        for (s, &(new, typ)) in self.splits.iter().zip(&new_allocs) {
            for (b, block) in f.live_blocks() {
                if let Some(i) = block.instrs.iter().position(|&id| id == s.alloc) {
                    insert.entry(b).or_default().push((i, new));
                    break;
                }
            }
            for &(b, before) in &s.copies {
                let load = f.instrs.alloc(InstrData::UnOp(UnOp {
                    op: Token::MUL,
                    x: Value::Instr(s.alloc),
                    comma_ok: false,
                    typ: guff_types::pointer_elem(&prog.type_arena, typ),
                }));
                let store = f.instrs.alloc(InstrData::Store(Store {
                    addr: Value::Instr(new),
                    val: Value::Instr(load),
                }));
                let at = insert.entry(b).or_default();
                at.push((before, load));
                at.push((before, store));
            }
        }
        for (b, mut at) in insert {
            at.sort_by_key(|&(i, _)| i); // stable
            let old = std::mem::take(&mut f.blocks.get_mut(b).instrs);
            let mut out = Vec::with_capacity(old.len() + at.len());
            let mut at = at.into_iter().peekable();
            for (i, id) in old.into_iter().enumerate() {
                while let Some((_, new)) = at.next_if(|&(before, _)| before == i) {
                    out.push(new);
                }
                out.push(id);
            }
            f.blocks.get_mut(b).instrs = out;
        }
        lift_whole(consts, f, &self.lift);
    }
}

/// Where the variable living in `alloc` is declared. The cell of a parameter
/// has no position of its own; the parameter stored in it does.
fn cell_pos(prog: &Program, orig: &Function, f: &Function, alloc: InstrId) -> guff::Pos {
    let me = Value::Instr(alloc);
    let param = refs(f, me).iter().find_map(|&r| match f.instrs.get(r) {
        InstrData::Store(s) if s.addr == me && !f.pos(r).is_valid() => match s.val {
            Value::Param(p) => orig.params.get(p).object,
            _ => None,
        },
        _ => None,
    });
    match param {
        Some(obj) => guff::Pos(i64::from(obj.pos(&prog.object_arena))),
        None => f.pos(alloc),
    }
}

/// Whether [`liftable`] can say anything but no: something loads the cell, or
/// nothing does more than store to it. The second kind is a cell whose
/// address was only held by variables lifted in an earlier round. The `new T`
/// of `x := &T{}; x = g()` goes away like that, and with it the value SA4006
/// would have reported.
fn may_lift(f: &Function, alloc: InstrId, first: bool) -> bool {
    let me = Value::Instr(alloc);
    let mut only_stores = true;
    for &r in refs(f, me) {
        match f.instrs.get(r) {
            InstrData::UnOp(u) if u.op == Token::MUL => return true,
            InstrData::Store(s) if s.val != me => {}
            InstrData::DebugRef(d) if !is_escape(d, first) => {}
            _ => only_stores = false,
        }
    }
    only_stores
}

/// Whether a `DebugRef` of an Alloc stands for an instruction of go/ir's that
/// keeps the Alloc in memory: a `BlankStore`, or in the first round the store
/// of the address into a variable. In `p = &x; use(*p)` the shared IR lifted
/// `p` and that store is gone, only the reference to `&x` is left; go/ir lifts
/// `p` in the same round in which the store makes it split `x`.
fn is_escape(d: &DebugRef, first: bool) -> bool {
    d.blank_store || (first && !d.is_addr)
}

enum Liftable {
    No,
    Whole,
    Split(Split),
}

/// (Go: `liftable`; `at` gives each instruction's block and index.)
fn liftable(
    f: &Function,
    at: &[Option<(BlockId, u32)>],
    alloc: InstrId,
    first: bool,
) -> Liftable {
    let me = Value::Instr(alloc);
    let mut blocks = vec![
        BlockDesc { first_unliftable: usize::MAX, ..BlockDesc::default() };
        f.blocks.len()
    ];
    let uses: Vec<(InstrId, BlockId, usize)> = refs(f, me)
        .iter()
        .filter_map(|&r| at[r.index()].map(|(b, i)| (r, b, i as usize)))
        .collect();

    // The first unliftable use in each block.
    for &(r, b, i) in &uses {
        let desc = &mut blocks[b.index()];
        match f.instrs.get(r) {
            InstrData::Store(s) if s.val != me => {}
            InstrData::UnOp(u) if u.op == Token::MUL => {}
            InstrData::DebugRef(d) if !is_escape(d, first) => {}
            InstrData::Phi(_) => {
                desc.unliftable = true;
                desc.store_in_preds = true;
                desc.first_unliftable = 0;
            }
            _ => {
                desc.unliftable = true;
                desc.first_unliftable = desc.first_unliftable.min(i);
            }
        }
    }
    // The last liftable use before it. DebugRefs are liftable but do not move
    // the boundary: the ones right before the escape belong to it.
    let mut has_load = vec![false; f.blocks.len()];
    let mut has_other = vec![false; f.blocks.len()];
    for &(r, b, i) in &uses {
        let desc = &mut blocks[b.index()];
        if i >= desc.first_unliftable {
            continue;
        }
        match f.instrs.get(r) {
            InstrData::Store(_) => has_other[b.index()] = true,
            InstrData::UnOp(_) => has_load[b.index()] = true,
            InstrData::DebugRef(_) => {
                has_other[b.index()] = true;
                continue;
            }
            _ => continue,
        }
        desc.last_liftable = desc.last_liftable.max(Some(i));
    }
    for (b, block) in f.live_blocks() {
        let desc = &mut blocks[b.index()];
        desc.first_unliftable = match desc.last_liftable {
            // Not before the φs at the head of the block.
            None if !desc.store_in_preds => block
                .instrs
                .iter()
                .position(|&id| !matches!(f.instrs.get(id), InstrData::Phi(_)))
                .unwrap_or(0),
            last => last.map_or(0, |i| i + 1),
        };
    }

    // Everything reachable from an unliftable use is unliftable.
    let mut stack: Vec<BlockId> = f
        .live_blocks()
        .filter(|(b, _)| blocks[b.index()].unliftable)
        .flat_map(|(_, block)| block.succs.iter().copied())
        .collect();
    let mut seen = vec![false; f.blocks.len()];
    while let Some(b) = stack.pop() {
        if std::mem::replace(&mut seen[b.index()], true) {
            continue;
        }
        has_load[b.index()] = false;
        has_other[b.index()] = false;
        let desc = &mut blocks[b.index()];
        desc.unliftable = true;
        desc.first_unliftable = 0;
        desc.store_in_preds = true;
        stack.extend(f.blocks.get(b).succs.iter().copied());
    }

    let any_load = has_load.contains(&true);
    if !any_load && !has_other.contains(&true) {
        return Liftable::No;
    }
    if !blocks.iter().any(|d| d.unliftable) {
        return Liftable::Whole;
    }
    if !any_load {
        // Only stores could be lifted; doing it would never reach a fixpoint.
        return Liftable::No;
    }

    let home = f.blocks.get(at[alloc.index()].expect("alloc has a block").0);
    let mut split = Split { alloc, rename_from: Vec::new(), copies: Vec::new() };
    let mut pred_has_store = vec![false; f.blocks.len()];
    for (b, block) in f.live_blocks() {
        let desc = &blocks[b.index()];
        if !desc.unliftable {
            continue;
        }
        split.rename_from.push((b, desc.first_unliftable));
        if !desc.store_in_preds {
            split.copies.push((b, desc.first_unliftable));
            continue;
        }
        for &p in &block.preds {
            let pred = f.blocks.get(p);
            // A pred the Alloc does not dominate never sees the variable.
            if blocks[p.index()].unliftable
                || !home.dominates(pred)
                || std::mem::replace(&mut pred_has_store[p.index()], true)
            {
                continue;
            }
            split.copies.push((p, pred.instrs.len() - 1));
        }
    }
    Liftable::Split(split)
}

/// Replaces `allocs`, which are only loaded and stored, by registers.
/// (Go: `liftAlloc`, `rename` and the sweep at the end of `lift`)
fn lift_whole(consts: &mut Consts, f: &mut Function, allocs: &[InstrId]) {
    let prog = consts.prog;
    let index: HashMap<InstrId, usize> =
        allocs.iter().enumerate().map(|(i, &id)| (id, i)).collect();
    let cell = |v: Value| match v {
        Value::Instr(id) => index.get(&id).copied(),
        _ => None,
    };

    let mut defs: Vec<HashSet<BlockId>> = vec![HashSet::default(); allocs.len()];
    let mut loads: Vec<Vec<BlockId>> = vec![Vec::new(); allocs.len()];
    for (b, block) in f.live_blocks() {
        for &id in &block.instrs {
            match f.instrs.get(id) {
                InstrData::Alloc(_) => {
                    if let Some(&i) = index.get(&id) {
                        defs[i].insert(b);
                    }
                }
                InstrData::Store(s) => {
                    if let Some(i) = cell(s.addr) {
                        defs[i].insert(b);
                    }
                }
                InstrData::UnOp(u) if u.op == Token::MUL => {
                    if let Some(i) = cell(u.x) {
                        loads[i].push(b);
                    }
                }
                _ => {}
            }
        }
    }

    // φ-insertion, only where a load can still follow.
    let df = DomFrontier::build(f);
    let mut new_phis: HashMap<BlockId, Vec<(usize, InstrId)>> = HashMap::default();
    for (i, &alloc) in allocs.iter().enumerate() {
        let mut reaches_load = vec![false; f.blocks.len()];
        let mut stack = std::mem::take(&mut loads[i]);
        while let Some(b) = stack.pop() {
            if !std::mem::replace(&mut reaches_load[b.index()], true) {
                stack.extend(f.blocks.get(b).preds.iter().copied());
            }
        }
        let InstrData::Alloc(a) = f.instrs.get(alloc) else {
            unreachable!("lifting a non-Alloc")
        };
        let typ = guff_types::pointer_elem(&prog.type_arena, a.typ);
        let comment: Box<str> = a.comment.as_str().into();
        let pos = f.pos(alloc);
        let mut placed = vec![false; f.blocks.len()];
        let mut work: Vec<BlockId> = defs[i].iter().copied().collect();
        while let Some(b) = work.pop() {
            for &y in &df.frontier[b.index()] {
                if std::mem::replace(&mut placed[y.index()], true) || !reaches_load[y.index()] {
                    continue;
                }
                let phi = f.instrs.alloc(InstrData::Phi(Phi {
                    edges: vec![None; f.blocks.get(y).preds.len()],
                    comment: comment.clone(),
                    typ,
                }));
                f.set_pos(phi, pos);
                new_phis.entry(y).or_default().push((i, phi));
                if !defs[i].contains(&y) {
                    work.push(y);
                }
            }
        }
    }

    // Renaming, in dominator-tree preorder. A load's replacement may itself be
    // a load that was replaced, so record them and rewrite operands at the end.
    let zeros: Vec<Value> = allocs
        .iter()
        .map(|&id| {
            let InstrData::Alloc(a) = f.instrs.get(id) else {
                unreachable!("lifting a non-Alloc")
            };
            consts.zero_of(guff_types::pointer_elem(&prog.type_arena, a.typ))
        })
        .collect();
    let mut subst: HashMap<Value, Value> = HashMap::default();
    let root = f.blocks.iter().next().map(|(id, _)| id).expect("function has blocks");
    let mut work = vec![(root, zeros.clone())];
    while let Some((b, mut cur)) = work.pop() {
        for &(i, phi) in new_phis.get(&b).into_iter().flatten() {
            cur[i] = Value::Instr(phi);
        }
        for n in 0..f.blocks.get(b).instrs.len() {
            let id = f.blocks.get(b).instrs[n];
            match f.instrs.get_mut(id) {
                InstrData::Alloc(_) => {
                    if let Some(&i) = index.get(&id) {
                        cur[i] = zeros[i];
                    }
                }
                InstrData::Store(s) => {
                    if let Some(i) = cell(s.addr) {
                        cur[i] = s.val;
                    }
                }
                InstrData::UnOp(u) if u.op == Token::MUL => {
                    if let Some(i) = cell(u.x) {
                        subst.insert(Value::Instr(id), cur[i]);
                    }
                }
                InstrData::DebugRef(d) if d.is_addr => {
                    if let Some(i) = cell(d.x) {
                        d.x = cur[i];
                        d.is_addr = false;
                    }
                }
                _ => {}
            }
        }
        for n in 0..f.blocks.get(b).succs.len() {
            let s = f.blocks.get(b).succs[n];
            let Some(phis) = new_phis.get(&s) else {
                continue;
            };
            let edge = f.blocks.get(s).pred_index(b);
            for &(i, phi) in phis {
                if let InstrData::Phi(p) = f.instrs.get_mut(phi) {
                    p.edges[edge] = Some(cur[i]);
                }
            }
        }
        for &c in &f.blocks.get(b).dom.children {
            work.push((c, cur.clone()));
        }
    }

    let dead = |f: &Function, id: InstrId| match f.instrs.get(id) {
        InstrData::Alloc(_) => index.contains_key(&id),
        InstrData::Store(s) => cell(s.addr).is_some(),
        InstrData::UnOp(u) if u.op == Token::MUL => cell(u.x).is_some(),
        InstrData::DebugRef(d) => cell(d.x).is_some(),
        _ => false,
    };
    let ids: Vec<BlockId> = f.live_blocks().map(|(b, _)| b).collect();
    for b in ids {
        let old = std::mem::take(&mut f.blocks.get_mut(b).instrs);
        let phis = new_phis.get(&b).into_iter().flatten().map(|&(_, phi)| phi);
        let mut kept: Vec<InstrId> = phis.collect();
        kept.extend(old.into_iter().filter(|&id| !dead(f, id)));
        for &id in &kept {
            f.instrs.get_mut(id).for_each_operand_mut(|v| {
                while let Some(&to) = subst.get(v) {
                    *v = to;
                }
            });
        }
        f.blocks.get_mut(b).instrs = kept;
    }
    for v in f.lift_notes.iter_mut().flat_map(|n| n.useless_phi_uses.iter_mut()) {
        while let Some(&to) = subst.get(v) {
            *v = to;
        }
    }
    f.compute_referrers();
    drop_dead_phis(consts, f, new_phis.values().flatten().map(|&(_, phi)| phi).collect());
}

/// The constants of a view: the program's, and the zeros of the cells it lifts
/// where nothing was stored yet, whose ids follow the program's own.
pub(crate) struct Consts<'a> {
    pub(crate) prog: &'a Program,
    /// The type of each zero; one per type.
    pub(crate) zeros: Vec<TypeId>,
}

impl Consts<'_> {
    fn zero_of(&mut self, typ: TypeId) -> Value {
        let i = self.zeros.iter().position(|&t| t == typ).unwrap_or_else(|| {
            self.zeros.push(typ);
            self.zeros.len() - 1
        });
        Value::Const(ConstId::from_index(self.prog.constants.len() + i))
    }

    /// The type of a constant and its value, `None` for a zero.
    fn get(&self, id: ConstId) -> (TypeId, Option<&ConstantValue>) {
        let own = self.prog.constants.len();
        if id.index() >= own {
            return (self.zeros[id.index() - own], None);
        }
        let c = self.prog.constants.get(id);
        let zero = match &c.val {
            None => true,
            Some(ConstantValue::Bool(b)) => !b,
            Some(ConstantValue::Int64(n)) => *n == 0,
            Some(ConstantValue::String(s)) => s.is_empty(),
            _ => false,
        };
        (c.typ, c.val.as_ref().filter(|_| !zero))
    }

    /// `v0.typ == e.typ && v0.Value == e.Value` on two `*Const`s, where both
    /// comparisons are Go's `==` on interfaces. Two spellings of `[3]int` are
    /// two types ([`crate::const_val::ArraySpelling`]); equal small integers and booleans are equal, big numbers and
    /// non-empty strings are pointers.
    fn same(&self, ida: ConstId, idb: ConstId) -> bool {
        let ((at, a), (bt, b)) = (self.get(ida), self.get(idb));
        let array = |id: ConstId| {
            (id.index() < self.prog.constants.len())
                .then(|| self.prog.constants.get(id).array)
                .flatten()
        };
        at == bt
            && array(ida) == array(idb)
            && match (a, b) {
                (None, None) => true,
                (Some(ConstantValue::Bool(x)), Some(ConstantValue::Bool(y))) => x == y,
                (Some(ConstantValue::Int64(x)), Some(ConstantValue::Int64(y))) => x == y,
                _ => false,
            }
    }
}

/// Whether `lift` made this φ. The ones the builder emits for `&&` and `||`
/// are not candidates for simplification and always live.
fn is_lifted_phi(phi: &Phi) -> bool {
    !matches!(&*phi.comment, "&&" | "||")
}

fn lifted_phis(f: &Function) -> Vec<InstrId> {
    let mut phis = Vec::new();
    for (_, block) in f.live_blocks() {
        for &id in &block.instrs {
            match f.instrs.get(id) {
                InstrData::Phi(p) if is_lifted_phi(p) => phis.push(id),
                InstrData::Phi(_) => {}
                _ => break,
            }
        }
    }
    phis
}

/// Which of `phis` are useless, and what replaces them. (Go: `simplifyPhis`)
pub(crate) fn useless_phis(
    consts: &Consts,
    f: &Function,
    phis: Vec<InstrId>,
) -> HashMap<InstrId, Value> {
    let mut phis: Vec<(InstrId, &Phi)> = phis
        .into_iter()
        .filter_map(|id| match f.instrs.get(id) {
            InstrData::Phi(p) => Some((id, p)),
            _ => None,
        })
        .collect();
    let mut replaced: HashMap<InstrId, Value> = HashMap::default();
    let resolve = |replaced: &HashMap<InstrId, Value>, mut v: Value| {
        while let Value::Instr(id) = v {
            match replaced.get(&id) {
                Some(&to) => v = to,
                None => break,
            }
        }
        v
    };
    loop {
        let before = replaced.len();
        phis.retain(|&(id, phi)| {
            let mut only: Option<Value> = None;
            for e in phi.edges.iter().flatten() {
                let e = resolve(&replaced, *e);
                if e == Value::Instr(id) {
                    continue;
                }
                match (only, e) {
                    (None, _) => only = Some(e),
                    (Some(o), _) if o == e => {}
                    (Some(Value::Const(a)), Value::Const(b)) if consts.same(a, b) => {}
                    _ => return true,
                }
            }
            match only {
                Some(v) => {
                    replaced.insert(id, v);
                    false
                }
                None => true,
            }
        });
        if replaced.len() == before {
            break;
        }
    }
    let ids: Vec<InstrId> = replaced.keys().copied().collect();
    for id in ids {
        let v = resolve(&replaced, Value::Instr(id));
        replaced.insert(id, v);
    }
    replaced
}

/// Removes those of `new_phis` that go/ir's dead-φ pass does. A useless φ is
/// not one of them: `simplifyPhis` marks a φ it replaced with the same `live`
/// flag that pass reads, so the φ stays in its block and goes on referring to
/// the value that replaced it.
fn drop_dead_phis(consts: &Consts, f: &mut Function, mut new_phis: HashSet<InstrId>) {
    if new_phis.is_empty() {
        return;
    }
    let replaced = useless_phis(consts, f, lifted_phis(f));
    let live = live_phis(f, &replaced);
    new_phis.retain(|id| !live.contains(id) && !replaced.contains_key(id));
    if new_phis.is_empty() {
        return;
    }
    for (_, block) in f.blocks.iter_mut() {
        block.instrs.retain(|id| !new_phis.contains(id));
    }
    f.compute_referrers();
}

/// (Go: `markLiveNodes`)
fn live_phis(f: &Function, replaced: &HashMap<InstrId, Value>) -> HashSet<InstrId> {
    let mut stack = Vec::new();
    let mut logical = Vec::new();
    for (_, block) in f.live_blocks() {
        for &id in &block.instrs {
            let InstrData::Phi(p) = f.instrs.get(id) else {
                break;
            };
            if !is_lifted_phi(p) {
                logical.push(id);
            }
            if refs(f, Value::Instr(id))
                .iter()
                .any(|&r| !matches!(f.instrs.get(r), InstrData::Phi(_)))
            {
                // A replaced φ's readers read its replacement.
                match replaced.get(&id) {
                    Some(&Value::Instr(to)) => stack.push(to),
                    Some(_) => {}
                    None => stack.push(id),
                }
            }
        }
    }
    stack.extend(logical);
    let mut live = HashSet::default();
    while let Some(id) = stack.pop() {
        let InstrData::Phi(p) = f.instrs.get(id) else {
            continue;
        };
        if !live.insert(id) {
            continue;
        }
        for e in p.edges.iter().flatten() {
            if let Value::Instr(e) = *e {
                match replaced.get(&e) {
                    Some(&Value::Instr(to)) => stack.push(to),
                    Some(_) => {}
                    None => stack.push(e),
                }
            }
        }
    }
    live
}
