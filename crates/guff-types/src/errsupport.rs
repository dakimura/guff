//! Port of `go/types/errsupport.go` (go1.27): the case-specific message used
//! when a selector or struct-literal key lookup fails but a case-folded
//! lookup (`lookupFieldOrMethod(..., foldCase=true)`) finds an object with an
//! alternative spelling.

use crate::arena::{ObjectData, ObjectId, TypeId};
use crate::check::Checker;
use crate::object::is_exported;

/// Which of `lookupError`'s message shapes applies.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LookupErrorCase {
    /// No alternative object found (or it does not count as one).
    Missing,
    /// Found an object with a different spelling.
    Misspelled,
    /// Found an unexported object whose name differs only in its first letter.
    Unexported,
    /// Found an object with the exact name, inaccessible from this package.
    Inaccessible,
}

impl Checker {
    /// Equivalent to `(*Checker).lookupError`: the message for a failed
    /// lookup of `sel` in `typ`, given the case-folded lookup's result `alt`.
    /// With `struct_lit`, the message is for a struct literal key.
    pub(crate) fn lookup_error(
        &mut self,
        typ: TypeId,
        sel: &str,
        alt: Option<ObjectId>,
        struct_lit: bool,
    ) -> String {
        // case           sel     pkg   have   message
        // misspelled     x.Foo   ==    FoO / foo / foO
        // misspelled     x.foo   ==    Foo / FoO / foO
        // misspelled     x.Foo   !=    FoO
        // unexported     x.Foo   !=    foo
        // missing        x.Foo   !=    foO
        // misspelled     x.foo   !=    Foo
        // missing        x.foo   !=    FoO / foO
        // inaccessible   x.foo   !=    foo
        let mut e = LookupErrorCase::Missing;
        let mut alt_name = String::new();
        if let Some(obj) = alt {
            alt_name = obj.name(&self.objects).to_string();
            // Package identity, as Go's `obj.Pkg() == check.pkg`.
            if obj.pkg(&self.objects) == Some(self.pkg) {
                e = LookupErrorCase::Misspelled;
            } else if is_exported(sel) {
                if is_exported(&alt_name) {
                    e = LookupErrorCase::Misspelled;
                } else if tail(sel) == tail(&alt_name) {
                    e = LookupErrorCase::Unexported;
                }
            } else if is_exported(&alt_name) {
                if tail(sel) == tail(&alt_name) {
                    e = LookupErrorCase::Misspelled;
                }
            } else if sel == alt_name {
                e = LookupErrorCase::Inaccessible;
            }
        }

        let ts = self.type_str(typ);
        if struct_lit {
            return match e {
                LookupErrorCase::Missing => {
                    format!("unknown field {} in struct literal of type {}", sel, ts)
                }
                LookupErrorCase::Misspelled => format!(
                    "unknown field {} in struct literal of type {}, but does have {}",
                    sel, ts, alt_name
                ),
                LookupErrorCase::Unexported => format!(
                    "unknown field {} in struct literal of type {}, but does have unexported {}",
                    sel, ts, alt_name
                ),
                LookupErrorCase::Inaccessible => format!(
                    "cannot refer to unexported field {} in struct literal of type {}",
                    alt_name, ts
                ),
            };
        }
        let what = match alt.map(|o| self.objects.get(o)) {
            Some(ObjectData::Var(_)) => "field",
            Some(ObjectData::Func(_)) => "method",
            _ => "object",
        };
        match e {
            LookupErrorCase::Missing => format!("type {} has no field or method {}", ts, sel),
            LookupErrorCase::Misspelled => format!(
                "type {} has no field or method {}, but does have {} {}",
                ts, sel, what, alt_name
            ),
            LookupErrorCase::Unexported => format!(
                "type {} has no field or method {}, but does have unexported {} {}",
                ts, sel, what, alt_name
            ),
            LookupErrorCase::Inaccessible => format!("cannot refer to unexported {} {}", what, alt_name),
        }
    }
}

/// `s` without its first (UTF-8) character; `s` itself when empty.
/// Equivalent to `errsupport.go`'s `tail`.
fn tail(s: &str) -> &str {
    match s.char_indices().nth(1) {
        Some((i, _)) => &s[i..],
        None => {
            // Go returns `s` unchanged when it has fewer than two characters
            // (the loop never sees an index > 0).
            s
        }
    }
}
