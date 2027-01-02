//! SSA Builder — Statements.
//!
//! Port of go/ssa's `builder.go` (stmt part).

use crate::builder::Builder;
use crate::const_val::ArraySpelling;
use crate::value::Value;
use guff::ast::{
    Stmt, AssignStmt, DeclStmt, ReturnStmt, Decl, ValueSpec, IfStmt, ForStmt, DeferStmt, GoStmt,
    Expr, Ident, RangeStmt, BranchStmt, LabeledStmt, SwitchStmt, TypeSwitchStmt, SelectStmt,
    SendStmt, IncDecStmt, CaseClause,
};
use guff::token::Token;
use guff_types::{
    chan_elem, map_elem, map_key, new_tuple, object::var::new_var, BasicKind, ChanDir, TypeData,
};
use crate::instr::{
    BinOp, Call, CallCommon, Index, InstrData, Next, Panic, Range, Select, SelectState, Send, UnOp,
};
use guff_types::object::builtin::BuiltinId;
use guff_types::{array_elem, array_len, basic::IS_INTEGER, basic::IS_STRING, basic::IS_UNSIGNED, pointer_elem, slice_elem, TypeId};

impl<'a> Builder<'a> {
    /// stmt translates a statement to SSA. (Go: `builder.stmt`)
    pub fn stmt(&mut self, s: &Stmt) {
        self.stmt_with_label(s, None);
    }

    /// `stmt(&Stmt::BlockStmt(b))` for a block borrowed from a parent node.
    /// Wrapping it in a `Stmt` meant cloning it, and since an `if`/`for` body
    /// holds the nested ones, every statement was deep-copied once per
    /// enclosing block.
    pub(crate) fn block_stmt(&mut self, b: &guff::ast::BlockStmt, label: Option<&str>) {
        for inner in &b.list {
            self.stmt_with_label(inner, label);
        }
    }

    /// Like [`stmt`](Self::stmt) but threads the optional label of an enclosing
    /// [`LabeledStmt`] to breakable statements (`for`, `range`, …).
    pub(crate) fn stmt_with_label(&mut self, s: &Stmt, label: Option<&str>) {
        match s {
            Stmt::AssignStmt(a) => self.assign_stmt(a),
            Stmt::DeclStmt(d) => self.decl_stmt(d),
            Stmt::ExprStmt(e) => {
                self.expr(&e.x);
            }
            Stmt::IfStmt(i) => self.if_stmt(i),
            Stmt::ForStmt(f) => self.for_stmt(f, label),
            Stmt::DeferStmt(d) => self.defer_stmt(d),
            Stmt::GoStmt(g) => self.go_stmt(g),
            Stmt::ReturnStmt(r) => self.return_stmt(r),
            Stmt::RangeStmt(r) => self.range_stmt(r, label),
            Stmt::BranchStmt(b) => self.branch_stmt(b),
            Stmt::LabeledStmt(l) => self.labeled_stmt(l, label),
            Stmt::BlockStmt(b) => self.block_stmt(b, label),
            Stmt::EmptyStmt(_) => {}
            Stmt::SendStmt(s) => self.send_stmt(s),
            Stmt::IncDecStmt(s) => self.inc_dec_stmt(s),
            Stmt::SwitchStmt(s) => self.switch_stmt(s, label),
            Stmt::TypeSwitchStmt(s) => self.type_switch_stmt(s, label),
            Stmt::SelectStmt(s) => self.select_stmt(s, label),
            // CaseClause / CommClause only appear inside switch/select bodies.
            Stmt::CaseClause(_) | Stmt::CommClause(_) | Stmt::BadStmt(_) => {
                panic!("unexpected stmt at top level: {:?}", s);
            }
        }
    }

    fn labeled_stmt(&mut self, l: &LabeledStmt, outer_label: Option<&str>) {
        if l.label.name == "_" {
            self.stmt_with_label(&l.stmt, outer_label);
            return;
        }
        let name = l.label.name.clone();
        let goto_ = self.lblock_of(&name);
        self.prog
            .functions
            .get_mut(self.func_id)
            .lblocks
            .get_mut(&name)
            .expect("lblock exists")
            .resolved = true;
        self.emit_jump(goto_);
        self.set_block(Some(goto_));
        self.stmt_with_label(&l.stmt, Some(&name));
        let _ = goto_; // label entry block is wired via lblock_of
    }

    fn branch_stmt(&mut self, s: &BranchStmt) {
        let (target, label_exit) = if let Some(lbl) = &s.label {
            let name = lbl.name.clone();
            if let Some(tb) = self.labelled_block(&name, s.tok) {
                (tb, None)
            } else {
                let lb = self.lblock_of(&name);
                let exit = if self.func().jump_var.is_some() && s.tok == Token::GOTO {
                    Some(self.label_exit(&name, s.tok_pos))
                } else {
                    None
                };
                (
                    crate::builder::TargetBlock {
                        func: self.func_id,
                        block: lb,
                    },
                    exit,
                )
            }
        } else {
            let tb = self
                .targeted_block(s.tok)
                .unwrap_or_else(|| panic!("{:?} not in loop/switch", s.tok));
            (tb, None)
        };
        let _ = label_exit;

        if target.func == self.func_id {
            self.emit_jump(target.block);
        } else {
            let e = self.block_exit(target.func, target.block, s.tok_pos);
            let jump = self.func().jump_var.expect("yield function has jump_var");
            let exit_id = self.int_const(e.id);
            self.store_jump_var(jump, exit_id, s.tok_pos);
            let bool_ty = self.prog.basic_type(BasicKind::Bool);
            let v_false = self
                .prog
                .emit_const(Some(guff_constant::Value::Bool(false)), bool_ty);
            let block = self.block.expect("no current block");
            crate::emit::emit_with_pos(
                self.func_mut(),
                block,
                crate::instr::InstrData::Return(crate::instr::Return {
                    results: vec![v_false],
                }),
                s.tok_pos,
            );
        }
        let unreachable = self.new_basic_block("unreachable".to_string());
        self.set_block(Some(unreachable));
    }

    /// range_int emits the header for a range loop with an integer operand.
    /// (Go: `builder.rangeInt`)
    fn range_int(
        &mut self,
        s: &RangeStmt,
        mut x: Value,
        x_ty: TypeId,
        label: Option<&str>,
    ) {
        let pos = s.for_;
        let want_key = s
            .key
            .as_ref()
            .is_some_and(|k| !is_blank_ident(k));

        if guff_types::is_untyped(&self.prog.type_arena, x_ty) {
            let int_ty = self.prog.basic_type(BasicKind::Int);
            let block = self.block.expect("no current block");
            x = crate::emit::emit_conv(self.prog, self.func_id, block, x, int_ty);
        }
        let t = crate::program::value_type_of(self.prog, self.func(), x);

        let block = self.block.expect("no current block");
        let iter_addr = crate::emit::emit_local(
            self.prog,
            self.func_id,
            block,
            t,
            pos,
            "rangeint.iter".to_string(),
        );
        // Go: `zeroConst(T)` — a constant of the operand's type.
        let zero = self
            .prog
            .emit_const(Some(guff_constant::make_int64(0)), t);
        let body = self.new_basic_block("rangeint.body".to_string());
        let done = self.new_basic_block("rangeint.done".to_string());
        let cond = self.emit_compare(Token::LSS, zero, x, pos);
        self.emit_if(cond, body, done);

        let loop_ = self.new_basic_block("rangeint.loop".to_string());
        self.set_block(Some(loop_));

        let iter_val = self.emit_load(iter_addr, t);
        let one = self.int_const(1);
        let one_t = {
            let block = self.block.expect("no current block");
            crate::emit::emit_conv(self.prog, self.func_id, block, one, t)
        };
        let incr = self.emit_binop(Token::ADD, iter_val, one_t, t, pos);
        self.emit_store(iter_addr, incr, pos);
        let loop_cond = self.emit_compare(Token::LSS, incr, x, pos);
        self.emit_if(loop_cond, body, done);

        self.set_block(Some(body));

        let k = want_key.then(|| self.emit_load(iter_addr, t));
        self.range_assign(s, k, None);

        // go/ssa sets the labelled statement's break/continue targets *before*
        // building the body (`label._break = done`). Setting them after left
        // every `break <label>` inside the body unresolved, and `branch_stmt`
        // falls back to the label's goto block on a miss — so a labelled break
        // jumped to the top of the loop it was trying to leave. Every CFG
        // consumer saw the wrong edge; wastedassign saw the loop's own next
        // store and called the assignment before the break wasted (gitea
        // `services/gitdiff`).
        if let Some(name) = label {
            self.set_label_loop_targets(name, done, loop_);
        }
        self.push_targets(done, loop_);
        for stmt in &s.body.list {
            self.stmt_with_label(stmt, None);
        }
        self.pop_targets();

        if self.block.is_some() {
            self.emit_jump(loop_);
        }
        self.set_block(Some(done));
    }

    /// range_stmt translates a `for range` loop. (Go: `builder.rangeStmt`)
    fn range_stmt(&mut self, s: &RangeStmt, label: Option<&str>) {
        // Before go1.22, `:=` iteration variables are created once, outside
        // the loop; from go1.22 `range_assign` creates them in the body, once
        // per iteration. (Go: `rangeStmt`'s `afterGo122`.)
        if s.tok == Some(Token::DEFINE) && self.func().pre_go122 {
            let (want_key, want_value) = range_wanted(s);
            self.range_create_vars(s, want_key, want_value);
        }
        let x = self.expr(&s.x);
        let x_ty = crate::program::value_type_of(self.prog, self.func(), x);
        // A type parameter ranges like one of its terms (`S ~[]E`). Without a
        // core type the code is ill-typed or its info incomplete.
        let Some(u) = self.core_type_of(x_ty) else {
            self.range_soft_skip(s, label);
            return;
        };
        match self.prog.type_arena.get(u) {
            TypeData::Chan(_) => self.range_chan(s, x, u, label),
            TypeData::Slice(_) | TypeData::Array(_) => self.range_indexed(s, x, u, label),
            TypeData::Pointer(_) => {
                let elem = pointer_elem(&self.prog.type_arena, u);
                if matches!(
                    self.prog.type_arena.get(elem.underlying(&self.prog.type_arena)),
                    TypeData::Array(_)
                ) {
                    self.range_indexed(s, x, u, label);
                } else {
                    // Incomplete hybrid info left a non-array pointer — soft-skip.
                    self.range_soft_skip(s, label);
                }
            }
            TypeData::Map(_) => self.range_iter(s, x, u, false, label),
            TypeData::Basic(b) => {
                let info = b.info();
                if info.contains(IS_STRING) {
                    self.range_iter(s, x, u, true, label);
                } else if info.contains(IS_INTEGER) || info.contains(IS_UNSIGNED) {
                    self.range_int(s, x, x_ty, label);
                } else {
                    // Typ[Invalid] / other non-rangeable basic under incomplete
                    // hybrid info — skip rather than abort the SSA build.
                    let _ = x;
                    self.range_soft_skip(s, label);
                }
            }
            TypeData::Signature(_) => match self.yield_type(u) {
                Some((yield_ty, y_sig)) => self.range_func(s, x, yield_ty, y_sig, label),
                // Ill-typed: no iterator.
                None => self.range_soft_skip(s, label),
            },
            // Incomplete Named / … — soft-skip.
            _ => {
                let _ = x;
                self.range_soft_skip(s, label);
            }
        }
    }

    /// Soft-skip a range whose ranged type is incomplete or non-rangeable.
    /// Still creates `:=` locals so later uses resolve, then continues in the
    /// current block as if the loop never ran.
    fn range_soft_skip(&mut self, s: &RangeStmt, label: Option<&str>) {
        if s.tok == Some(Token::DEFINE) && !self.func().pre_go122 {
            let want_key = s
                .key
                .as_ref()
                .is_some_and(|k| !is_blank_ident(k));
            let want_value = s
                .value
                .as_ref()
                .is_some_and(|v| !is_blank_ident(v));
            self.range_create_vars(s, want_key, want_value);
        }
        if let Some(name) = label {
            // No loop blocks — label targets stay unset; break/continue of this
            // label would already be ill-typed under incomplete info.
            let _ = name;
        }
    }

    /// range_indexed emits the header for a loop over an array, slice, or
    /// `*array`; `core` is the core type of `x`. (Go: `builder.rangeIndexed`)
    fn range_indexed(&mut self, s: &RangeStmt, x: Value, core: TypeId, label: Option<&str>) {
        let pos = s.for_;
        let int_ty = self.prog.basic_type(BasicKind::Int);
        let want_key = s
            .key
            .as_ref()
            .is_some_and(|k| !is_blank_ident(k));
        let want_value = s
            .value
            .as_ref()
            .is_some_and(|v| !is_blank_ident(v));

        let length = match self.prog.type_arena.get(core) {
            TypeData::Array(_) => self.int_const(array_len(&self.prog.type_arena, core)),
            // `len(p)` for `p *[N]T` is the constant N — Go computes it from the
            // type, and the pointer is never loaded. Same unwrap as the value
            // arm below: the pointee may be a named array type.
            TypeData::Pointer(_) => {
                let arr =
                    pointer_elem(&self.prog.type_arena, core).underlying(&self.prog.type_arena);
                match self.prog.type_arena.get(arr) {
                    TypeData::Array(_) => {
                        self.int_const(array_len(&self.prog.type_arena, arr))
                    }
                    _ => self.emit_len(x, pos),
                }
            }
            _ => self.emit_len(x, pos),
        };

        let block = self.block.expect("no current block");
        let index_addr = crate::emit::emit_local(
            self.prog,
            self.func_id,
            block,
            int_ty,
            pos,
            "rangeindex".to_string(),
        );
        let minus_one = self.int_const(-1);
        self.emit_store(index_addr, minus_one, pos);

        let loop_ = self.new_basic_block("rangeindex.loop".to_string());
        self.emit_jump(loop_);
        self.set_block(Some(loop_));

        let index_val = self.emit_load(index_addr, int_ty);
        let one = self.int_const(1);
        let incr = self.emit_binop(Token::ADD, index_val, one, int_ty, pos);
        self.emit_store(index_addr, incr, pos);

        let body = self.new_basic_block("rangeindex.body".to_string());
        let done = self.new_basic_block("rangeindex.done".to_string());
        let cond = self.emit_compare(Token::LSS, incr, length, pos);
        self.emit_if(cond, body, done);

        self.set_block(Some(body));

        // go/ssa loads the index even if there is no key. Lifting removes the
        // load; in NaiveForm it is what makes the store above a used one.
        let k = self.emit_load(index_addr, int_ty);
        let v = want_value.then(|| self.range_indexed_value(x, core, incr));
        self.range_assign(s, want_key.then_some(k), v);

        // go/ssa sets the labelled statement's break/continue targets *before*
        // building the body (`label._break = done`). Setting them after left
        // every `break <label>` inside the body unresolved, and `branch_stmt`
        // falls back to the label's goto block on a miss — so a labelled break
        // jumped to the top of the loop it was trying to leave. Every CFG
        // consumer saw the wrong edge; wastedassign saw the loop's own next
        // store and called the assignment before the break wasted (gitea
        // `services/gitdiff`).
        if let Some(name) = label {
            self.set_label_loop_targets(name, done, loop_);
        }
        self.push_targets(done, loop_);
        for stmt in &s.body.list {
            self.stmt_with_label(stmt, None);
        }
        self.pop_targets();

        if self.block.is_some() {
            self.emit_jump(loop_);
        }
        self.set_block(Some(done));
    }

    /// range_iter emits the header for a loop over a map or string.
    /// (Go: `builder.rangeIter`)
    fn range_iter(
        &mut self,
        s: &RangeStmt,
        x: Value,
        core: TypeId,
        is_string: bool,
        label: Option<&str>,
    ) {
        let pos = s.for_;
        let bool_ty = self.prog.basic_type(BasicKind::Bool);
        let invalid_ty = self.prog.basic_type(BasicKind::Invalid);
        let want_key = s
            .key
            .as_ref()
            .is_some_and(|k| !is_blank_ident(k));
        let want_value = s
            .value
            .as_ref()
            .is_some_and(|v| !is_blank_ident(v));

        let iter_ty = invalid_ty;
        let block = self.block.expect("no current block");
        let rng_id = crate::emit::emit_with_pos(
            self.func_mut(),
            block,
            InstrData::Range(Range { x, typ: iter_ty }),
            pos,
        );
        let it = Value::Instr(rng_id);

        let loop_ = self.new_basic_block("rangeiter.loop".to_string());
        self.emit_jump(loop_);
        self.set_block(Some(loop_));

        let (key_ty, val_ty) = if is_string {
            (
                if want_key {
                    self.prog.basic_type(BasicKind::Int)
                } else {
                    invalid_ty
                },
                if want_value {
                    self.prog.rune_type()
                } else {
                    invalid_ty
                },
            )
        } else {
            (
                if want_key {
                    map_key(&self.prog.type_arena, core)
                } else {
                    invalid_ty
                },
                if want_value {
                    map_elem(&self.prog.type_arena, core)
                } else {
                    invalid_ty
                },
            )
        };
        let ok_var = new_var(&mut self.prog.object_arena, "ok", bool_ty);
        let k_var = new_var(&mut self.prog.object_arena, "k", key_ty);
        let v_var = new_var(&mut self.prog.object_arena, "v", val_ty);
        let okv_tuple = new_tuple(&mut self.prog.type_arena, &[ok_var, k_var, v_var]).expect("tuple");

        let block = self.block.expect("no current block");
        let next_id = crate::emit::emit_with_pos(
            self.func_mut(),
            block,
            InstrData::Next(Next {
                iter: it,
                is_string,
                typ: okv_tuple,
            }),
            pos,
        );
        let okv = Value::Instr(next_id);

        let body = self.new_basic_block("rangeiter.body".to_string());
        let done = self.new_basic_block("rangeiter.done".to_string());
        let ok_cond = self.emit_extract(okv, 0);
        self.emit_if(ok_cond, body, done);

        self.set_block(Some(body));

        let k = want_key.then(|| self.emit_extract(okv, 1));
        let v = want_value.then(|| self.emit_extract(okv, 2));
        self.range_assign(s, k, v);

        // go/ssa sets the labelled statement's break/continue targets *before*
        // building the body (`label._break = done`). Setting them after left
        // every `break <label>` inside the body unresolved, and `branch_stmt`
        // falls back to the label's goto block on a miss — so a labelled break
        // jumped to the top of the loop it was trying to leave. Every CFG
        // consumer saw the wrong edge; wastedassign saw the loop's own next
        // store and called the assignment before the break wasted (gitea
        // `services/gitdiff`).
        if let Some(name) = label {
            self.set_label_loop_targets(name, done, loop_);
        }
        self.push_targets(done, loop_);
        for stmt in &s.body.list {
            self.stmt_with_label(stmt, None);
        }
        self.pop_targets();

        if self.block.is_some() {
            self.emit_jump(loop_);
        }
        self.set_block(Some(done));
    }

    /// range_assign finishes a range loop's header in its body block, after
    /// the range kind has produced the key `k` and value `v` (`None` when not
    /// wanted): it declares the `:=` variables, then evaluates *both* lvalues,
    /// and only then stores the key and the value. (Go: the tail of
    /// `rangeStmt` — "Evaluate both LHS expressions before we update either".
    /// Getting `k`/`v` first matters for an escaping `:=` variable, whose
    /// `new` comes after the element load, and for `for x.f, m[x.g] = range`,
    /// whose second lvalue reads `x.g` before the key is stored.)
    fn range_assign(&mut self, s: &RangeStmt, k: Option<Value>, v: Option<Value>) {
        if s.tok == Some(Token::DEFINE) && !self.func().pre_go122 {
            self.range_create_vars(s, k.is_some(), v.is_some());
        }
        let kl = match (k, &s.key) {
            (Some(_), Some(key)) => Some(self.address(key, false)),
            _ => None,
        };
        let vl = match (v, &s.value) {
            (Some(_), Some(value)) => Some(self.address(value, false)),
            _ => None,
        };
        if let (Some(k), Some(kl)) = (k, kl) {
            kl.store(self, k);
        }
        if let (Some(v), Some(vl)) = (v, vl) {
            vl.store(self, v);
        }
    }

    /// Creates iteration variables for `for k, v := range x`: inside the loop
    /// from go1.22, once before it for older files (see `range_stmt`). (Go:
    /// `rangeStmt`'s `createVars`.)
    pub(crate) fn range_create_vars(&mut self, s: &RangeStmt, want_key: bool, want_value: bool) {
        if want_key {
            if let Some(Expr::Ident(id)) = s.key.as_ref() {
                if !is_blank_name(id) {
                    self.local_var(id);
                }
            }
        }
        if want_value {
            if let Some(Expr::Ident(id)) = s.value.as_ref() {
                if !is_blank_name(id) {
                    self.local_var(id);
                }
            }
        }
    }

    fn range_indexed_value(&mut self, x: Value, core: TypeId, index: Value) -> Value {
        let block = self.block.expect("no current block");
        // (Go: `instr.setPos(x.Pos())` in all three arms of `rangeIndexed` —
        // the range expression, not the `for` keyword. nilness reports
        // "range of nil slice" at exactly this position.)
        let x_pos = crate::program::value_pos(self.prog, self.func(), x);
        match self.prog.type_arena.get(core) {
            TypeData::Array(_) => {
                let elem = array_elem(&self.prog.type_arena, core);
                let id = crate::emit::emit_with_pos(
                    self.func_mut(),
                    block,
                    InstrData::Index(Index { x, index, typ: elem }),
                    x_pos,
                );
                Value::Instr(id)
            }
            TypeData::Slice(_) => {
                let elem = slice_elem(&self.prog.type_arena, core);
                let ptr_ty = guff_types::new_pointer(&mut self.prog.type_arena, elem);
                let iaddr =
                    crate::emit::emit_index_addr(self.prog, self.func_id, block, x, index, ptr_ty, x_pos);
                self.emit_load(iaddr, elem)
            }
            // `range p` over a `*[N]T`. The pointee is the type as *written*,
            // so a named array type arrives as `Named` and `array_elem` — which
            // does not unwrap — panicked on it:
            //
            //     type Key [32]byte
            //     func f(p *Key) { for i, b := range p { … } }
            //
            // minio has one (`expected Array, got Discriminant(11)`), and the
            // panic took a whole analysis worker with it. `typeset.rs`'s
            // `index_elem` already does this correctly; this path did not.
            TypeData::Pointer(_) => {
                let arr = pointer_elem(&self.prog.type_arena, core).underlying(&self.prog.type_arena);
                if !matches!(self.prog.type_arena.get(arr), TypeData::Array(_)) {
                    return self.invalid_zero();
                }
                let elem = array_elem(&self.prog.type_arena, arr);
                let ptr_ty = guff_types::new_pointer(&mut self.prog.type_arena, elem);
                let iaddr =
                    crate::emit::emit_index_addr(self.prog, self.func_id, block, x, index, ptr_ty, x_pos);
                self.emit_load(iaddr, elem)
            }
            // Incomplete hybrid info mis-routed an indexed range — placeholder.
            _ => self.invalid_zero(),
        }
    }

    fn emit_binop(&mut self, op: Token, x: Value, y: Value, typ: TypeId, pos: guff::Pos) -> Value {
        let block = self.block.expect("no current block");
        let id = crate::emit::emit_with_pos(
            self.func_mut(),
            block,
            InstrData::BinOp(BinOp { op, x, y, typ }),
            pos,
        );
        Value::Instr(id)
    }

    /// Converts an operand of a binary operation to `typ`.
    ///
    /// A type the checker could not determine is left alone: go/ssa never sees
    /// one, and a conversion from or to it would say something about the value.
    fn operand_conv(&mut self, v: Value, typ: TypeId) -> Value {
        let vt = self.type_of_value(v);
        let invalid = |t: TypeId| {
            matches!(
                self.prog.type_arena.get(t.underlying(&self.prog.type_arena)),
                TypeData::Basic(b) if b.kind() == BasicKind::Invalid
            )
        };
        if vt == typ || invalid(vt) || invalid(typ) {
            return v;
        }
        let block = self.block.expect("no current block");
        crate::emit::emit_conv(self.prog, self.func_id, block, v, typ)
    }

    /// emit_arith emits the eager shift, logical or arithmetic operation
    /// `x op y` of type `typ`, converting the operands to it.
    ///
    /// The conversions fold a constant: `x >>= 8` has a constant right operand,
    /// and an analysis that asks for one (gosec's ranges, honnef's `ir.Const`
    /// matches) must not find a ChangeType around it.
    /// (Go: `emitArith`)
    pub(crate) fn emit_arith(
        &mut self,
        op: Token,
        x: Value,
        y: Value,
        typ: TypeId,
        pos: guff::Pos,
    ) -> Value {
        let x = self.operand_conv(x, typ);
        let y = if matches!(op, Token::SHL | Token::SHR) {
            // The shift count keeps its own type; only an untyped one becomes
            // `uint`.
            let yt = self.type_of_value(y);
            if guff_types::is_untyped(&self.prog.type_arena, yt.underlying(&self.prog.type_arena)) {
                let uint_ty = self.prog.basic_type(BasicKind::Uint);
                self.operand_conv(y, uint_ty)
            } else {
                y
            }
        } else {
            self.operand_conv(y, typ)
        };
        self.emit_binop(op, x, y, typ, pos)
    }

    /// emit_compare emits the comparison `x op y`, of type `bool`.
    ///
    /// When the operands' underlying types differ, the other one is converted
    /// to the interface (`err == ErrT{}` boxes the struct), or else a constant
    /// to the type of the other. Two channel types stay as they are.
    ///
    /// go/ssa also returns `y` for its own `true == y`, which only a tagless
    /// switch passes, and there only for a case of interface type; honnef go/ir
    /// does it for any constant `true`, which guff does not reproduce.
    /// (Go: `emitCompare`)
    pub(crate) fn emit_compare(
        &mut self,
        op: Token,
        mut x: Value,
        mut y: Value,
        pos: guff::Pos,
    ) -> Value {
        let (xt, yt) = (self.type_of_value(x), self.type_of_value(y));
        if xt != yt {
            let arena = &self.prog.type_arena;
            let (ux, uy) = (xt.underlying(arena), yt.underlying(arena));
            if guff_types::predicates::identical(
                &mut self.prog.type_arena,
                &self.prog.object_arena,
                &self.prog.package_arena,
                ux,
                uy,
            ) {
                // no conversion necessary
            } else if guff_types::is_non_type_param_interface(&self.prog.type_arena, xt) {
                y = self.operand_conv(y, xt);
            } else if guff_types::is_non_type_param_interface(&self.prog.type_arena, yt) {
                x = self.operand_conv(x, yt);
            } else if matches!(x, Value::Const(_)) {
                x = self.operand_conv(x, yt);
            } else if matches!(y, Value::Const(_)) {
                y = self.operand_conv(y, xt);
            }
        }
        let bool_ty = self.prog.basic_type(BasicKind::Bool);
        self.emit_binop(op, x, y, bool_ty, pos)
    }

    /// Converts the result of a comparison expression to the type the checker
    /// gave it: `var b MyBool = x == y` is a `MyBool`.
    pub(crate) fn conv_comparison(&mut self, cmp: Value, typ: TypeId) -> Value {
        // "The type of x==y may be UntypedBool."
        let typ = crate::emit::default_basic_type(self.prog, typ);
        self.operand_conv(cmp, typ)
    }

    fn emit_len(&mut self, x: Value, pos: guff::Pos) -> Value {
        let int_ty = self.prog.basic_type(BasicKind::Int);
        let len_fn = self.builtin_ssa(BuiltinId::Len);
        let block = self.block.expect("no current block");
        let id = crate::emit::emit_with_pos(
            self.func_mut(),
            block,
            InstrData::Call(Call {
                call: CallCommon {
                    value: len_fn,
                    method: None,
                    args: vec![x],
                    ellipsis: false,
                },
                typ: int_ty,
            }),
            pos,
        );
        Value::Instr(id)
    }

    fn builtin_ssa(&mut self, id: BuiltinId) -> Value {
        use guff_types::ObjectData;
        for oid in self.prog.object_arena.ids() {
            if let ObjectData::Builtin(b) = self.prog.object_arena.get(oid) {
                if b.id() == id {
                    let b_ssa = crate::program::Builtin {
                        name: b.name().to_string(),
                        typ: b.typ(),
                    };
                    let bid = self.prog.builtins.alloc(b_ssa);
                    return Value::Builtin(bid);
                }
            }
        }
        panic!("builtin {id:?} not found in object arena");
    }

    /// [`chan_elem`], tolerant of an operand that is not a channel.
    ///
    /// go/ssa can assume the type-checker typed every receive, but guff also
    /// builds SSA for packages whose checker info is incomplete, where a
    /// receive operand can come back Invalid. Panicking here unwinds the worker
    /// thread and drops every finding for the package, so fall back to Invalid
    /// the same way [`Builder::type_of`] does.
    fn chan_elem_or_invalid(&mut self, t: TypeId) -> TypeId {
        match self.core_type_of(t) {
            Some(c) if matches!(self.prog.type_arena.get(c), TypeData::Chan(_)) => {
                chan_elem(&self.prog.type_arena, c)
            }
            _ => self.prog.basic_type(BasicKind::Invalid),
        }
    }

    /// range_chan emits the header for a loop that receives from channel `x`
    /// until it is closed. (Go: `builder.rangeChan`)
    fn range_chan(
        &mut self,
        s: &RangeStmt,
        x: crate::value::Value,
        core: guff_types::TypeId,
        label: Option<&str>,
    ) {
        let elem = self.chan_elem_or_invalid(core);
        let bool_ty = self.prog.basic_type(BasicKind::Bool);
        let want_key = s
            .key
            .as_ref()
            .is_some_and(|k| !is_blank_ident(k));

        let loop_ = self.new_basic_block("rangechan.loop".to_string());
        self.emit_jump(loop_);
        self.set_block(Some(loop_));

        let k_var = new_var(&mut self.prog.object_arena, "k", elem);
        let ok_var = new_var(&mut self.prog.object_arena, "ok", bool_ty);
        let recv_tuple = new_tuple(&mut self.prog.type_arena, &[k_var, ok_var]).expect("tuple");

        let block = self.block.expect("no current block");
        let recv_id = crate::emit::emit_with_pos(
            self.func_mut(),
            block,
            InstrData::UnOp(UnOp {
                op: Token::ARROW,
                x,
                comma_ok: true,
                typ: recv_tuple,
            }),
            s.tok_pos,
        );
        let ko = crate::value::Value::Instr(recv_id);

        let body = self.new_basic_block("rangechan.body".to_string());
        let done = self.new_basic_block("rangechan.done".to_string());
        let ok_cond = self.emit_extract(ko, 1);
        self.emit_if(ok_cond, body, done);

        self.set_block(Some(body));

        // go/ssa's `rangeStmt` creates the `:=` locals for *every* range kind —
        // `rangeChan` returns the received key and the caller declares `k`.
        // This arm once skipped that, so `self.address(key)` found no local
        // and handed back a nil address: the body read `t = *nil` for every
        // use of the range variable. A channel range takes one iteration
        // variable, never a value.
        let k = want_key.then(|| self.emit_extract(ko, 0));
        self.range_assign(s, k, None);

        // go/ssa sets the labelled statement's break/continue targets *before*
        // building the body (`label._break = done`). Setting them after left
        // every `break <label>` inside the body unresolved, and `branch_stmt`
        // falls back to the label's goto block on a miss — so a labelled break
        // jumped to the top of the loop it was trying to leave. Every CFG
        // consumer saw the wrong edge; wastedassign saw the loop's own next
        // store and called the assignment before the break wasted (gitea
        // `services/gitdiff`).
        if let Some(name) = label {
            self.set_label_loop_targets(name, done, loop_);
        }
        self.push_targets(done, loop_);
        for stmt in &s.body.list {
            self.stmt_with_label(stmt, None);
        }
        self.pop_targets();

        if self.block.is_some() {
            self.emit_jump(loop_);
        }
        self.set_block(Some(done));
    }

    fn defer_stmt(&mut self, s: &DeferStmt) {
        let mut c = CallCommon {
            value: crate::value::Value::Builtin(unsafe { std::mem::transmute(1u32) }),
            method: None,
            args: Vec::new(),
            ellipsis: false,
        };
        self.set_call(&s.call, &mut c);
        let block = self.block.expect("no current block");
        crate::emit::emit_with_pos(
            self.func_mut(),
            block,
            InstrData::Defer(crate::instr::Defer { call: c }),
            s.defer_,
        );
        // (Go: `createRecoverBlock(fn.source)`)
        let source = self.func().source_func.unwrap_or(self.func_id);
        self.prog.functions.get_mut(source).has_recover = true;
    }

    fn go_stmt(&mut self, s: &GoStmt) {
        let mut c = CallCommon {
            value: crate::value::Value::Builtin(unsafe { std::mem::transmute(1u32) }),
            method: None,
            args: Vec::new(),
            ellipsis: false,
        };
        self.set_call(&s.call, &mut c);
        let block = self.block.expect("no current block");
        crate::emit::emit_with_pos(
            self.func_mut(),
            block,
            InstrData::Go(crate::instr::Go { call: c }),
            s.go_,
        );
    }

    fn if_stmt(&mut self, s: &IfStmt) {
        if let Some(init) = &s.init {
            self.stmt(init);
        }
        let t = self.new_basic_block("if.then".to_string());
        let done = self.new_basic_block("if.done".to_string());
        let mut e = done;
        if s.else_.is_some() {
            e = self.new_basic_block("if.else".to_string());
        }
        self.cond(&s.cond, t, e);

        self.set_block(Some(t));
        self.block_stmt(&s.body, None);
        if self.block.is_some() {
            self.emit_jump(done);
        }

        if let Some(els) = &s.else_ {
            self.set_block(Some(e));
            self.stmt(els);
            if self.block.is_some() {
                self.emit_jump(done);
            }
        }

        self.set_block(Some(done));
    }

    /// send_stmt emits `ch <- x`. (Go: `*ast.SendStmt` case of `builder.stmt`)
    fn send_stmt(&mut self, s: &SendStmt) {
        let ch = self.expr(&s.chan_);
        let ch_ty = self.type_of_value(ch);
        let elem = self.chan_elem_or_invalid(ch_ty);
        let x = self.expr(&s.value);
        let block = self.block.expect("no current block");
        let x = crate::emit::emit_conv(self.prog, self.func_id, block, x, elem);
        self.emit_pos(
            InstrData::Send(Send { chan: ch, x }),
            s.arrow,
        );
    }

    /// inc_dec_stmt emits `x++` / `x--` as `x = x ± 1`. (Go: `*ast.IncDecStmt`)
    fn inc_dec_stmt(&mut self, s: &IncDecStmt) {
        let op = if s.tok == Token::DEC {
            Token::SUB
        } else {
            Token::ADD
        };
        let loc = self.address(&s.x, false);
        // Go: `NewConst(constant.MakeInt64(1), loc.typ())`.
        let typ = loc.typ();
        let one = self
            .prog
            .emit_const(Some(guff_constant::make_int64(1)), typ);
        self.assign_op(loc, one, op, s.tok_pos);
    }

    /// assign_op emits `loc = loc <op> val`. (Go: `builder.assignOp`)
    fn assign_op(
        &mut self,
        loc: Box<dyn crate::lvalue::LValue>,
        val: Value,
        op: Token,
        pos: guff::Pos,
    ) {
        let typ = loc.typ();
        let old = loc.load(self);
        let result = self.emit_arith(op, old, val, typ, pos);
        loc.store(self, result);
    }

    /// switch_stmt lowers a value `switch` to an if-else chain.
    /// Multiway dispatch is recovered later by `ssautil::switches`.
    /// (Go: `builder.switchStmt`)
    fn switch_stmt(&mut self, s: &SwitchStmt, label: Option<&str>) {
        if let Some(init) = &s.init {
            self.stmt(init);
        }
        // No tag ⇒ boolean switch (each case is a bool condition).
        let tag = s.tag.as_ref().map(|t| self.expr(t));
        let bool_switch = tag.is_none();

        let done = self.new_basic_block("switch.done".to_string());
        if let Some(name) = label {
            self.set_label_break(name, done);
        }

        let mut dflt_body: Option<&[Stmt]> = None;
        let mut dflt_fallthrough = None;
        let mut dflt_block = None;
        let mut fallthru: Option<crate::ids::BlockId> = None;
        let ncases = s.body.list.len();

        for (i, clause) in s.body.list.iter().enumerate() {
            let Stmt::CaseClause(cc) = clause else {
                panic!("switch body must be CaseClause");
            };

            let body = match fallthru {
                Some(b) => b,
                None => self.new_basic_block("switch.body".to_string()),
            };

            // Preallocate body block for the next case (fallthrough target).
            fallthru = if i + 1 < ncases {
                Some(self.new_basic_block("switch.body".to_string()))
            } else {
                Some(done)
            };

            if cc.list.is_empty() {
                dflt_body = Some(&cc.body);
                dflt_fallthrough = fallthru;
                dflt_block = Some(body);
                continue;
            }

            let mut next_cond = None;
            for cond in &cc.list {
                let nc = self.new_basic_block("switch.next".to_string());
                if bool_switch {
                    let cond_ty = self.type_of(cond.id());
                    if !guff_types::is_non_type_param_interface(&self.prog.type_arena, cond_ty) {
                        self.cond(cond, body, nc);
                    } else {
                        let bool_ty = self.prog.basic_type(BasicKind::Bool);
                        let v_true = self
                            .prog
                            .emit_const(Some(guff_constant::Value::Bool(true)), bool_ty);
                        let rhs = self.expr(cond);
                        let c = self.emit_compare(Token::EQL, v_true, rhs, cond.pos());
                        self.emit_if(c, body, nc);
                    }
                } else {
                    let tag_v = tag.expect("tag present for value switch");
                    let rhs = self.expr(cond);
                    let c = self.emit_compare(Token::EQL, tag_v, rhs, cond.pos());
                    self.emit_if(c, body, nc);
                }
                self.set_block(Some(nc));
                next_cond = Some(nc);
            }

            self.set_block(Some(body));
            self.push_break_targets(done, fallthru);
            for stmt in &cc.body {
                self.stmt(stmt);
            }
            self.pop_targets();
            if self.block.is_some() {
                self.emit_jump(done);
            }
            if let Some(nc) = next_cond {
                self.set_block(Some(nc));
            }
        }

        if let Some(db) = dflt_block {
            if self.block.is_some() {
                self.emit_jump(db);
            }
            self.set_block(Some(db));
            self.push_break_targets(done, dflt_fallthrough);
            if let Some(body) = dflt_body {
                for stmt in body {
                    self.stmt(stmt);
                }
            }
            self.pop_targets();
        }
        if self.block.is_some() {
            self.emit_jump(done);
        }
        self.set_block(Some(done));
    }

    /// type_switch_stmt lowers `switch x.(type)` to a type-assert if-else chain.
    /// (Go: `builder.typeSwitchStmt`)
    fn type_switch_stmt(&mut self, s: &TypeSwitchStmt, label: Option<&str>) {
        if let Some(init) = &s.init {
            self.stmt(init);
        }

        let x = match s.assign.as_ref() {
            Stmt::ExprStmt(es) => {
                let ta = type_assert_of(&es.x);
                self.expr(&ta.x)
            }
            Stmt::AssignStmt(as_) => {
                let ta = type_assert_of(&as_.rhs[0]);
                self.expr(&ta.x)
            }
            other => panic!("type switch assign is ExprStmt or AssignStmt, got {other:?}"),
        };

        let done = self.new_basic_block("typeswitch.done".to_string());
        if let Some(name) = label {
            self.set_label_break(name, done);
        }

        let mut default_: Option<&CaseClause> = None;
        for clause in &s.body.list {
            let Stmt::CaseClause(cc) = clause else {
                panic!("type switch body must be CaseClause");
            };
            if cc.list.is_empty() {
                default_ = Some(cc);
                continue;
            }

            let body = self.new_basic_block("typeswitch.body".to_string());
            let mut next = None;
            let mut ti = x;
            for cond in &cc.list {
                let nc = self.new_basic_block("typeswitch.next".to_string());
                let ct = self.type_of(cond.id());
                let condv = if self.is_untyped_nil(ct) {
                    let zero = self.prog.emit_const(None, self.type_of_value(x));
                    ti = x;
                    self.emit_compare(Token::EQL, x, zero, cond.pos())
                } else {
                    let fid = self.func_id;
                    let block = self.block.expect("no current block");
                    let yok =
                        crate::emit::emit_type_test(self.prog, fid, block, x, ct, cc.case);
                    ti = self.emit_extract(yok, 0);
                    self.emit_extract(yok, 1)
                };
                self.emit_if(condv, body, nc);
                self.set_block(Some(nc));
                next = Some(nc);
            }
            if cc.list.len() != 1 {
                ti = x;
            }
            self.set_block(Some(body));
            self.type_case_body(cc, ti, done);
            if let Some(nc) = next {
                self.set_block(Some(nc));
            }
        }
        if let Some(cc) = default_ {
            self.type_case_body(cc, x, done);
        } else if self.block.is_some() {
            self.emit_jump(done);
        }
        self.set_block(Some(done));
    }

    fn type_case_body(&mut self, cc: &CaseClause, x: Value, done: crate::ids::BlockId) {
        if let Some(obj) = self.prog.info.implicits.get(&cc.id).copied() {
            if matches!(
                self.prog.object_arena.get(obj),
                guff_types::ObjectData::Var(_)
            ) {
                let block = self.block.expect("no current block");
                let local = crate::emit::emit_local_var(self.prog, self.func_id, block, obj);
                let block = self.block.expect("no current block");
                // (Go: `obj.Pos()`, the variable in the switch's header.)
                let pos = guff::Pos(i64::from(obj.pos(&self.prog.object_arena)));
                crate::emit::emit_with_pos(
                    self.func_mut(),
                    block,
                    InstrData::Store(crate::instr::Store {
                        addr: local,
                        val: x,
                    }),
                    pos,
                );
            }
        }
        self.push_break_targets(done, None);
        for stmt in &cc.body {
            self.stmt(stmt);
        }
        self.pop_targets();
        if self.block.is_some() {
            self.emit_jump(done);
        }
    }

    /// select_stmt lowers `select { … }`. (Go: `builder.selectStmt`)
    fn select_stmt(&mut self, s: &SelectStmt, label: Option<&str>) {
        // A blocking select of a single case degenerates to a simple send/recv.
        if s.body.list.len() == 1 {
            if let Stmt::CommClause(clause) = &s.body.list[0] {
                if let Some(comm) = &clause.comm {
                    // x/tools v0.52: a receive assignment evaluates the
                    // receive before its LHS (`assignSelectRecvStmt`).
                    match comm.as_ref() {
                        Stmt::AssignStmt(recv_assign) => {
                            self.assign_select_recv_stmt(recv_assign);
                        }
                        _ => self.stmt(comm),
                    }
                    let done = self.new_basic_block("select.done".to_string());
                    if let Some(name) = label {
                        self.set_label_break(name, done);
                    }
                    self.push_break_targets(done, None);
                    for stmt in &clause.body {
                        self.stmt(stmt);
                    }
                    self.pop_targets();
                    if self.block.is_some() {
                        self.emit_jump(done);
                    }
                    self.set_block(Some(done));
                    return;
                }
            }
        }

        let mut states: Vec<SelectState> = Vec::new();
        let mut blocking = true;
        for clause in &s.body.list {
            let Stmt::CommClause(cc) = clause else {
                panic!("select body must be CommClause");
            };
            match cc.comm.as_deref() {
                None => {
                    blocking = false;
                }
                Some(Stmt::SendStmt(send)) => {
                    let ch = self.expr(&send.chan_);
                    let ch_ty = self.type_of_value(ch);
                    let elem = self.chan_elem_or_invalid(ch_ty);
                    let val = self.expr(&send.value);
                    // The value may have moved to another block (`a && b`).
                    let block = self.block.expect("no current block");
                    let val =
                        crate::emit::emit_conv(self.prog, self.func_id, block, val, elem);
                    states.push(SelectState {
                        dir: ChanDir::SendOnly,
                        chan: ch,
                        send: Some(val),
                    });
                }
                Some(Stmt::AssignStmt(as_)) => {
                    let recv = unparen_unary_recv(&as_.rhs[0]);
                    states.push(SelectState {
                        dir: ChanDir::RecvOnly,
                        chan: self.expr(&recv.x),
                        send: None,
                    });
                }
                Some(Stmt::ExprStmt(es)) => {
                    let recv = unparen_unary_recv(&es.x);
                    states.push(SelectState {
                        dir: ChanDir::RecvOnly,
                        chan: self.expr(&recv.x),
                        send: None,
                    });
                }
                Some(other) => panic!("unexpected select comm: {other:?}"),
            }
        }

        let int_ty = self.prog.basic_type(BasicKind::Int);
        let bool_ty = self.prog.basic_type(BasicKind::Bool);
        let mut vars = vec![
            new_var(&mut self.prog.object_arena, "index", int_ty),
            new_var(&mut self.prog.object_arena, "ok", bool_ty),
        ];
        for st in &states {
            if st.dir == ChanDir::RecvOnly {
                let ch_ty = self.type_of_value(st.chan);
                let elem = self.chan_elem_or_invalid(ch_ty);
                vars.push(new_var(&mut self.prog.object_arena, "", elem));
            }
        }
        let sel_ty = new_tuple(&mut self.prog.type_arena, &vars).expect("select tuple");
        let sel_id = self.emit_pos(
            InstrData::Select(Select {
                states: states.clone(),
                blocking,
                typ: sel_ty,
            }),
            s.select_,
        );
        let sel = Value::Instr(sel_id);
        let idx = self.emit_extract(sel, 0);

        let done = self.new_basic_block("select.done".to_string());
        if let Some(name) = label {
            self.set_label_break(name, done);
        }

        let mut default_body: Option<&[Stmt]> = None;
        let mut state = 0usize;
        let mut r = 2usize; // index in sel tuple of next recv value
        for clause in &s.body.list {
            let Stmt::CommClause(cc) = clause else {
                continue;
            };
            if cc.comm.is_none() {
                default_body = Some(&cc.body);
                continue;
            }
            let body = self.new_basic_block("select.body".to_string());
            let next = self.new_basic_block("select.next".to_string());
            let state_const = self.int_const(state as i64);
            let cmp = self.emit_compare(Token::EQL, idx, state_const, guff::NO_POS);
            self.emit_if(cmp, body, next);
            self.set_block(Some(body));
            self.push_break_targets(done, None);

            match cc.comm.as_deref() {
                Some(Stmt::ExprStmt(_)) => {
                    r += 1;
                }
                Some(Stmt::AssignStmt(as_)) => {
                    if as_.tok == Some(Token::DEFINE) {
                        if let Expr::Ident(id) = &as_.lhs[0] {
                            if let Some(Some(obj)) = self.prog.info.defs.get(&id.id).copied() {
                                if matches!(
                                    self.prog.object_arena.get(obj),
                                    guff_types::ObjectData::Var(_)
                                ) {
                                    let block = self.block.expect("no current block");
                                    crate::emit::emit_local_var(
                                        self.prog, self.func_id, block, obj,
                                    );
                                }
                            }
                        }
                    }
                    let x = self.address(&as_.lhs[0], false);
                    let v = self.emit_extract(sel, r);
                    self.emit_debug_ref(&as_.rhs[0], v, false);
                    x.store(self, v);
                    if as_.lhs.len() == 2 {
                        if as_.tok == Some(Token::DEFINE) {
                            if let Expr::Ident(id) = &as_.lhs[1] {
                                if let Some(Some(obj)) = self.prog.info.defs.get(&id.id).copied() {
                                    if matches!(
                                        self.prog.object_arena.get(obj),
                                        guff_types::ObjectData::Var(_)
                                    ) {
                                        let block = self.block.expect("no current block");
                                        crate::emit::emit_local_var(
                                            self.prog, self.func_id, block, obj,
                                        );
                                    }
                                }
                            }
                        }
                        let ok = self.address(&as_.lhs[1], false);
                        let ok_val = self.emit_extract(sel, 1);
                        ok.store(self, ok_val);
                    }
                    r += 1;
                }
                _ => {}
            }

            for stmt in &cc.body {
                self.stmt(stmt);
            }
            self.pop_targets();
            if self.block.is_some() {
                self.emit_jump(done);
            }
            self.set_block(Some(next));
            state += 1;
        }

        if let Some(body) = default_body {
            self.push_break_targets(done, None);
            for stmt in body {
                self.stmt(stmt);
            }
            self.pop_targets();
        } else {
            // A blocking select must match some case.
            let msg = self.panic_message("blocking select matched no case");
            self.emit(InstrData::Panic(Panic { x: msg }));
            let unreachable = self.new_basic_block("unreachable".to_string());
            self.set_block(Some(unreachable));
        }
        if self.block.is_some() {
            self.emit_jump(done);
        }
        self.set_block(Some(done));
    }

    fn set_label_break(&mut self, name: &str, break_: crate::ids::BlockId) {
        if let Some(lb) = self.prog.functions.get_mut(self.func_id).lblocks.get_mut(name) {
            lb.break_ = Some(break_);
        }
    }

    fn is_untyped_nil(&self, t: guff_types::TypeId) -> bool {
        match self.prog.type_arena.get(t) {
            TypeData::Basic(b) => b.kind() == BasicKind::UntypedNil,
            _ => false,
        }
    }

    pub(crate) fn type_of_value(&self, v: Value) -> guff_types::TypeId {
        crate::program::value_type_of(self.prog, self.prog.functions.get(self.func_id), v)
    }

    fn for_stmt(&mut self, s: &ForStmt, label: Option<&str>) {
        // Use for_stmt_go122 when the init defines its variables and the
        // function's syntax is go1.22 or later. (Go: `forStmt`'s
        // `versions.AtLeast(fn.goversion, versions.Go1_22)`, the same in
        // honnef go/ir.)
        if let Some(init) = s.init.as_deref() {
            if let Stmt::AssignStmt(a) = init {
                if a.tok == Some(Token::DEFINE) && !self.func().pre_go122 {
                    if let Some(vars) = self.for_go122_vars(a) {
                        self.for_stmt_go122(s, a, vars, label);
                        return;
                    }
                }
            }
        }
        if let Some(init) = &s.init {
            self.stmt_with_label(init, None);
        }
        let body = self.new_basic_block("for.body".to_string());
        let done = self.new_basic_block("for.done".to_string());
        // With no condition the back-edge goes straight to the body: there is
        // no `for.loop` block. (Go: `loop := body; if s.Cond != nil { loop =
        // fn.newBasicBlock("for.loop") }`.)
        let loop_ = if s.cond.is_some() {
            self.new_basic_block("for.loop".to_string())
        } else {
            body
        };
        // go/ssa's `forStmt`: with a post statement, `continue` goes to a
        // `for.post` block that runs it and then jumps to the loop. guff used
        // to jump straight back to `for.loop` and append the post statement to
        // the body's fallthrough, so a `continue` skipped `i++` — and in a loop
        // whose body otherwise leaves (`break` / `return`), the post statement
        // was unreachable and SA4006 called its value unused (gin
        // `gin.go:709`).
        let cont = if s.post.is_some() {
            self.new_basic_block("for.post".to_string())
        } else {
            loop_
        };

        self.emit_jump(loop_);
        self.set_block(Some(loop_));

        if let Some(cond) = &s.cond {
            self.cond(cond, body, done);
            self.set_block(Some(body));
        }

        // go/ssa sets the labelled statement's break/continue targets *before*
        // building the body (`label._break = done`). Setting them after left
        // every `break <label>` inside the body unresolved, and `branch_stmt`
        // falls back to the label's goto block on a miss — so a labelled break
        // jumped to the top of the loop it was trying to leave. Every CFG
        // consumer saw the wrong edge; wastedassign saw the loop's own next
        // store and called the assignment before the break wasted (gitea
        // `services/gitdiff`).
        if let Some(name) = label {
            self.set_label_loop_targets(name, done, cont);
        }
        self.push_targets(done, cont);
        self.block_stmt(&s.body, None);
        self.pop_targets();
        if self.block.is_some() {
            self.emit_jump(cont);
        }
        if let Some(post) = &s.post {
            self.set_block(Some(cont));
            self.stmt_with_label(post, None);
            if self.block.is_some() {
                self.emit_jump(loop_);
            }
        }

        self.set_block(Some(done));
    }

    /// The variables a `for` init `:=` defines, or `None` if one of its LHSs is
    /// not an identifier with a recorded `Var` definition (ill-typed code),
    /// in which case the loop is built the pre-go1.22 way. Blank identifiers
    /// are left out: upstream allocates cells for them too, but nothing ever
    /// refers to those, so `lift` deletes them before anything is numbered.
    /// (Go: `identVar(fn, lhs.(*ast.Ident))` in `forStmtGo122`.)
    fn for_go122_vars(&self, init: &AssignStmt) -> Option<Vec<guff_types::ObjectId>> {
        let mut vars = Vec::with_capacity(init.lhs.len());
        for lhs in &init.lhs {
            let Expr::Ident(id) = lhs else {
                return None;
            };
            if is_blank_name(id) {
                continue;
            }
            let obj = self.prog.info.defs.get(&id.id).copied().flatten()?;
            if !matches!(self.prog.object_arena.get(obj), guff_types::ObjectData::Var(_)) {
                return None;
            }
            obj.typ(&self.prog.object_arena)?;
            vars.push(obj);
        }
        Some(vars)
    }

    /// for_stmt_go122 emits a `for` statement whose init defines its
    /// variables, giving each iteration its own copy of them (go1.22 loop
    /// semantics). (Go: `builder.forStmtGo122`, x/tools v0.52.0
    /// builder.go:1861; honnef go/ir v0.8.2 builder.go:2185 is the same
    /// algorithm.)
    ///
    /// ```text
    ///     i_outer = alloc[T]
    ///     *i_outer = ...init...        // under objects[i] = i_outer
    ///     jump loop
    /// loop:
    ///     i = phi [head: i_outer, loop: i_next]
    ///     ...cond...                   // under objects[i] = i
    ///     if cond goto body else done
    /// body:
    ///     ...body...                   // under objects[i] = i (same as loop)
    ///     jump post
    /// post:
    ///     tmp = *i
    ///     i_next = alloc[T]
    ///     *i_next = tmp
    ///     ...post...                   // under objects[i] = i_next
    ///     goto loop
    /// done:
    /// ```
    ///
    /// A variable whose `i_next` does not escape (the common case) is then
    /// fused back into `i_outer`, and the loop is the single cell it was
    /// before go1.22 — but the blocks are now always `for.loop`, `for.body`,
    /// `for.post`, `for.done`, in that order, with a `for.post` even when
    /// there is no post statement. A variable that escapes (captured by a
    /// closure, `&i`) keeps its per-iteration cells and the φ over them.
    fn for_stmt_go122(
        &mut self,
        s: &ForStmt,
        init: &AssignStmt,
        objs: Vec<guff_types::ObjectId>,
        label: Option<&str>,
    ) {
        use crate::ids::InstrId;
        struct LoopVar {
            obj: guff_types::ObjectId,
            outer: Value,
            phi: InstrId,
            load: InstrId,
            next: Value,
            store: InstrId,
        }
        let starting_blocks = self.func().blocks.len();
        let pre = self.block.expect("no current block");
        let loop_ = self.new_basic_block("for.loop".to_string());
        let body = self.new_basic_block("for.body".to_string());
        let post = self.new_basic_block("for.post".to_string());
        let done = self.new_basic_block("for.done".to_string());

        // Five SSA values per loop variable: outer (pre), phi (loop), and
        // load, next and store (post).
        let fid = self.func_id;
        let mut vars: Vec<LoopVar> = Vec::with_capacity(objs.len());
        for obj in objs {
            let typ = obj.typ(&self.prog.object_arena).expect("loop var has a type");
            let name = obj.name(&self.prog.object_arena).to_string();
            let pos = guff::position::Pos(obj.pos(&self.prog.object_arena) as i64);
            let outer = crate::emit::emit_local(self.prog, fid, pre, typ, pos, name.clone());
            let ptr = crate::program::value_type_of(self.prog, self.func(), outer);
            let phi = crate::emit::emit_with_pos(
                self.func_mut(),
                loop_,
                InstrData::Phi(crate::instr::Phi {
                    edges: Vec::new(),
                    comment: name.clone().into(),
                    typ: ptr,
                }),
                pos,
            );
            // If next is local, it reuses the address and zeroes the old
            // value, so load before allocating next.
            let load = crate::emit::emit_load(self.func_mut(), post, Value::Instr(phi), typ);
            let next = crate::emit::emit_local(self.prog, fid, post, typ, pos, name);
            crate::emit::emit_store(self.prog, fid, post, next, load, guff::NO_POS);
            let store = *self.func().blocks.get(post).instrs.last().expect("store emitted");
            // The pre edge is added before the post edge.
            if let InstrData::Phi(p) = self.func_mut().instrs.get_mut(phi) {
                p.edges = vec![Some(outer), Some(next)];
            }
            let Value::Instr(load) = load else {
                unreachable!("emit_load returns an instruction")
            };
            vars.push(LoopVar { obj, outer, phi, load, next, store });
        }

        // ...init... under objects[v] = i_outer
        self.set_block(Some(pre));
        for v in &vars {
            self.func_mut().objects.insert(v.obj, v.outer);
        }
        self.assign_lists(&init.lhs, &init.rhs, false); // assign to the outers
        if let Some(name) = label {
            self.set_label_loop_targets(name, done, post);
        }
        if self.block.is_some() {
            self.emit_jump(loop_);
        }

        // ...cond... under objects[v] = i
        self.set_block(Some(loop_));
        for v in &vars {
            self.func_mut().objects.insert(v.obj, Value::Instr(v.phi));
        }
        if let Some(cond) = &s.cond {
            self.cond(cond, body, done);
        } else {
            self.emit_jump(body);
        }

        // ...body... under objects[v] = i
        self.set_block(Some(body));
        self.push_targets(done, post);
        self.block_stmt(&s.body, None);
        self.pop_targets();
        if self.block.is_some() {
            self.emit_jump(post);
        }

        // ...post... under objects[v] = i_next
        for v in &vars {
            self.func_mut().objects.insert(v.obj, v.next);
        }
        self.set_block(Some(post));
        if let Some(p) = &s.post {
            self.stmt_with_label(p, None);
        }
        if self.block.is_some() {
            self.emit_jump(loop_); // back-edge
        }
        self.set_block(Some(done));

        // Fuse each variable whose next cell does not escape into its outer
        // cell: their live ranges are disjoint. Testing i_next suffices, since
        // escape through the cond or post marks it too (`mark_escaping`
        // distributes over the φ).
        let is_heap = |f: &crate::function::Function, v: Value| match v {
            Value::Instr(id) => matches!(f.instrs.get(id), InstrData::Alloc(a) if a.heap),
            _ => false,
        };
        let mut replace: Vec<(Value, Value)> = Vec::new();
        let mut dead: Vec<crate::ids::InstrId> = Vec::new();
        for v in &vars {
            if is_heap(self.func(), v.next) {
                continue;
            }
            replace.push((v.next, v.outer));
            replace.push((Value::Instr(v.phi), v.outer));
            let Value::Instr(next) = v.next else { unreachable!() };
            dead.extend([v.phi, next, v.load, v.store]);
            self.func_mut().objects.insert(v.obj, v.outer);
        }
        if replace.is_empty() {
            return;
        }
        // Replace every use of i_next and the φ with i_outer. Only the blocks
        // the loop added can hold one.
        let f = self.func_mut();
        let blocks: Vec<crate::ids::BlockId> =
            f.blocks.iter().skip(starting_blocks).map(|(id, _)| id).collect();
        for b in &blocks {
            let instrs = f.blocks.get(*b).instrs.clone();
            for id in instrs {
                f.instrs.get_mut(id).for_each_operand_mut(|op| {
                    if let Some((_, to)) = replace.iter().find(|(from, _)| from == op) {
                        *op = *to;
                    }
                });
            }
        }
        // Remove the φ, load, store and next. (Upstream leaves the dead next
        // Alloc in `Locals` for `lift` to drop; guff drops it here.)
        for b in [loop_, post] {
            f.blocks.get_mut(b).instrs.retain(|id| !dead.contains(id));
        }
        f.locals.retain(|id| !dead.contains(id));
    }

    /// assign_stmt translates an assignment or short variable declaration.
    /// The side effects of all LHSs and RHSs must occur in left-to-right order,
    /// so it computes every lvalue first (evaluating LHS receivers eagerly),
    /// then evaluates the RHSs, and only then emits the stores. Deferring the
    /// stores lets a parallel assignment (`x, y = y, x`) and short var decl read
    /// the old LHS values. (Go: `builder.assignStmt`, whose `storebuf` this
    /// two-phase structure inlines.)
    ///
    /// `:=` (a short variable declaration, `s.tok == DEFINE`) creates a fresh
    /// local cell for each newly defined variable before taking its address.
    /// Compound assignments (`+=`, etc.) lower to `loc = loc <op> rhs`.
    fn assign_stmt(&mut self, s: &AssignStmt) {
        use guff::token::Token;

        // Compound assignment: x += y → x = x + y
        if let Some(tok) = s.tok {
            if let Some(op) = compound_assign_op(tok) {
                let loc = self.address(&s.lhs[0], false);
                let val = self.expr(&s.rhs[0]);
                self.assign_op(loc, val, op, s.tok_pos);
                return;
            }
        }

        let is_def = s.tok == Some(Token::DEFINE);
        self.assign_lists(&s.lhs, &s.rhs, is_def);
    }

    /// The non-compound half of [`Self::assign_stmt`], on bare LHS/RHS lists
    /// so `for_stmt_go122` can assign its init into pre-allocated cells with
    /// `is_def == false`. (Go: `builder.assignStmt(fn, lhss, rhss, isDef)`.)
    fn assign_lists(&mut self, lhs: &[Expr], rhs: &[Expr], is_def: bool) {
        // Phase 1: compute an lvalue for each LHS (left-to-right), creating a
        // local cell first for each variable a `:=` newly defines.
        let lvals = self.assign_lhs(lhs, is_def);

        if lhs.len() == rhs.len() {
            // Simple / parallel assignment or short var decl. The RHSs may refer
            // to the LHSs, so evaluate every RHS into a store buffer, then flush.
            // Each newly-`:=`-defined cell holds its zero value (`is_zero`);
            // a redeclared one does not.
            let mut sb = crate::lvalue::StoreBuf::new();
            for ((lval, is_zero), r) in lvals.into_iter().zip(rhs) {
                self.assign(lval, r, is_zero, Some(&mut sb));
            }
            sb.emit(self);
        } else {
            // Multi-valued assignment: a, b = f()
            let tuple = self.expr_n(&rhs[0]);
            self.emit_debug_ref(&rhs[0], tuple, false);
            let block = self.block.expect("no current block");
            for (i, (lval, _)) in lvals.into_iter().enumerate() {
                let elem = crate::emit::emit_extract(self.prog, self.func_id, block, tuple, i);
                lval.store(self, elem);
            }
        }
    }

    /// assign_lhs computes an lvalue for each of `lhss` (left-to-right). When
    /// `is_def` (a `:=`), it first creates a fresh local cell for each variable
    /// the statement newly defines. Blank identifiers yield a `Blank` lvalue.
    /// (Go: `builder.assignLHS`, x/tools v0.52.)
    ///
    /// Alongside each lvalue it reports whether the location holds its zero
    /// value: true only for a variable this `:=` newly defines, not for one it
    /// redeclares. (Go, honnef go/ir v0.8.2: `assignLHS`'s `isZero`.)
    fn assign_lhs(
        &mut self,
        lhss: &[Expr],
        is_def: bool,
    ) -> Vec<(Box<dyn crate::lvalue::LValue>, bool)> {
        let mut lvals: Vec<(Box<dyn crate::lvalue::LValue>, bool)> = Vec::with_capacity(lhss.len());
        for lhs in lhss {
            if is_blank_ident(lhs) {
                lvals.push((Box::new(crate::lvalue::Blank), false));
                continue;
            }
            let mut is_zero = false;
            if is_def {
                if let Expr::Ident(id) = lhs {
                    if let Some(Some(obj)) = self.prog.info.defs.get(&id.id).copied() {
                        if matches!(self.prog.object_arena.get(obj), guff_types::ObjectData::Var(_)) {
                            let block = self.block.expect("no current block");
                            crate::emit::emit_local_var(self.prog, self.func_id, block, obj);
                            is_zero = true;
                        }
                    }
                }
            }
            lvals.push((self.address(lhs, false), is_zero)); // non-escaping
        }
        lvals
    }

    /// assign_select_recv_stmt emits the receive assignment of a single-case
    /// select (`select { case a[f()] = <-ch: }`). Unlike an ordinary
    /// assignment, its single RHS is evaluated and the receive performed
    /// *before* the LHS is evaluated (and before any `:=` cell is created).
    /// (Go: `builder.assignSelectRecvStmt`, x/tools v0.52; honnef go/ir v0.8.2
    /// has the same order.)
    fn assign_select_recv_stmt(&mut self, s: &AssignStmt) {
        let mut values: Vec<Value> = Vec::with_capacity(s.lhs.len());
        if s.lhs.len() == 1 {
            values.push(self.expr(&s.rhs[0]));
        } else {
            let tuple = self.expr_n(&s.rhs[0]);
            self.emit_debug_ref(&s.rhs[0], tuple, false);
            let block = self.block.expect("no current block");
            for i in 0..s.lhs.len() {
                values.push(crate::emit::emit_extract(self.prog, self.func_id, block, tuple, i));
            }
        }
        let is_def = s.tok == Some(guff::token::Token::DEFINE);
        let lvals = self.assign_lhs(&s.lhs, is_def);
        for ((lval, _), v) in lvals.into_iter().zip(values) {
            lval.store(self, v);
        }
    }

    /// assign emits code to initialize the lvalue `loc` with the value of
    /// expression `e`. It is equivalent to `loc.store(expr(e))` but generates
    /// better code for a composite literal in an addressable location: when
    /// `loc` is a pointer-core location and `e` is a composite literal, an
    /// `&`-operation is implied and the literal's address is stored. When `sb`
    /// is `Some`, the store is deferred into the buffer (evaluating `e` still
    /// happens eagerly) so a group of assignments can update in the right order.
    /// (Go: `builder.assign`.)
    ///
    /// Under [`BuilderMode::IR_IN_PLACE_PARTIAL_ARRAYS`] (the `buildir` build
    /// staticcheck reads) a *partial* array literal stored into a plain
    /// [`Address`] is initialized in place, as honnef's IR does — see
    /// [`Builder::partial_array_in_place`]. x/tools v0.52's go/ssa never
    /// initializes in place; `is_zero` is only consulted on that path.
    ///
    /// [`BuilderMode::IR_IN_PLACE_PARTIAL_ARRAYS`]: crate::mode::BuilderMode::IR_IN_PLACE_PARTIAL_ARRAYS
    ///
    /// [`Address`]: crate::lvalue::Address
    pub(crate) fn assign(
        &mut self,
        loc: Box<dyn crate::lvalue::LValue>,
        e: &Expr,
        is_zero: bool,
        sb: Option<&mut crate::lvalue::StoreBuf>,
    ) {
        self.assign_to(loc, e, is_zero, sb, true);
    }

    /// assign_composite_element is [`assign`](Builder::assign) for a slot of a
    /// struct literal or of an array/slice literal that lists every element.
    /// honnef's IR builds those as one `CompositeValue` whose slots are
    /// `compositeElement` lvalues, never `*address`, so nothing is initialized
    /// in place there even though guff addresses the slot (go/ssa's form).
    /// (Go, honnef go/ir v0.8.2: the `compositeElement` callers of
    /// `builder.assign` in `compLit`.)
    fn assign_composite_element(
        &mut self,
        loc: Box<dyn crate::lvalue::LValue>,
        e: &Expr,
        is_zero: bool,
        sb: Option<&mut crate::lvalue::StoreBuf>,
    ) {
        self.assign_to(loc, e, is_zero, sb, false);
    }

    fn assign_to(
        &mut self,
        loc: Box<dyn crate::lvalue::LValue>,
        e: &Expr,
        is_zero: bool,
        sb: Option<&mut crate::lvalue::StoreBuf>,
        in_place_ok: bool,
    ) {
        // Can we initialize it in place?
        let inner = crate::builder::unparen(e);
        if let Expr::CompositeLit(cl) = inner {
            // A composite literal never evaluates to a pointer, so if the
            // location's type is a pointer, an `&`-operation is implied.
            if !loc.is_blank() && self.pointer_core_elem(loc.typ()).is_some() {
                let ptr = self.address(inner, true).address(self);
                // x/tools v0.52 reaches the implied `&` through `expr`
                // (`expr0`), which records the literal's value as well.
                self.emit_implied_addr_debug_ref(inner, ptr);
                match sb {
                    Some(sb) => sb.store(loc, ptr),
                    None => loc.store(self, ptr),
                }
                return;
            }
            if in_place_ok
                && self.prog.mode.contains(crate::mode::BuilderMode::IR_IN_PLACE_PARTIAL_ARRAYS)
                && loc.is_address()
                && self.core_type_of(loc.typ()).is_some_and(|u| {
                    !matches!(self.prog.type_arena.get(u), guff_types::TypeData::Interface(_))
                })
            {
                // honnef asks for the address of the location before anything
                // else, which records a DebugRef for `x`: after lifting it
                // names the value `x` has *before* the assignment, and keeps
                // the φ that merges it alive (SA4009 then counts that φ as a
                // use of the parameter it merges).
                let addr = loc.address(self);
                if !self.partial_array_in_place(cl, loc.typ()) {
                    // The literal's value is the same one guff's copy yields.
                    let mut rhs = self.expr(e);
                    if cl.elts.is_empty() || !is_zero {
                        let core = self.core_type_of(loc.typ());
                        match core.map(|u| self.prog.type_arena.get(u)) {
                            Some(guff_types::TypeData::Slice(_)) if !is_zero => {
                                self.clear_slice_lit(cl.elts.len());
                            }
                            Some(guff_types::TypeData::Struct(_) | guff_types::TypeData::Array(_))
                                if cl.elts.is_empty() =>
                            {
                                self.note_zeroed_literal(cl, loc.typ(), addr, rhs);
                                rhs = self.zero_of_empty_lit(cl, loc.typ(), is_zero);
                            }
                            _ => {}
                        }
                    }
                    match sb {
                        Some(sb) => sb.store(loc, rhs),
                        None => loc.store(self, rhs),
                    }
                    return;
                }
                // x = [N]T{...} or x := [N]T{...} with fewer than N elements.
                let lit = crate::lvalue::DebugExpr::of_composite_lit(cl);
                let mut elems = Vec::with_capacity(cl.elts.len());
                match sb {
                    Some(sb) => {
                        self.comp_lit(addr, cl, is_zero, sb, Some(&mut elems));
                        self.note_in_place_literal(cl, is_zero, elems);
                        // Not before the stores into `addr` have happened.
                        sb.store_addr_debug_ref(lit, addr);
                    }
                    None => {
                        let mut sb = crate::lvalue::StoreBuf::new();
                        self.comp_lit(addr, cl, is_zero, &mut sb, Some(&mut elems));
                        self.note_in_place_literal(cl, is_zero, elems);
                        sb.emit(self);
                        self.emit_debug_ref_at(lit, addr, true);
                    }
                }
                return;
            }
        }

        // Simple case: evaluate the RHS and store it.
        let rhs = self.expr(e);
        match sb {
            Some(sb) => sb.store(loc, rhs),
            None => loc.store(self, rhs),
        }
    }

    /// Whether to note the literals [`crate::literal_temps`] works from. Not in
    /// the package initializer: it holds every table of the package, and no
    /// analyzer asks for its go/ssa body.
    fn notes_literals(&self) -> bool {
        self.prog.mode.contains(crate::mode::BuilderMode::KEEP_GO_SSA_BODY)
            && self.func().synthetic.as_deref() != Some("package initializer")
    }

    /// note_zeroed_literal records that `x = T{}` is about to store a zero of
    /// `x`'s type, `loc_ty`, instead of the literal's `value`, if go/ssa has to
    /// convert that value: `var a Arr = [3]int{}`.
    fn note_zeroed_literal(
        &mut self,
        cl: &guff::ast::CompositeLit,
        loc_ty: guff_types::TypeId,
        addr: Value,
        value: Value,
    ) {
        if !self.notes_literals() {
            return;
        }
        let typ = self.type_of(cl.id);
        if guff_types::identical(
            &mut self.prog.type_arena,
            &self.prog.object_arena,
            &self.prog.package_arena,
            typ,
            loc_ty,
        ) {
            return;
        }
        let f = self.func_mut();
        let end = f.instrs.len();
        f.lift_notes
            .get_or_insert_default()
            .literals
            .push(crate::function::GoIrLiteral::Zeroed { addr, value, end });
    }

    /// note_in_place_literal records a literal that was just evaluated into an
    /// existing variable through the element addresses `elems`, before any
    /// store that follows from it.
    fn note_in_place_literal(
        &mut self,
        cl: &guff::ast::CompositeLit,
        is_zero: bool,
        elems: Vec<crate::ids::InstrId>,
    ) {
        if !self.notes_literals() {
            return;
        }
        let typ = self.type_of(cl.id);
        let f = self.func_mut();
        let end = f.instrs.len();
        f.lift_notes
            .get_or_insert_default()
            .literals
            .push(crate::function::GoIrLiteral::InPlace { elems, end, typ, is_zero });
    }

    /// zero_of_empty_lit is the constant honnef's `compLit` stores for `x =
    /// T{}` into a variable of type `loc_ty`: a zero of the variable's own type
    /// for a struct. For an array it starts out with the core type of the
    /// literal, which `emitConv` leaves alone if it is identical to the
    /// variable's. (`is_zero`: nothing is stored, the variable has its zero.)
    fn zero_of_empty_lit(
        &mut self,
        cl: &guff::ast::CompositeLit,
        loc_ty: guff_types::TypeId,
        is_zero: bool,
    ) -> Value {
        use guff_types::TypeData;
        let zero = self.prog.emit_const(None, loc_ty);
        let arena = &self.prog.type_arena;
        let unnamed_array =
            matches!(arena.get(guff_types::alias::unalias_readonly(arena, loc_ty)), TypeData::Array(_));
        if let (false, true, Value::Const(id)) = (is_zero, unnamed_array, zero) {
            let lit_ty = self.type_of(cl.id);
            self.prog.constants.get_mut(id).array =
                Some(match self.prog.type_arena.get(lit_ty) {
                    TypeData::Array(_) => ArraySpelling::Literal(cl.id),
                    _ => ArraySpelling::Named(lit_ty),
                });
        }
        zero
    }

    /// clear_slice_lit stores the zero array into the backing array of `x =
    /// []T{}`, or of `x = []T{2: v}`, which leaves elements out. honnef's
    /// `compLit` does so whenever the *location* is not known to be zero (`final
    /// = zc`), although the array is fresh; SA4010 takes that store for an alias
    /// of the slice and stays silent about appends to it, while it reports them
    /// after `x := []T{}`.
    ///
    /// `listed` is the number of elements the literal lists.
    fn clear_slice_lit(&mut self, listed: usize) {
        // The literal was just built, so the nearest `Slice` is its own.
        let block = self.block.expect("no current block");
        let f = self.func();
        let Some(slice) = f.blocks.get(block).instrs.iter().rev().find_map(|&id| {
            match f.instrs.get(id) {
                InstrData::Slice(s) => Some(s),
                _ => None,
            }
        }) else {
            return;
        };
        let array @ Value::Instr(alloc) = slice.x else {
            return;
        };
        let InstrData::Alloc(a) = f.instrs.get(alloc) else {
            return;
        };
        let typ = guff_types::pointer_elem(&self.prog.type_arena, a.typ);
        if listed > 0 && guff_types::array_len(&self.prog.type_arena, typ) == listed as i64 {
            return;
        }
        let zero = self.prog.emit_const(None, typ);
        self.emit_store(array, zero, guff::NO_POS);
    }

    /// partial_array_in_place reports whether `assign` fills the array literal
    /// `cl` straight into a location of type `loc_ty`: an array (not slice)
    /// literal that lists at least one but not every element.
    ///
    /// honnef's IR (go/ir v0.8.2 `builder.assign`) initializes *every*
    /// composite literal in place at an `*address` whose type is not an
    /// interface, and its `compLit` then writes a partial array through
    /// `IndexAddr`s of the location itself — so the location's `Alloc` is not
    /// lifted and the literal's DebugRef (`IsAddr`) names that `Alloc`.
    /// SA4006 reads that as "used": staticcheck never reports
    /// `ar = [3]int{g()}`. For a struct, an empty literal, or an array that
    /// lists every element its `compLit` builds one `CompositeValue` and
    /// stores it once, which after lifting is the same value guff's copy
    /// produces; guff fills those through `FieldAddr`/`IndexAddr` (go/ssa's
    /// form), and doing that in place would keep the `Alloc` alive where
    /// honnef's is lifted. Slices and maps store a fresh value either way.
    ///
    /// A literal of type-parameter type (`t = T{g()}` with `T ~[3]int`) is
    /// one through `CoreType(T)`; honnef's `assign` exempts type parameters
    /// from the interface check.
    fn partial_array_in_place(
        &mut self,
        cl: &guff::ast::CompositeLit,
        loc_ty: guff_types::TypeId,
    ) -> bool {
        use guff_types::TypeData;
        let lit_ty = self.type_of(cl.id);
        let mut array_core = |ty| {
            self.core_type_of(ty)
                .filter(|&u| matches!(self.prog.type_arena.get(u), TypeData::Array(_)))
        };
        if array_core(loc_ty).is_none() {
            return false;
        }
        let Some(u) = array_core(lit_ty) else {
            return false;
        };
        let n = cl.elts.len() as i64;
        n > 0 && n != guff_types::array_len(&self.prog.type_arena, u)
    }

    /// comp_lit emits code to initialize the aggregate at address `addr` from
    /// the composite literal `cl`. `is_zero` reports whether `addr` already holds
    /// the zero value (so field/element clearing can be skipped). (Go:
    /// `builder.compLit`.)
    ///
    /// In x/tools v0.52 `addr` is always a fresh zero-valued `Alloc` that no
    /// element expression can reach, so each field/element is stored as soon
    /// as it is evaluated and nothing is appended to `sb`. Under
    /// [`BuilderMode::IR_COMPLIT_STOREBUF`] (buildir) the stores are instead
    /// appended to `sb`, as v0.50 did and as honnef's IR orders them, and
    /// `addr` may be an existing variable initialized in place (`is_zero`
    /// false, the memclear branches).
    ///
    /// `elems`, if given, receives the element addresses of an array literal.
    ///
    /// [`BuilderMode::IR_COMPLIT_STOREBUF`]: crate::mode::BuilderMode::IR_COMPLIT_STOREBUF
    pub(crate) fn comp_lit(
        &mut self,
        addr: crate::value::Value,
        cl: &guff::ast::CompositeLit,
        is_zero: bool,
        sb: &mut crate::lvalue::StoreBuf,
        elems: Option<&mut Vec<crate::ids::InstrId>>,
    ) {
        use guff_types::TypeData;
        // typ = Deref(typeOf(cl)): retain the named/alias type, but strip the
        // implicit pointer of a nested literal (e.g. the `*T` element of
        // `[]*T{{}}`, where `addr` holds a `T`).
        let raw = self.type_of(cl.id);
        let typ = self.pointer_core_elem(raw).unwrap_or(raw);
        // Switch on the core type, so that a literal of type-parameter type
        // (`T{1: 2}` with `T ~map[int]int`) is built like one of its terms;
        // for any other type that is its underlying type. go/ssa v0.52/v0.53
        // and honnef go/ir v0.8.2 all switch this way.
        // No core type: the type checker rejects such a literal.
        let Some(u) = self.core_type_of(typ) else {
            return;
        };
        if u != typ.underlying(&self.prog.type_arena) {
            self.prog.literal_core_types.insert(typ, u);
        }
        match self.prog.type_arena.get(u) {
            TypeData::Struct(_) => self.comp_lit_struct(addr, cl, typ, u, is_zero, sb),
            TypeData::Array(_) | TypeData::Slice(_) => {
                self.comp_lit_array_slice(addr, cl, typ, u, is_zero, sb, elems)
            }
            TypeData::Map(_) => self.comp_lit_map(addr, cl, typ, u, sb),
            // Ill-typed packages can surface Invalid/basic here; skip rather than
            // aborting SSA for the whole package (needed for contextcheck parity).
            _ => {}
        }
    }

    /// core_type_of is the core type of `t`: its underlying type, unless `t` is
    /// a type parameter (or interface), which has one only if its terms agree.
    /// (Go: `typeparams.CoreType`.)
    ///
    /// The underlying type of a type parameter is itself until its implicit
    /// interface is made, else that interface.
    pub(crate) fn core_type_of(&mut self, t: guff_types::TypeId) -> Option<guff_types::TypeId> {
        use guff_types::TypeData;
        let u = t.underlying(&self.prog.type_arena);
        if !matches!(self.prog.type_arena.get(u), TypeData::TypeParam(_) | TypeData::Interface(_)) {
            return Some(u);
        }
        crate::typeset::core_type(
            &mut self.prog.type_arena,
            &self.prog.object_arena,
            &self.prog.package_arena,
            t,
        )
    }

    /// pointer_core_elem is the element type of `t` when `t`'s core type is a
    /// pointer — a pointer type, or a type parameter whose terms are all one
    /// pointer type (`P ~*S`) — and `None` otherwise. A composite literal of
    /// such a type (the elided `{…}` of `[]P{{…}}` or `map[P]V{{…}: …}`)
    /// implies an `&`-operation on a literal of the element type. (Go:
    /// `isPointerCore` and `typeparams.Deref`.)
    pub(crate) fn pointer_core_elem(&mut self, t: guff_types::TypeId) -> Option<guff_types::TypeId> {
        use guff_types::TypeData;
        if guff_types::is_pointer(&self.prog.type_arena, t) {
            return Some(guff_types::pointer_elem(&self.prog.type_arena, t));
        }
        let c = self.core_type_of(t)?;
        matches!(self.prog.type_arena.get(c), TypeData::Pointer(_))
            .then(|| guff_types::pointer_elem(&self.prog.type_arena, c))
    }

    /// complit_defers_stores reports whether [`comp_lit`](Builder::comp_lit)
    /// buffers its stores into the literal's storage (buildir) rather than
    /// emitting each one right after its value (x/tools v0.52's go/ssa).
    ///
    /// `IR_IN_PLACE_PARTIAL_ARRAYS` implies it: a literal filled in place
    /// into an existing variable may read that variable (`ar = [3]int{ar[2]}`),
    /// so every read must precede the first store.
    fn complit_defers_stores(&self) -> bool {
        use crate::mode::BuilderMode;
        self.prog.mode.contains(BuilderMode::IR_COMPLIT_STOREBUF)
            || self.prog.mode.contains(BuilderMode::IR_IN_PLACE_PARTIAL_ARRAYS)
    }

    /// emit_implied_addr_debug_ref records the value of a composite literal
    /// `cl` whose implicit type is a pointer (`[]*T{{}}`'s element,
    /// `map[*T]V{{}: …}`'s key), which `ptr` holds. x/tools v0.52 builds that
    /// `&T{…}` in `expr0`, so `expr`'s DebugRef follows the `address of` one;
    /// v0.50's `assign` (and honnef's IR) took the address directly and
    /// recorded nothing more, which buildir keeps.
    fn emit_implied_addr_debug_ref(&mut self, cl: &Expr, ptr: crate::value::Value) {
        if !self.complit_defers_stores() {
            self.emit_debug_ref(cl, ptr, false);
        }
    }

    /// complit_store stores `v` into `loc` for [`comp_lit`](Builder::comp_lit):
    /// through `sb` under [`complit_defers_stores`](Builder::complit_defers_stores),
    /// otherwise at once. (Go: `(&address{…}).store(fn, v)` in v0.52's
    /// `compLit`.)
    fn complit_store(
        &mut self,
        loc: Box<dyn crate::lvalue::LValue>,
        v: crate::value::Value,
        sb: &mut crate::lvalue::StoreBuf,
    ) {
        if self.complit_defers_stores() {
            sb.store(loc, v);
        } else {
            loc.store(self, v);
        }
    }

    /// comp_lit_struct handles the struct case of [`comp_lit`]. Each element is a
    /// field initializer, keyed (`{f: v}`) or positional (`{v0, v1}`). A key
    /// names a direct field, or since Go 1.27 a promoted one, whose address is
    /// reached through the implicit embedded selections first.
    fn comp_lit_struct(
        &mut self,
        addr: crate::value::Value,
        cl: &guff::ast::CompositeLit,
        typ: guff_types::TypeId,
        u_struct: guff_types::TypeId,
        mut is_zero: bool,
        sb: &mut crate::lvalue::StoreBuf,
    ) {
        let nfields = guff_types::struct_num_fields(&self.prog.type_arena, u_struct);
        if !is_zero && cl.elts.len() != nfields {
            // A partial literal of a non-zero location: clear it first (the zero
            // value of `typ`, since `addr` holds a `*typ`). (Go: memclear.)
            let zero = self.prog.emit_const(None, typ);
            let loc = Box::new(crate::lvalue::Address { addr, typ, pos: cl.lbrace, expr: None });
            self.complit_store(loc, zero, sb);
            is_zero = true;
        }

        for (i, elt) in cl.elts.iter().enumerate() {
            // Every `None` below is a shape the type checker rejects, so on a
            // well-typed package none of them is reachable: a struct key is an
            // identifier naming a direct field, and a positional literal has
            // exactly `nfields` elements. An ill-typed package reaches all
            // three, and skipping the element keeps the rest of the package's
            // SSA (see `comp_lit`, which skips the same way).
            let element = match elt {
                Expr::KeyValueExpr(kv) => match kv.key.as_ref() {
                    Expr::Ident(id) => self
                        .struct_field_path(u_struct, id)
                        .map(|path| (path, kv.value.as_ref(), kv.colon)),
                    // `T{"Age": 1}` / `T{pkg.X: 1}`: not a field name at all.
                    _ => None,
                },
                // `T{1, 2, 3}` for a one-field `T`: more values than fields.
                _ => (i < nfields).then(|| (vec![i], elt, elt.pos())),
            };
            let Some((path, value_expr, pos)) = element else {
                continue;
            };

            // A promoted key (Go 1.27) selects the embedded fields on the way.
            let (last, implicit) = path.split_last().expect("non-empty field path");
            let field_index = *last;
            let block = self.block.expect("no current block");
            let fid = self.func_id;
            let base = crate::emit::emit_implicit_selections(self.prog, fid, block, addr, implicit, pos);
            let holder = if implicit.is_empty() {
                u_struct
            } else {
                let bt = crate::program::value_type_of(self.prog, self.func(), base);
                let st = guff_types::pointer_elem(&self.prog.type_arena, bt);
                st.underlying(&self.prog.type_arena)
            };
            let fld = guff_types::struct_field(&self.prog.type_arena, holder, field_index);
            let ftype = fld
                .typ(&self.prog.object_arena)
                .expect("struct field has a type");
            let ptr_ty = guff_types::new_pointer(&mut self.prog.type_arena, ftype);
            let block = self.block.expect("no current block");
            let faddr = crate::emit::emit_with_pos(
                self.func_mut(),
                block,
                InstrData::FieldAddr(crate::instr::FieldAddr {
                    x: base,
                    field: field_index,
                    typ: ptr_ty,
                }),
                pos,
            );
            let loc = Box::new(crate::lvalue::Address {
                addr: crate::value::Value::Instr(faddr),
                typ: ftype,
                pos,
                expr: Some(crate::lvalue::DebugExpr::of(value_expr)),
            });
            let sb = if self.complit_defers_stores() { Some(&mut *sb) } else { None };
            self.assign_composite_element(loc, value_expr, is_zero, sb);
        }
    }

    /// struct_field_index returns the position of the direct field named `name`
    /// in the struct whose underlying type is `u_struct`. (Go: the field index
    /// from `types.LookupFieldOrMethod`, which for a composite-literal key is a
    /// direct, non-promoted field.)
    ///
    /// `None` only for an ill-typed literal such as `T{Nope: 1}`, which the
    /// type checker rejects before any well-typed package gets here.
    fn struct_field_index(&self, u_struct: guff_types::TypeId, name: &str) -> Option<usize> {
        let n = guff_types::struct_num_fields(&self.prog.type_arena, u_struct);
        (0..n).find(|&i| {
            guff_types::struct_field(&self.prog.type_arena, u_struct, i)
                .name(&self.prog.object_arena)
                == name
        })
    }

    /// struct_field_path is the field-index path a struct-literal key names:
    /// a direct field, or since Go 1.27 a promoted one, resolved as go/ssa
    /// does with `types.LookupFieldOrMethod`. `None` only for an ill-typed key.
    fn struct_field_path(&mut self, u_struct: guff_types::TypeId, key: &Ident) -> Option<Vec<usize>> {
        if let Some(i) = self.struct_field_index(u_struct, &key.name) {
            return Some(vec![i]);
        }
        let fld = self.object_of(key)?;
        let pkg = fld.pkg(&self.prog.object_arena);
        match guff_types::lookup_field_or_method(
            &mut self.prog.type_arena,
            &self.prog.object_arena,
            &self.prog.package_arena,
            u_struct,
            true,
            pkg,
            &key.name,
        ) {
            guff_types::LookupResult::Found { obj, index, .. } if obj == fld => {
                Some(index.iter().map(|&i| i as usize).collect())
            }
            _ => None,
        }
    }

    /// comp_lit_array_slice handles the array and slice cases of [`comp_lit`].
    /// For an array the elements are written in place at `addr`; for a slice a
    /// fresh backing array is heap-allocated (`new [N]T (slicelit)`), filled,
    /// and resliced (`slice arr[:]`) into `addr`. Because a slice's backing
    /// array is unaliased its element stores need no store buffer, whereas an
    /// array is filled in place through `sb`. Elements are positional or keyed
    /// by a constant index; a keyed index resets the running position. (Go: the
    /// `*types.Array, *types.Slice` case of `builder.compLit`.)
    fn comp_lit_array_slice(
        &mut self,
        addr: crate::value::Value,
        cl: &guff::ast::CompositeLit,
        typ: guff_types::TypeId,
        u: guff_types::TypeId,
        is_zero: bool,
        sb: &mut crate::lvalue::StoreBuf,
        mut elems: Option<&mut Vec<crate::ids::InstrId>>,
    ) {
        use guff_types::TypeData;
        let is_slice = matches!(self.prog.type_arena.get(u), TypeData::Slice(_));

        // The array value to fill and its element type. A slice allocates a
        // fresh backing array of length `arrayLen(elts)`; an array fills `addr`
        // in place, clearing it first for a partial literal.
        let (array, elem, full) = if is_slice {
            let elem = guff_types::slice_elem(&self.prog.type_arena, u);
            let len = self.array_len(&cl.elts);
            let at = guff_types::new_array(&mut self.prog.type_arena, elem, len);
            let fid = self.func_id;
            let block = self.block.expect("no current block");
            let array =
                crate::emit::emit_new(self.prog, fid, block, at, cl.lbrace, "slicelit".to_string());
            (array, elem, cl.elts.len() as i64 == len)
        } else {
            let elem = guff_types::array_elem(&self.prog.type_arena, u);
            let alen = guff_types::array_len(&self.prog.type_arena, u);
            if !is_zero && cl.elts.len() as i64 != alen {
                // A partial literal of a non-zero location: clear it first.
                let zero = self.prog.emit_const(None, typ);
                let loc = Box::new(crate::lvalue::Address { addr, typ, pos: cl.lbrace, expr: None });
                self.complit_store(loc, zero, sb);
            }
            (addr, elem, cl.elts.len() as i64 == alen)
        };

        let ptr_elem = guff_types::new_pointer(&mut self.prog.type_arena, elem);

        // Fill each element, tracking the running index for positional elements
        // (a keyed element sets the index, positional ones increment it).
        let mut idx: Option<i64> = None;
        for elt in &cl.elts {
            let (cur, value_expr, pos): (i64, &Expr, guff::Pos) = match elt {
                Expr::KeyValueExpr(kv) => {
                    let key_v = self.expr(&kv.key);
                    (self.const_int64(key_v), kv.value.as_ref(), kv.colon)
                }
                _ => (idx.map_or(0, |v| v + 1), elt, elt.pos()),
            };
            idx = Some(cur);

            let index = self.int_const(cur);
            let block = self.block.expect("no current block");
            let iaddr = crate::emit::emit_index_addr(
                self.prog, self.func_id, block, array, index, ptr_elem, pos,
            );
            if let (Some(elems), Value::Instr(id)) = (elems.as_deref_mut(), iaddr) {
                elems.push(id);
            }
            let loc = Box::new(crate::lvalue::Address {
                addr: iaddr,
                typ: elem,
                pos,
                expr: Some(crate::lvalue::DebugExpr::of(value_expr)),
            });
            // A literal listing every element is honnef's `CompositeValue`
            // (its slots are `compositeElement`s); a partial one fills
            // `*address`es of `IndexAddr`s.
            // A slice's backing array is unaliased, so its stores are never
            // buffered (v0.50 passed no storebuf there either).
            let sb = if !is_slice && self.complit_defers_stores() { Some(&mut *sb) } else { None };
            if full {
                self.assign_composite_element(loc, value_expr, true, sb);
            } else {
                self.assign(loc, value_expr, true, sb);
            }
        }

        if is_slice {
            // Reslice the backing array (`slice array[:]`) and store the slice
            // into `addr`.
            let block = self.block.expect("no current block");
            let sid = crate::emit::emit_with_pos(
                self.func_mut(),
                block,
                InstrData::Slice(crate::instr::Slice {
                    x: array,
                    low: None,
                    high: None,
                    max: None,
                    typ,
                }),
                cl.lbrace,
            );
            let loc = Box::new(crate::lvalue::Address {
                addr,
                typ,
                pos: cl.lbrace,
                expr: Some(crate::lvalue::DebugExpr::of_composite_lit(cl)),
            });
            self.complit_store(loc, crate::value::Value::Instr(sid), sb);
        }
    }

    /// comp_lit_map handles the map case of [`comp_lit`]: it makes a fresh map
    /// (`make map[K]V N`, where N is the element count reserved), updates it with
    /// each keyed entry (`m[k] = v`), and stores the completed map into `addr`.
    /// (Go: the `*types.Map` case of `builder.compLit`.)
    fn comp_lit_map(
        &mut self,
        addr: crate::value::Value,
        cl: &guff::ast::CompositeLit,
        typ: guff_types::TypeId,
        u: guff_types::TypeId,
        sb: &mut crate::lvalue::StoreBuf,
    ) {
        let key_ty = guff_types::map_key(&self.prog.type_arena, u);
        let elem_ty = guff_types::map_elem(&self.prog.type_arena, u);

        let reserve = self.int_const(cl.elts.len() as i64);
        let block = self.block.expect("no current block");
        let mid = crate::emit::emit_with_pos(
            self.func_mut(),
            block,
            InstrData::MakeMap(crate::instr::MakeMap { reserve: Some(reserve), typ }),
            cl.lbrace,
        );
        let m = crate::value::Value::Instr(mid);

        for elt in &cl.elts {
            let kv = match elt {
                Expr::KeyValueExpr(kv) => kv,
                other => panic!("map literal element is not a key-value pair: {other:?}"),
            };

            // A composite-literal key whose element (location) type is a pointer
            // implies an `&`-operation, e.g. `map[*T]V{{}: …}` or
            // `map[P]V{{}: …}` with `P ~*T`. (Go: `isPointerCore`.)
            let inner = crate::builder::unparen(&kv.key);
            let want_addr = matches!(inner, Expr::CompositeLit(_))
                && self.pointer_core_elem(key_ty).is_some();
            let key = if want_addr {
                let ptr = self.address(inner, true).address(self);
                self.emit_implied_addr_debug_ref(inner, ptr);
                ptr
            } else {
                self.expr(&kv.key)
            };

            let block = self.block.expect("no current block");
            let k = crate::emit::emit_conv(self.prog, self.func_id, block, key, key_ty);
            let loc = Box::new(crate::lvalue::Element { m, k, typ: elem_ty, pos: kv.colon });
            // In-place update is impossible and no store buffer is needed; assign
            // still handles any implied `&`-operation for a composite value.
            self.assign(loc, &kv.value, true, None);
        }

        let loc = Box::new(crate::lvalue::Address {
            addr,
            typ,
            pos: cl.lbrace,
            expr: Some(crate::lvalue::DebugExpr::of_composite_lit(cl)),
        });
        self.complit_store(loc, m, sb);
    }

    /// array_len computes the length of the backing array for an array or slice
    /// composite literal: one more than the highest element index, where keyed
    /// elements set the running index (from a constant key) and positional
    /// elements increment it. (Go: `builder.arrayLen`.)
    fn array_len(&mut self, elts: &[Expr]) -> i64 {
        let mut max: i64 = -1;
        let mut i: i64 = -1;
        for e in elts {
            if let Expr::KeyValueExpr(kv) = e {
                let key_v = self.expr(&kv.key);
                i = self.const_int64(key_v);
            } else {
                i += 1;
            }
            if i > max {
                max = i;
            }
        }
        max + 1
    }

    /// int_const returns an untyped-`int` SSA constant with value `i`.
    /// (Go: `intConst`.)
    pub(crate) fn int_const(&mut self, i: i64) -> crate::value::Value {
        let int_ty = self.prog.basic_type(guff_types::BasicKind::Int);
        self.prog.emit_const(Some(guff_constant::make_int64(i)), int_ty)
    }

    /// const_int64 reads the `i64` value of a constant SSA value, used for
    /// composite-literal index keys (which are always integer constants).
    /// (Go: `(*Const).Int64()` on the value returned by `b.expr(key)`.)
    fn const_int64(&self, v: crate::value::Value) -> i64 {
        match v {
            crate::value::Value::Const(id) => {
                self.prog
                    .constants
                    .get(id)
                    .int64()
                    .expect("composite literal index key is not a constant")
            }
            _ => panic!("composite literal index key did not fold to a constant"),
        }
    }

    fn decl_stmt(&mut self, s: &DeclStmt) {
        match &s.decl {
            Decl::GenDecl(g) => {
                // `Con, Var or Typ` — only `var` declares storage. A local
                // `const` is a compile-time value; go/ssa emits nothing for it
                // and reads of it resolve through the type info like any other
                // constant. Building a cell and a Store for one made
                // wastedassign call an unread `const a = iota + 1` a wasted
                // assignment — three times in gitea, where migrations declare a
                // nine-name `const (…)` block inside the migration function and
                // use only some of the names.
                // (Go: `builder.stmt`'s `case *ast.DeclStmt`, `d.Tok == token.VAR`.)
                if g.tok != Some(Token::VAR) {
                    return;
                }
                for spec in &g.specs {
                    match spec {
                        guff::ast::Spec::ValueSpec(v) => self.value_spec(v),
                        // DEFERRED: TypeSpec (nothing to do for SSA IR usually)
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// value_spec translates a local `var` declaration. In NaiveForm every
    /// local gets an `Alloc` cell (value type `*T`, recorded in `objects` and
    /// `locals` by [`crate::emit::emit_local_var`]); reads load and writes store
    /// through it, and lifting later promotes it where possible. It mirrors the
    /// three cases of go's `localValueSpec`. (Go: `builder.localValueSpec`.)
    fn value_spec(&mut self, v: &ValueSpec) {
        let n_names = v.names.len();
        let n_values = v.values.len();
        if n_values == n_names {
            // 1:1 assignment, e.g. `var x, y = 0, 1`. Create each cell (which
            // then holds its zero value), then assign its initializer. A freshly
            // allocated cell allows a composite-literal initializer to fill in
            // place. (Go: `localValueSpec`, case 1:1.)
            for (i, id) in v.names.iter().enumerate() {
                if !is_blank_name(id) {
                    self.local_var(id);
                }
                let lval = self.address(&Expr::Ident(id.clone()), false);
                self.assign(lval, &v.values[i], true, None);
            }
        } else if n_values == 0 {
            // No initializer, e.g. `var x, y int`. Locals are implicitly
            // zero-initialized; emit an address DebugRef for each.
            for id in &v.names {
                if !is_blank_name(id) {
                    let lhs = self.local_var(id);
                    self.emit_debug_ref(&Expr::Ident(id.clone()), lhs, true);
                }
            }
        } else {
            // n:1, e.g. `var x, y = pos()`. One call yields a tuple; project
            // each element into its cell.
            let tuple = self.expr_n(&v.values[0]);
            let block = self.block.expect("no current block");
            for (i, id) in v.names.iter().enumerate() {
                if !is_blank_name(id) {
                    self.local_var(id);
                    let lval = self.address(&Expr::Ident(id.clone()), false);
                    let elem = crate::emit::emit_extract(self.prog, self.func_id, block, tuple, i);
                    lval.store(self, elem);
                }
            }
        }
    }

    /// local_var creates the stack cell for the local variable defined by `id`
    /// and returns its address. (Go: `emitLocalVar(fn, identVar(fn, id))`.)
    fn local_var(&mut self, id: &Ident) -> crate::value::Value {
        let Some(obj_id) = self.prog.info.defs.get(&id.id).copied().flatten() else {
            return self.invalid_zero();
        };
        let block = self.block.expect("no current block");
        crate::emit::emit_local_var(self.prog, self.func_id, block, obj_id)
    }

    /// Number of values this function's signature returns.
    fn func_result_count(&self) -> usize {
        let Some(sig) = self.func().signature else {
            return 0;
        };
        let results = guff_types::signature::signature_results(&self.prog.type_arena, sig);
        guff_types::tuple::tuple_len(&self.prog.type_arena, results)
    }

    fn return_stmt(&mut self, s: &ReturnStmt) {
        let mut results = Vec::with_capacity(s.results.len());
        // `return f()` where f returns several values: go/ssa returns the
        // components, not the tuple, so a consumer reading `Return.results`
        // sees one value per result. Returning the tuple made nilerr read
        // traefik's `return r.rw.Write(p)` as a bare `return nil` — there was
        // no error-typed result in the list to say otherwise.
        // (Go: `builder.stmt`'s `len(s.Results) == 1 && sig.Results().Len() > 1`.)
        let want = self.func_result_count();
        if s.results.len() == 1 && want > 1 {
            let tuple = self.expr_n(&s.results[0]);
            for i in 0..want {
                results.push(self.emit_extract(tuple, i));
            }
        } else {
            for r in &s.results {
                results.push(self.expr(r));
            }
        }

        // If the function has named result variables, spill each returned value
        // into its result var and then reload them to form the returned tuple.
        // This makes a subsequent naked `return` (whose `results` is empty here)
        // and any deferred function observe the returned values. For a naked
        // return the store loop is a no-op and the reload alone builds the
        // tuple. (Go: the `fn.namedResults` handling in the ReturnStmt case.)
        // DEFERRED vs go/ssa: `fn.emitRunDefers()` runs between the spill and
        // the reload; defers are not modeled yet.
        let named = self.func().named_results.clone();
        if !named.is_empty() {
            for (i, &r) in results.iter().enumerate() {
                self.emit_store(named[i], r, s.return_);
            }
            let mut reloaded = Vec::with_capacity(named.len());
            for &nr in &named {
                let ptr_ty = crate::program::value_type_of(self.prog, self.func(), nr);
                let elem = guff_types::pointer::pointer_elem(&self.prog.type_arena, ptr_ty);
                reloaded.push(self.emit_load(nr, elem));
            }
            results = reloaded;
        }

        if self.func().jump_var.is_some() {
            // A `return` inside a range-over-func body still assigns the
            // enclosing function's results; only the *transfer* is deferred to
            // the `switch jump {…}` the loop lowers to. go/ssa stores them
            // through `fn.lookup(fn.returnVars[i], false)`, which reaches the
            // source function's cells as free variables. Without this the
            // values are dropped, and every consumer of `Return.results` sees
            // only the outer function's own returns — unparam read traefik's
            // `lookupMiInstances` as "result 1 is always nil" because the two
            // `return nil, fmt.Errorf(…)` inside its `for … range chunkIDs(…)`
            // were invisible.
            if let Some(src) = self.func().source_func {
                let vars = self.prog.functions.get(src).return_vars.clone();
                for (i, obj) in vars.iter().enumerate() {
                    let Some(&r) = results.get(i) else {
                        break;
                    };
                    let addr = self.lookup_result_var(*obj);
                    self.emit_store(addr, r, s.return_);
                }
            }
            let e = self.return_exit(s.return_);
            let jump = self.func().jump_var.expect("yield function has jump_var");
            let exit_id = self.int_const(e.id);
            self.store_jump_var(jump, exit_id, s.return_);
            let bool_ty = self.prog.basic_type(BasicKind::Bool);
            let v_false = self
                .prog
                .emit_const(Some(guff_constant::Value::Bool(false)), bool_ty);
            let block = self.block.expect("no current block");
            crate::emit::emit_with_pos(
                self.func_mut(),
                block,
                crate::instr::InstrData::Return(crate::instr::Return {
                    results: vec![v_false],
                }),
                s.return_,
            );
            let unreachable = self.new_basic_block("unreachable".to_string());
            self.set_block(Some(unreachable));
            return;
        }

        let block = self.block.expect("no current block");
        crate::emit::emit_with_pos(self.func_mut(), block, crate::instr::InstrData::Return(crate::instr::Return {
            results,
        }), s.return_);
        // Any statements following a return are unreachable, but the builder
        // may still translate them (e.g. the code after `if c { return }`).
        // go/ssa directs them into a fresh, predecessor-less block that block
        // optimization (delete_unreachable_blocks) later removes, rather than
        // leaving no current block. (Go: `fn.currentBlock = fn.newBasicBlock("unreachable")`)
        let unreachable = self.new_basic_block("unreachable".to_string());
        self.set_block(Some(unreachable));
    }
}

/// is_blank_name reports whether `id` is the blank identifier `_`.
/// (Go: `isBlankIdent`, on an `*ast.Ident`.)
fn is_blank_name(id: &guff::ast::Ident) -> bool {
    id.name == "_"
}

/// is_blank_ident reports whether `e` is the blank identifier `_`.
/// (Go: `isBlankIdent`.)
pub(crate) fn is_blank_ident(e: &guff::ast::Expr) -> bool {
    matches!(e, guff::ast::Expr::Ident(id) if is_blank_name(id))
}

/// Whether a range statement's key and value are present and not `_` — the
/// iteration variables `createVars` declares. (Go: `tk != nil` / `tv != nil`
/// in `rangeStmt`.)
fn range_wanted(s: &RangeStmt) -> (bool, bool) {
    let want = |e: &Option<Expr>| e.as_ref().is_some_and(|e| !is_blank_ident(e));
    (want(&s.key), want(&s.value))
}

/// Maps a compound-assignment token (`+=`, …) to the corresponding binary op.
fn compound_assign_op(tok: Token) -> Option<Token> {
    match tok {
        Token::AddAssign => Some(Token::ADD),
        Token::SubAssign => Some(Token::SUB),
        Token::MulAssign => Some(Token::MUL),
        Token::QuoAssign => Some(Token::QUO),
        Token::RemAssign => Some(Token::REM),
        Token::AndAssign => Some(Token::AND),
        Token::OrAssign => Some(Token::OR),
        Token::XorAssign => Some(Token::XOR),
        Token::ShlAssign => Some(Token::SHL),
        Token::ShrAssign => Some(Token::SHR),
        Token::AndNotAssign => Some(Token::AndNot),
        _ => None,
    }
}

/// Extracts the `TypeAssertExpr` from a type-switch assign RHS / ExprStmt.
fn type_assert_of(e: &Expr) -> &guff::ast::TypeAssertExpr {
    match crate::builder::unparen(e) {
        Expr::TypeAssertExpr(ta) => ta,
        other => panic!("type switch expects x.(type), got {other:?}"),
    }
}

/// Extracts `<-ch` from a select receive communication.
fn unparen_unary_recv(e: &Expr) -> &guff::ast::UnaryExpr {
    match crate::builder::unparen(e) {
        Expr::UnaryExpr(u) if u.op == Token::ARROW => u,
        other => panic!("select receive expects <-ch, got {other:?}"),
    }
}
