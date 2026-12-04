//! Internal helpers shared across the public modules.
//!
//! These mirror the unexported helpers in go/constant/value.go:
//! `makeInt`, `makeRat`, `makeFloat`, `makeComplex`, `smallInt`, `smallFloat`,
//! `i64toi`, `i64tor`, `i64tof`, `itor`, `itof`, `rtof`, `vtoc`, plus the
//! ordering/matching used by `BinaryOp` and `Compare` to coerce operands to a
//! common representation.

use dashu::base::{BitTest, Sign};
use dashu::float::FBig;
use dashu::integer::{IBig, UBig};
use dashu::rational::RBig;

use crate::value::{BinFloat, Value, PREC};

/// Mirror of `maxExp` in Go's value.go — used to decide when a [`BinFloat`] /
/// [`RBig`] is small enough to keep in its current representation.
pub(crate) const MAX_EXP: i32 = 4 << 10;

// ----------------------------------------------------------------------------
// Variant choosers

/// Wrap an arbitrary-precision integer in the most compact [`Value`] form: if
/// it fits in an `i64`, return [`Value::Int64`]; otherwise [`Value::Int`].
///
/// Mirrors `makeInt` in Go's value.go.
pub(crate) fn make_int(x: IBig) -> Value {
    match i64::try_from(&x) {
        Ok(v) => Value::Int64(v),
        Err(_) => Value::Int(x),
    }
}

/// Wrap a rational as a [`Value::Rat`], or promote to [`Value::Float`] if
/// numerator/denominator are too large to keep in fraction form.
///
/// Mirrors `makeRat` in Go's value.go. Note: Go intentionally keeps `n/1` as
/// `ratVal{n/1}` (kind = Float) rather than collapsing to an `Int`; this lets
/// the caller distinguish "1.0" from "1" by `Kind` alone. We mirror that.
pub(crate) fn make_rat(r: RBig) -> Value {
    let num_small = small_int(r.numerator());
    let den_small = r.denominator().bit_len() < MAX_EXP as usize;
    if num_small && den_small {
        return Value::Rat(r);
    }
    Value::Float(rbig_to_fbig(r))
}

/// Wrap a [`BinFloat`] in [`Value::Float`].
///
/// Mirrors `makeFloat` in Go's value.go. Go's helper also returns
/// `Value::Unknown` for `±Inf`; we mirror that behavior.
pub(crate) fn make_float(f: BinFloat) -> Value {
    if !is_finite(&f) {
        return Value::Unknown;
    }
    Value::Float(f)
}

/// Construct a [`Value::Complex`] from real and imaginary parts.
///
/// Mirrors `makeComplex` in Go's value.go. If either part is [`Value::Unknown`]
/// the entire complex value is `Unknown`.
pub(crate) fn make_complex(re: Value, im: Value) -> Value {
    if matches!(re, Value::Unknown) || matches!(im, Value::Unknown) {
        return Value::Unknown;
    }
    Value::Complex {
        re: Box::new(re),
        im: Box::new(im),
    }
}

// ----------------------------------------------------------------------------
// "Smallness" predicates

/// Mirror of `smallInt` in Go: an integer is "small" when its magnitude does
/// not exceed `MAX_EXP` bits — i.e. it could plausibly fit in a float
/// representation without absurd memory cost.
pub(crate) fn small_int(x: &IBig) -> bool {
    x.bit_len() < MAX_EXP as usize
}

/// Mirror of `smallFloat` in Go: a float is "small" when its big.Float
/// exponent (`x.MantExp(nil)`, the `0.5 <= mantissa < 1` one) lies strictly
/// inside `±MAX_EXP`. Operations that would convert this float to a
/// rational/integer use this to avoid producing huge representations.
pub(crate) fn small_float(f: &BinFloat) -> bool {
    if f.repr().is_infinite() {
        return false;
    }
    if is_zero(f) {
        return true;
    }
    let exp = mant_exp(f);
    -(MAX_EXP as i64) < exp && exp < MAX_EXP as i64
}

/// Returns true when `f` represents zero (positive or negative).
pub(crate) fn is_zero(f: &BinFloat) -> bool {
    f.repr().is_zero()
}

/// Returns true when `f` is finite (not `±Inf`).
///
/// `FBig` cannot represent NaN by construction. Infinities are represented by
/// a zero significand with a non-zero exponent; we treat those as non-finite.
pub(crate) fn is_finite(f: &BinFloat) -> bool {
    !f.repr().is_infinite()
}

/// big.Float's `MantExp` of a non-zero finite [`BinFloat`]: dashu stores
/// `significand * 2^exponent`, big.Float `0.5 <= mantissa < 1`, so the
/// exponent is the exclusive top-bit position.
pub(crate) fn mant_exp(f: &BinFloat) -> i64 {
    let repr = f.repr();
    repr.exponent() as i64 + repr.significand().bit_len() as i64
}

// ----------------------------------------------------------------------------
// Inter-variant conversions (mirror Go's i64toi, i64tor, i64tof, itor, itof,
// rtof, vtoc helpers).

/// `i64` → arbitrary-precision integer.
pub(crate) fn i64_to_ibig(x: i64) -> IBig {
    IBig::from(x)
}

/// `i64` → exact rational.
pub(crate) fn i64_to_rbig(x: i64) -> RBig {
    RBig::from(IBig::from(x))
}

/// `i64` → binary float at [`PREC`] precision.
pub(crate) fn i64_to_fbig(x: i64) -> BinFloat {
    ibig_to_fbig(IBig::from(x))
}

/// `IBig` → exact rational.
pub(crate) fn ibig_to_rbig(x: IBig) -> RBig {
    RBig::from(x)
}

/// `IBig` → binary float at [`PREC`] precision.
pub(crate) fn ibig_to_fbig(x: IBig) -> BinFloat {
    round_to_prec(x, 0, PREC)
}

/// The exact value `sig * 2^exp` rounded to nearest-even at `prec` bits.
///
/// dashu-float's own rounding (`with_precision`, `Context`) cannot be used
/// for this: its `round_fract` decides "above half" from a `log2_bounds`
/// estimate, and when the dropped bits are a multiple of 64 it gets that
/// wrong — `2^640 - 1` at 512 bits stays `2^640 - 2^128` instead of
/// rounding up to `2^640`, as does a dropped part of exactly half plus one.
/// Here the half bit and the sticky bits are read directly; the rounded
/// significand has at most `prec + 1` bits and only trailing zeros past
/// `prec`, so the final `with_precision` is exact.
pub(crate) fn round_to_prec(sig: IBig, exp: isize, prec: usize) -> BinFloat {
    use dashu::base::UnsignedAbs;
    let bits = sig.bit_len();
    if bits <= prec {
        return FBig::from_parts(sig, exp).with_precision(prec).value();
    }
    let shift = bits - prec;
    let neg = sig.sign() == Sign::Negative;
    let mag = sig.unsigned_abs();
    let mut hi = &mag >> shift;
    let half = mag.bit(shift - 1);
    let sticky = mag.trailing_zeros().is_some_and(|tz| tz < shift - 1);
    if half && (sticky || hi.bit(0)) {
        hi += UBig::ONE;
    }
    let hi = IBig::from(hi);
    let hi = if neg { -hi } else { hi };
    FBig::from_parts(hi, exp + shift as isize)
        .with_precision(prec)
        .value()
}

/// An IEEE binary format for [`exact_to_ieee`]: `prec` significand bits,
/// the smallest normal is `2^(emin-1)`, values reach up to `2^emax`.
#[derive(Clone, Copy)]
pub(crate) struct Ieee {
    prec: i64,
    emin: i64,
    emax: i64,
}

pub(crate) const IEEE_F64: Ieee = Ieee { prec: 53, emin: -1021, emax: 1024 };
pub(crate) const IEEE_F32: Ieee = Ieee { prec: 24, emin: -125, emax: 128 };

/// `2^e` as an f64, for `-1074 <= e <= 1023`.
fn pow2(e: i64) -> f64 {
    if e >= -1022 {
        f64::from_bits(((e + 1023) as u64) << 52)
    } else {
        f64::from_bits(1u64 << (e + 1074))
    }
}

/// The exact value `sig * 2^exp` rounded to the nearest value of `fmt`
/// (ties to even), with its subnormals and overflow to ±Inf, and whether
/// that was exact: big.Float's `Float64`/`Float32`. dashu's `to_f64` rounds
/// subnormals wrongly (`1.5 * 2^-1075` became 0, not `2^-1074`). A `float32`
/// result is returned as the f64 holding it exactly.
pub(crate) fn exact_to_ieee(sig: &IBig, exp: isize, fmt: Ieee) -> (f64, bool) {
    use dashu::base::UnsignedAbs;
    if sig.is_zero() {
        return (0.0, true);
    }
    let neg = sig.sign() == Sign::Negative;
    let mag = sig.clone().unsigned_abs();
    let bits = mag.bit_len() as i64;
    let top = exp as i64 + bits; // 2^(top-1) <= |x| < 2^top
    // Significand bits available at this magnitude (fewer when subnormal).
    let prec = if top >= fmt.emin { fmt.prec } else { top - (fmt.emin - fmt.prec) };
    let (v, exact) = if prec < 0 {
        (0.0, false)
    } else if prec == 0 {
        // Between half the smallest subnormal and it: exactly half is a tie
        // that rounds to even (0).
        let tie = mag.trailing_zeros() == Some(bits as usize - 1);
        (if tie { 0.0 } else { pow2(fmt.emin - fmt.prec) }, false)
    } else {
        let shift = bits - prec;
        let exact = shift <= 0 || mag.trailing_zeros().is_some_and(|tz| tz as i64 >= shift);
        let r = round_to_prec(IBig::from(mag), exp, prec as usize);
        let rs = u64::try_from(r.repr().significand()).expect("rounded significand fits u64");
        let re = r.repr().exponent() as i64;
        if re + (64 - rs.leading_zeros() as i64) > fmt.emax {
            (f64::INFINITY, false)
        } else {
            (rs as f64 * pow2(re), exact)
        }
    };
    (if neg { -v } else { v }, exact)
}

/// big.Rat's `Float64`/`Float32`: the exact quotient rounded once to `fmt`.
/// The integer quotient keeps at least two bits past `fmt`'s precision and
/// a sticky bit for a non-zero remainder, so the one rounding is correct.
///
/// Below half the smallest subnormal `quotToFloat64` skips its subnormal
/// step: the result is ±0, and it is called exact when the quotient is
/// exact and fits `fmt`'s precision (`0x1p-1076` is `(0, true)`). That
/// flag is Go's, and `Float64Val` passes it on.
pub(crate) fn rbig_to_ieee(r: &RBig, fmt: Ieee) -> (f64, bool) {
    use dashu::base::{DivRem, UnsignedAbs};
    let (num, den) = (r.numerator(), r.denominator());
    if num.is_zero() {
        return (0.0, true);
    }
    let neg = num.sign() == Sign::Negative;
    let mag = num.clone().unsigned_abs();
    let k = (fmt.prec as usize + 2 + den.bit_len()).saturating_sub(mag.bit_len());
    let (q, rem) = (mag << k).div_rem(den);
    // 2^(top-1) <= |r| < 2^top.
    let top = q.bit_len() as i64 - k as i64;
    if top < fmt.emin - fmt.prec {
        let width = q.bit_len() - q.trailing_zeros().unwrap_or(0);
        let exact = rem.is_zero() && width as i64 <= fmt.prec;
        return (if neg { -0.0 } else { 0.0 }, exact);
    }
    let sig = IBig::from((q << 1) | UBig::from(u8::from(!rem.is_zero())));
    let sig = if neg { -sig } else { sig };
    exact_to_ieee(&sig, -(k as isize) - 1, fmt)
}

/// `RBig` → binary float at [`PREC`] precision.
pub(crate) fn rbig_to_fbig(r: RBig) -> BinFloat {
    let (num, den) = r.into_parts();
    // `Float.SetRat`: numerator and denominator stay exact, one rounding.
    let num_f: BinFloat = FBig::from_parts(num, 0);
    let den_f: BinFloat = FBig::from_parts(IBig::from(den), 0);
    fbig_quo(&num_f, &den_f)
}

/// The exact value `sig * 2^exp` rounded once to [`PREC`] bits, with
/// big.Float's exponent range (`setExpAndRound`, `round`): an exponent below
/// `MinExp` *before* rounding underflows to zero, one above `MaxExp` after
/// rounding overflows to infinity (which `make_float` turns into Unknown).
/// big.Float's exponent is the `0.5 <= mantissa < 1` one, i.e. the exclusive
/// top-bit position. dashu's exponent is an isize and never does either.
pub(crate) fn round_exact(sig: IBig, exp: isize) -> BinFloat {
    if sig.is_zero() {
        return BinFloat::ZERO.with_precision(PREC).value();
    }
    if (exp as i64 + sig.bit_len() as i64) < i32::MIN as i64 {
        return BinFloat::ZERO.with_precision(PREC).value();
    }
    let f = round_to_prec(sig, exp, PREC);
    let r = f.repr();
    if r.exponent() as i64 + r.significand().bit_len() as i64 > i32::MAX as i64 {
        return BinFloat::INFINITY;
    }
    f
}

/// `a + b` (or `a - b` when `negate_b`) correctly rounded to [`PREC`] bits.
/// The sum is exact before the one rounding, except that an operand lying
/// wholly below a quarter of the last bit of a `PREC`-bit result led by the
/// other cannot change the rounded result (that other operand is then
/// exactly representable), so it is dropped instead of aligning across a
/// gap of millions of bits (`1e-600000000 + 1`).
pub(crate) fn fbig_add(a: &BinFloat, b: &BinFloat, negate_b: bool) -> BinFloat {
    let (ra, rb) = (a.repr(), b.repr());
    let sb = if negate_b {
        -rb.significand().clone()
    } else {
        rb.significand().clone()
    };
    let sa = ra.significand().clone();
    if sb.is_zero() {
        return round_exact(sa, ra.exponent());
    }
    if sa.is_zero() {
        return round_exact(sb, rb.exponent());
    }
    // Top bit position (exclusive) of each operand.
    let top = |s: &IBig, e: isize| e as i64 + s.bit_len() as i64;
    let (ta, tb) = (top(&sa, ra.exponent()), top(&sb, rb.exponent()));
    let (ea, eb) = (ra.exponent() as i64, rb.exponent() as i64);
    // The last bit of a PREC-bit result led by the larger operand.
    let p = PREC as i64;
    if sa.bit_len() <= PREC && tb < ta - p - 2 {
        return round_exact(sa, ra.exponent());
    }
    if sb.bit_len() <= PREC && ta < tb - p - 2 {
        return round_exact(sb, rb.exponent());
    }
    let e = ea.min(eb);
    let sum = (sa << (ea - e) as usize) + (sb << (eb - e) as usize);
    round_exact(sum, e as isize)
}

/// `a * b` from the exact product, rounded once (big.Float's `umul`).
pub(crate) fn fbig_mul(a: &BinFloat, b: &BinFloat) -> BinFloat {
    let (a, b) = (a.repr(), b.repr());
    round_exact(a.significand() * b.significand(), a.exponent() + b.exponent())
}

/// `a / b` correctly rounded to [`PREC`] bits, as big.Float's `uquo` does:
/// an integer quotient with at least two guard bits, a sticky bit for a
/// non-zero remainder, then one rounding. The quotient's top bit is the
/// exact value's, so the underflow test in [`round_exact`] sees Go's
/// pre-rounding exponent.
pub(crate) fn fbig_quo(a: &BinFloat, b: &BinFloat) -> BinFloat {
    use dashu::base::{BitTest, DivRem, UnsignedAbs};
    let (a, b) = (a.repr(), b.repr());
    let (sa, sb) = (a.significand(), b.significand());
    if sa.is_zero() {
        return BinFloat::ZERO.with_precision(PREC).value();
    }
    let neg = (sa.sign() == dashu::base::Sign::Negative) != (sb.sign() == dashu::base::Sign::Negative);
    let (ma, mb) = (sa.clone().unsigned_abs(), sb.clone().unsigned_abs());
    let k = (PREC + 2 + mb.bit_len()).saturating_sub(ma.bit_len());
    let (q, r) = (ma << k).div_rem(&mb);
    let mut sig = q << 1;
    if !r.is_zero() {
        sig |= dashu::integer::UBig::ONE;
    }
    let mut sig = IBig::from(sig);
    if neg {
        sig = -sig;
    }
    let exp = a.exponent() - b.exponent() - k as isize - 1;
    round_exact(sig, exp)
}

/// Numeric `Value` → [`Value::Complex`] (with zero imaginary part).
///
/// Mirror of `vtoc` in Go's value.go.
pub(crate) fn v_to_complex(v: Value) -> Value {
    Value::Complex {
        re: Box::new(v),
        im: Box::new(Value::Int64(0)),
    }
}

// ----------------------------------------------------------------------------
// Ordering used by `match`/`match0` to coerce two operands to a common type.

/// Mirror of `ord` in Go: maps a `Value` variant to its complexity rank, so
/// `match0` can promote the lower-ranked operand up to the higher-ranked one.
pub(crate) fn ord(v: &Value) -> i32 {
    match v {
        Value::Unknown => 0,
        Value::Bool(_) | Value::String(_) => 1,
        Value::Int64(_) => 2,
        Value::Int(_) => 3,
        Value::Rat(_) => 4,
        Value::Float(_) => 5,
        Value::Complex { .. } => 6,
    }
}

/// Match two operands by promoting the lower-ranked one. If one is `Unknown`
/// or non-numeric, both returned values are that "x position" operand so
/// callers can panic with a proper message.
///
/// Mirror of `match` in Go's value.go.
pub(crate) fn match_pair(x: Value, y: Value) -> (Value, Value) {
    let ox = ord(&x);
    let oy = ord(&y);
    if ox < oy {
        match0(x, y)
    } else if ox > oy {
        let (ny, nx) = match0(y, x);
        (nx, ny)
    } else {
        (x, y)
    }
}

/// Helper for [`match_pair`]: invariant `ord(x) < ord(y)`. Returns
/// `(promoted_x, y)`.
fn match0(x: Value, y: Value) -> (Value, Value) {
    match &y {
        Value::Int(_) => {
            if let Value::Int64(v) = x {
                return (Value::Int(i64_to_ibig(v)), y);
            }
        }
        Value::Rat(_) => match x {
            Value::Int64(v) => return (Value::Rat(i64_to_rbig(v)), y),
            Value::Int(v) => return (Value::Rat(ibig_to_rbig(v)), y),
            ref _other => {}
        },
        Value::Float(_) => match x {
            Value::Int64(v) => return (Value::Float(i64_to_fbig(v)), y),
            Value::Int(v) => return (Value::Float(ibig_to_fbig(v)), y),
            Value::Rat(v) => return (Value::Float(rbig_to_fbig(v)), y),
            ref _other => {}
        },
        Value::Complex { .. } => match &x {
            Value::Int64(_) | Value::Int(_) | Value::Rat(_) | Value::Float(_) => {
                return (v_to_complex(x), y);
            }
            _ => {}
        },
        _ => {}
    }
    // Fallback: force unknown/invalid into "x position".
    (x.clone(), x)
}

// ----------------------------------------------------------------------------
// Sign helpers

/// Return -1, 0, or 1 for an [`IBig`]'s sign.
pub(crate) fn ibig_signum(x: &IBig) -> i32 {
    if x.is_zero() {
        0
    } else {
        match x.sign() {
            Sign::Negative => -1,
            Sign::Positive => 1,
        }
    }
}

/// Return -1, 0, or 1 for an [`RBig`]'s sign.
pub(crate) fn rbig_signum(x: &RBig) -> i32 {
    ibig_signum(x.numerator())
}

/// Return -1, 0, or 1 for a [`BinFloat`]'s sign.
pub(crate) fn fbig_signum(x: &BinFloat) -> i32 {
    if is_zero(x) {
        return 0;
    }
    match x.repr().sign() {
        Sign::Negative => -1,
        Sign::Positive => 1,
    }
}
