//! Port of literal type-checking from `go/types/literals.go`
//! (`cmd/compile/internal/types2/literals.go`).
//!
//! **Chunk 31a**: function literals ([`Checker::func_lit`]). The signature is
//! built via [`Checker::func_type`] (chunk 24) — *not* `Checker::typ`, since
//! type-expression checking of `func(...)` types is still deferred (chunk 21) —
//! and the body is checked later via [`Checker::func_body`] (chunk 30e), the
//! same machinery used for named function declarations.
//!
//! Composite literals ([`Checker::composite_lit`]) land in 31b.
//!
//! ## Deferrals (chunk-31a, see §8)
//!
//! - `langCompat` (go1.13 numeric-literal version gate) and `basicLit`'s
//!   overflow recheck are handled in `expr.rs` (chunk 25b), not here.
//! - `describef` (Trace bookkeeping) and `Info` recording are omitted.

use crate::hash::{HashMap, HashSet};

use guff::ast::{CompositeLit, Expr, FuncLit};
use guff_constant::{Kind as ConstKind, Value};
use guff_types_errors::Code;

use crate::arena::TypeData;
use crate::array::new_array;
use crate::array::{array_elem, array_len};
use crate::check::Checker;
use crate::lookup::deref;
use crate::map::{map_elem, map_key};
use crate::operand::{Operand, OperandMode};
use crate::predicates::{identical, is_non_type_param_interface, is_valid};
use crate::r#struct::{struct_field, struct_num_fields};
use crate::slice::slice_elem;
use crate::under::common_under;
use crate::TypeId;

/// A hashable key derived from a constant map-literal key, mirroring Go's
/// `keyVal`. Unlike switch's `goVal`, every representable constant yields a key
/// (bool and complex included), and values are normalised complex→float→int so
/// that e.g. `1`, `1.0`, and `1.0+0i` collide as the same key.
#[derive(PartialEq, Eq, Hash)]
enum MapKey {
    Int(i64),
    Uint(u64),
    Float(u64),        // f64 bit pattern
    Complex(u64, u64), // (real bits, imag bits)
    // Bytes, not text: `"\xff"` and `"ÿ"` are distinct Go strings and so
    // must be distinct keys.
    Str(Vec<u8>),
    Bool(bool),
}

/// Equivalent to Go's `keyVal(constant.Value) any`. Returns `None` only for an
/// `Unknown` (non-representable) constant, which disables dedup for that key.
fn key_val(val: &Value) -> Option<MapKey> {
    let mut x = val.clone();
    // Complex: collapse to a real value when the imaginary part is zero.
    if x.kind() == ConstKind::Complex {
        let f = guff_constant::to_float(x.clone());
        if f.kind() != ConstKind::Float {
            let (r, _) = guff_constant::float64_val(&guff_constant::real(x.clone()));
            let (i, _) = guff_constant::float64_val(&guff_constant::imag(x));
            return Some(MapKey::Complex(r.to_bits(), i.to_bits()));
        }
        x = f;
    }
    // Float: collapse to an integer when the value is integral.
    if x.kind() == ConstKind::Float {
        let i = guff_constant::to_int(x.clone());
        if i.kind() != ConstKind::Int {
            let (v, _) = guff_constant::float64_val(&x);
            return Some(MapKey::Float(v.to_bits()));
        }
        x = i;
    }
    match x.kind() {
        ConstKind::Int => {
            let (v, ok) = guff_constant::int64_val(&x);
            if ok {
                return Some(MapKey::Int(v));
            }
            let (v, ok) = guff_constant::uint64_val(&x);
            if ok {
                return Some(MapKey::Uint(v));
            }
            None
        }
        ConstKind::String => Some(MapKey::Str(guff_constant::string_val(&x))),
        ConstKind::Bool => Some(MapKey::Bool(guff_constant::bool_val(&x))),
        _ => None,
    }
}

impl Checker {
    /// Type-check a function literal `func(...) {...}`.
    ///
    /// Equivalent to `Checker.funcLit`. The body is queued with
    /// [`Checker::later`] so it is checked after the enclosing declaration's
    /// objects are in place (matching Go's deferral for func literals that may
    /// refer to a type still being defined).
    pub fn func_lit(&mut self, x: &mut Operand, e: &FuncLit) {
        // Build the signature directly (typexpr's func-type path is deferred).
        let sig = self.func_type(None, &e.ty);
        if matches!(self.types.get(sig), TypeData::Signature(_)) {
            let body = e.body.clone();
            let parent = self.env.scope;
            let ftid = e.ty.id;
            // A func literal inherits the enclosing package-level declaration so
            // identifiers in its body add dependency edges to the right node
            // (Go: `funcLit` captures `check.decl`).
            let decl = self.env.decl;
            // `const C = len([1]func(){func() { _ = iota }})`: the body is
            // part of the constant declaration (Go: `funcLit` captures
            // `check.iota`, go.dev/issue/22345).
            let iota = self.env.iota.clone();
            // In IgnoreFuncBodies mode (dependency seed builds) skip queueing the
            // literal's body; its type is the signature, already set below.
            if !self.ignore_func_bodies {
                self.later(move |c| c.func_body(decl, sig, ftid, parent, &body, iota));
            }
            x.mode = OperandMode::Value;
            x.typ = Some(sig);
        } else {
            self.error(
                e.ty.pos().0 as u32,
                Code::InvalidSyntaxTree,
                "invalid function literal",
            );
            x.mode = OperandMode::Invalid;
        }
    }

    /// Type-check a composite literal `T{...}` (or a typeless `{...}` element
    /// when `hint` gives the enclosing element type).
    ///
    /// Equivalent to `Checker.compositeLit`. Array/slice elements and map
    /// keys/values are now evaluated with an element-type hint (Go's
    /// `exprWithHint`), so a typeless inner `{...}` resolves against it
    /// (`[]T{{...}, {...}}`). Struct fields intentionally use plain `expr`
    /// (Go requires an explicit type for nested struct literals).
    /// **Deferrals**: `Info` recording of nested-literal element types.
    pub fn composite_lit(&mut self, x: &mut Operand, e: &CompositeLit, hint: Option<TypeId>) {
        // Open `[...]T` arrays may only appear as a composite-literal type;
        // handle them here so the general path needn't deal with `...`.
        if let Some(te) = e.ty.as_deref() {
            if let Expr::ArrayType(a) = te {
                if matches!(a.len.as_deref(), Some(Expr::Ellipsis(_))) {
                    let elem = self.var_type(&a.elt);
                    let n = self.indexed_elts(&e.elts, elem, -1);
                    let arr = new_array(&mut self.types, elem, n);
                    x.mode = OperandMode::Value;
                    x.typ = Some(arr);
                    return;
                }
            }
        }

        // Determine the literal type and its base.
        let mut is_elem = false;
        let (typ, base): (TypeId, TypeId) = if let Some(te) = e.ty.as_deref() {
            let t = self.typ(te);
            (t, t)
        } else if let Some(h) = hint {
            // `*T` element type implies `&T{}`: deref the common underlying.
            let (u, _) = common_under(&mut self.types, &self.objects, &self.packages, h, None);
            let b = match u {
                Some(uu) => {
                    let (d, ok) = deref(&self.types, uu);
                    if ok {
                        d
                    } else {
                        h
                    }
                }
                None => h,
            };
            is_elem = true;
            (h, b)
        } else {
            self.error(
                e.lbrace.0 as u32,
                Code::UntypedLit,
                "missing type in composite literal",
            );
            let inv = self.invalid_type();
            (inv, inv)
        };

        // We cannot create a literal of an incomplete type; make sure it's
        // complete (go1.27; the elements are not evaluated).
        if !self.is_complete(base) {
            x.mode = OperandMode::Invalid;
            return;
        }

        // Switch on the common underlying type of `base`.
        let (cu, _) = common_under(&mut self.types, &self.objects, &self.packages, base, None);

        match cu.map(|u| (u, self.types.get(u))) {
            Some((u, TypeData::Struct(_))) => self.composite_struct(x, e, base, u),
            Some((u, TypeData::Array(_))) => {
                let elem = array_elem(&self.types, u);
                let len = array_len(&self.types, u);
                self.indexed_elts(&e.elts, elem, len);
            }
            Some((u, TypeData::Slice(_))) => {
                let elem = slice_elem(&self.types, u);
                self.indexed_elts(&e.elts, elem, -1);
            }
            Some((u, TypeData::Map(_))) => self.composite_map(x, e, u),
            _ => {
                // "Use" every element (unpacking key:value pairs) so they're
                // evaluated, then report an error if the type was otherwise OK.
                for el in &e.elts {
                    let target = match el {
                        Expr::KeyValueExpr(kv) => &kv.value,
                        other => other,
                    };
                    self.use_n(std::slice::from_ref(target), false);
                }
                // go/types tests the core type (`isValid(utyp)`), not `base`:
                // a named instance with the wrong number of type arguments is
                // a valid type whose underlying is invalid, and its count
                // error is reported later (`G1[C, C]{}`).
                if is_valid(&self.types, base) && cu.is_none_or(|u| is_valid(&self.types, u)) {
                    let qualifier = if is_elem { " element" } else { "" };
                    // `commonUnder` found no common underlying type (type
                    // sets with different underlyings, no specific type, an
                    // empty set, conflicting channel directions).
                    let cause = if cu.is_none() { " (no common underlying type)" } else { "" };
                    let ts = self.type_str(typ);
                    // Reported at the literal (`errorf(e, …)`): its type if
                    // it has one, else the `{`.
                    let at = e.ty.as_deref().map_or(e.lbrace.0, |t| t.pos().0);
                    self.error(
                        at as u32,
                        Code::InvalidLit,
                        format!("invalid composite literal{} type {}{}", qualifier, ts, cause),
                    );
                    x.mode = OperandMode::Invalid;
                    return;
                }
            }
        }

        x.mode = OperandMode::Value;
        x.typ = Some(typ);
    }

    /// Check the elements of a struct composite literal against `u`'s fields.
    fn composite_struct(&mut self, x: &mut Operand, e: &CompositeLit, base: TypeId, u: TypeId) {
        if e.elts.is_empty() {
            return;
        }
        // Snapshot the field list before evaluating elements (which mutate the
        // arenas).
        let n = struct_num_fields(&self.types, u);
        let field_objs: Vec<crate::ObjectId> =
            (0..n).map(|i| struct_field(&self.types, u, i)).collect();

        let keyed = matches!(e.elts.first(), Some(Expr::KeyValueExpr(_)));
        if keyed {
            // All elements must have keys.
            let mut visited: Vec<(Vec<i32>, crate::ObjectId)> = Vec::new();
            for el in &e.elts {
                let kv = match el {
                    Expr::KeyValueExpr(kv) => kv,
                    _ => {
                        self.error(
                            crate::util::start_pos(el).0 as u32,
                            Code::MixedStructLit,
                            "mixture of field:value and value elements in struct literal",
                        );
                        continue;
                    }
                };
                // Struct fields (keyed or positional) do NOT propagate the
                // element hint in Go — nested `{...}` needs an explicit type.
                let mut xe = Operand::invalid();
                self.generic_expr(&mut xe, &kv.value, None);
                let key = match &*kv.key {
                    Expr::Ident(id) => id,
                    _ => {
                        self.error(
                            kv.key.pos().0 as u32,
                            Code::InvalidLitField,
                            format!(
                                "invalid field name {} in struct literal",
                                crate::exprstring::expr_string(&kv.key)
                            ),
                        );
                        continue;
                    }
                };
                // Since Go 1.27 a key may name a promoted field, so it is
                // resolved like a selector.
                let found = crate::lookup::lookup_field_or_method(
                    &mut self.types,
                    &self.objects,
                    &self.packages,
                    u,
                    false,
                    Some(self.pkg),
                    &key.name,
                );
                let (obj, index, indirect) = match found {
                    crate::lookup::LookupResult::Found { obj, index, indirect } => {
                        (obj, index, indirect)
                    }
                    _ => {
                        let alt = match crate::lookup::lookup_field_or_method_fold(
                            &mut self.types,
                            &self.objects,
                            &self.packages,
                            u,
                            false,
                            Some(self.pkg),
                            &key.name,
                            true,
                        ) {
                            crate::lookup::LookupResult::Found { obj, .. } => Some(obj),
                            _ => None,
                        };
                        let msg = self.lookup_error(base, &key.name, alt, true);
                        self.error(kv.key.pos().0 as u32, Code::MissingLitField, msg);
                        continue;
                    }
                };
                if !matches!(self.objects.get(obj), crate::arena::ObjectData::Var(_)) {
                    self.error(
                        kv.key.pos().0 as u32,
                        Code::MissingLitField,
                        format!("{} is not a field", key.name),
                    );
                    continue;
                }
                let fld = obj;
                if index.len() > 1 {
                    let msg = format!(
                        "use of promoted field {} in struct literal of type {}",
                        self.field_path(u, &index),
                        self.type_str(base)
                    );
                    if !self.verify_versionf(kv.key.pos().0 as u32, &crate::version::go1_27(), msg) {
                        continue;
                    }
                }
                if indirect {
                    self.error(
                        kv.key.pos().0 as u32,
                        Code::InvalidLitField,
                        format!("invalid implicit pointer indirection to reach {}", key.name),
                    );
                    continue;
                }
                // `check.recordUse(key, fld)`: a struct literal's key is a use
                // of the field. Without it `Uses` had no entry for the key, and
                // everything that asks `ObjectOf(key)` — SA1019's struct-literal
                // branch (staticcheck v0.8.1) first — found nothing.
                self.record_use(key, fld);
                let etyp = fld
                    .typ(&self.objects)
                    .unwrap_or_else(|| self.invalid_type());
                self.assignment(&mut xe, Some(etyp), "struct literal");
                // Go's `trie.insert`: a key collides with another that names
                // the same field, an enclosing embedded field, or a field
                // inside it.
                if let Some((alt, n)) = trie_collision(&visited, &index) {
                    let (fname, aname) = (
                        fld.name(&self.objects).to_string(),
                        alt.name(&self.objects).to_string(),
                    );
                    let msg = if fld == alt {
                        format!("duplicate field name {} in struct literal", fname)
                    } else if n < index.len() {
                        format!(
                            "cannot specify promoted field {} and enclosing embedded field {}",
                            fname, aname
                        )
                    } else {
                        format!(
                            "cannot specify embedded field {} and enclosed promoted field {}",
                            fname, aname
                        )
                    };
                    self.error(kv.key.pos().0 as u32, Code::DuplicateLitField, msg);
                    continue;
                }
                visited.push((index, fld));
            }
        } else {
            // No element must have a key.
            for (i, el) in e.elts.iter().enumerate() {
                if let Expr::KeyValueExpr(_) = el {
                    self.error(
                        crate::util::start_pos(el).0 as u32,
                        Code::MixedStructLit,
                        "mixture of field:value and value elements in struct literal",
                    );
                    continue;
                }
                let mut xe = Operand::invalid();
                self.generic_expr(&mut xe, el, None);
                if i >= field_objs.len() {
                    let bs = self.type_str(base);
                    self.error(
                        crate::util::start_pos(el).0 as u32,
                        Code::InvalidStructLit,
                        format!("too many values in struct literal of type {}", bs),
                    );
                    break;
                }
                let fld = field_objs[i];
                if !fld.exported(&self.objects) && fld.pkg(&self.objects) != Some(self.pkg) {
                    let (name, bs) = (fld.name(&self.objects).to_string(), self.type_str(base));
                    self.error(
                        crate::util::start_pos(el).0 as u32,
                        Code::UnexportedLitField,
                        format!(
                            "implicit assignment to unexported field {} in struct literal of type {}",
                            name, bs
                        ),
                    );
                    continue;
                }
                let etyp = fld
                    .typ(&self.objects)
                    .unwrap_or_else(|| self.invalid_type());
                self.assignment(&mut xe, Some(etyp), "struct literal");
            }
            if e.elts.len() < field_objs.len() {
                let bs = self.type_str(base);
                let hint = if field_objs.iter().any(|f| {
                    !f.exported(&self.objects) && f.pkg(&self.objects) != Some(self.pkg)
                }) {
                    " (type has unexported fields - use key:value pairs)"
                } else {
                    ""
                };
                self.error(
                    e.rbrace.0 as u32,
                    Code::InvalidStructLit,
                    format!("too few values in struct literal of type {}{}", bs, hint),
                );
            }
        }
        let _ = x;
    }

    /// `fieldPath`: the dotted field names along `index` from struct `u`.
    fn field_path(&mut self, mut typ: TypeId, index: &[i32]) -> String {
        let mut names = Vec::new();
        for &i in index {
            let (base, _) = deref(&self.types, typ);
            let u = base.underlying(&self.types);
            if !matches!(self.types.get(u), TypeData::Struct(_)) {
                break;
            }
            let fld = struct_field(&self.types, u, i as usize);
            names.push(fld.name(&self.objects).to_string());
            typ = fld.typ(&self.objects).unwrap_or_else(|| self.invalid_type());
        }
        names.join(".")
    }

    /// Check the elements of a map composite literal against `u`'s key/value.
    fn composite_map(&mut self, x: &mut Operand, e: &CompositeLit, u: TypeId) {
        let key_t = map_key(&self.types, u);
        let elem_t = map_elem(&self.types, u);
        // When the key type is an interface (but not a type parameter), two
        // constant keys with the same underlying value but different types are
        // distinct, so we must also compare types. For a concrete key type the
        // underlying value alone determines duplication.
        let key_is_interface = is_non_type_param_interface(&self.types, key_t);
        let mut visited: HashMap<MapKey, Vec<TypeId>> = HashMap::default();
        for el in &e.elts {
            let kv = match el {
                Expr::KeyValueExpr(kv) => kv,
                _ => {
                    self.error(
                        crate::util::start_pos(el).0 as u32,
                        Code::MissingLitKey,
                        "missing key in map literal",
                    );
                    continue;
                }
            };
            let mut xk = Operand::invalid();
            self.generic_expr(&mut xk, &kv.key, Some(key_t));
            self.assignment(&mut xk, Some(key_t), "map literal");
            if xk.mode == OperandMode::Invalid {
                continue;
            }
            if let (OperandMode::Constant, Some(val)) = (xk.mode, xk.val.as_ref()) {
                if let Some(key) = key_val(val) {
                    let ktyp = xk.typ.unwrap_or_else(|| self.invalid_type());
                    let duplicate = if key_is_interface {
                        // Snapshot to avoid holding the `visited` borrow
                        // across `Identical` calls on `self.types`.
                        let prev: Vec<TypeId> = visited.get(&key).cloned().unwrap_or_default();
                        let dup = prev.iter().any(|&vt| {
                            identical(&mut self.types, &self.objects, &self.packages, vt, ktyp)
                        });
                        visited.entry(key).or_default().push(ktyp);
                        dup
                    } else {
                        let dup = visited.contains_key(&key);
                        visited.entry(key).or_default();
                        dup
                    };
                    if duplicate {
                        // go/types prints `x.val` (constant.Value's
                        // String), not the operand.
                        let ks = val.go_string();
                        self.error(
                            crate::util::start_pos(&kv.key).0 as u32,
                            Code::DuplicateLitKey,
                            format!("duplicate key {} in map literal", ks),
                        );
                        continue;
                    }
                }
            }
            let mut xv = Operand::invalid();
            self.generic_expr(&mut xv, &kv.value, Some(elem_t));
            self.assignment(&mut xv, Some(elem_t), "map literal");
        }
        let _ = x;
    }

    /// Check the elements of an array/slice composite literal against the
    /// element type `typ`, validating indices against `length` (if `>= 0`).
    /// Returns the literal length (max index + 1).
    ///
    /// Equivalent to `Checker.indexedElts`.
    fn indexed_elts(&mut self, elts: &[Expr], typ: TypeId, length: i64) -> i64 {
        let mut visited: HashSet<i64> = HashSet::default();
        let mut index: i64 = 0;
        let mut max: i64 = 0;
        for el in elts {
            let (eval, kv_key): (&Expr, Option<&Expr>) = match el {
                Expr::KeyValueExpr(kv) => (&kv.value, Some(&kv.key)),
                other => (other, None),
            };

            let mut valid_index = false;
            if let Some(key) = kv_key {
                let (it, i) = self.index(key, length);
                if is_valid(&self.types, it) {
                    if i >= 0 {
                        index = i;
                        valid_index = true;
                    } else {
                        self.error(
                            crate::util::start_pos(key).0 as u32,
                            Code::InvalidLitIndex,
                            format!("index {} must be integer constant", crate::exprstring::expr_string(key)),
                        );
                    }
                }
            } else if length >= 0 && index >= length {
                self.error(
                    crate::util::start_pos(el).0 as u32,
                    Code::OversizeArrayLit,
                    format!("index {} is out of bounds (>= {})", index, length),
                );
            } else {
                valid_index = true;
            }

            if valid_index {
                if visited.contains(&index) {
                    self.error(
                        crate::util::start_pos(el).0 as u32,
                        Code::DuplicateLitKey,
                        format!("duplicate index {} in array or slice literal", index),
                    );
                }
                visited.insert(index);
            }
            index += 1;
            if index > max {
                max = index;
            }

            let mut xe = Operand::invalid();
            self.generic_expr(&mut xe, eval, Some(typ));
            self.assignment(&mut xe, Some(typ), "array or slice literal");
        }
        max
    }
}

/// Go's `trie.insert` collision check over the field paths already keyed in a
/// struct literal: an existing path that is a prefix of (or equal to) `key`
/// collides at its own length; else one that `key` is a prefix of collides at
/// `key`'s length (the smallest such path, as `pickValue` does).
fn trie_collision(
    visited: &[(Vec<i32>, crate::ObjectId)],
    key: &[i32],
) -> Option<(crate::ObjectId, usize)> {
    visited
        .iter()
        .filter(|(p, _)| key.starts_with(p))
        .min_by_key(|(p, _)| p.len())
        .map(|(p, v)| (*v, p.len()))
        .or_else(|| {
            visited
                .iter()
                .filter(|(p, _)| p.starts_with(key))
                .min_by(|a, b| a.0.cmp(&b.0))
                .map(|(_, v)| (*v, key.len()))
        })
}
