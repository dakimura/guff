//! Checker-side interface-satisfaction logic, ported from `lookup.go`
//! (`missingMethod`, `hasAllMethods`) and `instantiate.go` (`implements`).
//!
//! This is the chunk-20a recovery of the chunk-11 deferral: the structural
//! `lookup.rs` is done, and now the `Checker` gets the real
//! [`implements`] / [`missing_method`].
//!
//! ## Arena-based free functions (chunk 20c)
//!
//! Both routines depend only on the three arenas — not on any other `Checker`
//! state — so they're written as free functions over `(&mut TypeArena,
//! &ObjectArena, &PackageArena, …)`. [`Checker::implements`] etc. are thin
//! delegations. This shape lets `assignments.rs` / `conversions.rs` call the
//! satisfaction logic from inside a closure that the free `assignable_to`
//! threads its own arena into (chunk 20c) — a Checker method capturing `self`
//! couldn't, because `self.types` is already borrowed `&mut`.
//!
//! ## Deferrals
//!
//! - `funcString`'s rich rendering is simplified to a `type_string` of the
//!   signature.
//! - The comparability **version gate** in `implements` (go1.20) is treated as
//!   always satisfied (matches the Checker-less path in `conversions.rs`).
//!
//! Checker wrappers call [`Checker::ensure_method_sigs`] before the free
//! [`missing_method`] / [`implements`] so package-level `var _ Iface = (*T)(nil)`
//! checks that appear *before* method declarations still see resolved
//! signatures (Go's `objDecl(f)` in `missingMethod`).

use crate::hash::HashSet;

use guff::ast::Expr;
use guff_types_errors::Code;

use crate::arena::{ObjectArena, ObjectData, ObjectId, PackageArena, TypeArena, TypeData, TypeId};
use crate::check::Checker;
use crate::exprstring::expr_string;
use crate::interface::interface_typeset;
use crate::lookup::{
    as_named, deref, has_invalid_embedded_fields, interface_ptr_error, is_interface_ptr,
    lookup_field_or_method,
    lookup_field_or_method_fold, LookupResult,
};
use crate::named::{named_method, named_num_methods};
use crate::operand::Operand;
use crate::pointer::pointer_elem;
use crate::predicates::{comparable_type, identical, is_interface, is_valid};
use crate::termlist;
use crate::typestring::{func_string, type_string, Qualifier};

/// The outcome of a failed [`missing_method`] check: which method on `T` was
/// the problem, whether it was a signature/receiver mismatch (vs. a plain
/// absence), and a human-readable cause.
///
/// Equivalent to Go's `(method *Func, wrongType bool)` plus the `*cause`
/// out-param.
#[derive(Debug, Clone)]
pub struct MissingMethod {
    /// The method declared on `T` that `V` fails to provide correctly.
    pub method: ObjectId,
    /// True if a method *was* found but with the wrong signature or a pointer
    /// receiver — Go's `wrongType`.
    pub wrong_type: bool,
    /// Human-readable explanation (parenthesised, like Go's `*cause`).
    pub cause: String,
}

// State of the method search (mirrors Go's local `iota` consts).
#[derive(Copy, Clone, PartialEq, Eq)]
enum State {
    Ok,
    NotFound,
    WrongName,
    Unexported,
    WrongSig,
    AmbigSel,
    PtrRecv,
    Field,
}

/// Cast `obj` to a method (`*Func`), or `None` if it's not a function.
fn as_func(oarena: &ObjectArena, obj: ObjectId) -> Option<ObjectId> {
    match oarena.get(obj) {
        ObjectData::Func(_) => Some(obj),
        _ => None,
    }
}

/// Compare two (optional) signature types with `Identical`. Missing types
/// never match.
fn sig_identical(
    types: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    a: Option<TypeId>,
    b: Option<TypeId>,
) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => identical(types, oarena, parena, a, b),
        _ => false,
    }
}

/// Report which method (if any) of interface `t` is missing from, or wrongly
/// implemented by, `v`. Returns `None` when `v` provides every method of `t`.
///
/// Equivalent to `Checker.missingMethod` (with `equivalent = Identical`).
/// `qf` qualifies the types in the cause; go/types uses the checker's
/// qualifier (`check.sprintf`), so checker callers pass theirs.
#[allow(clippy::too_many_arguments)]
pub fn missing_method(
    types: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    v: TypeId,
    t: TypeId,
    static_: bool,
    qf: Qualifier<'_>,
) -> Option<MissingMethod> {
    missing_method_impl(types, oarena, parena, v, t, static_, qf, true)
}

/// [`missing_method`] with go/types' optional `cause`: with `want_cause`
/// false the returned [`MissingMethod::cause`] is empty and the
/// case-insensitive retry (which only picks the wording) is skipped.
/// `method` and `wrong_type` are the same either way.
#[allow(clippy::too_many_arguments)]
pub(crate) fn missing_method_impl(
    types: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    v: TypeId,
    t: TypeId,
    static_: bool,
    qf: Qualifier<'_>,
    want_cause: bool,
) -> Option<MissingMethod> {
    let tu = t.underlying(types);
    let methods = match types.get(tu) {
        TypeData::Interface(_) => {
            let ts = interface_typeset(types, oarena, parena, tu);
            ts.methods().to_vec()
        }
        _ => return None,
    };
    if methods.is_empty() {
        return None;
    }

    let vu = v.underlying(types);
    let v_iface = matches!(types.get(vu), TypeData::Interface(_));

    let mut state = State::Ok;
    let mut cur_m: Option<ObjectId> = None; // method on T being matched
    let mut cur_f: Option<ObjectId> = None; // method found on V (if any)

    if v_iface {
        let vts = interface_typeset(types, oarena, parena, vu);
        for &m in &methods {
            cur_m = Some(m);
            let name = m.name(oarena).to_string();
            let pkg = m.pkg(oarena);
            match vts.lookup_method(oarena, parena, pkg, &name, false) {
                None => {
                    if !static_ {
                        continue;
                    }
                    state = State::NotFound;
                    break;
                }
                Some((_, f)) => {
                    cur_f = Some(f);
                    let ftyp = f.typ(oarena);
                    let mtyp = m.typ(oarena);
                    if !sig_identical(types, oarena, parena, ftyp, mtyp) {
                        state = State::WrongSig;
                        break;
                    }
                }
            }
        }
    } else {
        for &m in &methods {
            cur_m = Some(m);
            let name = m.name(oarena).to_string();
            let pkg = m.pkg(oarena);
            let res = lookup_field_or_method(types, oarena, parena, v, false, pkg, &name);
            match res {
                LookupResult::Ambiguous { .. } => {
                    state = State::AmbigSel;
                    break;
                }
                LookupResult::PtrRecvRequired => {
                    state = State::PtrRecv;
                    break;
                }
                LookupResult::NotFound => {
                    state = State::NotFound;
                    // Retry case-insensitively for a wrong-name / unexported
                    // candidate (better error message). The states it picks
                    // all map to `wrong_type == false`, so without a cause the
                    // retry cannot change the result.
                    let fold = if want_cause {
                        lookup_field_or_method_fold(
                            types, oarena, parena, v, false, pkg, &name, true,
                        )
                    } else {
                        LookupResult::NotFound
                    };
                    if let LookupResult::Found { obj, .. } = fold {
                        if let Some(f) = as_func(oarena, obj) {
                            cur_f = Some(f);
                            state = State::WrongName;
                            if f.name(oarena) == name {
                                state = State::Unexported;
                            }
                        }
                    }
                    break;
                }
                LookupResult::Found { obj, .. } => match as_func(oarena, obj) {
                    None => {
                        state = State::Field;
                        break;
                    }
                    Some(f) => {
                        cur_f = Some(f);
                        // Free-function path cannot call Checker::obj_decl; see
                        // Checker::ensure_method_sigs for the source-checked case.
                        let ftyp = f.typ(oarena);
                        let mtyp = m.typ(oarena);
                        if !sig_identical(types, oarena, parena, ftyp, mtyp) {
                            state = State::WrongSig;
                            break;
                        }
                    }
                },
            }
        }
    }

    if state == State::Ok {
        return None;
    }

    let m = cur_m.expect("non-ok state must have a current method");
    if !want_cause {
        return Some(MissingMethod {
            method: m,
            wrong_type: matches!(state, State::WrongSig | State::PtrRecv),
            cause: String::new(),
        });
    }
    let m_name = m.name(oarena).to_string();
    // `check.funcString(f, false)`: the method name and its signature
    // without parameter names (`M(int)`).
    let sig_str = |types: &TypeArena, obj: Option<ObjectId>| -> String {
        obj.and_then(|o| o.typ(oarena).map(|s| (o.name(oarena).to_string(), s)))
            .map(|(n, s)| func_string(types, oarena, parena, &n, s, qf))
            .unwrap_or_default()
    };
    let cause = match state {
        // isInterfacePtr(T) cannot hold here (T's underlying is an
        // interface), but keep upstream's order.
        State::NotFound if is_interface_ptr(types, v) || is_interface_ptr(types, t) => {
            let p = if is_interface_ptr(types, v) { v } else { t };
            let ps = type_string(types, oarena, parena, p, qf);
            format!("({})", interface_ptr_error(types, p, &ps))
        }
        State::NotFound => format!("(missing method {})", m_name),
        State::WrongName => format!(
            "(missing method {})\n\t\thave {}\n\t\twant {}",
            m_name,
            sig_str(types, cur_f),
            sig_str(types, Some(m))
        ),
        State::Unexported => format!("(unexported method {})", m_name),
        State::WrongSig => format!(
            "(wrong type for method {})\n\t\thave {}\n\t\twant {}",
            m_name,
            sig_str(types, cur_f),
            sig_str(types, Some(m))
        ),
        State::AmbigSel => format!(
            "(ambiguous selector {}.{})",
            type_string(types, oarena, parena, v, qf),
            m_name
        ),
        State::PtrRecv => format!("(method {} has pointer receiver)", m_name),
        State::Field => format!(
            "({}.{} is a field, not a method)",
            type_string(types, oarena, parena, v, qf),
            m_name
        ),
        State::Ok => unreachable!(),
    };

    Some(MissingMethod {
        method: m,
        wrong_type: matches!(state, State::WrongSig | State::PtrRecv),
        cause,
    })
}

/// Reports whether `v` implements (or, for `constraint`, satisfies) the
/// interface `t`. `Ok(())` on success, `Err(cause)` otherwise.
///
/// Equivalent to `Checker.implements` (`instantiate.go`). The go1.20
/// comparability version gate is deferred (see module docs).
pub fn implements(
    types: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    v: TypeId,
    t: TypeId,
    constraint: bool,
) -> Result<(), String> {
    implements_qf(types, oarena, parena, v, t, constraint, None)
}

/// [`implements`], rendering the types in the cause with `qf` (the
/// checker's qualifier, as `check.sprintf` does).
pub fn implements_qf(
    types: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    v: TypeId,
    t: TypeId,
    constraint: bool,
    qf: Qualifier<'_>,
) -> Result<(), String> {
    implements_impl(types, oarena, parena, v, t, constraint, qf, true)
}

/// [`implements`] for callers that only need the answer — go/types'
/// `Implements`/`Satisfies` call `check.implements(V, T, constraint, nil)`
/// with a nil cause, so no type is ever rendered. Same result as
/// `implements(..).is_ok()` without formatting the failure cause (V9-59:
/// rendering was ~70% of `api_implements` for nilnesserr / errcheck).
pub fn implements_ok(
    types: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    v: TypeId,
    t: TypeId,
    constraint: bool,
) -> bool {
    implements_impl(types, oarena, parena, v, t, constraint, None, false).is_ok()
}

/// Shared body of [`implements_qf`] / [`implements_ok`]. With `want_cause`
/// false every `Err` carries an empty string and nothing that exists only for
/// the message (type strings, `mentions`, the missing-`~` hint) is computed —
/// upstream's `if cause != nil` guards.
#[allow(clippy::too_many_arguments)]
fn implements_impl(
    types: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    v: TypeId,
    t: TypeId,
    constraint: bool,
    qf: Qualifier<'_>,
    want_cause: bool,
) -> Result<(), String> {
    // `fail!(…)` builds the cause only when the caller asked for one.
    macro_rules! fail {
        ($e:expr) => {
            return Err(if want_cause { $e } else { String::new() })
        };
    }
    let ts = |types: &TypeArena, x: TypeId| type_string(types, oarena, parena, x, qf);

    // Go's `under(V)` on a type parameter is `tpar.iface()` — a constraint is
    // *always* an interface there, because a constraint written as a bare type
    // (`type fake[T []float32]`, weaviate's `fakeBatchClientWithRL`) is
    // normalised to `interface{ []float32 }` when the type parameter is
    // declared. guff builds that wrapper lazily, so ask for it here: without
    // it `underlying` hands back the type parameter itself, `V` never looks
    // like an interface, and its type set is never compared — `T does not
    // satisfy dto.Embedding` for a `T` whose only term is one of Embedding's.
    // (`type_param_iface` panics on anything else, so ask first.)
    if crate::predicates::is_type_param(types, v) {
        crate::typeparam::type_param_iface(types, oarena, parena, v);
    }
    if crate::predicates::is_type_param(types, t) {
        crate::typeparam::type_param_iface(types, oarena, parena, t);
    }

    let vu = v.underlying(types);
    let tu = t.underlying(types);
    if !is_valid(types, vu) || !is_valid(types, tu) {
        return Ok(()); // avoid follow-on errors
    }
    // Pointer to an invalid base: avoid follow-on errors.
    if let TypeData::Pointer(_) = types.get(vu) {
        let base = pointer_elem(types, vu);
        let base_u = base.underlying(types);
        if !is_valid(types, base_u) {
            return Ok(());
        }
    }

    let verb = if constraint { "satisfy" } else { "implement" };

    // T's underlying must be an interface.
    if !matches!(types.get(tu), TypeData::Interface(_)) {
        fail!({
            let detail = if is_interface_ptr(types, tu) {
                interface_ptr_error(types, t, &ts(types, t))
            } else {
                format!("{} is not an interface", ts(types, t))
            };
            format!("{} does not {} {} ({})", ts(types, v), verb, ts(types, t), detail)
        });
    }

    let tts = interface_typeset(types, oarena, parena, tu);
    // Every type satisfies the empty interface.
    if tts.is_all() {
        return Ok(());
    }

    // An interface V with an empty type set satisfies any interface.
    let v_iface = matches!(types.get(vu), TypeData::Interface(_));
    let vts = if v_iface {
        Some(interface_typeset(types, oarena, parena, vu))
    } else {
        None
    };
    if let Some(vts) = &vts {
        if vts.is_empty() {
            return Ok(());
        }
    }

    // No type with a non-empty type set satisfies the empty type set.
    if tts.is_empty() {
        fail!(format!("cannot {} {} (empty type set)", verb, ts(types, t)));
    }

    // V must implement T's methods.
    if let Some(mm) = missing_method_impl(types, oarena, parena, v, t, true, qf, want_cause) {
        // `hasAllMethods`: an embedded field of invalid type may have the
        // method, so nothing is said of it.
        if !has_invalid_embedded_fields(types, oarena, v) {
            fail!(format!("{} does not {} {} {}", ts(types, v), verb, ts(types, t), mm.cause));
        }
    }

    // Comparability: if T is comparable, V must be comparable.
    let check_comparability = |types: &mut TypeArena| -> Result<(), String> {
        // `if !Ti.IsComparable() { return true }` — the computed answer, not the
        // `comparable` flag: an interface whose terms are all comparable is
        // comparable even though it never embedded `comparable`.
        let mut tseen = HashSet::default();
        if !crate::predicates::typeset_is_comparable(types, oarena, parena, tu, &mut tseen) {
            return Ok(());
        }
        let mut seen = HashSet::default();
        if comparable_type(types, oarena, parena, v, false, &mut seen).is_ok() {
            return Ok(());
        }
        if constraint {
            let mut seen2 = HashSet::default();
            if comparable_type(types, oarena, parena, v, true, &mut seen2).is_ok() {
                // Needs go1.20, which `Checker::verify_targs` checks.
                return Ok(());
            }
        }
        fail!(format!(
            "{} does not {} comparable",
            type_string(types, oarena, parena, v, qf),
            verb
        ));
    };

    // V must also be in T's type set, if T restricts it.
    if !tts.has_terms() {
        return check_comparability(types);
    }

    if let Some(vts) = &vts {
        // V is an interface: its type set must be a subset of T's.
        if !termlist::subset_of(types, oarena, parena, &vts.terms, &tts.terms) {
            fail!(format!("{} does not {} {}", ts(types, v), verb, ts(types, t)));
        }
        return check_comparability(types);
    }

    // Otherwise V's type must be included in T's type set. While looking,
    // remember the first non-tilde term `t` with `V ∈ ~t` (and `t` its own
    // underlying type) to suggest the missing `~`.
    let mut alt: Option<TypeId> = None;
    let mut included = false;
    for &term in &tts.terms {
        if crate::typeterm::includes(types, oarena, parena, term, v) {
            included = true;
            break;
        }
        // `alt` only feeds the message.
        if want_cause && alt.is_none() {
            if let Some(crate::typeterm::Term { tilde: false, typ: Some(tt) }) = term {
                let ttu = tt.underlying(types);
                if identical(types, oarena, parena, tt, ttu)
                    && crate::typeterm::includes(
                        types,
                        oarena,
                        parena,
                        Some(crate::typeterm::Term::tilde(tt)),
                        v,
                    )
                {
                    alt = Some(tt);
                }
            }
        }
    }
    if !included {
        fail!({
            let detail = if let Some(alt) = alt {
                format!("possibly missing ~ for {} in {}", ts(types, alt), ts(types, t))
            } else if mentions(types, oarena, parena, tu, v) {
                format!(
                    "{} mentions {}, but {} is not in the type set of {}",
                    ts(types, t),
                    ts(types, v),
                    ts(types, v),
                    ts(types, t)
                )
            } else {
                // `check.sprintf` has no case for a termlist, so it falls back to
                // `termlist.String`, which prints each type with a nil qualifier —
                // imported types by their full import path (`example.com/q.T`).
                format!(
                    "{} missing in {}",
                    ts(types, v),
                    termlist_string(types, oarena, parena, &tts.terms)
                )
            };
            format!("{} does not {} {} ({})", ts(types, v), verb, ts(types, t), detail)
        });
    }
    check_comparability(types)
}

/// Reports whether `t` "mentions" `typ` in an (embedded) element or term of
/// `t`, whether or not `typ` is in `t`'s type set. Only for error messages.
///
/// Equivalent to `mentions` (`instantiate.go`): the switch is on `t`'s own
/// type, so a *named* embedded interface is compared with `Identical` rather
/// than searched.
fn mentions(
    types: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    t: TypeId,
    typ: TypeId,
) -> bool {
    match types.get(t) {
        TypeData::Interface(_) => {
            let n = crate::interface::interface_num_embeddeds(types, t);
            (0..n).any(|i| {
                let e = crate::interface::interface_embedded_type(types, t, i);
                mentions(types, oarena, parena, e, typ)
            })
        }
        TypeData::Union(_) => {
            let n = crate::union::union_len(types, t);
            (0..n).any(|i| {
                let e = crate::union::union_term(types, t, i).typ();
                mentions(types, oarena, parena, e, typ)
            })
        }
        _ => identical(types, oarena, parena, t, typ),
    }
}

/// `termlist.String`: terms joined by ` | `, `∅` for the empty list, each
/// type printed with a nil qualifier (`term.String` calls `typ.String()`).
fn termlist_string(
    types: &TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    xl: &termlist::TermList,
) -> String {
    if xl.is_empty() {
        return "∅".to_string();
    }
    let mut out = String::new();
    for (i, x) in xl.iter().enumerate() {
        if i > 0 {
            out.push_str(" | ");
        }
        match x {
            None => out.push('∅'),
            Some(crate::typeterm::Term { typ: None, .. }) => out.push('𝓤'),
            Some(crate::typeterm::Term { tilde, typ: Some(ty) }) => {
                if *tilde {
                    out.push('~');
                }
                out.push_str(&type_string(types, oarena, parena, *ty, None));
            }
        }
    }
    out
}

impl Checker {
    /// Force [`Self::obj_decl`] on every method attached to `v`'s named base
    /// (following a single pointer indirection). Mirrors Go `missingMethod`'s
    /// `objDecl(f)` so interface checks see real signatures even when a
    /// package-level `var _ I = (T)(nil)` appears *before* the method decls.
    pub fn ensure_method_sigs(&mut self, v: TypeId) {
        let mut seen = crate::hash::HashSet::default();
        self.ensure_method_sigs_rec(v, &mut seen);
    }

    /// `ensure_method_sigs`, following embedded fields.
    ///
    /// A method set is not only the type's own methods: `struct{ Multi }`
    /// answers `Reset()` out of `Multi`, and the lookup that finds it needs
    /// `Multi`'s *signatures* resolved just as much as it needs `Wrap`'s.
    /// Stopping at the outer type left promoted methods unresolved, so
    ///
    /// ```go
    /// var _ Resettable = &Wrap{}   // ← checked here
    /// type Wrap struct{ Multi }
    /// type Multi []Base
    /// func (m Multi) Reset() {}    // ← declared here
    /// ```
    ///
    /// failed while the same file with the `var` moved to the bottom passed —
    /// an order dependence, which is the signature of a missing lazy
    /// completion rather than a missing rule. Reduced from kubernetes'
    /// `apimachinery/pkg/api/meta` (483 files → 3, COMPAT-HARDENING §4).
    fn ensure_method_sigs_rec(&mut self, v: TypeId, seen: &mut crate::hash::HashSet<TypeId>) {
        use crate::named::named_origin;
        use crate::r#struct::{struct_field, struct_num_fields};

        let (base, _) = deref(&self.types, v);
        if !seen.insert(base) {
            return;
        }
        let Some(named) = as_named(&self.types, base) else {
            return;
        };
        // Methods live on the origin for instances.
        let origin = named_origin(&self.types, named);
        let n = named_num_methods(&self.types, origin);
        // Collect ids first — `obj_decl` may mutate arenas.
        let methods: Vec<ObjectId> = (0..n).map(|i| named_method(&self.types, origin, i)).collect();
        for m in methods {
            if matches!(self.objects.get(m), ObjectData::Func(_)) {
                self.obj_decl(m);
            }
        }

        // Descend through embedded fields. Snapshot first: `obj_decl` above and
        // the recursion below both mutate the arenas.
        let u = base.underlying(&self.types);
        if !matches!(self.types.get(u), crate::arena::TypeData::Struct(_)) {
            return;
        }
        let embedded: Vec<TypeId> = (0..struct_num_fields(&self.types, u))
            .map(|i| struct_field(&self.types, u, i))
            .filter(|f| match self.objects.get(*f) {
                ObjectData::Var(var) => var.embedded(),
                _ => false,
            })
            .filter_map(|f| f.typ(&self.objects))
            .collect();
        for e in embedded {
            self.ensure_method_sigs_rec(e, seen);
        }
    }

    /// Resolve `v`'s method signatures and, if `v` is a generic instance,
    /// substitute them — everything the free functions below need in place
    /// before they can compare a method set.
    ///
    /// Go needs no such step: `Named.Method(i)` expands lazily, so every reader
    /// of a method set gets substituted signatures whoever asks first. guff
    /// expands eagerly at a call site, which means **every** entry point into an
    /// interface-satisfaction check has to do it. `assignable_to` did; the
    /// assertion path did not, so `x.(S[T])` compared the *origin's* `add` (bound
    /// to `S`'s own `T`) against the interface's substituted one and called the
    /// assertion impossible. Both print as `func(item T, priority int)`, which is
    /// why the resulting error names the same type on both sides of "does not
    /// implement". Found by reducing controller-runtime's priorityqueue
    /// (COMPAT-HARDENING Phase 6).
    ///
    /// Resolution comes first: `expand_instance_methods` copies the origin's
    /// signatures and then refuses to run twice, so expanding before the origin
    /// is resolved would bake unresolved signatures into the instance for good.
    pub(crate) fn prepare_method_set(&mut self, v: TypeId) {
        self.ensure_method_sigs(v);
        self.expand_instance_methods(v);
    }

    /// See the free [`missing_method`].
    pub fn missing_method(&mut self, v: TypeId, t: TypeId, static_: bool) -> Option<MissingMethod> {
        self.prepare_method_set(v);
        let cur = self.pkg;
        let qf = move |pkg, parena: &PackageArena| crate::format::qualifier(cur, pkg, parena);
        missing_method(
            &mut self.types,
            &self.objects,
            &self.packages,
            v,
            t,
            static_,
            Some(&qf),
        )
    }

    /// See the free [`implements`].
    pub fn implements(&mut self, v: TypeId, t: TypeId, constraint: bool) -> Result<(), String> {
        self.prepare_method_set(v);
        let cur = self.pkg;
        let qf = move |pkg, parena: &PackageArena| crate::format::qualifier(cur, pkg, parena);
        implements_qf(
            &mut self.types,
            &self.objects,
            &self.packages,
            v,
            t,
            constraint,
            Some(&qf),
        )
    }

    /// Boolean wrapper: does `v` implement interface `t` (non-constraint)?
    pub fn implements_bool(&mut self, v: TypeId, t: TypeId) -> bool {
        self.prepare_method_set(v);
        implements_ok(&mut self.types, &self.objects, &self.packages, v, t, false)
    }

    /// Reports whether every method of `t` is present on `v`. Used to avoid
    /// follow-on errors due to incorrect types.
    ///
    /// Equivalent to `Checker.hasAllMethods` (with `equivalent = Identical`,
    /// which is what `missing_method` already uses). Returns `Ok(())` when all
    /// methods are present, `Err(cause)` otherwise.
    pub fn has_all_methods(&mut self, v: TypeId, t: TypeId, static_: bool) -> Result<(), String> {
        // We don't know anything about an invalid V — assume it implements T.
        if !is_valid(&self.types, v) {
            return Ok(());
        }
        self.prepare_method_set(v);
        let cur = self.pkg;
        let qf = move |pkg, parena: &PackageArena| crate::format::qualifier(cur, pkg, parena);
        match missing_method(
            &mut self.types,
            &self.objects,
            &self.packages,
            v,
            t,
            static_,
            Some(&qf),
        ) {
            None => Ok(()),
            Some(mm) => {
                // An invalid embedded field could hide the method — assume present.
                if has_invalid_embedded_fields(&self.types, &self.objects, v) {
                    Ok(())
                } else {
                    Err(mm.cause)
                }
            }
        }
    }

    /// Populate the method list of the generic *instance* reachable from `v`
    /// (after one optional pointer dereference) with copies of the origin's
    /// methods whose signatures are instantiated with the instance's type
    /// arguments. Idempotent (skips an instance that already has methods) and a
    /// no-op for non-instances.
    ///
    /// This is Go's lazy `Named.Method(i)` / `expandMethod`, driven from the
    /// `Checker` where `&mut` access to all arenas (and the `Context`) is
    /// available. Doing it here — at the point an instance is checked for
    /// interface satisfaction — guarantees the origin's method signatures are
    /// already resolved (unlike expanding eagerly at instantiation time, which
    /// can precede method-signature resolution for struct-field instances).
    /// Once populated, `named_lookup_method` finds the substituted methods
    /// directly, so `missing_method` compares the instantiated signatures.
    ///
    /// Follows embedded fields, for the same reason `ensure_method_sigs_rec`
    /// does: a method set is not only the type's own methods. The instance may
    /// sit one struct down,
    ///
    /// ```go
    /// type Client[T any] struct{ name string }
    /// func (c *Client[T]) Get(name string) (T, error) { ... }
    /// type noCtor struct{ *Client[*Route] }
    /// var _ OnlyGet = &noCtor{}   // ← checked here
    /// ```
    ///
    /// and `noCtor` itself is not an instance, so stopping at it left
    /// `Client[*Route]` unexpanded. `lookup_field_or_method` then promoted
    /// `Get` out of the *origin* — signature `func(string) (T, error)`, with
    /// `T` still `Client`'s own type parameter — and comparing that against
    /// `Get(string) (*Route, error)` reported a wrong signature. As with
    /// `ensure_method_sigs_rec`, the tell was an order dependence: any
    /// expression elsewhere in the package that forced an interface check on
    /// `*Client[*Route]` itself (`NewClient[*Route]("r")`,
    /// `(*Client[*Route])(nil)`) expanded the shared instance and made the
    /// whole package pass, while `var _ *Client[*Route]` — a type context, no
    /// interface check — did not. The k8s generated clients
    /// (`gentype.ClientWithListAndApply[...]` embedded in a wrapper struct)
    /// are this shape: traefik, argo-cd and prometheus, 5 ill-typed packages.
    pub fn expand_instance_methods(&mut self, v: TypeId) {
        let mut seen = crate::hash::HashSet::default();
        self.expand_instance_methods_rec(v, &mut seen);
    }

    /// `expand_instance_methods`, following embedded fields.
    fn expand_instance_methods_rec(&mut self, v: TypeId, seen: &mut crate::hash::HashSet<TypeId>) {
        let (base, _) = deref(&self.types, v);
        if !seen.insert(base) {
            return;
        }
        if let Some(named) = as_named(&self.types, base) {
            self.expand_one_instance(named);
        }

        // Descend through embedded fields. Snapshot first: the expansion above
        // and the recursion below both mutate the arenas.
        let u = base.underlying(&self.types);
        if !matches!(self.types.get(u), crate::arena::TypeData::Struct(_)) {
            return;
        }
        let embedded: Vec<TypeId> = (0..crate::r#struct::struct_num_fields(&self.types, u))
            .map(|i| crate::r#struct::struct_field(&self.types, u, i))
            .filter(|f| match self.objects.get(*f) {
                ObjectData::Var(var) => var.embedded(),
                _ => false,
            })
            .filter_map(|f| f.typ(&self.objects))
            .collect();
        for e in embedded {
            self.expand_instance_methods_rec(e, seen);
        }
    }

    /// Expand `named`'s own method list, if it is a not-yet-expanded instance.
    /// No-op otherwise.
    fn expand_one_instance(&mut self, named: TypeId) {
        if crate::named::named_type_args(&self.types, named).is_none()
            || crate::named::named_num_methods(&self.types, named) > 0
        {
            return; // not an instance, or already expanded
        }
        // Force each origin method's signature to be resolved before reading
        // it, so we never capture an unresolved (placeholder) signature (Go's
        // `Named.resolve` fully resolves the origin first). Matches the
        // `obj_decl` the selector runs on a found method.
        let origin = crate::named::named_origin(&self.types, named);
        for i in 0..crate::named::named_num_methods(&self.types, origin) {
            let om = crate::named::named_method(&self.types, origin, i);
            if matches!(self.objects.get(om), ObjectData::Func(_)) {
                self.obj_decl(om);
            }
        }
        expand_instance_methods_resolved(&mut self.types, &mut self.objects, &mut self.ctxt, named);
    }

    /// Reports whether a value of type `v` can be asserted to have type `t`.
    /// The underlying type of `v` must be an interface.
    ///
    /// Equivalent to `Checker.assertableTo` (`lookup.go`). If `t` is an
    /// interface, no static check is required (the dynamic type is what is
    /// asserted). Otherwise `t` must have all of `v`'s methods.
    pub fn assertable_to(&mut self, v: TypeId, t: TypeId) -> Result<(), String> {
        // Go's `IsInterface(T)` reads `under(T)`, which for a type parameter is
        // `tpar.iface()` — always an interface. A constraint written as a bare
        // type (`func f[R t1]()`, `[R *t1]`) is only wrapped in its implicit
        // `interface{ t1 }` lazily here, so build the wrapper first: without
        // it `underlying` hands back the type parameter itself, `case R:` in
        // a type switch was reported as "impossible type switch case", and
        // the whole package went ill-typed (exhaustive then reported nothing).
        if crate::predicates::is_type_param(&self.types, t) {
            let tp = crate::alias::unalias_readonly(&self.types, t);
            crate::typeparam::type_param_iface(&mut self.types, &self.objects, &self.packages, tp);
        }
        // No static check required if T is an interface.
        if is_interface(&self.types, t) {
            return Ok(());
        }
        // TODO(gri, upstream): fix this for generalized interfaces.
        self.has_all_methods(t, v, false)
    }

    /// Check the type assertion `x.(T)`. The type of `x` must be an interface.
    ///
    /// Equivalent to `Checker.typeAssertion` (`expr.go`). Reports an
    /// `ImpossibleAssert` error at `e` when the assertion can never succeed:
    /// `e` is the whole `x.(T)` expression, or for a type switch the case's
    /// type expression. The cause already carries its parentheses.
    pub fn type_assertion(&mut self, e: &Expr, x: &Operand, t: TypeId, type_switch: bool) {
        let v = x.typ.unwrap_or_else(|| self.invalid_type());
        let cause = match self.assertable_to(v, t) {
            Ok(()) => return, // success
            Err(c) => c,
        };
        let (es, ts) = (expr_string(e), self.type_str(t));
        let msg = if type_switch {
            format!(
                "impossible type switch case: {}\n\t{} cannot have dynamic type {} {}",
                es,
                self.operand_string_of(x),
                ts,
                cause
            )
        } else {
            format!(
                "impossible type assertion: {}\n\t{} does not implement {} {}",
                es,
                ts,
                self.type_str(v),
                cause
            )
        };
        self.error(crate::util::start_pos(e).0 as u32, Code::ImpossibleAssert, msg);
    }
}

/// Populate the method list of generic instance `named` with copies of its
/// origin's methods whose signatures are instantiated with the instance's type
/// arguments — Go's lazy `Named.Method(i)` / `expandMethod`. No-op for a
/// non-instance or an instance that already has methods.
///
/// Unlike [`Checker::expand_instance_methods`] this does not resolve the
/// origin's method signatures first, so it is for use once checking is done
/// (go/ssa reads `types.NewMethodSet`, which always sees the expanded copies).
/// The checker only expands an instance it checks against an interface with
/// methods; one that is only a field type, or is converted to `any`, keeps an
/// empty list, and a method set read from it was empty.
pub fn expand_instance_methods_resolved(
    types: &mut crate::arena::TypeArena,
    objects: &mut crate::arena::ObjectArena,
    ctxt: &mut crate::context::Context,
    named: TypeId,
) {
    let targs: Vec<TypeId> = match crate::named::named_type_args(types, named) {
        Some(list) => list.list().to_vec(),
        None => return, // not an instance
    };
    if crate::named::named_num_methods(types, named) > 0 {
        return; // already expanded
    }
    let origin = crate::named::named_origin(types, named);
    // `expandUnderlying` records the instance before substituting, so a
    // method signature that mentions `G[A]` itself maps back to `named`
    // instead of minting a second, distinct `G[A]`.
    ctxt.update(origin, targs.clone(), named);
    let n = crate::named::named_num_methods(types, origin);
    for i in 0..n {
        let om = crate::named::named_method(types, origin, i);
        let expanded = expand_one_method(types, objects, ctxt, named, om, &targs);
        crate::named::push_method(types, named, expanded);
    }
}

/// The signature origin method `om` has as a method of generic instance
/// `inst` — what `expandMethod` gives `Named.Method(i)` — without adding the
/// expanded copy to `inst`'s method list. `None` when `inst` is not an
/// instance or `om` has no receiver type parameters to substitute.
///
/// For go/ssa's `createInstance` of a method whose instance the checker never
/// expanded (`S[int]{}.m()` with no interface check): the instance function
/// keeps `om` as its object, which every pass's object arena knows, while its
/// signature is the instance's (`func() []int`, not `func() []T`).
pub fn instance_method_signature(
    types: &mut crate::arena::TypeArena,
    objects: &mut crate::arena::ObjectArena,
    ctxt: &mut crate::context::Context,
    inst: TypeId,
    om: ObjectId,
) -> Option<TypeId> {
    let targs: Vec<TypeId> = crate::named::named_type_args(types, inst)?.list().to_vec();
    let origin = crate::named::named_origin(types, inst);
    ctxt.update(origin, targs.clone(), inst);
    expand_method_signature(types, objects, ctxt, inst, om, &targs)
}

/// Instantiate origin method `om` for instance `inst` with type arguments
/// `targs`, substituting the method's receiver type parameters. Returns a
/// fresh `Func` with the substituted signature, or `om` unchanged when there
/// is nothing to substitute.
fn expand_one_method(
    types: &mut crate::arena::TypeArena,
    objects: &mut crate::arena::ObjectArena,
    ctxt: &mut crate::context::Context,
    inst: TypeId,
    om: ObjectId,
    targs: &[TypeId],
) -> ObjectId {
    let Some(new_sig) = expand_method_signature(types, objects, ctxt, inst, om, targs) else {
        return om;
    };
    let name = om.name(objects).to_string();
    let new_m = crate::object::func::new_func(objects, name, Some(new_sig));
    if let Some(pkg) = om.pkg(objects) {
        new_m.set_pkg(objects, pkg);
    }
    // `expandMethod`: the copy sits at the declared method's position and
    // its Origin is that method. Without it a consumer holding the copy —
    // printf's `LookupFieldOrMethod(gen[int], "Logf")` — could not find
    // the declaration its facts are recorded against.
    let pos = om.pos(objects);
    new_m.set_pos(objects, pos);
    let origin = crate::object::func::func_origin(objects, om);
    if let ObjectData::Func(f) = objects.get_mut(new_m) {
        f.set_origin(origin);
    }
    new_m
}

/// [`expand_one_method`]'s signature: `om`'s with the receiver type
/// parameters substituted and the receiver re-typed to `inst`.
fn expand_method_signature(
    types: &mut crate::arena::TypeArena,
    objects: &mut crate::arena::ObjectArena,
    ctxt: &mut crate::context::Context,
    inst: TypeId,
    om: ObjectId,
    targs: &[TypeId],
) -> Option<TypeId> {
    let sig = om.typ(objects)?;
    let rparams: Vec<TypeId> =
        crate::signature::signature_recv_type_params(types, sig)?.list().to_vec();
    if rparams.is_empty() || rparams.len() != targs.len() {
        return None;
    }
    let smap = crate::subst::make_subst_map(&rparams, targs);
    let subst_sig = crate::subst::subst(types, objects, &smap, Some(inst), ctxt, sig);
    // `expandMethod`: the receiver is re-typed to the instance (`*G[A]` for a
    // pointer receiver) and the receiver type parameters dropped; `subst`
    // leaves the receiver as the origin's `G[T]`, whose type arguments are
    // what go/ssa's `receiverTypeArgs` reads.
    let orig_recv = crate::signature::signature_recv(types, sig)?;
    let recv_typ = match orig_recv.typ(objects).map(|t| types.get(t)) {
        Some(TypeData::Pointer(_)) => crate::pointer::new_pointer(types, inst),
        _ => inst,
    };
    let recv_name = orig_recv.name(objects).to_string();
    let recv = crate::object::var::new_param(objects, recv_name, recv_typ);
    if let Some(pkg) = orig_recv.pkg(objects) {
        recv.set_pkg(objects, pkg);
    }
    let recv_pos = orig_recv.pos(objects);
    recv.set_pos(objects, recv_pos);
    crate::object::var::set_var_origin(objects, recv, orig_recv);
    let (params, results, variadic, tparams) = match types.get(subst_sig) {
        TypeData::Signature(s) => (s.params(), s.results(), s.variadic(), s.tparams.clone()),
        _ => return None,
    };
    Some(crate::signature::new_generic_signature_type(
        types,
        Some(recv),
        None,
        tparams,
        params,
        results,
        variadic,
    ))
}
