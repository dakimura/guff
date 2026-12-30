//! SSA lifting pass.
//!
//! Port of go/ssa's `lift.go`.

use crate::hash::{HashMap, HashSet};
use crate::program::Program;
use crate::function::Function;
use crate::ids::{BlockId, InstrId, FuncId};
use crate::value::Value;
use crate::instr::{InstrData, Phi};
use crate::dom::DomFrontier;
use crate::arena::ArenaId;
use guff::token::Token;

/// lift replaces local and new Allocs accessed only with load/store by SSA
/// registers, inserting φ-nodes where necessary.
///
/// Returns `true` if any Alloc was lifted. The CFG is never changed, so
/// the dominator tree built before lifting stays valid.
/// (Go: `lift`)
///
/// go/ssa, whose shape this gives the function, emits nothing for `_ = &x`, and
/// `x` becomes a register. In go/ir the `BlankStore` keeps `x` in memory, which
/// cannot be told once its cell is gone. For a buildir program such a function
/// is therefore lifted a second time with those cells left alone, for
/// [`crate::irview`] to start from.
///
/// The reverse holds for `x = [3]int{1}`, which the builder fills in place as
/// go/ir does: go/ssa's body is lifted separately (see [`crate::literal_temps`]).
pub fn lift(prog: &mut Program, func_id: FuncId) -> bool {
    let f = prog.functions.get_mut(func_id);
    if f.blocks.is_empty() {
        return false;
    }

    // Most instructions are a value something mentions.
    f.compute_referrers_sized(f.instrs.len());
    if prog.mode.contains(crate::mode::BuilderMode::IR_IN_PLACE_PARTIAL_ARRAYS)
        && blank_stores_a_cell(f)
    {
        let mut other = Box::new(crate::irview::copy_body(f));
        std::mem::swap(prog.functions.get_mut(func_id), &mut *other);
        lift_cells(prog, func_id, true);
        std::mem::swap(prog.functions.get_mut(func_id), &mut *other);
        prog.functions.get_mut(func_id).lift_notes.get_or_insert_default().blank_cells_kept = Some(other);
    }
    let f = prog.functions.get_mut(func_id);
    let lits = f.lift_notes.as_mut().map(|n| std::mem::take(&mut n.literals));
    if let Some(lits) = lits.filter(|l| !l.is_empty()) {
        let mut other = Box::new(crate::literal_temps::copy_with_params(f));
        std::mem::swap(prog.functions.get_mut(func_id), &mut *other);
        crate::literal_temps::use_temporaries(prog, func_id, &lits);
        lift_cells(prog, func_id, false);
        std::mem::swap(prog.functions.get_mut(func_id), &mut *other);
        prog.functions.get_mut(func_id).lift_notes.get_or_insert_default().go_ssa_body = Some(other);
    }
    lift_cells(prog, func_id, false)
}

/// Whether the function has a `_ = &x` on a variable or `new(T)` itself.
fn blank_stores_a_cell(f: &Function) -> bool {
    f.live_blocks().any(|(_, block)| {
        block.instrs.iter().any(|&id| match f.instrs.get(id) {
            InstrData::DebugRef(d) if d.blank_store => {
                matches!(d.x, Value::Instr(x) if matches!(f.instrs.get(x), InstrData::Alloc(_)))
            }
            _ => false,
        })
    })
}

/// `keep_blank`: a cell whose address is stored to `_` is not lifted.
fn lift_cells(prog: &mut Program, func_id: FuncId, keep_blank: bool) -> bool {
    let f = prog.functions.get_mut(func_id);
    let df = DomFrontier::build(f);

    // Indexed by instruction: every one the function has now is in the arena.
    let mut instr_to_block: Vec<Option<BlockId>> = vec![None; f.instrs.len()];
    for (id, block) in f.blocks.iter() {
        if block.deleted {
            continue;
        }
        for &instr_id in &block.instrs {
            instr_to_block[instr_id.index()] = Some(id);
        }
    }

    let mut new_phis = HashMap::default();
    let mut num_allocs = 0;
    // buildir's program is read as honnef's IR, whose `liftAlloc` places a φ
    // only where a load of the cell can still follow. Without debug info the
    // others are dead and removed below, but a DebugRef for the cell's address
    // (the `x` of `x = T{…}`) would keep one, and SA4009 would then take its
    // edge from a parameter for a use.
    let prune = prog.mode.contains(crate::mode::BuilderMode::IR_IN_PLACE_PARTIAL_ARRAYS);

    // A deferred call can assign to a named result, so those cells stay
    // addressable in a function that defers — their stores must survive as
    // stores. (Go: `liftAlloc`'s `fn.Recover != nil` guard; honnef's IR spells
    // the same condition `fn.hasDefer`.) Without this, SA4006 reads the
    // overwritten value as dead and reports rclone's `startRc`.
    let has_recover = f.has_recover;

    // Determine which allocs we can lift and number them densely.
    let block_ids: Vec<_> = f
        .blocks
        .iter()
        .filter(|(_, b)| !b.deleted)
        .map(|(id, _)| id)
        .collect();
    for block_id in block_ids {
        let instrs = f.blocks.get(block_id).instrs.clone();
        for instr_id in instrs {
            if let InstrData::Alloc(_) = f.instrs.get(instr_id) {
                if has_recover && f.named_results.contains(&Value::Instr(instr_id)) {
                    continue;
                }
                if lift_alloc(f, prune, keep_blank, &prog.type_arena, &df, instr_id, &instr_to_block, &mut new_phis) {
                    if let InstrData::Alloc(alloc) = f.instrs.get_mut(instr_id) {
                        alloc.index = num_allocs;
                        num_allocs += 1;
                    }
                }
            }
        }
    }

    if num_allocs == 0 {
        // These referrers stay with the function.
        if let Some(referrers) = prog.functions.get_mut(func_id).referrers.as_mut() {
            referrers.shrink_to_fit();
        }
        return false;
    }

    let mut renaming = vec![None; num_allocs as usize];
    let root_id = f.blocks.iter().next().map(|(id, _)| id).unwrap();
    rename(prog, func_id, root_id, &mut renaming, &new_phis);

    let dropped = remove_dead_phis(prog, func_id, &mut new_phis);
    if prune && !dropped.is_empty() {
        let kept = new_phis.values().flatten().map(|np| np.phi_id);
        let phis: Vec<InstrId> = kept.chain(dropped.iter().copied()).collect();
        let replaced = crate::irview::useless_phis(
            &crate::irview::Consts { prog, zeros: Vec::new() },
            prog.functions.get(func_id),
            phis,
        );
        let uses: Vec<Value> = dropped
            .iter()
            .filter_map(|id| replaced.get(id).copied())
            .filter(|v| !matches!(v, Value::Const(_)))
            .collect();
        if !uses.is_empty() {
            prog.functions.get_mut(func_id).lift_notes.get_or_insert_default().useless_phi_uses = uses;
        }
    }

    let f = prog.functions.get_mut(func_id);
    for (block_id, block) in f.blocks.iter_mut() {
        let nps = new_phis.get(&block_id);
        let mut new_instrs = Vec::new();
        if let Some(nps) = nps {
            for np in nps {
                new_instrs.push(np.phi_id);
            }
        }
        
        for &instr_id in &block.instrs {
            let instr = f.instrs.get(instr_id);
            match instr {
                InstrData::Alloc(a) if a.index >= 0 => continue,
                InstrData::Store(s) => {
                    if let Value::Instr(addr_id) = s.addr {
                        if let InstrData::Alloc(a) = f.instrs.get(addr_id) {
                            if a.index >= 0 { continue; }
                        }
                    }
                }
                InstrData::UnOp(u) if u.op == Token::MUL => {
                    if let Value::Instr(addr_id) = u.x {
                        if let InstrData::Alloc(a) = f.instrs.get(addr_id) {
                            if a.index >= 0 { continue; }
                        }
                    }
                }
                // `rename` turned every address DebugRef of a lifted cell into
                // a value one; what still points at the cell is a non-address
                // ref to an Alloc that no longer exists. (Go: `instr.X = nil`
                // and the DebugRef is deleted.)
                InstrData::DebugRef(d) => {
                    if let Value::Instr(addr_id) = d.x {
                        if let InstrData::Alloc(a) = f.instrs.get(addr_id) {
                            if a.index >= 0 { continue; }
                        }
                    }
                }
                _ => {}
            }
            new_instrs.push(instr_id);
        }
        block.instrs = new_instrs;
    }

    f.locals.retain(|&id| {
        if let InstrData::Alloc(a) = f.instrs.get(id) {
            a.index < 0
        } else {
            true
        }
    });

    // Referrers still list lifted-away Stores/Loads; rebuild so analyzers
    // (e.g. SA4006 has_use) see post-lift use-def only — but keep the order
    // rename appended them in, which is go/ssa's (see `keep_rename_order`).
    let renamed = f.referrers.take();
    f.compute_referrers_sized(renamed.as_ref().map_or(0, |r| r.len()));
    if let Some(renamed) = renamed {
        keep_rename_order(f, &renamed);
    }
    true
}

/// Reorders each rebuilt referrer list to follow `renamed`, the lists as
/// `rename` left them, without changing what they hold.
///
/// go/ssa never rebuilds: lift's `replaceAll` appends a load's users to the
/// stored value's referrers as the dominator-tree walk reaches the load, and a
/// φ when its edge is filled at the end of the predecessor block. Analyzers
/// that decide on the *last* referrer see that order (sqlclosecheck settles a
/// value whose last referrer is a call it is passed to): `for rows.Next() {
/// scan(rows) }` ends with `scan` there, while a rebuild in block-id order
/// ends with `Next`, the loop body being created before its header.
///
/// The rebuilt list is the truth for membership; entries `renamed` has for
/// deleted instructions are skipped, and anything it lacks keeps its rebuilt
/// position after the ones it has.
fn keep_rename_order(f: &mut Function, renamed: &HashMap<Value, Vec<InstrId>>) {
    let Some(rebuilt) = f.referrers.as_mut() else {
        return;
    };
    for (v, list) in rebuilt.iter_mut() {
        let Some(order) = renamed.get(v) else {
            continue;
        };
        if list.len() < 2 || order.as_slice() == list.as_slice() {
            continue;
        }
        let mut out = Vec::with_capacity(list.len());
        if list.len() <= 32 {
            // The common case: a few uses. Match by scanning, no hashing.
            let mut used = [false; 32];
            for &i in order {
                if let Some(j) = (0..list.len()).find(|&j| !used[j] && list[j] == i) {
                    used[j] = true;
                    out.push(i);
                }
            }
            out.extend((0..list.len()).filter(|&j| !used[j]).map(|j| list[j]));
            *list = out;
            continue;
        }
        let mut left: HashMap<InstrId, usize> = HashMap::default();
        for &i in list.iter() {
            *left.entry(i).or_default() += 1;
        }
        for &i in order {
            if let Some(n) = left.get_mut(&i) {
                if *n > 0 {
                    *n -= 1;
                    out.push(i);
                }
            }
        }
        for &i in list.iter() {
            if let Some(n) = left.get_mut(&i) {
                if *n > 0 {
                    *n -= 1;
                    out.push(i);
                }
            }
        }
        *list = out;
    }
}

struct NewPhi {
    phi_id: InstrId,
    alloc_id: InstrId,
}

fn lift_alloc(
    f: &mut Function,
    prune: bool,
    keep_blank: bool,
    type_arena: &guff_types::TypeArena,
    df: &DomFrontier,
    alloc_id: InstrId,
    instr_to_block: &[Option<BlockId>],
    new_phis: &mut HashMap<BlockId, Vec<NewPhi>>,
) -> bool {
    let referrers = f.referrers.as_ref().unwrap().get(&Value::Instr(alloc_id));
    if referrers.is_none() {
        return true;
    }

    let mut def_blocks = HashSet::default();
    let mut load_blocks = Vec::new();
    for &instr_id in referrers.unwrap() {
        let instr = f.instrs.get(instr_id);
        match instr {
            InstrData::Store(s) => {
                if s.val == Value::Instr(alloc_id) {
                    return false;
                }
                def_blocks.insert(instr_to_block[instr_id.index()].expect("block not found"));
            }
            InstrData::UnOp(u) if u.op == Token::MUL => {
                load_blocks.push(instr_to_block[instr_id.index()].expect("block not found"));
            }
            InstrData::DebugRef(d) if !(keep_blank && d.blank_store) => {}
            _ => return false,
        }
    }

    let alloc_block_id = instr_to_block[alloc_id.index()].expect("alloc block not found");
    def_blocks.insert(alloc_block_id);

    let mut has_already = HashSet::default();
    let mut work = def_blocks.clone();
    let mut w: Vec<BlockId> = def_blocks.into_iter().collect();

    // The promoted register holds the *pointee* value, so the φ type is the
    // Alloc's pointee `T`, not its own `*T` value type. (Go: `deref(alloc.Type())`.)
    // The φ is named after the variable it replaces: go/ssa sets
    // `phi.Comment = alloc.Comment`, which `Phi.String()` prints as ` #x`
    // (unusedwrite's "unused write to array index phi [...] #i" shows it).
    let (alloc_typ, alloc_comment) = if let InstrData::Alloc(a) = f.instrs.get(alloc_id) {
        (guff_types::pointer_elem(type_arena, a.typ), a.comment.clone())
    } else {
        panic!("not an alloc");
    };
    // A φ inherits the cell's position (Go: `phi.pos = alloc.Pos()`), which for
    // a spilled parameter is that parameter's identifier. Without it a
    // conditionally reassigned variable has no position anywhere in the
    // function, and a diagnostic anchored on the φ either lands on the `func`
    // token or is dropped: contextcheck's "Non-inherited new context" went
    // missing for every `if … { ctx = context.Background() }`.
    let alloc_pos = f.pos(alloc_id);

    // The blocks a load can follow; only worked out once a φ is wanted.
    let mut before_load: Option<HashSet<BlockId>> = None;
    while let Some(u_id) = w.pop() {
        for &v_id in &df.frontier[u_id.index()] {
            if has_already.insert(v_id) {
                if prune {
                    let reaches = before_load.get_or_insert_with(|| {
                        let mut seen = HashSet::default();
                        let mut stack = std::mem::take(&mut load_blocks);
                        while let Some(b) = stack.pop() {
                            if seen.insert(b) {
                                stack.extend(f.blocks.get(b).preds.iter().copied());
                            }
                        }
                        seen
                    });
                    if !reaches.contains(&v_id) {
                        continue;
                    }
                }
                let v = f.blocks.get(v_id);
                let phi = Phi {
                    edges: vec![None; v.preds.len()],
                    comment: alloc_comment.as_str().into(),
                    typ: alloc_typ,
                };
                let phi_id = f.instrs.alloc(InstrData::Phi(phi));
                f.set_pos(phi_id, alloc_pos);
                new_phis.entry(v_id).or_default().push(NewPhi { phi_id, alloc_id });

                if work.insert(v_id) {
                    w.push(v_id);
                }
            }
        }
    }

    true
}

fn rename(
    prog: &mut Program,
    func_id: FuncId,
    u_id: BlockId,
    renaming: &mut Vec<Option<Value>>,
    new_phis: &HashMap<BlockId, Vec<NewPhi>>,
) {
    let f = prog.functions.get_mut(func_id);
    if let Some(nps) = new_phis.get(&u_id) {
        for np in nps {
            if let InstrData::Alloc(alloc) = f.instrs.get(np.alloc_id) {
                renaming[alloc.index as usize] = Some(Value::Instr(np.phi_id));
            }
        }
    }

    let instrs_to_process = f.blocks.get(u_id).instrs.clone();
    for instr_id in instrs_to_process {
        // We use a block here to drop the mutable borrow of f.instrs
        let action = {
            let f = prog.functions.get(func_id);
            match f.instrs.get(instr_id) {
                InstrData::Alloc(alloc) if alloc.index >= 0 => {
                    Some(RenameAction::KillAlloc(alloc.index))
                }
                InstrData::Store(store) => {
                    if let Value::Instr(addr_id) = store.addr {
                        if let InstrData::Alloc(alloc) = f.instrs.get(addr_id) {
                            if alloc.index >= 0 {
                                Some(RenameAction::Store(alloc.index, store.val))
                            } else { None }
                        } else { None }
                    } else { None }
                }
                InstrData::UnOp(unop) if unop.op == Token::MUL => {
                    if let Value::Instr(addr_id) = unop.x {
                        if let InstrData::Alloc(alloc) = f.instrs.get(addr_id) {
                            if alloc.index >= 0 {
                                Some(RenameAction::Load(alloc.index, unop.typ))
                            } else { None }
                        } else { None }
                    } else { None }
                }
                InstrData::DebugRef(dr) => {
                    if let Value::Instr(addr_id) = dr.x {
                        if let InstrData::Alloc(alloc) = f.instrs.get(addr_id) {
                            if alloc.index >= 0 && dr.is_addr {
                                Some(RenameAction::DebugRef(alloc.index, alloc.typ))
                            } else { None }
                        } else { None }
                    } else { None }
                }
                _ => None,
            }
        };

        match action {
            Some(RenameAction::KillAlloc(idx)) => {
                renaming[idx as usize] = None;
            }
            Some(RenameAction::Store(idx, val)) => {
                renaming[idx as usize] = Some(val);
            }
            Some(RenameAction::Load(idx, typ)) => {
                let new_val = renamed(prog, renaming, idx, typ);
                let f = prog.functions.get_mut(func_id);
                replace_all(f, Value::Instr(instr_id), new_val);
            }
            Some(RenameAction::DebugRef(idx, alloc_typ)) => {
                // A source expression denoting the cell's address now denotes
                // the value the cell holds at this point. (Go: lift.go `case
                // *DebugRef`, honnef go/ir lift.go likewise.) A non-address
                // DebugRef of a lifted cell — the address of an Alloc that was
                // optimized away — is left for `lift`'s sweep to delete.
                let typ = guff_types::pointer_elem(&prog.type_arena, alloc_typ);
                let new_val = renamed(prog, renaming, idx, typ);
                let f = prog.functions.get_mut(func_id);
                if let InstrData::DebugRef(dr) = f.instrs.get_mut(instr_id) {
                    dr.x = new_val;
                    dr.is_addr = false;
                }
                f.referrers.as_mut().unwrap().entry(new_val).or_default().push(instr_id);
            }
            None => {}
        }
    }

    let succs = {
        let f = prog.functions.get(func_id);
        f.blocks.get(u_id).succs.clone()
    };
    for v_id in succs {
        if let Some(phis) = new_phis.get(&v_id) {
            let pred_idx = prog.functions.get(func_id).blocks.get(v_id).pred_index(u_id);
            for np in phis {
                let (idx, alloc_typ, phi_id) = {
                    let f = prog.functions.get(func_id);
                    if let InstrData::Alloc(alloc) = f.instrs.get(np.alloc_id) {
                        (alloc.index, alloc.typ, np.phi_id)
                    } else {
                        panic!("not an alloc");
                    }
                };
                // The zero value for a never-stored cell has the pointee type
                // `T`, not the Alloc's own `*T`. (Go: `zeroConst(deref(...))`.)
                let typ = guff_types::pointer_elem(&prog.type_arena, alloc_typ);
                let new_val = renamed(prog, renaming, idx, typ);
                let f = prog.functions.get_mut(func_id);
                if let InstrData::Phi(phi) = f.instrs.get_mut(phi_id) {
                    phi.edges[pred_idx] = Some(new_val);
                    f.referrers.as_mut().unwrap().entry(new_val).or_default().push(phi_id);
                }
            }
        }
    }

    let children = {
        let f = prog.functions.get(func_id);
        f.blocks.get(u_id).dom.children.clone()
    };
    for v_id in children {
        let mut r_copy = renaming.clone();
        rename(prog, func_id, v_id, &mut r_copy, new_phis);
    }
}

enum RenameAction {
    KillAlloc(i32),
    Store(i32, Value),
    Load(i32, guff_types::TypeId),
    /// An `IsAddr` DebugRef of a lifted cell: its index and the Alloc's `*T`.
    DebugRef(i32, guff_types::TypeId),
}

/// The value the cell numbered `idx` is being renamed to. A cell not yet
/// stored to on this path reads as the zero of its pointee type `typ`, and
/// that zero is remembered so later reads on the same path share it.
/// (Go: `renamed`)
fn renamed(prog: &mut Program, renaming: &mut [Option<Value>], idx: i32, typ: guff_types::TypeId) -> Value {
    if let Some(v) = renaming[idx as usize] {
        return v;
    }
    let v = prog.emit_const(None, typ);
    renaming[idx as usize] = Some(v);
    v
}

fn replace_all(f: &mut Function, x: Value, y: Value) {
    if let Some(mut referrers) = f.referrers.take() {
        if let Some(instr_ids) = referrers.remove(&x) {
            for instr_id in instr_ids {
                let instr = f.instrs.get_mut(instr_id);
                instr.for_each_operand_mut(|val| {
                    if *val == x {
                        *val = y;
                        referrers.entry(y).or_default().push(instr_id);
                    }
                });
            }
        }
        f.referrers = Some(referrers);
    }
}

/// Drops the φs nothing reads and returns them.
fn remove_dead_phis(
    prog: &mut Program,
    func_id: FuncId,
    new_phis: &mut HashMap<BlockId, Vec<NewPhi>>,
) -> Vec<InstrId> {
    let mut dropped = Vec::new();
    let f = prog.functions.get_mut(func_id);
    let mut live_phis = HashSet::default();
    
    for nps in new_phis.values() {
        for np in nps {
            if !live_phis.contains(&np.phi_id) && phi_has_direct_referrer(f, np.phi_id) {
                mark_live_phi(f, &mut live_phis, np.phi_id);
            }
        }
    }
    
    for (_, block) in f.blocks.iter() {
        if block.deleted {
            continue;
        }
        for &instr_id in &block.instrs {
            // Existing φ-nodes due to && and || operators are all
            // considered live (Go issue 19622), whether or not anything
            // reads them; a lifted φ on one of their edges stays with them.
            if let InstrData::Phi(_) = f.instrs.get(instr_id) {
                mark_live_phi(f, &mut live_phis, instr_id);
            } else {
                break;
            }
        }
    }
    
    for nps in new_phis.values_mut() {
        nps.retain(|np| {
            if live_phis.contains(&np.phi_id) {
                true
            } else {
                let edges = if let InstrData::Phi(phi) = f.instrs.get(np.phi_id) {
                    phi.edges.clone()
                } else { vec![] };
                
                for edge in edges {
                    if let Some(val) = edge {
                        remove_referrer(f, val, np.phi_id);
                    }
                }
                dropped.push(np.phi_id);
                false
            }
        });
    }
    dropped
}

fn phi_has_direct_referrer(f: &Function, phi_id: InstrId) -> bool {
    if let Some(refs) = f.referrers.as_ref().unwrap().get(&Value::Instr(phi_id)) {
        for &instr_id in refs {
            if let InstrData::Phi(_) = f.instrs.get(instr_id) {
                continue;
            }
            return true;
        }
    }
    false
}

fn mark_live_phi(f: &Function, live_phis: &mut HashSet<InstrId>, phi_id: InstrId) {
    if !live_phis.insert(phi_id) {
        return;
    }
    if let InstrData::Phi(phi) = f.instrs.get(phi_id) {
        for edge in &phi.edges {
            if let Some(Value::Instr(v_instr_id)) = edge {
                if let InstrData::Phi(_) = f.instrs.get(*v_instr_id) {
                    mark_live_phi(f, live_phis, *v_instr_id);
                }
            }
        }
    }
}

fn remove_referrer(f: &mut Function, val: Value, instr_id: InstrId) {
    if let Some(referrers) = f.referrers.as_mut() {
        if let Some(instr_ids) = referrers.get_mut(&val) {
            instr_ids.retain(|&id| id != instr_id);
        }
    }
}
