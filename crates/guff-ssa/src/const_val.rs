//! SSA Constants.

use guff_constant::Value as ConstantValue;
use guff_types::TypeId;

/// Const represents a Go constant.
/// (Go: `Const`)
pub struct Const {
    pub typ: TypeId,
    pub val: Option<ConstantValue>,
    /// Set on the zero `x = [3]int{}` stores: see [`ArraySpelling`].
    pub array: Option<ArraySpelling>,
}

/// Which `[3]int` the zero of an empty array literal has. Go compares the
/// types of two constants by pointer when it looks for useless φs in go/ir, so
/// each spelling of an unnamed array type is a type of its own there, while
/// guff has one `TypeId` for all of them. (See `irview`.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArraySpelling {
    /// The composite literal with this node id spells the type out.
    Literal(u32),
    /// It names this defined type or alias, which has one underlying array.
    Named(TypeId),
}

impl Const {
    /// DEFERRED: go/ssa's `NewConst` *normalizes* a `None` value through
    /// `soleTypeKind` — `0` for any numeric type, `false` for a boolean, `""`
    /// for a string — so a zero constant of `int` reads back as the integer `0`
    /// rather than as "no value" (x/tools `go/ssa/const.go`).
    ///
    /// guff keeps the `None`, which makes every consumer responsible for the
    /// normalization. It is not academic: `var acc int` has no initializing
    /// store, so the lifter feeds the loop phi one of these, and a range
    /// analysis that reads it as unknown loses the bound. gosec G115 hit exactly
    /// that and normalizes locally (`gosec_g115::const_id_int64`); fixing it
    /// here would be the real repair, and touches every SSA consumer — see
    /// docs/DEVELOPMENT.md §8 R27.1.
    pub fn new(val: Option<ConstantValue>, typ: TypeId) -> Self {
        Self { typ, val, array: None }
    }

    /// Returns a new "zero" constant of the specified type.
    pub fn zero(typ: TypeId) -> Self {
        Self::new(None, typ)
    }

    /// The constant as an `int64`, or `None` when it has no value. Go converts
    /// with `constant.ToInt` first: an untyped operand keeps the value it was
    /// written with, so in `make([]int, 0, (4.0))` the constant of type `int`
    /// holds a `Float`. (Go: `(*Const).Int64`)
    pub fn int64(&self) -> Option<i64> {
        let val = self.val.as_ref()?;
        Some(guff_constant::int64_val(&guff_constant::to_int(val.clone())).0)
    }

    /// Whether this constant has no value: it is nil, or the zero of a type that
    /// has no nil (a struct, an array). go/ssa's `IsNil` tells them apart with
    /// [`nillable`](crate::typeset::nillable), which needs the type arena.
    pub fn is_nil(&self) -> bool {
        self.val.is_none()
    }
}
