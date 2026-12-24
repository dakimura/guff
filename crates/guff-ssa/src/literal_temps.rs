//! go/ssa's body of a function whose literals were assigned as in go/ir.
//!
//! The shared program builds `x = [N]T{…}` with fewer than N elements the way
//! honnef's go/ir does, into `x` itself (see
//! [`crate::mode::BuilderMode::IR_IN_PLACE_PARTIAL_ARRAYS`]). x/tools v0.53
//! builds every literal in a temporary, loads it, and stores the value:
//!
//! ```text
//! in place                         go/ssa
//!                                  t0 = local [3]int (complit)
//! t0 = &x[0:int]                   t1 = &t0[0:int]
//! t1 = f()                         t2 = f()
//!                                  *t1 = t2
//!                                  t3 = *t0
//! *x = [3]int{}:[3]int             *x = t3
//! *t0 = t1
//! ```
//!
//! `var a Arr = [3]int{}` stores a zero of type `Arr` there, and the converted
//! value of the literal in go/ssa.
//!
//! The former is more than a different spelling: an `x` that is otherwise only read
//! and assigned whole is lifted to registers there, and here its element
//! addresses keep it in memory. So this runs before lifting, on a copy.

use crate::arena::ArenaId;
use crate::function::{FreeVar, Function, GoIrLiteral, Parameter};
use crate::hash::HashMap;
use crate::ids::{BlockId, FuncId, InstrId};
use crate::instr::{Alloc, InstrData, Store, UnOp};
use crate::program::{value_type_of, Program};
use crate::value::Value;
use guff::token::Token;
use guff::NO_POS;
use guff_types::TypeId;

/// A copy of `f` that can stand in for it where only the body is read.
pub(crate) fn copy_with_params(f: &Function) -> Function {
    let mut c = crate::irview::copy_body(f);
    for (_, p) in f.params.iter() {
        c.params.alloc(Parameter {
            name: p.name.clone(),
            typ: p.typ,
            parent: p.parent,
            object: p.object,
        });
    }
    for (_, v) in f.freevars.iter() {
        c.freevars.alloc(FreeVar {
            name: v.name.clone(),
            typ: v.typ,
            parent: v.parent,
            outer: v.outer,
        });
    }
    c
}

/// Gives each literal of `lits` its go/ssa form and drops the `DebugRef`s,
/// which go/ssa's debug-free body does not have and which would keep φs alive.
/// `lits` is in evaluation order, an inner literal before the one around it.
pub(crate) fn use_temporaries(prog: &mut Program, fid: FuncId, lits: &[GoIrLiteral]) {
    let mut m = Mover::new(prog.functions.get(fid));
    for lit in lits {
        match lit {
            GoIrLiteral::InPlace { elems, end, typ, is_zero } => {
                m.move_literal(prog, fid, elems, *end, *typ, *is_zero)
            }
            GoIrLiteral::Zeroed { addr, value, end } => {
                m.store_value(prog, fid, *addr, *value, *end)
            }
        }
    }
    let f = prog.functions.get_mut(fid);
    m.write_back(f);
    f.compute_referrers();
}

/// An instruction's neighbours in its block, so that a table of thousands of
/// elements is moved in linear time.
#[derive(Clone, Copy)]
struct Link {
    block: BlockId,
    prev: Option<InstrId>,
    next: Option<InstrId>,
}

/// What `emit_conv` emits.
fn is_conversion(d: &InstrData) -> bool {
    matches!(
        d,
        InstrData::ChangeType(_)
            | InstrData::Convert(_)
            | InstrData::MultiConvert(_)
            | InstrData::ChangeInterface(_)
            | InstrData::MakeInterface(_)
    )
}

fn stores_zero(prog: &Program, f: &Function, store: InstrId) -> bool {
    matches!(
        f.instrs.get(store),
        InstrData::Store(Store { val: Value::Const(c), .. }) if prog.constants.get(*c).val.is_none()
    )
}

struct Mover {
    /// The instructions the builder left in live blocks, in emission order.
    emitted: Vec<InstrId>,
    links: HashMap<InstrId, Link>,
    heads: Vec<(BlockId, Option<InstrId>)>,
    /// Every store ever seen to an address, in emission order; one that was
    /// removed is no longer in `links`.
    stores_to: HashMap<Value, Vec<InstrId>>,
    /// The last instruction put behind one that ends a literal.
    behind: HashMap<InstrId, InstrId>,
    /// What stood right before an instruction taken from its place.
    gone: HashMap<InstrId, InstrId>,
}

impl Mover {
    fn new(f: &Function) -> Self {
        let mut m = Mover {
            emitted: Vec::new(),
            links: HashMap::default(),
            heads: Vec::new(),
            stores_to: HashMap::default(),
            behind: HashMap::default(),
            gone: HashMap::default(),
        };
        for (b, block) in f.live_blocks() {
            m.heads.push((b, block.instrs.first().copied()));
            for (k, &i) in block.instrs.iter().enumerate() {
                m.emitted.push(i);
                let prev = k.checked_sub(1).map(|p| block.instrs[p]);
                let next = block.instrs.get(k + 1).copied();
                m.links.insert(i, Link { block: b, prev, next });
                if let InstrData::Store(s) = f.instrs.get(i) {
                    m.stores_to.entry(s.addr).or_default().push(i);
                }
            }
        }
        m.emitted.sort_unstable_by_key(|i| i.index());
        for stores in m.stores_to.values_mut() {
            stores.sort_unstable_by_key(|i| i.index());
        }
        m
    }

    /// `*addr = zero` becomes `*addr = value`, converted.
    fn store_value(&mut self, prog: &mut Program, fid: FuncId, addr: Value, value: Value, end: usize) {
        // In unreachable code the literal is gone, and the next store into
        // `addr` belongs to another statement.
        if !matches!(value, Value::Instr(v) if self.links.contains_key(&v)) {
            return;
        }
        let Some(stores) = self.stores_to.get(&addr) else {
            return;
        };
        let from = stores.partition_point(|i| i.index() < end);
        let zero = stores[from..].iter().copied().find(|s| {
            self.links.contains_key(s) && stores_zero(prog, prog.functions.get(fid), *s)
        });
        if let Some(s) = zero {
            self.store_before(prog, fid, addr, value, s);
            self.remove(s);
        }
    }

    fn move_literal(
        &mut self,
        prog: &mut Program,
        fid: FuncId,
        elems: &[InstrId],
        end: usize,
        typ: TypeId,
        is_zero: bool,
    ) {
        // Nothing is touched before all the parts are found: code the builder
        // or `optimize_blocks` dropped as unreachable has lost some.
        let (Some(&first), Some(&last)) = (elems.first(), elems.last()) else {
            return;
        };
        let f = prog.functions.get(fid);
        let InstrData::IndexAddr(ia) = f.instrs.get(first) else {
            return;
        };
        let var = ia.x;
        if !self.links.contains_key(&first) {
            return;
        }
        // Evaluating the literal finished at the last instruction before `end`.
        let n = self.emitted.partition_point(|i| i.index() < end);
        let Some(&finish) = self.emitted[..n].last().filter(|i| i.index() >= last.index()) else {
            return;
        };
        let mut stores = Vec::with_capacity(elems.len());
        for &e in elems {
            let to_elem = self.stores_to.get(&Value::Instr(e)).into_iter().flatten().copied();
            let Some(s) = to_elem.into_iter().find(|s| self.links.contains_key(s)) else {
                return;
            };
            stores.push(s);
        }
        let clear = if is_zero {
            None
        } else {
            // Right before the first element's store. Looking for a store into
            // `var` instead could find another value of a parallel assignment
            // (`x, x = y, [3]int{1}`).
            let mut at = self.links[&stores[0]].prev;
            loop {
                let Some(i) = at else {
                    return;
                };
                match f.instrs.get(i) {
                    InstrData::Store(s) if s.addr == var => break Some(i),
                    d if is_conversion(d) || matches!(d, InstrData::DebugRef(_)) => {
                        at = self.links[&i].prev;
                    }
                    _ => return,
                }
            }
        };

        // The temporary, addressed instead of the variable.
        let ptr = guff_types::new_pointer(&mut prog.type_arena, typ);
        let temp = self.add(
            prog,
            fid,
            InstrData::Alloc(Alloc {
                typ: ptr,
                heap: false,
                comment: "complit".to_string(),
                index: -1,
            }),
        );
        self.insert_before(&[temp], first);
        let f = prog.functions.get_mut(fid);
        for &e in elems {
            if let InstrData::IndexAddr(ia) = f.instrs.get_mut(e) {
                ia.x = Value::Instr(temp);
            }
        }

        // The element stores, each with the conversion emitted for it.
        let mut moved: Vec<Vec<InstrId>> = Vec::with_capacity(stores.len());
        for &s in &stores {
            let mut group = Vec::with_capacity(3);
            if let (Some(c), InstrData::Store(st)) = (self.links[&s].prev, f.instrs.get(s)) {
                if is_conversion(f.instrs.get(c)) && st.val == Value::Instr(c) && c.index() >= end {
                    group.push(c);
                }
            }
            group.push(s);
            moved.push(group);
        }

        // One store into the variable where they were.
        let load = self.add(
            prog,
            fid,
            InstrData::UnOp(UnOp {
                op: Token::MUL,
                x: Value::Instr(temp),
                comma_ok: false,
                typ,
            }),
        );
        self.store_before(prog, fid, var, Value::Instr(load), moved[0][0]);

        for &i in moved.iter().flatten().chain(&clear) {
            self.remove(i);
        }
        // Each element is stored before the next one is addressed.
        let mut last_group = moved.pop().expect("a literal with an element");
        for (group, &next) in moved.iter().zip(&elems[1..]) {
            self.insert_before(group, next);
        }
        last_group.push(load);
        // Without `DebugRef`s, a literal can end in a store that was moved.
        let mut finish = finish;
        while let Some(&before) = self.gone.get(&finish) {
            finish = before;
        }
        let after = self.behind.get(&finish).copied().unwrap_or(finish);
        self.insert_after(&last_group, after);
        self.behind.insert(finish, load);
    }

    /// Stores `val`, converted to the type of the variable, into `addr` right
    /// before the instruction `at`.
    fn store_before(&mut self, prog: &mut Program, fid: FuncId, addr: Value, val: Value, at: InstrId) {
        let block = self.links[&at].block;
        let ptr = value_type_of(prog, prog.functions.get(fid), addr);
        let elem = guff_types::pointer_elem(&prog.type_arena, ptr);
        let stored = crate::emit::emit_conv(prog, fid, block, val, elem);
        let store = self.add(prog, fid, InstrData::Store(Store { addr, val: stored }));
        self.stores_to.entry(addr).or_default().push(store);
        match stored {
            Value::Instr(conv) if stored != val => {
                // `emit_conv` appended it to the block.
                prog.functions.get_mut(fid).blocks.get_mut(block).instrs.pop();
                self.insert_before(&[conv, store], at);
            }
            _ => self.insert_before(&[store], at),
        }
    }

    fn add(&mut self, prog: &mut Program, fid: FuncId, data: InstrData) -> InstrId {
        let f = prog.functions.get_mut(fid);
        let id = f.instrs.alloc(data);
        f.set_pos(id, NO_POS);
        id
    }

    fn insert_before(&mut self, new: &[InstrId], at: InstrId) {
        let Link { block, prev, .. } = self.links[&at];
        self.splice(block, prev, new, Some(at));
    }

    fn insert_after(&mut self, new: &[InstrId], at: InstrId) {
        let Link { block, next, .. } = self.links[&at];
        self.splice(block, Some(at), new, next);
    }

    fn remove(&mut self, id: InstrId) {
        let Link { block, prev, next } = self.links.remove(&id).expect("instruction in a block");
        self.splice(block, prev, &[], next);
        if let Some(before) = prev {
            self.gone.insert(id, before);
        }
    }

    /// Makes `new` everything between the neighbours `prev` and `next`.
    fn splice(
        &mut self,
        block: BlockId,
        prev: Option<InstrId>,
        new: &[InstrId],
        next: Option<InstrId>,
    ) {
        for (k, &i) in new.iter().enumerate() {
            let prev = k.checked_sub(1).map(|p| new[p]).or(prev);
            let next = new.get(k + 1).copied().or(next);
            self.links.insert(i, Link { block, prev, next });
        }
        let (first, last) = (new.first().copied().or(next), new.last().copied().or(prev));
        match prev {
            Some(p) => self.links.get_mut(&p).expect("linked").next = first,
            None => {
                let head = self.heads.iter_mut().find(|(b, _)| *b == block).expect("live block");
                head.1 = first;
            }
        }
        if let Some(n) = next {
            self.links.get_mut(&n).expect("linked").prev = last;
        }
    }

    /// Puts the edited lists back into the blocks, without the `DebugRef`s.
    fn write_back(self, f: &mut Function) {
        for (b, head) in self.heads {
            let mut instrs = Vec::with_capacity(f.blocks.get(b).instrs.len());
            let mut at = head;
            while let Some(i) = at {
                if !matches!(f.instrs.get(i), InstrData::DebugRef(_)) {
                    instrs.push(i);
                }
                at = self.links[&i].next;
            }
            f.blocks.get_mut(b).instrs = instrs;
        }
    }
}
