//! SA5009 — invalid Printf call.
//!
//! Port of `honnef.co/go/tools/staticcheck/sa5009`, including its
//! `honnef.co/go/tools/printf` format-string grammar.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use guff::token::Token;
use guff_analysis::callcheck::{self, Call, CallContext};
use guff_analysis::passes::buildir;
use guff_analysis::passes::facts::nilness::maybe_pointer_like;
use guff_analysis::{referrers, AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_constant::{string_val, Kind};
use guff_ssa::function::Function;
use guff_ssa::ids::{BlockId, InstrId};
use guff_ssa::instr::{CallCommon, InstrData, Slice};
use guff_ssa::irview::IrView;
use guff_ssa::program::{value_type_of, Program};
use guff_ssa::value::Value;
use guff_types::arena::{ObjectArena, ObjectData, PackageArena, TypeArena, TypeData};
use guff_types::basic::BasicKind;
use guff_types::lookup::{lookup_field_or_method, LookupResult};
use guff_types::{
    TypeId, IS_BOOLEAN, IS_COMPLEX, IS_FLOAT, IS_INTEGER, IS_STRING,
};

fn check(call: &mut Call<'_>, ctx: &CallContext<'_>, format_idx: usize, args_start: usize) {
    if format_idx >= call.args.len() {
        return;
    }
    let view = needs_view(ctx.caller, call.common, format_idx, args_start)
        .then(|| ctx.ir.view(ctx.site.0));
    let ir = Ir {
        prog: ctx.prog,
        orig: ctx.caller,
        func: view.as_ref().map_or(ctx.caller, |v| v.func(ctx.caller)),
        view: view.as_deref(),
    };
    let Some(common) = ir.call(ctx.site.1) else {
        return;
    };
    let Some(&format) = common.args.get(format_idx) else {
        return;
    };
    let args = if common.ellipsis {
        match common.args.get(args_start).and_then(|&v| ir.spread(v)) {
            Some(args) => args,
            // We don't know what the actual arguments to the function are.
            None => return,
        }
    } else {
        common.args[args_start.min(common.args.len())..].to_vec()
    };
    let Some(format) = ir.const_string(format) else {
        return;
    };
    let operands: Vec<Option<TypeId>> = args.iter().map(|&a| ir.boxed_type(a)).collect();
    let msgs = STATE.with(|state| {
        let mut types = TypeChecker { prog: ctx.prog, state: &mut state.borrow_mut() };
        check_format(&format, &operands, &mut types)
    });
    for msg in msgs {
        call.args[format_idx].invalid(msg);
    }
}

/// Whether go/ir may have another value than guff's IR for an operand the check
/// looks at (see [`guff_ssa::irview`]). A view can cost a copy of the function,
/// so this asks for one only where it could turn the operand into another value:
/// for a load of a variable, and for a φ. What was stored, or flows into the φ,
/// says nothing about the result: it can be another load or another φ, or, for a
/// variable that still has its zero value, not be there at all.
fn needs_view(f: &Function, common: &CallCommon, format_idx: usize, args_start: usize) -> bool {
    if common.ellipsis {
        return true;
    }
    let operands = common.args.iter().enumerate();
    operands.filter(|&(i, _)| i == format_idx || i >= args_start).any(|(_, &v)| {
        let Value::Instr(id) = v else {
            return false;
        };
        match f.instrs.get(id) {
            InstrData::Phi(_) => true,
            InstrData::UnOp(u) => u.op == Token::MUL && is_alloc(f, u.x),
            _ => false,
        }
    })
}

fn is_alloc(f: &Function, v: Value) -> bool {
    matches!(v, Value::Instr(id) if matches!(f.instrs.get(id), InstrData::Alloc(_)))
}

/// The calling function, as honnef's IR has it if there is a view.
struct Ir<'a> {
    prog: &'a Program,
    orig: &'a Function,
    /// `orig`, or the view's copy of its body. The copy has no parameters, and
    /// may use constants that `prog` does not have: the zeros of variables.
    func: &'a Function,
    view: Option<&'a IrView>,
}

impl<'a> Ir<'a> {
    fn call(&self, id: InstrId) -> Option<&'a CallCommon> {
        match self.func.instrs.get(id) {
            InstrData::Call(c) => Some(&c.call),
            InstrData::Defer(d) => Some(&d.call),
            InstrData::Go(g) => Some(&g.call),
            _ => None,
        }
    }

    fn resolve(&self, v: Value) -> Value {
        self.view.map_or(v, |view| view.resolve(v))
    }

    fn instr(&self, v: Value) -> Option<(InstrId, &'a InstrData)> {
        match self.resolve(v) {
            Value::Instr(id) => Some((id, self.func.instrs.get(id))),
            _ => None,
        }
    }

    /// `irutil.Flatten(f).(*ir.Const)`, as the string it holds. A φ of two
    /// constants is no constant, even if they are equal, and neither is a
    /// conversion of one.
    fn const_string(&self, v: Value) -> Option<String> {
        let mut seen = HashSet::new();
        let mut stack = vec![v];
        let mut out = None;
        while let Some(v) = stack.pop() {
            let v = self.resolve(v);
            if !seen.insert(v) {
                continue;
            }
            if let Some((_, InstrData::Phi(phi))) = self.instr(v) {
                stack.extend(phi.edges.iter().flatten());
            } else if out.is_some_and(|o| o != v) {
                return None;
            } else {
                out = Some(v);
            }
        }
        let Some(Value::Const(id)) = out else {
            return None;
        };
        if !self.prog.constants.contains(id) {
            return Some(String::new());
        }
        let val = self.prog.constants.get(id).val.as_ref()?;
        (val.kind() == Kind::String)
            .then(|| String::from_utf8_lossy(&string_val(val)).into_owned())
    }

    /// The type of the value `v` boxes: `v.(*ir.MakeInterface).X.Type()`.
    ///
    /// DEFERRED: in `switch y := x.(type)`, the `y` of a clause for any but one
    /// type is an `Extract` in go/ir and `x` itself in go/ssa, so if `x` is known
    /// to box a value, `y` is taken for that value too.
    fn boxed_type(&self, v: Value) -> Option<TypeId> {
        let (id, InstrData::MakeInterface(_)) = self.instr(v)? else {
            return None;
        };
        // A view adds loads, stores and φs only, and changes no type.
        match self.orig.instrs.get(id) {
            InstrData::MakeInterface(mi) => Some(value_type_of(self.prog, self.orig, mi.x)),
            _ => None,
        }
    }

    /// The operands of `Printf(format, v...)`, or `None` if they are unknown.
    fn spread(&self, v: Value) -> Option<Vec<Value>> {
        let v = self.resolve(v);
        if let Value::Const(_) = v {
            return Some(Vec::new()); // nil, i.e. no arguments
        }
        match self.instr(v)? {
            (id, InstrData::Slice(s)) => self.vararg(id, s),
            _ => None,
        }
    }

    /// Port of `irutil.Vararg`. It wants an array that nothing but the slice
    /// and one store per element refers to, all of them in one block, and
    /// returns what is stored in the order of the stores: neither the indices
    /// nor the array's length matter.
    ///
    /// go/ir stores a literal that lists every element (`[]any{1}`) as one
    /// value, so of the slice literals only those with a gap or without any
    /// element get here. guff's IR fills both kinds element by element.
    fn vararg(&self, id: InstrId, s: &Slice) -> Option<Vec<Value>> {
        let f = self.func;
        let (alloc, InstrData::Alloc(a)) = self.instr(s.x)? else {
            return None;
        };
        let block = self.block_of(id)?;
        let mut zeroed = false;
        let mut out = Vec::new();
        for r in self.uses(Value::Instr(alloc))? {
            if r == id {
                continue;
            }
            // Not of a slice literal, where go/ir has the store too, nor of the
            // variable a view splits off, which starts with a copy.
            if !matches!(&*a.comment, "slicelit" | "split alloc") && self.is_unstored_zero(r) {
                zeroed = true;
                continue;
            }
            if self.block_of(r) != Some(block) {
                return None;
            }
            let InstrData::IndexAddr(_) = f.instrs.get(r) else {
                return None;
            };
            let [store] = self.uses(Value::Instr(r))?[..] else {
                return None;
            };
            let InstrData::Store(store) = f.instrs.get(store) else {
                return None;
            };
            if store.addr != Value::Instr(r) {
                return None;
            }
            out.push(store.val);
        }
        let types = &self.prog.type_arena;
        let literal = matches!(&*a.comment, "slicelit" | "complit");
        if literal && !out.is_empty() {
            let array = guff_types::pointer_elem(types, a.typ).underlying(types);
            if let TypeData::Array(_) = types.get(array) {
                if guff_types::array_len(types, array) == out.len() as i64 {
                    return None;
                }
            }
        }
        // DEFERRED: `x := [2]any{}; x[0] = v`. The zero may also be the one that
        // clears `x` before `x = [2]any{0: v}`, which go/ir does store.
        (!zeroed || out.is_empty()).then_some(out)
    }

    /// Whether `r` is the store of `x := [2]any{}`. go/ir emits none, since the
    /// new variable is zero already; guff's IR has it, and marks the constant
    /// (`Const::array`) if the variable is an older one.
    ///
    /// DEFERRED: it does not for a named array type (`x := Pair{}`), so there
    /// the store counts and the operands stay unknown.
    fn is_unstored_zero(&self, r: InstrId) -> bool {
        let InstrData::Store(s) = self.func.instrs.get(r) else {
            return false;
        };
        let Value::Const(c) = s.val else {
            return false;
        };
        if !self.prog.constants.contains(c) {
            return false;
        }
        let c = self.prog.constants.get(c);
        let types = &self.prog.type_arena;
        let typ = guff_types::alias::unalias_readonly(types, c.typ);
        c.is_nil() && c.array.is_none() && matches!(types.get(typ), TypeData::Array(_))
    }

    /// The referrers of `v`, or `None` if one is go/ir's `BlankStore`.
    fn uses(&self, v: Value) -> Option<Vec<InstrId>> {
        let mut out = Vec::new();
        for &r in referrers(self.func, v) {
            match self.func.instrs.get(r) {
                InstrData::DebugRef(d) if d.blank_store => return None,
                InstrData::DebugRef(_) => {}
                _ => out.push(r),
            }
        }
        Some(out)
    }

    fn block_of(&self, id: InstrId) -> Option<BlockId> {
        self.func.live_blocks().find(|(_, b)| b.instrs.contains(&id)).map(|(b, _)| b)
    }
}

const INT: u16 = 1 << 0;
const BOOL: u16 = 1 << 1;
const FP: u16 = 1 << 2;
const STRING: u16 = 1 << 3;
const POINTER: u16 = 1 << 4;
/// Verbs that accept "pseudo pointers" will sometimes dereference non-nil
/// pointers. For example, `%x` on a non-nil `*struct` will print the individual
/// fields, but on a nil pointer it will print the address.
const PSEUDO_POINTER: u16 = 1 << 5;
const SLICE: u16 = 1 << 6;
const ANY: u16 = 1 << 7;
const NO_RECURSE: u16 = 1 << 8;

/// Upstream's `verbs` table; 0 is an unknown verb.
fn verb_flags(verb: char) -> u16 {
    match verb {
        'b' => PSEUDO_POINTER | INT | FP,
        'c' | 'U' => INT,
        'd' | 'o' | 'O' => PSEUDO_POINTER | INT,
        'e' | 'E' | 'f' | 'F' | 'g' | 'G' => FP,
        'p' => SLICE | POINTER | NO_RECURSE,
        'q' => INT | STRING,
        's' => STRING,
        't' => BOOL,
        'T' | 'v' => ANY,
        'X' | 'x' => PSEUDO_POINTER | INT | FP | STRING,
        _ => 0,
    }
}

fn basic_info(flags: u16) -> u32 {
    let mut info = 0;
    if flags & INT != 0 {
        info |= IS_INTEGER.0;
    }
    if flags & BOOL != 0 {
        info |= IS_BOOLEAN.0;
    }
    if flags & FP != 0 {
        info |= IS_FLOAT.0 | IS_COMPLEX.0;
    }
    if flags & STRING != 0 {
        info |= IS_STRING.0;
    }
    info
}

/// What the calls of one package share.
#[derive(Default)]
struct State {
    /// A private copy of the type arena: method lookup and `identical` memoise
    /// into it.
    types: Option<TypeArena>,
    /// `fmt.Stringer`, from [`run`].
    stringer: Option<TypeId>,
    /// The universe's `error`, once asked for.
    error: Option<TypeId>,
    /// The answers for the types of whole operands.
    known: HashMap<(u16, TypeId), bool>,
}

thread_local! {
    /// Empty except while [`run`] is on the stack.
    static STATE: RefCell<State> = RefCell::default();
}

/// What [`check_format`] asks about the operands' types.
trait Operands {
    fn accepts(&mut self, verb: char, typ: TypeId) -> bool;
    fn is_integer(&mut self, typ: TypeId) -> bool;
    fn render(&mut self, typ: TypeId) -> String;
}

struct TypeChecker<'a> {
    prog: &'a Program,
    state: &'a mut State,
}

impl Operands for TypeChecker<'_> {
    fn accepts(&mut self, verb: char, typ: TypeId) -> bool {
        let flags = verb_flags(verb);
        if flags == 0 || flags & ANY != 0 {
            return true;
        }
        if let TypeData::Basic(b) = self.prog.type_arena.get(typ) {
            // Most operands: no methods, nothing to recurse into.
            return b.info().0 & basic_info(flags) != 0
                || (flags & (POINTER | PSEUDO_POINTER) != 0
                    && b.kind() == BasicKind::UnsafePointer);
        }
        if let Some(&ok) = self.state.known.get(&(flags, typ)) {
            return ok;
        }
        let mut seen = Seen::default();
        let ok = self.check_type(flags, typ, true, &mut seen);
        self.state.known.insert((flags, typ), ok);
        ok
    }

    fn is_integer(&mut self, typ: TypeId) -> bool {
        is_info(&self.prog.type_arena, typ, IS_INTEGER.0)
    }

    fn render(&mut self, typ: TypeId) -> String {
        let p = self.prog;
        callcheck::render_type(&p.type_arena, &p.object_arena, &p.package_arena, typ)
    }
}

fn is_info(types: &TypeArena, typ: TypeId, info: u32) -> bool {
    matches!(types.get(typ.underlying(types)), TypeData::Basic(b) if b.info().0 & info != 0)
}

/// `typ.Underlying()` is the type `byte`.
fn is_byte(types: &TypeArena, typ: TypeId) -> bool {
    matches!(types.get(typ.underlying(types)), TypeData::Basic(b) if b.kind() == BasicKind::Uint8)
}

/// `typeutil.Dereference`.
fn dereference(types: &TypeArena, typ: TypeId) -> TypeId {
    let u = typ.underlying(types);
    match types.get(u) {
        TypeData::Pointer(_) => guff_types::pointer_elem(types, u),
        _ => typ,
    }
}

/// Upstream's `seen`, a `typeutil.Map`: identical types are one key.
#[derive(Default)]
struct Seen {
    ids: HashSet<TypeId>,
    types: Vec<TypeId>,
}

impl TypeChecker<'_> {
    fn arenas(&mut self) -> (&mut TypeArena, &ObjectArena, &PackageArena) {
        let p = self.prog;
        let types = self.state.types.get_or_insert_with(|| p.type_arena.clone());
        (types, &p.object_arena, &p.package_arena)
    }

    /// Whether `typ` was there already.
    fn insert_seen(&mut self, seen: &mut Seen, typ: TypeId) -> bool {
        if !seen.ids.insert(typ) {
            return true;
        }
        let (types, objects, packages) = self.arenas();
        if seen.types.iter().any(|&t| guff_types::identical(types, objects, packages, t, typ)) {
            return true;
        }
        seen.types.push(typ);
        false
    }

    /// Upstream's `isFormatter`: the method set has a `Format` with two
    /// parameters and no result. It does not look at the parameters' types.
    fn is_formatter(&mut self, typ: TypeId) -> bool {
        use guff_types::signature::{signature_params, signature_results};
        use guff_types::tuple::tuple_len;

        let (types, objects, packages) = self.arenas();
        let found = lookup_field_or_method(types, objects, packages, typ, false, None, "Format");
        let LookupResult::Found { obj, .. } = found else {
            return false;
        };
        if !matches!(objects.get(obj), ObjectData::Func(_)) {
            return false;
        }
        obj.typ(objects).is_some_and(|sig| {
            tuple_len(types, signature_params(types, sig)) == 2
                && tuple_len(types, signature_results(types, sig)) == 0
        })
    }

    /// `types.Implements` of `fmt.Stringer` or of `error`.
    fn is_stringer(&mut self, typ: TypeId) -> bool {
        if self.state.error.is_none() {
            self.state.error = universe_error(&self.prog.object_arena);
        }
        let ifaces = [self.state.stringer, self.state.error];
        let (types, objects, packages) = self.arenas();
        ifaces.into_iter().flatten().any(|iface| {
            guff_types::check_lookup::implements_ok(types, objects, packages, typ, iface, false)
        })
    }

    /// Port of `checkType`. Where upstream switches on `T` itself rather than on
    /// `T.Underlying()` — after `Dereference` the two differ — a named type or
    /// an alias matches no case, and so it does here.
    fn check_type(&mut self, flags: u16, typ: TypeId, top: bool, seen: &mut Seen) -> bool {
        if self.insert_seen(seen, typ) {
            return true;
        }
        let prog = self.prog;
        // The value is responsible for formatting itself.
        if self.is_formatter(typ) {
            return true;
        }
        if flags & STRING != 0 && self.is_stringer(typ) {
            // Check for stringer early because we're about to dereference.
            return true;
        }

        let types = &*self.arenas().0;
        let mut t = typ.underlying(types);
        if let TypeData::TypeParam(_) = types.get(t) {
            return true; // go/types: the constraint interface
        }
        if flags & (POINTER | PSEUDO_POINTER) == 0 && top {
            t = dereference(types, t);
        }
        if flags & PSEUDO_POINTER != 0 && top {
            let elem = dereference(types, t);
            if let TypeData::Struct(_) = types.get(elem.underlying(types)) {
                t = elem;
            }
        }
        if let TypeData::Interface(_) = types.get(t) {
            // We don't know what's in the interface.
            return true;
        }
        if is_info(types, t, basic_info(flags)) {
            return true;
        }

        if flags & STRING != 0 {
            let elem = match types.get(t) {
                TypeData::Slice(_) => Some(guff_types::slice_elem(types, t)),
                TypeData::Array(_) => Some(guff_types::array_elem(types, t)),
                _ => None,
            };
            if elem.is_some_and(|e| is_byte(types, e)) || self.is_stringer(t) {
                return true;
            }
        }

        let types = &*self.arenas().0;
        if flags & POINTER != 0 && maybe_pointer_like(types, t) {
            return true;
        }
        let u = t.underlying(types);
        if flags & PSEUDO_POINTER != 0 {
            match types.get(u) {
                // A pointer to a struct was dereferenced above if it is the
                // operand, and is printed as an address if it is part of one.
                TypeData::Pointer(_) => return true,
                // Channels and functions are always treated as pointers and
                // never recursed into.
                TypeData::Chan(_) | TypeData::Signature(_) => return true,
                TypeData::Basic(b) if b.kind() == BasicKind::UnsafePointer => return true,
                // Other pointer-like types, such as maps or slices, will be
                // printed element-wise.
                _ => {}
            }
        }
        if flags & SLICE != 0 && matches!(types.get(t), TypeData::Slice(_)) {
            return true;
        }

        // Upstream's `elem`.
        if flags & NO_RECURSE != 0 {
            return false;
        }
        let elems = match types.get(u) {
            TypeData::Slice(_) => {
                let elem = guff_types::slice_elem(types, u);
                if flags & STRING != 0 && is_byte(types, elem) {
                    return false;
                }
                vec![elem]
            }
            TypeData::Map(_) => vec![guff_types::map_key(types, u), guff_types::map_elem(types, u)],
            TypeData::Struct(s) => {
                let fields = (0..s.num_fields()).map(|i| s.field(i));
                fields.filter_map(|f| f.typ(&prog.object_arena)).collect()
            }
            TypeData::Array(_) => vec![guff_types::array_elem(types, u)],
            _ => return false,
        };
        elems.into_iter().all(|e| self.check_type(flags, e, false, seen))
    }
}

/// `fmt.Stringer`. Every function the check knows is in `fmt` or, as
/// `xerrors.Errorf`, in a package that imports it.
fn fmt_stringer(pass: &Pass<'_>) -> Option<TypeId> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let pkg = artifacts.packages.find_by_path("fmt")?;
    let scope = artifacts.packages.get(pkg).scope();
    let obj = guff_types::scope::lookup(&artifacts.scopes, scope, "Stringer")?;
    obj.typ(&artifacts.objects)
}

fn universe_error(objects: &ObjectArena) -> Option<TypeId> {
    objects.ids().find_map(|id| match objects.get(id) {
        ObjectData::TypeName(tn) if tn.name() == "error" && id.pkg(objects).is_none() => tn.typ(),
        _ => None,
    })
}

/// One parsed verb of a format string. Port of `printf.Verb`.
struct Verb {
    letter: char,
    width: Argument,
    precision: Argument,
    /// Which value in the argument list the verb uses. `-1` denotes the next
    /// argument, values > 0 denote explicit arguments, and `0` denotes that no
    /// argument is consumed — which is the case for `%%`.
    value: i64,
    raw: String,
}

/// Port of `printf.Argument`. Only `Star` carries information the check uses;
/// `Default` / `Zero` / `Literal` all mean "consumes no argument".
enum Argument {
    Other,
    Star { index: i64 },
}

/// `honnef.co/go/tools/printf`'s grammar, verbatim. Go's regexp and Rust's
/// `regex` both resolve alternations leftmost-first, so the submatch numbering
/// upstream relies on carries over unchanged.
fn verb_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        const FLAGS: &str = r"([+#0 -]*)";
        const VERB: &str = r"([a-zA-Z%])";
        const INDEX: &str = r"(?:\[([0-9]+)\])";
        // star = `((` + index + `)?\*)`
        let star = format!(r"(({INDEX})?\*)");
        // width = `(?:([0-9]+)|` + star + `)`
        let width = format!(r"(?:([0-9]+)|{star})");
        let precision = format!(r"(?:([0-9]+)|{star})");
        let width_and_precision = format!(r"(?:(?:{width})?(?:(\.)(?:{precision})?)?)");
        regex::Regex::new(&format!(
            r"^%{FLAGS}{width_and_precision}?{INDEX}?{VERB}"
        ))
        .expect("printf verb grammar")
    })
}

/// `strconv.Atoi` with its error ignored, for a run of digits or nothing: a
/// number that is too large is the largest one.
fn atoi(s: &str) -> i64 {
    s.parse().unwrap_or(if s.is_empty() { 0 } else { i64::MAX })
}

/// Port of `printf.ParseVerb`. Returns the verb and how many bytes it consumed.
fn parse_verb(f: &str) -> Option<(Verb, usize)> {
    // Submatch numbers from upstream's `ParseVerb` constants.
    const WIDTH: usize = 2;
    const WIDTH_STAR: usize = 3;
    const WIDTH_INDEX: usize = 5;
    const DOT: usize = 6;
    const PREC: usize = 7;
    const PREC_STAR: usize = 8;
    const PREC_INDEX: usize = 10;
    const VERB_INDEX: usize = 11;
    const VERB: usize = 12;

    if f.len() < 2 {
        return None;
    }
    let m = verb_re().captures(f)?;
    let g = |i: usize| m.get(i).map(|x| x.as_str()).unwrap_or("");

    let star = |whole: usize, index: usize| {
        if g(whole).is_empty() {
            Argument::Other
        } else if g(index).is_empty() {
            Argument::Star { index: -1 }
        } else {
            Argument::Star {
                index: atoi(g(index)),
            }
        }
    };

    let width = if !g(WIDTH).is_empty() {
        Argument::Other
    } else {
        star(WIDTH_STAR, WIDTH_INDEX)
    };
    let precision = if g(DOT).is_empty() || !g(PREC).is_empty() {
        Argument::Other
    } else {
        star(PREC_STAR, PREC_INDEX)
    };

    let letter = g(VERB).chars().next()?;
    let value = if g(VERB) == "%" {
        0
    } else if !g(VERB_INDEX).is_empty() {
        atoi(g(VERB_INDEX))
    } else {
        -1
    };

    let raw = m.get(0)?.as_str().to_string();
    let n = raw.len();
    Some((
        Verb {
            letter,
            width,
            precision,
            value,
            raw,
        },
        n,
    ))
}

/// Port of `printf.Parse`, keeping only the verbs (literal runs carry nothing
/// the check needs). `Err(())` is upstream's `ErrInvalid`.
fn parse_format(format: &str) -> Result<Vec<Verb>, ()> {
    let mut out = Vec::new();
    let mut f = format;
    while !f.is_empty() {
        if f.as_bytes()[0] == b'%' {
            let (v, n) = parse_verb(f).ok_or(())?;
            f = &f[n..];
            out.push(v);
        } else {
            match f.find('%') {
                Some(n) => f = &f[n..],
                None => break,
            }
        }
    }
    Ok(out)
}

/// Port of `sa5009.checkImpl` from the parsed format on. `args` has the type
/// each operand boxes, or `None` for one that is an interface already.
///
/// Upstream stops at the first problem, since a mistake with an index tends to
/// invalidate all future implicit indices. The exception is a `*` whose operand
/// is no integer.
fn check_format(format: &str, args: &[Option<TypeId>], types: &mut impl Operands) -> Vec<String> {
    let mut msgs = Vec::new();
    let Ok(verbs) = parse_format(format) else {
        return vec!["couldn't parse format string".into()];
    };
    let nargs = args.len() as i64;
    let mut ptr: i64 = 1;
    let mut has_explicit = false;

    for verb in &verbs {
        for star in [&verb.width, &verb.precision] {
            let Argument::Star { index } = *star else {
                continue;
            };
            let idx = if index == -1 {
                let idx = ptr;
                ptr += 1;
                idx
            } else {
                has_explicit = true;
                ptr = index.wrapping_add(1);
                index
            };
            if idx == 0 {
                msgs.push(format!(
                    "Printf format {} reads invalid arg 0; indices are 1-based",
                    verb.raw
                ));
                return msgs;
            }
            if idx > nargs {
                msgs.push(format!(
                    "Printf format {} reads arg #{idx}, but call has only {nargs} args",
                    verb.raw
                ));
                return msgs;
            }
            if args[idx as usize - 1].is_some_and(|t| !types.is_integer(t)) {
                msgs.push(format!(
                    "Printf format {} reads non-int arg #{idx} as argument of *",
                    verb.raw
                ));
            }
        }

        let mut off = ptr;
        if verb.value != -1 {
            // Note that `%%` parses as value 0, so a format containing one
            // suppresses the trailing too-many-arguments check below. That is
            // upstream's behaviour, verified against golangci-lint 2.12.2.
            has_explicit = true;
            off = verb.value;
        }
        if off > nargs {
            msgs.push(format!(
                "Printf format {} reads arg #{off}, but call has only {nargs} args",
                verb.raw
            ));
            return msgs;
        } else if verb.value == 0 && verb.letter != '%' {
            msgs.push(format!(
                "Printf format {} reads invalid arg 0; indices are 1-based",
                verb.raw
            ));
            return msgs;
        } else if off != 0 {
            if args[off as usize - 1].is_some_and(|t| !types.accepts(verb.letter, t)) {
                // The number and the type are those of the *running* argument,
                // which an explicit index does not move. Upstream panics, and
                // golangci-lint reports nothing at all, if there is none or if
                // it is an interface; here only this call goes unreported.
                if let Some(&Some(t)) = args.get(ptr as usize - 1) {
                    msgs.push(format!(
                        "Printf format {} has arg #{ptr} of wrong type {}",
                        verb.raw,
                        types.render(t)
                    ));
                }
                return msgs;
            }
        }

        match verb.value {
            -1 => ptr += 1,
            0 => {}
            v => ptr = v + 1,
        }
    }

    if !has_explicit && ptr <= nargs {
        msgs.push(format!("Printf call needs {} args but has {nargs} args", ptr - 1));
    }
    msgs
}

fn rules() -> &'static HashMap<&'static str, callcheck::CheckFn> {
    static RULES: OnceLock<HashMap<&'static str, callcheck::CheckFn>> = OnceLock::new();
    RULES.get_or_init(|| {
        HashMap::from([
            ("fmt.Errorf", check0 as callcheck::CheckFn),
            ("fmt.Printf", check0 as callcheck::CheckFn),
            ("fmt.Sprintf", check0 as callcheck::CheckFn),
            ("fmt.Fprintf", check1 as callcheck::CheckFn),
            ("golang.org/x/xerrors.Errorf", check0 as callcheck::CheckFn),
        ])
    })
}

fn check0(call: &mut Call<'_>, ctx: &CallContext<'_>) {
    check(call, ctx, 0, 1);
}

fn check1(call: &mut Call<'_>, ctx: &CallContext<'_>) {
    check(call, ctx, 1, 2);
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    if pass
        .result_of::<buildir::BuildIrResult>(buildir::analyzer())
        .is_none()
    {
        return Err("SA5009 requires buildir analyzer".into());
    }
    // Dropped on the way out, also after a panic: type ids are only good for
    // the package they come from.
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            STATE.with(|s| s.take());
        }
    }
    let _clear = Clear;
    let stringer = fmt_stringer(pass);
    STATE.with(|s| s.borrow_mut().stringer = stringer);
    callcheck::run(pass, rules());
    Ok(None)
}

fn sa5009_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "SA5009",
        doc: "invalid Printf call",
        url: "https://staticcheck.dev/docs/checks/#SA5009",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![buildir::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(sa5009_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn sa5009_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }

    /// No operand has a type to look at.
    struct Untyped;

    impl Operands for Untyped {
        fn accepts(&mut self, _: char, _: TypeId) -> bool {
            unreachable!()
        }
        fn is_integer(&mut self, _: TypeId) -> bool {
            unreachable!()
        }
        fn render(&mut self, _: TypeId) -> String {
            unreachable!()
        }
    }

    fn check_format(format: &str, nargs: usize) -> Result<(), String> {
        let mut msgs = super::check_format(format, &vec![None; nargs], &mut Untyped);
        assert!(msgs.len() <= 1, "{msgs:?}");
        msgs.pop().map_or(Ok(()), Err)
    }

    #[test]
    fn format_arg_count() {
        assert!(check_format("%s %d", 2).is_ok());
        assert!(check_format("%s", 2).is_err());
        // Explicit indices reuse args (`%[1]q … %[1]q … %q` needs 2).
        assert!(check_format(
            r#"/explore?left={"datasource":%[1]q,"queries":[{"datasource":%[1]q,"expr":%q}],"range":{}}"#,
            2
        )
        .is_ok());
        assert!(check_format("%[2]s %[1]s", 2).is_ok());
        assert!(check_format("%[2]s", 1).is_err());
        // Width `*` after flags (`%-*s`) consumes an extra arg.
        assert!(check_format("%-*s %-*s %s\n", 5).is_ok());
        assert!(check_format("%-*s", 1).is_err());
    }

    /// Every string here was read off golangci-lint 2.12.2 on a scratch module,
    /// not derived from upstream's source.
    #[test]
    fn format_messages_match_upstream() {
        let err = |f: &str, n: usize| check_format(f, n).unwrap_err();
        // Too few arguments names the verb and the index it wanted.
        assert_eq!(
            err("%s %d", 0),
            "Printf format %s reads arg #1, but call has only 0 args"
        );
        assert_eq!(
            err("%[2]s", 1),
            "Printf format %[2]s reads arg #2, but call has only 1 args"
        );
        // A `*` width consumes an argument before the verb does.
        assert_eq!(
            err("%*d", 1),
            "Printf format %*d reads arg #2, but call has only 1 args"
        );
        assert_eq!(
            err("%[0]d", 1),
            "Printf format %[0]d reads invalid arg 0; indices are 1-based"
        );
        // Too many arguments is the only case that uses the "needs" wording.
        assert_eq!(err("hello", 1), "Printf call needs 0 args but has 1 args");
        assert_eq!(
            err("%-*s %s", 4),
            "Printf call needs 3 args but has 4 args"
        );
        // A lone `%`, or one followed by a non-verb, fails the grammar.
        assert_eq!(err("%", 0), "couldn't parse format string");
        assert_eq!(err("%!", 0), "couldn't parse format string");
        // `%%` parses with Value == 0, which trips upstream's `hasExplicit`
        // flag and so suppresses the trailing too-many-arguments check for the
        // whole format string. Verified against golangci-lint, which reports
        // nothing for either of these.
        assert!(check_format("%%", 1).is_ok());
        assert!(check_format("%v %%", 2).is_ok());
    }
}
