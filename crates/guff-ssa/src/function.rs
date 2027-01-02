//! SSA Function.

use crate::hash::HashMap;
use crate::arena::{Arena, ArenaId};
use crate::canon::CanonListId;
use crate::ids::{BlockId, FreeVarId, FuncId, InstrId, PackageId, ParamId};
use crate::block::BasicBlock;
use crate::instr::InstrData;
use crate::subst::Subster;
use crate::value::Value;
use guff::{Pos, NO_POS};
use guff_types::{ObjectId, TypeId};

/// Selects which builder routine constructs a function's body. Replaces
/// go/ssa's `Function.build` function pointer (`buildFunc`), which cannot be a
/// value in Rust. Only the strategies produced by generic instantiation are
/// modelled so far; wrapper/bound/thunk strategies land with `wrappers.rs`.
/// (Go: the `build buildFunc` field, set to `(*builder).buildXxx`.)
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BuildStrategy {
    /// Not an instance / built through the direct build orchestration path
    /// (`build_function`) rather than a recorded strategy.
    #[default]
    Unset,
    /// Build a fully-concrete generic instance from the origin's syntax,
    /// substituting type arguments. (Go: `(*builder).buildFromSyntax`.)
    FromSyntax,
    /// Build only the parameters of an instance with no available syntax
    /// (imported generic origin). (Go: `(*builder).buildParamsOnly`.)
    ParamsOnly,
    /// Build a wrapper that coerces arguments/results and tail-calls the
    /// generic origin. (Go: `(*builder).buildInstantiationWrapper`.)
    InstantiationWrapper,
    /// Build a promotion/indirection method wrapper. (Go: `(*builder).buildWrapper`.)
    Wrapper,
    /// Build a bound-method closure target. (Go: `(*builder).buildBound`.)
    Bound,
    /// Build a synthetic yield function for range-over-func. (Go:
    /// `(*builder).buildYieldFunc`.)
    YieldFunc,
}

/// A control-flow exit from a range-over-func yield function to an ancestor
/// function (break, continue, goto, or return). (Go: `exit`)
#[derive(Debug, Clone)]
pub struct Exit {
    pub id: i64,
    pub from: FuncId,
    /// Destination function; `None` while unresolved (forward goto).
    pub to: Option<FuncId>,
    pub pos: Pos,
    pub block: Option<crate::ids::BlockId>,
    pub label: Option<String>,
}

/// Parameter represents a function parameter.
/// (Go: `Parameter`)
pub struct Parameter {
    pub name: String,
    pub typ: TypeId,
    pub parent: FuncId,
    /// the type-checker `Var` object this parameter was declared from; `None`
    /// for synthetic/hand-built parameters. Used by `Program::var_value` to
    /// match a defining identifier to its parameter. (Go: `Parameter.object`)
    pub object: Option<ObjectId>,
}

/// Destinations associated with a labelled statement. Populated as labels are
/// encountered in forward gotos or labelled statements. (Go: `lblock`)
#[derive(Debug, Clone)]
pub struct LBlock {
    pub name: String,
    /// `_goto` block was entered (back jump or resolved forward jump).
    pub resolved: bool,
    /// None only on a yield function's lblock for its own range statement's
    /// label: `goto L` there searches the parent, which owns `L`'s block.
    pub goto_: Option<BlockId>,
    pub break_: Option<BlockId>,
    pub continue_: Option<BlockId>,
}

/// FreeVar represents a free variable captured by a closure.
/// (Go: `FreeVar`)
pub struct FreeVar {
    pub name: String,
    pub typ: TypeId,
    pub parent: FuncId,
    /// the value captured from the enclosing function (in that function's
    /// value-space); supplies the corresponding `MakeClosure` binding. (Go:
    /// `FreeVar.outer`)
    pub outer: Value,
}

/// Where one function's go/ssa and go/ir bodies differ in a way the shared
/// body does not show.
#[derive(Default)]
pub struct LiftNotes {
    /// Values a useless φ stood for when `lift` removed it: go/ir keeps the φ
    /// and with it a use of the value.
    ///
    /// This and `blank_cells_kept` are what go/ir's lifting has that
    /// [`crate::lift::lift`], which follows go/ssa's, drops; [`crate::irview`]
    /// reads them.
    pub useless_phi_uses: Vec<Value>,
    /// The body with every `x` of a `_ = &x` still in memory; only for a
    /// function with such a statement.
    pub blank_cells_kept: Option<Box<Function>>,
    /// The literals the builder assigned the way go/ir does, in evaluation
    /// order; [`crate::lift::lift`] takes them.
    pub literals: Vec<GoIrLiteral>,
    /// go/ssa's body, without `DebugRef`s; only for a function with such a
    /// literal (see [`crate::literal_temps`]), and only under
    /// [`crate::mode::BuilderMode::KEEP_GO_SSA_BODY`].
    pub go_ssa_body: Option<Box<Function>>,
}

/// A composite literal the builder assigned as go/ir does and go/ssa does not.
pub enum GoIrLiteral {
    /// `x = [N]T{…}` with fewer than N elements, built into `x` itself.
    InPlace {
        /// The `IndexAddr` of each element, in source order; never empty.
        elems: Vec<InstrId>,
        /// One past the index of the last instruction evaluating the literal;
        /// the stores into `x`, and whatever a parallel assignment evaluates
        /// next, come after it.
        end: usize,
        /// The literal's type.
        typ: TypeId,
        /// `x` was known to be zero, so no store clears it first.
        is_zero: bool,
    },
    /// `x = T{}` where `x` has another type: a zero of that type is stored into
    /// `addr`, at `end` or later, and `value`, the literal's own, is unused.
    Zeroed { addr: Value, value: Value, end: usize },
}

// One per SSA function, ~56k on prometheus `./...` (most of them external
// stubs with no body). `syntax_range` (320 B) and `subst` (144 B) are boxed:
// only yield functions and generic instances set them (PERF_TASKS_V9 §V9-7).
const _: () = assert!(std::mem::size_of::<Function>() <= 704);

/// Function represents a Go function or method.
/// (Go: `Function`)
pub struct Function {
    pub name: String,
    /// enclosing function if anon; None if global
    pub parent: Option<FuncId>,
    /// enclosing package; None for shared funcs
    pub pkg: Option<PackageId>,
    /// the function's type (a *types.Signature); None until recorded
    pub signature: Option<TypeId>,
    /// the type-checker `Func` object this function was created from; `None` for
    /// synthetic functions (e.g. the package initializer) and hand-built test
    /// functions. Used by source-level lookups to recover a function's
    /// declaring position/object. (Go: `Function.object`)
    pub object: Option<ObjectId>,
    /// Source position of the function's declaration: the `func` token of a
    /// function literal, and the declared identifier of a named function.
    /// (Go: the `pos token.Pos` field behind `Function.Pos()`.)
    ///
    /// Only literals need it stored — a named function's position is reachable
    /// through `object`, so [`crate::program::Program::func_pos`] is what
    /// callers should ask.
    pub decl_pos: Pos,
    /// basic blocks of the function; empty => external
    pub blocks: Arena<BlockId, BasicBlock>,
    /// instructions in this function
    pub instrs: Arena<InstrId, InstrData>,
    /// parameters of this function
    pub params: Arena<ParamId, Parameter>,
    /// free variables of this function
    pub freevars: Arena<FreeVarId, FreeVar>,
    /// local variables (Alloc instructions)
    pub locals: Vec<InstrId>,
    /// the stack-local `Alloc` for each named result variable, in result order;
    /// empty if the function has no named results. A `return` spills its result
    /// operands into these cells and reloads them to form the returned tuple, so
    /// deferred functions and naked returns observe the latest values.
    /// (Go: `Function.namedResults`.)
    pub named_results: Vec<Value>,
    /// The result *objects*, in result order — what a nested function looks up
    /// to store into the enclosing function's result cells. (Go:
    /// `Function.returnVars`.)
    pub return_vars: Vec<guff_types::ObjectId>,
    /// maps each type-checker object to its SSA value
    pub objects: HashMap<ObjectId, Value>,
    /// maps each value to instructions that use it
    pub referrers: Option<HashMap<Value, Vec<InstrId>>>,
    /// register numbers ("tN") for value-producing instructions, assigned by
    /// number_registers after all transformation passes. (Go: `register.num`)
    pub reg_nums: HashMap<InstrId, u32>,
    /// source position of each instruction, indexed by [`InstrId`] and set at
    /// emit time; `NO_POS` where none was recorded, and the vector stops at the
    /// last positioned instruction. Read it through [`Self::pos`]. (Go: the
    /// per-instruction `pos token.Pos` field, embedded in
    /// `register`/`anInstruction`.)
    ///
    /// Dense rather than a map: almost every instruction has a position, and a
    /// hash entry costs 2–4× the 8-byte `Pos` (PERF_TASKS_V9 §V9-7).
    pub instr_pos: Vec<Pos>,
    /// if non-empty, a description of the reason this function was synthesized
    /// rather than derived from syntax (e.g. `"package initializer"`). Mirrors
    /// go/ssa's `Function.Synthetic`, printed by the disassembler preamble.
    pub synthetic: Option<String>,
    /// anonymous functions (`FuncLit`s) directly enclosed by this function, in
    /// source order. Their SSA names are `parent$1`, `parent$2`, … (Go:
    /// `Function.AnonFuncs`).
    pub anon_funcs: Vec<FuncId>,
    /// Labelled branch targets keyed by label name. (Go: `Function.lblocks`.)
    pub lblocks: HashMap<String, LBlock>,

    /// Range-over-func jump-state variable (`*int` local in the enclosing
    /// function). Set on yield functions and their ancestors during
    /// `rangeFunc` lowering. (Go: `Function.jump`.)
    pub jump_var: Option<guff_types::ObjectId>,
    /// Exits recorded while building a yield function. (Go: `Function.exits`.)
    pub exits: Vec<Exit>,
    /// Outermost source function for return exits from yield bodies. (Go:
    /// `Function.source`.)
    pub source_func: Option<FuncId>,
    /// `RangeStmt` syntax for a synthetic yield function. (Go: `Function.syntax`.)
    pub syntax_range: Option<Box<guff::ast::RangeStmt>>,
    /// Label on the enclosing `range` statement, if any.
    pub yield_label: Option<String>,
    /// Monotonic counter for unique exit ids within this function tree. (Go:
    /// `Function.uniq`.)
    pub uniq: i64,

    // -- generics (instantiation) ------------------------------------------
    /// True if this function was derived from syntax (a `FuncDecl`/`FuncLit`
    /// body is available), as opposed to reconstructed from type information.
    /// Proxy for go/ssa's `fn.syntax != nil`, consulted when choosing a generic
    /// instance's build strategy. Set when a `FuncDecl` body is recorded.
    pub from_syntax: bool,
    /// The function has a `Recover` block: a `defer` statement occurs in it or
    /// in the body of one of its range-over-func loops, reachable or not. Its
    /// named results then stay in memory. (Go: `Function.Recover != nil`, set
    /// by `createRecoverBlock(fn.source)`; guff does not build the block.)
    pub has_recover: bool,
    /// What only one of go/ssa and go/ir has, when there is anything. Filled
    /// only under [`crate::mode::BuilderMode::IR_IN_PLACE_PARTIAL_ARRAYS`].
    pub lift_notes: Option<Box<LiftNotes>>,
    /// The function's syntax is older than go1.22, so `for i := …` and
    /// `for k, v := range …` share one variable across iterations. Set from
    /// the declaring file's version (see [`crate::builder::file_before_go122`])
    /// and inherited by closures, yield functions and generic instances;
    /// `false` (go1.22 semantics) for synthetic functions, as upstream's
    /// `goversion: ""` is the unknown future version. (Go: the only two reads
    /// of `Function.goversion`, `versions.AtLeast(fn.goversion,
    /// versions.Go1_22)` in `forStmt` and `rangeStmt`.)
    pub pre_go122: bool,
    /// The function declaration AST when built from syntax, kept only for a
    /// generic function (one with type parameters or receiver type parameters):
    /// its instances are built from this syntax and share it. (Go:
    /// `Function.syntax`.) A non-generic declaration is translated once from the
    /// borrowed AST and never re-read, so it is not copied here; use
    /// [`Function::syntax_pos`] to ask whether a function came from a
    /// declaration.
    pub syntax_decl: Option<std::sync::Arc<guff::ast::FuncDecl>>,
    /// `FuncDecl.Type.Pos()` of the declaration this function was built from
    /// (the `func` keyword), for every function built by
    /// [`crate::builder::build_function`] and for its generic instances; `None`
    /// otherwise. Stands in for go/ssa's `fn.syntax != nil` / `fn.Syntax().Pos()`
    /// on declared functions without keeping the AST alive.
    pub syntax_pos: Option<Pos>,
    /// The origin (uninstantiated) generic function this function is an
    /// instance of, or `None` if this is not a generic instance. (Go:
    /// `Function.topLevelOrigin`.)
    pub top_level_origin: Option<FuncId>,
    /// This function's type parameters (shared with the origin for instances).
    /// (Go: `Function.typeparams`.)
    pub type_params: Vec<TypeId>,
    /// The type arguments this instance was instantiated with; empty for a
    /// non-instance. (Go: `Function.typeargs`.)
    pub type_args: Vec<TypeId>,
    /// Receiver type parameters, for a method on a generic type. (Go:
    /// `Function.recvtypeparams`.)
    pub recv_type_params: Vec<TypeId>,
    /// Receiver type arguments, for a method instance. (Go:
    /// `Function.recvtypeargs`.)
    pub recv_type_args: Vec<TypeId>,
    /// Type-argument substitution applied when building a concrete instance
    /// from the origin's syntax; `None` unless the build strategy is
    /// [`BuildStrategy::FromSyntax`]. (Go: `Function.subst`, a `*subster`.)
    pub subst: Option<Box<Subster>>,
    /// Which builder routine constructs this function's body. (Go:
    /// `Function.build`.)
    pub build_strategy: BuildStrategy,
    /// For a generic origin function, the cache of already-created instances,
    /// keyed by the canonical concatenation of receiver + regular type
    /// arguments. Populated lazily by [`crate::program::Program::instance`].
    /// (Go: `Function.generic.instances`, a `map[*typeList]*Function`.)
    pub generic_instances: HashMap<CanonListId, FuncId>,
    /// For a promotion/indirection wrapper or method-expression thunk, the
    /// selection that describes the wrapped method. (Go: `Function.method`.)
    pub method: Option<crate::wrappers::WrapperSelection>,

    // DEFERRED: Recover, etc.
}

impl Function {
    pub fn new(name: String, parent: Option<FuncId>, pkg: Option<PackageId>) -> Self {
        Self {
            name,
            parent,
            pkg,
            signature: None,
            object: None,
            decl_pos: NO_POS,
            blocks: Arena::new(),
            instrs: Arena::new(),
            params: Arena::new(),
            freevars: Arena::new(),
            locals: Vec::new(),
            named_results: Vec::new(),
            return_vars: Vec::new(),
            objects: HashMap::default(),
            referrers: None,
            reg_nums: HashMap::default(),
            instr_pos: Vec::new(),
            synthetic: None,
            anon_funcs: Vec::new(),
            lblocks: HashMap::default(),
            jump_var: None,
            exits: Vec::new(),
            source_func: None,
            syntax_range: None,
            yield_label: None,
            uniq: 0,
            from_syntax: false,
            has_recover: false,
            lift_notes: None,
            pre_go122: false,
            syntax_decl: None,
            syntax_pos: None,
            top_level_origin: None,
            type_params: Vec::new(),
            type_args: Vec::new(),
            recv_type_params: Vec::new(),
            recv_type_args: Vec::new(),
            subst: None,
            build_strategy: BuildStrategy::Unset,
            generic_instances: HashMap::default(),
            method: None,
        }
    }

    /// Whether this is the body of a range-over-func loop.
    pub fn is_range_yield(&self) -> bool {
        self.synthetic.as_deref() == Some("range-over-func yield")
    }

    /// pos returns the source position of instruction `id`, or `NO_POS` if none
    /// was recorded. (Go: `Instruction.Pos`)
    pub fn pos(&self, id: InstrId) -> Pos {
        self.instr_pos.get(id.index()).copied().unwrap_or(NO_POS)
    }

    /// set_pos records the source position of instruction `id`. Recording
    /// `NO_POS` is a no-op (it neither grows the vector nor clears a recorded
    /// position, as the map this replaced did not).
    pub fn set_pos(&mut self, id: InstrId, pos: Pos) {
        if pos.is_valid() {
            let i = id.index();
            if i >= self.instr_pos.len() {
                self.instr_pos.resize(i + 1, NO_POS);
            }
            self.instr_pos[i] = pos;
        }
    }

    /// finish_body is called when the function's body has been fully built.
    /// (Go: `Function.finishBody`)
    pub fn finish_body(&mut self) {
        if self.blocks.is_empty() {
            return;
        }
        // DEFERRED: Milestone C/D: optimizeBlocks, computeLiveness, etc.
    }

    pub fn dom_preorder(&self) -> Vec<BlockId> {
        let mut ids: Vec<_> = self.blocks.iter().map(|(id, _)| id).collect();
        ids.sort_by_key(|&id| self.blocks.get(id).dom.pre);
        ids
    }

    pub fn dom_postorder(&self) -> Vec<BlockId> {
        let mut ids: Vec<_> = self.blocks.iter().map(|(id, _)| id).collect();
        ids.sort_by_key(|&id| self.blocks.get(id).dom.post);
        ids
    }

    /// number_registers assigns sequential numbers ("t0", "t1", ...) to all
    /// value-producing instructions, in block order then instruction order,
    /// skipping deleted blocks. (Go: `numberRegisters`)
    pub fn number_registers(&mut self) {
        self.reg_nums.clear();
        let mut n = 0u32;
        // Blocks are visited in their semantic order, which (after
        // remove_deleted_blocks renumbering) matches arena order among the
        // surviving blocks.
        let ids: Vec<BlockId> = self.blocks.iter().map(|(id, _)| id).collect();
        for id in ids {
            if self.blocks.get(id).deleted {
                continue;
            }
            let instrs = self.blocks.get(id).instrs.clone();
            for instr_id in instrs {
                if self.instrs.get(instr_id).is_value() {
                    self.reg_nums.insert(instr_id, n);
                    n += 1;
                }
            }
        }
    }

    pub fn compute_referrers(&mut self) {
        self.compute_referrers_sized(0)
    }

    /// [`Self::compute_referrers`] for a caller that knows about how many
    /// distinct values the instructions mention, so the map does not grow on
    /// the way there.
    pub(crate) fn compute_referrers_sized(&mut self, distinct_values: usize) {
        let mut referrers: HashMap<Value, Vec<InstrId>> =
            HashMap::with_capacity_and_hasher(distinct_values, Default::default());
        for (_, block) in self.blocks.iter() {
            if block.deleted {
                continue;
            }
            for &instr_id in &block.instrs {
                let instr = self.instrs.get(instr_id);
                instr.for_each_operand(|val| {
                    referrers.entry(*val).or_default().push(instr_id);
                });
            }
        }
        self.referrers = Some(referrers);
    }

    /// Iterate non-deleted blocks (blockopt leaves deleted entries in the arena).
    pub fn live_blocks(&self) -> impl Iterator<Item = (BlockId, &BasicBlock)> {
        self.blocks.iter().filter(|(_, b)| !b.deleted)
    }
}
