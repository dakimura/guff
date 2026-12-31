//! Port of the `Checker.interfaceType` builder from `go/types/interface.go`
//! (`cmd/compile/internal/types2/interface.go`).
//!
//! **Chunk 33b**: builds an `Interface` type from an `interface { ... }` type
//! expression — explicit methods plus embedded elements (interfaces, and
//! `~T`/`A | B` type-constraint unions). Wired into [`Checker::typ`] so
//! interface type expressions and `type T interface{...}` resolve.
//!
//! ## Deferrals (chunk-33b, see §8)
//!
//! - method type-parameter rejection and `Info` recording are omitted.
//!
//! `def`-based receiver naming is *not* deferred, but it is spelled differently:
//! Go threads `def` into `interfaceType` and names the receiver up front, while
//! here the interface is built with itself as the receiver and `Checker.typeDecl`
//! re-points it at the named type (`interface_repoint_method_receivers`).

use guff::ast::{Expr, InterfaceType};
use guff::token::Token;
use guff_types_errors::Code;

use crate::arena::TypeData;
use crate::check::Checker;
use crate::interface::{interface_compute_typeset, new_interface_type};
use crate::object::func::new_func;
use crate::exprstring::expr_string;
use crate::interface::interface_typeset;
use crate::predicates::{identical, is_interface, is_type_param, is_valid};
use crate::typeset::sort_methods;
use crate::typestring::type_string;
use crate::typeterm::{disjoint, Term as TTerm};
use crate::union::{new_term, new_union};
use crate::version::go1_18;
use crate::{ObjectId, TypeId};

impl Checker {
    /// Build an `Interface` type from an `interface { ... }` type expression.
    ///
    /// Equivalent to `Checker.interfaceType` (minus the deferrals above).
    pub fn interface_type(&mut self, e: &InterfaceType) -> TypeId {
        let mut methods: Vec<ObjectId> = Vec::new();
        let mut embeddeds: Vec<TypeId> = Vec::new();
        let mut embed_pos: Vec<u32> = Vec::new();

        for f in &e.methods.list {
            if f.names.is_empty() {
                // Embedded element: an interface, or a type-constraint union.
                if let Some(te) = &f.ty {
                    let emb = self.parse_interface_embedded(te);
                    embeddeds.push(emb);
                    embed_pos.push(crate::util::start_pos(crate::stmt::unparen(te)).0 as u32);
                }
                continue;
            }

            // Named method.
            let name = &f.names[0];
            if name.name == "_" {
                self.error(
                    name.pos().0 as u32,
                    Code::BlankIfaceMethod,
                    "methods must have a unique non-blank name",
                );
                continue;
            }
            let typ = match &f.ty {
                Some(t) => self.typ(t),
                None => continue,
            };
            if !matches!(self.types.get(typ), TypeData::Signature(_)) {
                if is_valid(&self.types, typ) {
                    self.error(
                        f.ty.as_ref().map(|t| t.pos().0 as u32).unwrap_or(0),
                        Code::InvalidSyntaxTree,
                        "is not a method signature",
                    );
                }
                continue;
            }
            let m = new_func(&mut self.objects, name.name.clone(), Some(typ));
            // `NewFunc(name.Pos(), ..)`: predeclared v0.3.0 reports a method
            // at `obj.Pos()`, so without it every one landed on 0:0.
            m.set_pos(&mut self.objects, name.pos().0 as u32);
            // `check.recordDef(name, m)` in go/types' `interface.go`. Without
            // it an interface method's declaring identifier is absent from
            // `Info.Defs`, so anything that starts from `Defs` cannot see the
            // method at all.
            self.record_def(name, Some(m));
            m.set_pkg(&mut self.objects, self.pkg);
            methods.push(m);
        }

        // `sortMethods`, which shows wherever the interface is printed. The
        // embedded elements keep their source order, as in go/types.
        sort_methods(&mut methods, &self.objects, &self.packages);
        let embedded: Vec<(u32, TypeId)> = embed_pos.into_iter().zip(embeddeds.iter().copied()).collect();
        let iface = new_interface_type(&mut self.types, methods, embeddeds);
        // Give each method a receiver of the interface itself. A `type T
        // interface{…}` declaration re-points them at the named type once its
        // underlying is set (`Checker.typeDecl`), which is what Go's `def`
        // argument to `interfaceType` does; that back-fill is a no-op for an
        // interface literal, which keeps the interface as its own receiver.
        crate::interface::interface_set_method_receivers(
            &mut self.types,
            &mut self.objects,
            iface,
            iface,
        );
        // Compute the type set in a delayed action, exactly like Go's
        // `Checker.interfaceType`. Computing it here instead would cache a
        // method set built from embedded named types whose underlying is not
        // resolved yet — every interface declared while we are still inside
        // another interface's declaration cycle would silently lose the
        // methods promoted from its embedded interfaces. The type set is also
        // computed lazily on demand (lookup, assignability), so nothing
        // depends on it being ready before the delayed queue drains.
        self.later(move |check| {
            check.verify_embedded(iface, &embedded);
            interface_compute_typeset(&mut check.types, &check.objects, &check.packages, iface);
            check.report_duplicate_methods(iface, &embedded);
        });
        iface
    }

    /// Report the methods `iface` has twice: declared twice, or brought in by
    /// an embedded interface with another signature (before go1.14, with the
    /// same one too).
    ///
    /// Equivalent to the errors of `addMethod` in `computeInterfaceTypeSet`.
    /// go/types reports them when the type set is first computed, guff in the
    /// delayed action of the interface, so the order can differ. An instance
    /// of a generic interface is not looked at: its methods clash where those
    /// of the generic one do. The compiler repeats the errors for each
    /// instance, which shows when there are two or more.
    fn report_duplicate_methods(&mut self, iface: TypeId, embedded: &[(u32, TypeId)]) {
        fn method_set(types: &crate::arena::TypeArena, t: TypeId) -> &[ObjectId] {
            match types.get(t.underlying(types)) {
                TypeData::Interface(i) => i.cached_typeset().map(|ts| ts.methods()).unwrap_or_default(),
                _ => &[],
            }
        }
        let TypeData::Interface(i) = self.types.get(iface) else {
            return;
        };
        // Nearly always every method is there once.
        let from_embedded: usize = embedded.iter().map(|&(_, t)| method_set(&self.types, t).len()).sum();
        if i.num_explicit_methods() + from_embedded == method_set(&self.types, iface).len() {
            return;
        }
        let explicit: Vec<ObjectId> = (0..i.num_explicit_methods()).map(|k| i.explicit_method(k)).collect();
        let sets: Vec<Vec<ObjectId>> = embedded.iter().map(|&(_, t)| method_set(&self.types, t).to_vec()).collect();

        let mut seen: crate::hash::HashMap<String, (ObjectId, u32)> = Default::default();
        for m in explicit {
            let pos = m.pos(&self.objects);
            match seen.entry(m.id(&self.objects, &self.packages)) {
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert((m, pos));
                }
                std::collections::hash_map::Entry::Occupied(e) => {
                    let other_pos = e.get().1;
                    self.duplicate_method(m, pos, other_pos);
                }
            }
        }
        let overlap_ok = self.allow_version(&crate::version::go1_14());
        let constraints_ok = self.allow_version(&go1_18());
        for (&(pos, typ), methods) in embedded.iter().zip(sets) {
            // Refused by `verify_embedded`.
            if !constraints_ok && !methods.is_empty() && self.is_imported_constraint(typ) {
                continue;
            }
            for m in methods {
                match seen.entry(m.id(&self.objects, &self.packages)) {
                    std::collections::hash_map::Entry::Vacant(e) => {
                        e.insert((m, pos));
                    }
                    std::collections::hash_map::Entry::Occupied(e) => {
                        let (other, other_pos) = *e.get();
                        if overlap_ok && m == other {
                            continue;
                        }
                        // Signatures are compared after all types are computed
                        // (go.dev/issue/33656).
                        self.later(move |c| {
                            let same = overlap_ok
                                && match (m.typ(&c.objects), other.typ(&c.objects)) {
                                    (Some(x), Some(y)) => {
                                        crate::predicates::identical(&mut c.types, &c.objects, &c.packages, x, y)
                                    }
                                    _ => true,
                                };
                            if !same {
                                c.duplicate_method(m, pos, other_pos);
                            }
                        });
                    }
                }
            }
        }
    }

    fn duplicate_method(&mut self, m: ObjectId, pos: u32, other_pos: u32) {
        let name = m.name(&self.objects);
        let head = format!("duplicate method {name}");
        let part = format!("other declaration of method {name}");
        self.error_with_parts(pos, Code::DuplicateDecl, head, &[(other_pos, part)]);
    }

    /// Embedding anything but an ordinary interface needs go1.18. A refused
    /// element is reported and left out of `iface`'s type set.
    ///
    /// Equivalent to the version checks of `computeInterfaceTypeSet`.
    fn verify_embedded(&mut self, iface: TypeId, embedded: &[(u32, TypeId)]) {
        if self.allow_version(&go1_18()) {
            return;
        }
        let mut allowed = Vec::with_capacity(embedded.len());
        for &(pos, typ) in embedded {
            let u = typ.underlying(&self.types);
            let imported_constraint = self.is_imported_constraint(typ);
            let what = match self.types.get(u) {
                TypeData::Interface(_) if imported_constraint => "constraint interface",
                TypeData::Union(_) => "interface element",
                TypeData::Interface(_) => {
                    allowed.push(typ);
                    continue;
                }
                _ if !is_valid(&self.types, u) => continue,
                _ => "non-interface type",
            };
            let msg = format!("embedding {what} {}", self.type_str(typ));
            self.version_errorf(pos, &go1_18(), msg);
        }
        if allowed.len() == embedded.len() {
            return;
        }
        // The type itself keeps the element: that is how it prints.
        if let TypeData::Interface(i) = self.types.get_mut(iface) {
            i.tset = None;
            let all = std::mem::replace(&mut i.embeddeds, allowed);
            interface_compute_typeset(&mut self.types, &self.objects, &self.packages, iface);
            if let TypeData::Interface(i) = self.types.get_mut(iface) {
                i.embeddeds = all;
            }
        }
    }

    /// Whether `typ` is another package's constraint interface. One of this
    /// package was reported where it is declared.
    ///
    /// Equivalent to `Checker.isImportedConstraint`.
    pub(crate) fn is_imported_constraint(&mut self, typ: TypeId) -> bool {
        let TypeData::Named(n) = self.types.get(crate::alias::unalias_readonly(&self.types, typ)) else {
            return false;
        };
        let pkg = n.obj().pkg(&self.objects);
        if pkg.is_none() || pkg == Some(self.pkg) {
            return false;
        }
        let u = typ.underlying(&self.types);
        matches!(self.types.get(u), TypeData::Interface(_))
            && !interface_typeset(&mut self.types, &self.objects, &self.packages, u).is_method_set()
    }

    /// Parse an embedded interface element: a plain type, or a type-constraint
    /// union `~T | U | ...`. A single non-`~` term yields that type directly;
    /// otherwise a `Union` is built, and the validity of its terms is checked
    /// later (once the term types are set up).
    ///
    /// Equivalent to `parseUnion` (union.go). Not ported: the
    /// `recordTypeAndValue` calls for the `|` binary expressions and `~T`
    /// terms (nothing reads them).
    fn parse_interface_embedded(&mut self, e: &Expr) -> TypeId {
        let mut tlist: Vec<UnionTermExpr<'_>> = Vec::new();
        collect_union_terms(e, &mut tlist);

        let n = tlist.len();
        let mut terms: Vec<(bool, TypeId)> = Vec::with_capacity(n.min(MAX_TERM_COUNT));
        // `isValid(u)` in go/types: false once the term limit was exceeded
        // (`u = Typ[Invalid]`), so the limit is reported only once.
        let mut valid = true;
        for x in &tlist {
            let (tilde, typ) = self.parse_tilde(x);
            if n == 1 && !tilde {
                // Single type. All relevant checks were done in parse_tilde.
                return typ;
            }
            if terms.len() >= MAX_TERM_COUNT {
                if valid {
                    self.error(
                        x.full.pos().0 as u32,
                        Code::InvalidUnion,
                        format!(
                            "cannot handle more than {} union terms (implementation limitation)",
                            MAX_TERM_COUNT
                        ),
                    );
                    valid = false;
                }
            } else {
                terms.push((tilde, typ));
            }
        }

        if !valid {
            return self.invalid_type();
        }

        let union_terms = terms.iter().map(|&(tilde, t)| new_term(tilde, t)).collect();
        let u = new_union(&mut self.types, union_terms);

        // Check validity of terms. Done later because it requires the term
        // types to be set up. Quadratic, but unions tend to be short.
        let positions: Vec<u32> = tlist.iter().map(|x| x.full.pos().0 as u32).collect();
        self.later(move |check| check.check_union_terms(&terms, &positions));

        u
    }

    /// The `later` part of `parseUnion`: reject `~` on interfaces and on
    /// types that are not their own underlying type, interfaces with methods
    /// or `comparable` in a union, and overlapping (non-disjoint) terms.
    fn check_union_terms(&mut self, terms: &[(bool, TypeId)], positions: &[u32]) {
        for (i, &(tilde, typ)) in terms.iter().enumerate() {
            if !is_valid(&self.types, typ) {
                continue;
            }
            let pos = positions[i];
            let u = typ.underlying(&self.types);
            let f = matches!(self.types.get(u), TypeData::Interface(_));
            if tilde {
                if f {
                    let msg = format!("invalid use of ~ ({} is an interface)", self.type_str(typ));
                    self.error(pos, Code::InvalidUnion, msg);
                    continue; // don't report another error for t
                }
                if !identical(&mut self.types, &self.objects, &self.packages, u, typ) {
                    let msg = format!(
                        "invalid use of ~ (underlying type of {} is {})",
                        self.type_str(typ),
                        self.type_str(u)
                    );
                    self.error(pos, Code::InvalidUnion, msg);
                    continue;
                }
            }

            // Stand-alone embedded interfaces are handled by the single-type
            // case in parse_interface_embedded; `~` on interfaces is excluded
            // above. Here there are at least two syntactic terms.
            if f {
                let tset = interface_typeset(&mut self.types, &self.objects, &self.packages, u);
                // `%s` of a `*Term` is `Term.String()`: no qualifier.
                let ts = || self.term_string(tilde, typ);
                if tset.num_methods() != 0 {
                    let t = ts();
                    let msg = format!("cannot use {} in union ({} contains methods)", t, t);
                    self.error(pos, Code::InvalidUnion, msg);
                } else if typ == self.universe_comparable {
                    self.error(pos, Code::InvalidUnion, "cannot use comparable in union");
                } else if tset.comparable() {
                    let t = ts();
                    let msg = format!("cannot use {} in union ({} embeds comparable)", t, t);
                    self.error(pos, Code::InvalidUnion, msg);
                }
                continue; // interface terms are not subject to the no-overlap rule
            }

            // Report overlapping (non-disjoint) terms such as a|a, a|~a,
            // ~a|~a, and ~a|A (where under(A) == a). A soft error in go/types,
            // which only matters to an `Error` callback; collected the same.
            if let Some(j) = self.overlapping_term(&terms[..i], tilde, typ) {
                let msg = format!(
                    "overlapping terms {} and {}",
                    self.term_string(tilde, typ),
                    self.term_string(terms[j].0, terms[j].1)
                );
                self.error(pos, Code::InvalidUnion, msg);
            }
        }
    }

    /// The index of the term in `terms` that overlaps (is not disjoint from)
    /// the non-interface term `(tilde, typ)`; terms with an interface type are
    /// ignored.
    ///
    /// Equivalent to `overlappingTerm`.
    fn overlapping_term(&mut self, terms: &[(bool, TypeId)], tilde: bool, typ: TypeId) -> Option<usize> {
        let y = TTerm { tilde, typ: Some(typ) };
        for (i, &(xt, xtyp)) in terms.iter().enumerate() {
            if is_interface(&self.types, xtyp) {
                continue;
            }
            let x = TTerm { tilde: xt, typ: Some(xtyp) };
            if !disjoint(&mut self.types, &self.objects, &self.packages, Some(x), Some(y)) {
                return Some(i);
            }
        }
        None
    }

    /// `Term.String()`: `~` for a tilde term, then the type rendered without
    /// a qualifier (full package paths), as `fmt`'s `%s` does for a `*Term`
    /// argument (`Checker.sprintf` has no case for it).
    fn term_string(&self, tilde: bool, typ: TypeId) -> String {
        let s = type_string(&self.types, &self.objects, &self.packages, typ, None);
        if tilde {
            format!("~{}", s)
        } else {
            s
        }
    }

    /// Evaluate one union term, rejecting a type parameter as a term
    /// (go.dev/issue/47127); such a term becomes `Typ[Invalid]`.
    ///
    /// Equivalent to `parseTilde`.
    fn parse_tilde(&mut self, x: &UnionTermExpr<'_>) -> (bool, TypeId) {
        let mut typ = self.typ(x.typ);
        if is_type_param(&self.types, typ) {
            let pos = x.typ.pos().0 as u32;
            if x.tilde {
                let msg = format!(
                    "type in term {} cannot be a type parameter",
                    expr_string(x.full)
                );
                self.error(pos, Code::MisplacedTypeParam, msg);
            } else {
                self.error(pos, Code::MisplacedTypeParam, "term cannot be a type parameter");
            }
            typ = self.invalid_type();
        }
        (x.tilde, typ)
    }
}

/// Avoid excessive type-checking times due to quadratic termlist operations.
///
/// Equivalent to `maxTermCount`.
const MAX_TERM_COUNT: usize = 100;

/// One leaf of a union expression: the whole term (`~T`, the error position
/// of the term checks) and its type expression (`T`).
struct UnionTermExpr<'a> {
    tilde: bool,
    typ: &'a Expr,
    full: &'a Expr,
}

/// Collect the `|`-separated terms of a type-constraint element, recording for
/// each whether it carried a leading `~`.
///
/// Equivalent to `flattenUnion` (the leaf list `tlist`).
fn collect_union_terms<'a>(e: &'a Expr, out: &mut Vec<UnionTermExpr<'a>>) {
    match e {
        Expr::BinaryExpr(b) if b.op == Token::OR => {
            collect_union_terms(&b.x, out);
            collect_union_terms(&b.y, out);
        }
        Expr::UnaryExpr(u) if u.op == Token::TILDE => out.push(UnionTermExpr {
            tilde: true,
            typ: &u.x,
            full: e,
        }),
        other => out.push(UnionTermExpr {
            tilde: false,
            typ: other,
            full: other,
        }),
    }
}
