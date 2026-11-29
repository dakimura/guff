//! Retained-bytes estimate of a built SSA [`Program`], by component.
//!
//! Debug-only (`GUFF_DEBUG_RSS=1`, sampled by the `buildir` pass). Every
//! figure is `capacity × size_of` of the container plus the heap buffers its
//! elements own, so — like the type-arena attribution in `guff-types` — it
//! includes reserved-but-unwritten tails and is an upper bound on what is
//! resident, not a peak-RSS delta.

use std::mem::size_of;

use crate::block::BasicBlock;
use crate::function::Function;
use crate::ids::InstrId;
use crate::instr::{CallCommon, InstrData};
use crate::program::Program;
use crate::value::Value;

/// Per-component byte estimate of the functions of one [`Program`].
#[derive(Debug, Default, Clone, Copy)]
pub struct SsaBytes {
    pub functions: usize,
    pub blocks: usize,
    pub instrs: usize,
    /// heap buffers owned by instructions (call args, phi edges, comments, ...)
    pub instr_heap: usize,
    pub referrers: usize,
    pub reg_nums: usize,
    pub instr_pos: usize,
    pub objects: usize,
    pub other: usize,
    pub n_functions: usize,
    pub n_blocks: usize,
    pub n_instrs: usize,
}

impl SsaBytes {
    pub fn total(&self) -> usize {
        self.functions
            + self.blocks
            + self.instrs
            + self.instr_heap
            + self.referrers
            + self.reg_nums
            + self.instr_pos
            + self.objects
            + self.other
    }

    pub fn add(&mut self, o: &SsaBytes) {
        self.functions += o.functions;
        self.blocks += o.blocks;
        self.instrs += o.instrs;
        self.instr_heap += o.instr_heap;
        self.referrers += o.referrers;
        self.reg_nums += o.reg_nums;
        self.instr_pos += o.instr_pos;
        self.objects += o.objects;
        self.other += o.other;
        self.n_functions += o.n_functions;
        self.n_blocks += o.n_blocks;
        self.n_instrs += o.n_instrs;
    }
}

/// hashbrown: one control byte per bucket plus the entry; `capacity()` is
/// 7/8 of the bucket count.
fn map_bytes<K, V>(cap: usize) -> usize {
    if cap == 0 {
        return 0;
    }
    let buckets = (cap * 8).div_ceil(7).next_power_of_two();
    buckets * (size_of::<(K, V)>() + 1)
}

fn vec_bytes<T>(v: &Vec<T>) -> usize {
    v.capacity() * size_of::<T>()
}

fn call_heap(c: &CallCommon) -> usize {
    vec_bytes(&c.args)
}

fn instr_heap(d: &InstrData) -> usize {
    match d {
        InstrData::Alloc(a) => a.comment.capacity(),
        InstrData::Call(c) => call_heap(&c.call),
        InstrData::Defer(c) => call_heap(&c.call),
        InstrData::Go(c) => call_heap(&c.call),
        InstrData::MakeClosure(m) => vec_bytes(&m.bindings),
        InstrData::Phi(p) => vec_bytes(&p.edges) + p.comment.len(),
        InstrData::Select(s) => vec_bytes(&s.states),
        InstrData::Return(r) => vec_bytes(&r.results),
        _ => 0,
    }
}

fn block_heap(b: &BasicBlock) -> usize {
    b.comment.capacity()
        + vec_bytes(&b.instrs)
        + vec_bytes(&b.preds)
        + vec_bytes(&b.succs)
        + vec_bytes(&b.dom.children)
}

/// Estimate the bytes retained by `f` (excluding the `Function` envelope
/// itself, which the caller counts from the program's function arena).
pub fn account_function(f: &Function, out: &mut SsaBytes) {
    out.n_blocks += f.blocks.len();
    out.n_instrs += f.instrs.len();
    out.blocks += f.blocks.capacity() * size_of::<BasicBlock>();
    out.blocks += f.blocks.values().map(block_heap).sum::<usize>();
    out.instrs += f.instrs.capacity() * size_of::<InstrData>();
    out.instr_heap += f.instrs.values().map(instr_heap).sum::<usize>();
    if let Some(r) = &f.referrers {
        out.referrers += map_bytes::<Value, Vec<InstrId>>(r.capacity());
        out.referrers += r.values().map(vec_bytes).sum::<usize>();
    }
    out.reg_nums += map_bytes::<InstrId, u32>(f.reg_nums.capacity());
    out.instr_pos += vec_bytes(&f.instr_pos);
    out.objects += map_bytes::<guff_types::ObjectId, Value>(f.objects.capacity());
    out.other += f.name.capacity()
        + f.params.capacity() * size_of::<crate::function::Parameter>()
        + f.freevars.capacity() * size_of::<crate::function::FreeVar>()
        + vec_bytes(&f.locals)
        + vec_bytes(&f.named_results)
        + vec_bytes(&f.anon_funcs);
}

/// Estimate the bytes retained by all functions of `prog`.
pub fn account_program(prog: &Program) -> SsaBytes {
    let mut out = SsaBytes {
        n_functions: prog.functions.len(),
        functions: prog.functions.capacity() * size_of::<Function>(),
        ..SsaBytes::default()
    };
    for f in prog.functions.values() {
        account_function(f, &mut out);
    }
    out
}
