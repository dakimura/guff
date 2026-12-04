//! Port of go/constant/value.go.
//!
//! Original Go source:
//!   Copyright 2013 The Go Authors. All rights reserved.
//!   Use of this source code is governed by a BSD-style license.
//!
//! Representation of values mirrors the original Go package: `Int` and `Float`
//! kinds each have two variants, the "smaller" / more precise one being
//! preferred. Once a `Float` value becomes a [`Value::Float`] (arbitrary
//! precision binary), subsequent results stay `Float` — no attempt is made to
//! convert back to a [`Value::Rat`].
//!
//! - [`Value::Int64`] — `Int` representable as an `i64` (fast path).
//! - [`Value::Int`]   — `Int` outside the `i64` range, using [`IBig`].
//! - [`Value::Rat`]   — `Float` representable as an exact rational ([`RBig`]).
//! - [`Value::Float`] — `Float` requiring an arbitrary-precision binary float
//!   ([`BinFloat`]), at [`PREC`] bits of mantissa precision.

use std::fmt;
use std::sync::Arc;

use dashu::base::{BitTest, UnsignedAbs};
use dashu::float::round::mode::HalfEven;
use dashu::float::FBig;
use dashu::integer::IBig;
use dashu::rational::RBig;
use serde::{Deserialize, Serialize};

use crate::helpers::{
    fbig_signum, ibig_signum, is_zero as fbig_is_zero, make_int as helpers_make_int, rbig_signum,
};

/// Arbitrary-precision binary float type used for [`Value::Float`].
///
/// Equivalent of Go's `*big.Float` with the default rounding mode
/// (`ToNearestEven`).
pub type BinFloat = FBig<HalfEven, 2>;

/// Maximum supported mantissa precision for [`Value::Float`].
///
/// The Go spec requires at least 256 bits; the reference implementation uses
/// 512 bits, which we mirror here.
pub const PREC: usize = 512;

/// Kind specifies the kind of value represented by a [`Value`].
///
/// Mirrors `constant.Kind` in Go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    /// Unknown — used when a value is unknown due to an error. Operations on
    /// unknown values produce unknown values unless otherwise specified.
    Unknown,
    Bool,
    String,
    Int,
    Float,
    Complex,
}

/// Value represents the value of a Go constant.
///
/// Mirrors the `constant.Value` interface in Go. Use [`Value::kind`] to
/// discriminate. Internal variant choice (e.g. [`Value::Int64`] vs
/// [`Value::Int`]) is an implementation detail — consumers should treat both
/// as `Int`-kind.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Value {
    Unknown,
    Bool(bool),
    /// A Go `string`, which is a **byte** string and not a sequence of runes:
    /// `"\xff"` is one byte, and `len` of it is 1. Storing it as a Rust
    /// `String` would force `\xff` to become U+00FF (two bytes in UTF-8) and
    /// silently make guff disagree with Go about the value, its length, and
    /// its identity as a map key or switch case.
    String(Arc<Vec<u8>>),
    Int64(i64),
    Int(IBig),
    Rat(RBig),
    Float(BinFloat),
    Complex {
        re: Box<Value>,
        im: Box<Value>,
    },
}

impl Value {
    /// Returns the [`Kind`] of this value.
    pub fn kind(&self) -> Kind {
        match self {
            Value::Unknown => Kind::Unknown,
            Value::Bool(_) => Kind::Bool,
            Value::String(_) => Kind::String,
            Value::Int64(_) | Value::Int(_) => Kind::Int,
            Value::Rat(_) | Value::Float(_) => Kind::Float,
            Value::Complex { .. } => Kind::Complex,
        }
    }
}

// ----------------------------------------------------------------------------
// Factories

/// Returns the [`Kind::Unknown`] value.
///
/// Equivalent to `constant.MakeUnknown()`.
pub fn make_unknown() -> Value {
    Value::Unknown
}

/// Returns the [`Kind::Bool`] value for `b`.
///
/// Equivalent to `constant.MakeBool(b)`.
pub fn make_bool(b: bool) -> Value {
    Value::Bool(b)
}

/// Returns the [`Kind::String`] value for `s`.
///
/// Equivalent to `constant.MakeString(s)`. The Go implementation uses a lazy
/// concatenation tree to keep `BinaryOp(Add, ...)` of strings cheap; for now
/// we eagerly own the string and revisit if profiling demands it.
///
/// Takes Rust text, so the result is always valid UTF-8. Constants that can
/// hold arbitrary bytes — anything decoded from a Go literal — must go through
/// [`make_string_bytes`].
pub fn make_string<S: Into<String>>(s: S) -> Value {
    Value::String(Arc::new(s.into().into_bytes()))
}

/// Returns the [`Kind::String`] value for the byte string `b`.
///
/// Go's `string` is a byte string, so this — not [`make_string`] — is the
/// faithful constructor; the escapes `\xff`, `\377` and a `\u` surrogate half
/// all produce bytes that are not valid UTF-8.
pub fn make_string_bytes<B: Into<Vec<u8>>>(b: B) -> Value {
    Value::String(Arc::new(b.into()))
}

/// Returns the [`Kind::Int`] value for `x`.
///
/// Equivalent to `constant.MakeInt64(x)`.
pub fn make_int64(x: i64) -> Value {
    Value::Int64(x)
}

/// Returns the [`Kind::Int`] value for `x`.
///
/// Equivalent to `constant.MakeUint64(x)`. Values that fit in an `i64` use the
/// fast [`Value::Int64`] variant.
pub fn make_uint64(x: u64) -> Value {
    if x < 1u64 << 63 {
        Value::Int64(x as i64)
    } else {
        Value::Int(IBig::from(x))
    }
}

/// Returns the [`Kind::Float`] value for `x`.
///
/// Equivalent to `constant.MakeFloat64(x)`. If `x` is `-0.0`, the result is
/// `0.0`. If `x` is not finite, the result is [`Value::Unknown`].
pub fn make_float64(x: f64) -> Value {
    if !x.is_finite() {
        return Value::Unknown;
    }
    // Normalize -0.0 to 0.0 to match Go's behavior.
    let x = x + 0.0;
    if small_float64(x) {
        // Exact representation as a rational. f64 → RBig is lossless when finite.
        if let Ok(r) = RBig::try_from(x) {
            return Value::Rat(r);
        }
        return Value::Unknown;
    }
    match BinFloat::try_from(x) {
        Ok(f) => Value::Float(f.with_precision(PREC).value()),
        Err(_) => Value::Unknown,
    }
}

/// Maximum exponent for which we still consider an `f64` "small enough" to
/// keep as an exact [`Value::Rat`] rather than promoting to [`Value::Float`].
///
/// Mirrors `maxExp` in Go's value.go.
const MAX_EXP: i32 = 4 << 10;

/// Returns true iff `x` is small enough to store as a [`Value::Rat`] without
/// blowing up rational arithmetic. Mirrors `smallFloat64` in Go's value.go.
fn small_float64(x: f64) -> bool {
    if x == 0.0 {
        return true;
    }
    let (_, exp) = frexp(x);
    -MAX_EXP < exp && exp < MAX_EXP
}

/// `frexp` decomposes a finite `f64` into a normalized fraction in `[0.5, 1)`
/// and a power of two, mirroring Go's `math.Frexp`.
fn frexp(x: f64) -> (f64, i32) {
    if x == 0.0 || !x.is_finite() {
        return (x, 0);
    }
    let bits = x.to_bits();
    let mut exp = ((bits >> 52) & 0x7ff) as i32;
    let mantissa = bits & 0x000f_ffff_ffff_ffff;
    if exp == 0 {
        // Subnormal: normalize.
        let lz = mantissa.leading_zeros() as i32 - (64 - 53);
        exp = 1 - lz;
    }
    let frac_bits = (bits & 0x800f_ffff_ffff_ffff) | (0x3fe_u64 << 52);
    (f64::from_bits(frac_bits), exp - 1022)
}

// ----------------------------------------------------------------------------
// Accessors

/// Returns the Go `bool` value of `x`, which must be a [`Kind::Bool`] or
/// [`Kind::Unknown`]. Unknown produces `false`.
///
/// # Panics
/// Panics if `x` is not Bool or Unknown.
pub fn bool_val(x: &Value) -> bool {
    match x {
        Value::Bool(b) => *b,
        Value::Unknown => false,
        other => panic!("{:?} not a Bool", other),
    }
}

/// Returns the Go `string` value of `x` as **bytes**, which must be a
/// [`Kind::String`] or [`Kind::Unknown`]. Unknown produces `""`.
///
/// Equivalent to `constant.StringVal`. Bytes rather than a Rust `String`
/// because Go strings are byte strings — see [`Value::String`]. Callers that
/// need text and can accept U+FFFD for the ill-formed bytes should use
/// [`string_val_lossy`].
///
/// # Panics
/// Panics if `x` is not String or Unknown.
pub fn string_val(x: &Value) -> Vec<u8> {
    match x {
        Value::String(s) => (**s).clone(),
        Value::Unknown => Vec::new(),
        other => panic!("{:?} not a String", other),
    }
}

/// Returns the length in bytes of `x`, which must be a [`Kind::String`] or
/// [`Kind::Unknown`]. Unknown produces 0.
///
/// Equivalent to `constant.StringLen` (go1.27). Unlike [`string_val`] it does
/// not copy the bytes.
///
/// # Panics
/// Panics if `x` is not String or Unknown.
pub fn string_len(x: &Value) -> i64 {
    match x {
        Value::String(s) => s.len() as i64,
        Value::Unknown => 0,
        other => panic!("{:?} not a String", other),
    }
}

/// [`string_val`] decoded as UTF-8, with ill-formed bytes replaced by U+FFFD.
///
/// This is the right accessor whenever the consumer would itself have ranged
/// over the string in Go: `for range s` yields U+FFFD for each ill-formed
/// byte, so the replacement is Go's own behaviour and not an approximation.
/// It is the wrong accessor whenever the bytes are handed to something that
/// inspects them — a parser, a hash, a comparison against another constant.
///
/// Uses [`crate::utf8::decode_lossy`], not `String::from_utf8_lossy`: the two
/// disagree on how many U+FFFD a truncated sequence produces.
///
/// # Panics
/// Panics if `x` is not String or Unknown.
pub fn string_val_lossy(x: &Value) -> String {
    crate::utf8::decode_lossy(&string_val(x))
}

/// Returns the Go `i64` value of `x` and whether the result is exact.
///
/// `x` must be a [`Kind::Int`] or [`Kind::Unknown`]. Unknown returns
/// `(0, false)`.
///
/// # Panics
/// Panics if `x` is not Int or Unknown.
pub fn int64_val(x: &Value) -> (i64, bool) {
    match x {
        Value::Int64(v) => (*v, true),
        Value::Int(v) => {
            // Mirrors Go: returns the low 64 bits, marked inexact.
            (i64::try_from(v).unwrap_or(0), false)
        }
        Value::Unknown => (0, false),
        other => panic!("{:?} not an Int", other),
    }
}

/// Returns the Go `u64` value of `x` and whether the result is exact.
///
/// `x` must be a [`Kind::Int`] or [`Kind::Unknown`]. Unknown returns
/// `(0, false)`.
///
/// # Panics
/// Panics if `x` is not Int or Unknown.
pub fn uint64_val(x: &Value) -> (u64, bool) {
    match x {
        Value::Int64(v) => (*v as u64, *v >= 0),
        Value::Int(v) => match u64::try_from(v) {
            Ok(u) => (u, true),
            Err(_) => (0, false),
        },
        Value::Unknown => (0, false),
        other => panic!("{:?} not an Int", other),
    }
}

/// Nearest `f32` value of `x` and whether the result is exact.
///
/// `x` must be numeric or [`Kind::Unknown`], but not [`Kind::Complex`].
/// Unknown returns `(0.0, false)`.
///
///
/// # Panics
/// Panics if `x` is not numeric or Unknown.
pub fn float32_val(x: &Value) -> (f32, bool) {
    match x {
        Value::Int64(v) => {
            let f = *v as f32;
            (f, (f as i64) == *v)
        }
        Value::Int(v) => {
            let (f, exact) = int_to_ieee(v, crate::helpers::IEEE_F32);
            (f as f32, exact)
        }
        Value::Rat(v) => {
            let (f, exact) = crate::helpers::rbig_to_ieee(v, crate::helpers::IEEE_F32);
            (f as f32, exact)
        }
        Value::Float(v) => {
            let (f, exact) = fbig_to_ieee(v, crate::helpers::IEEE_F32);
            (f as f32, exact)
        }
        Value::Unknown => (0.0, false),
        other => panic!("{:?} not a Float", other),
    }
}

/// Nearest `f64` value of `x` and whether the result is exact.
///
/// `x` must be numeric or [`Kind::Unknown`], but not [`Kind::Complex`].
/// Unknown returns `(0.0, false)`.
///
/// # Panics
/// Panics if `x` is not numeric or Unknown.
pub fn float64_val(x: &Value) -> (f64, bool) {
    match x {
        Value::Int64(v) => {
            let f = *v as f64;
            (f, (f as i64) == *v)
        }
        Value::Int(v) => int_to_ieee(v, crate::helpers::IEEE_F64),
        Value::Rat(v) => crate::helpers::rbig_to_ieee(v, crate::helpers::IEEE_F64),
        Value::Float(v) => fbig_to_ieee(v, crate::helpers::IEEE_F64),
        Value::Unknown => (0.0, false),
        other => panic!("{:?} not a Float", other),
    }
}

/// `newFloat().SetInt(x).Float64()`: an integer past [`PREC`] bits is
/// rounded to the 512-bit float first (its accuracy dropped), then to the
/// float64 — two roundings, as in Go (`2^600 + 2^547 + 2^88` rounds down
/// twice to `2^600`; `2^600 + 1` is then exact).
fn int_to_ieee(v: &IBig, fmt: crate::helpers::Ieee) -> (f64, bool) {
    fbig_to_ieee(&crate::helpers::round_to_prec(v.clone(), 0, PREC), fmt)
}

fn fbig_to_ieee(v: &BinFloat, fmt: crate::helpers::Ieee) -> (f64, bool) {
    let repr = v.repr();
    crate::helpers::exact_to_ieee(repr.significand(), repr.exponent(), fmt)
}

/// Untyped "dynamic" snapshot of a [`Value`], used by [`val`] / [`make`] as a
/// Rust-friendly alternative to Go's `any`-typed `Val()` / `Make()`.
///
/// The possible variants mirror the dynamic return types documented on
/// Go's [`constant.Val`](https://pkg.go.dev/go/constant#Val).
#[derive(Debug, Clone)]
pub enum ValRepr {
    /// Returned for [`Value::Unknown`] and [`Value::Complex`] — Go uses `nil`.
    Nil,
    Bool(bool),
    /// Go's `string` — bytes, see [`Value::String`].
    String(Vec<u8>),
    Int64(i64),
    Int(IBig),
    Rat(RBig),
    Float(BinFloat),
}

/// Returns a Rust-typed snapshot of the underlying value. Equivalent to
/// `constant.Val()` in Go (which returns `any`).
pub fn val(x: &Value) -> ValRepr {
    match x {
        Value::Bool(b) => ValRepr::Bool(*b),
        Value::String(s) => ValRepr::String((**s).clone()),
        Value::Int64(v) => ValRepr::Int64(*v),
        Value::Int(v) => ValRepr::Int(v.clone()),
        Value::Rat(v) => ValRepr::Rat(v.clone()),
        Value::Float(v) => ValRepr::Float(v.clone()),
        Value::Unknown | Value::Complex { .. } => ValRepr::Nil,
    }
}

/// Constructs a [`Value`] from a Rust-typed snapshot. Equivalent to
/// `constant.Make()` in Go. Anything not matched yields [`Value::Unknown`].
pub fn make(x: ValRepr) -> Value {
    match x {
        ValRepr::Bool(b) => make_bool(b),
        ValRepr::String(s) => make_string_bytes(s),
        ValRepr::Int64(v) => make_int64(v),
        ValRepr::Int(v) => helpers_make_int(v),
        ValRepr::Rat(v) => crate::helpers::make_rat(v),
        ValRepr::Float(v) => crate::helpers::make_float(v),
        ValRepr::Nil => Value::Unknown,
    }
}

/// Returns -1, 0, or 1 depending on whether `x < 0`, `x == 0`, or `x > 0`.
///
/// `x` must be numeric or [`Kind::Unknown`]. For complex values the result is
/// `0` iff `x == 0`, otherwise non-zero. For [`Value::Unknown`] the result is
/// `1` (mirroring Go, which uses this to suppress spurious division-by-zero
/// errors).
///
/// # Panics
/// Panics if `x` is not numeric / Unknown.
pub fn sign(x: &Value) -> i32 {
    match x {
        Value::Int64(v) => {
            if *v < 0 {
                -1
            } else if *v > 0 {
                1
            } else {
                0
            }
        }
        Value::Int(v) => ibig_signum(v),
        Value::Rat(v) => rbig_signum(v),
        Value::Float(v) => fbig_signum(v),
        Value::Complex { re, im } => sign(re) | sign(im),
        Value::Unknown => 1,
        other => panic!("{:?} not numeric", other),
    }
}

/// Returns the number of bits required to represent `|x|` in binary.
///
/// `x` must be [`Kind::Int`] or [`Kind::Unknown`]. Unknown returns `0`.
///
/// # Panics
/// Panics if `x` is not Int or Unknown.
pub fn bit_len(x: &Value) -> usize {
    match x {
        Value::Int64(v) => {
            let u = if *v < 0 {
                // Mirror Go's "uint64(-x)" without wraparound surprises.
                (v.unsigned_abs()) as u64
            } else {
                *v as u64
            };
            64 - u.leading_zeros() as usize
        }
        Value::Int(v) => v.bit_len(),
        Value::Unknown => 0,
        other => panic!("{:?} not an Int", other),
    }
}

// ----------------------------------------------------------------------------
// Display
//
// Go exposes two display forms:
//   String        — possibly shortened, for human consumption
//   ExactString   — full precision, suitable for round-tripping numerics
//
// We map `String` onto `fmt::Display`, and provide [`Value::exact_string`] for
// the full-precision form.

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Unknown => f.write_str("unknown"),
            Value::Bool(b) => write!(f, "{}", b),
            Value::String(s) => write!(f, "{}", quote_shortened(s)),
            Value::Int64(v) => write!(f, "{}", v),
            Value::Int(v) => write!(f, "{}", v),
            Value::Rat(v) => {
                if fbig_is_zero_rat(v) {
                    f.write_str("0")
                } else {
                    fmt::Display::fmt(v, f)
                }
            }
            Value::Float(v) => {
                if fbig_is_zero(v) {
                    f.write_str("0")
                } else {
                    fmt::Display::fmt(v, f)
                }
            }
            Value::Complex { re, im } => write!(f, "({} + {}i)", re, im),
        }
    }
}

impl Value {
    /// Returns a short, quoted (human-readable) form of the value, exactly as
    /// Go's `constant.Value.String()` does: strings are quoted and shortened,
    /// and floats and fractions are printed with `%.6g` (`3/2` is `1.5`,
    /// `1e30` is `1e+30`). [`fmt::Display`] differs for fractions (it prints
    /// them exactly) and is kept for its existing callers.
    ///
    /// Equivalent to Go's `constant.Value.String()`.
    pub fn go_string(&self) -> String {
        match self {
            Value::Rat(v) => {
                // ratVal.String is rtof(x).String().
                let fv = crate::helpers::rbig_to_fbig(v.clone());
                let (f, _) = fbig_to_ieee(&fv, crate::helpers::IEEE_F64);
                // `IsInt` of the rounded float, not of the fraction.
                let is_int = fv.repr().exponent() >= 0 || fv.repr().significand().is_zero();
                float_val_string(f, rbig_signum(v) == 0, is_int).unwrap_or_else(|| float_val_string_out_of_range(&fv))
            }
            Value::Float(v) => {
                let (f, _) = float64_val(self);
                let repr = v.repr();
                let is_int = repr.exponent() >= 0 || repr.significand().is_zero();
                float_val_string(f, fbig_is_zero(v), is_int).unwrap_or_else(|| float_val_string_out_of_range(v))
            }
            Value::Complex { re, im } => format!("({} + {}i)", re.go_string(), im.go_string()),
            _ => self.to_string(),
        }
    }


    ///
    /// Equivalent to Go's `constant.Value.ExactString()`.
    pub fn exact_string(&self) -> String {
        match self {
            Value::Unknown => self.to_string(),
            Value::Bool(_) => self.to_string(),
            Value::String(s) => quote(s),
            Value::Int64(_) | Value::Int(_) => self.to_string(),
            Value::Rat(v) => v.to_string(),
            Value::Float(v) => float_text_p(v),
            Value::Complex { re, im } => format!("({} + {}i)", re.exact_string(), im.exact_string()),
        }
    }
}

/// `big.Float.Text('p', 0)`, Go's `floatVal.ExactString`: `0`, or
/// `[-]0x.<hex mantissa>p±<exp>` with the mantissa in `[0.5, 1)`, its hex
/// digits msb-first and trailing zeros dropped.
fn float_text_p(v: &BinFloat) -> String {
    let repr = v.repr();
    let sig = repr.significand();
    if sig.is_zero() {
        return "0".to_string();
    }
    let neg = sig.sign() == dashu::base::Sign::Negative;
    let mag = sig.clone().unsigned_abs();
    let bits = mag.bit_len();
    let exp = repr.exponent() as i64 + bits as i64;
    let mag = mag << ((4 - bits % 4) % 4);
    let hex = format!("{:x}", mag);
    let hex = hex.trim_end_matches('0');
    format!("{}0x.{}p{}{}", if neg { "-" } else { "" }, hex, if exp >= 0 { "+" } else { "" }, exp)
}

fn fbig_is_zero_rat(r: &RBig) -> bool {
    use dashu::base::Sign::*;
    let num = r.numerator();
    matches!(num.sign(), Positive) && i64::try_from(num) == Ok(0)
}

/// Returns `s` wrapped in Go-style double-quote escaping.
///
/// A minimal implementation of `strconv.Quote` sufficient for displaying
/// constant values; full Unicode/printability handling can come later when we
/// port `strconv` proper.
///
/// The input is bytes because a Go string is bytes. `strconv.Quote` decodes
/// runes and writes each byte that does not start a well-formed rune as
/// `\xNN`, which is what keeps the quoted form round-trippable — that part is
/// ported exactly.
fn quote(s: &[u8]) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    let mut rest = s;
    while !rest.is_empty() {
        let (ch, width) = crate::utf8::decode_rune(rest);
        // `utf8.DecodeRune` returns (RuneError, 1) for a byte that does not
        // start a well-formed rune; Go writes those out as raw hex.
        let Some(ch) = ch else {
            out.push_str(&format!("\\x{:02x}", rest[0]));
            rest = &rest[1..];
            continue;
        };
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
        rest = &rest[width..];
    }
    out.push('"');
    out
}

/// Like [`quote`], but truncates with `...` if the quoted form exceeds
/// `MAX_LEN` runes. Matches the shortening done by Go's `stringVal.String`.
fn quote_shortened(s: &[u8]) -> String {
    const MAX_LEN: usize = 72;
    let quoted = quote(s);
    if quoted.chars().count() <= MAX_LEN {
        return quoted;
    }
    let mut out: String = quoted.chars().take(MAX_LEN - 3).collect();
    out.push_str("...");
    out
}

/// The float64-range half of Go's `floatVal.String`: `%.6g`, or the shortest
/// `%g` when `%.6g` would hide that a non-integer is not an integer. `None`
/// when `f` (the nearest float64) underflows to 0 or overflows to infinity;
/// the caller then uses [`float_val_string_out_of_range`].
fn float_val_string(f: f64, is_zero: bool, is_int: bool) -> Option<String> {
    if is_zero != (f == 0.0) || f.is_infinite() {
        return None;
    }
    let s = format_g(f, Some(6));
    if !is_int && !s.contains('.') {
        return Some(format_g(f, None));
    }
    Some(s)
}

/// The out-of-float64-range half of Go's `floatVal.String` (also reached by
/// `ratVal.String` through `rtof`): an approximate manual conversion to
/// `%.6ge%+d`. `mant` is the float with its exponent removed
/// (`0.5 <= |mant| < 1`), rounded to a float64; the decimal exponent is
/// `exp * log10(2)` truncated, its fractional part folded back into `mant`.
fn float_val_string_out_of_range(v: &BinFloat) -> String {
    use dashu::base::BitTest;
    let repr = v.repr();
    let sig = repr.significand();
    let bits = sig.bit_len() as i64;
    let exp = repr.exponent() as i64 + bits;
    // mant.Float64(): round to 53 bits (nearest even), then it is exact.
    let m53 = crate::helpers::round_to_prec(sig.clone(), 0, 53);
    let r = m53.repr();
    let hi = i64::try_from(r.significand()).expect("53-bit significand fits i64");
    let mut m = hi as f64 * 2f64.powi((r.exponent() as i64 - bits) as i32);
    let d = exp as f64 * std::f64::consts::LOG10_2;
    let mut e = d as i64;
    m *= 10f64.powf(d - e as f64);
    let am = m.abs();
    if am < 1.0 - 0.5e-6 {
        m *= 10.0;
        e -= 1;
    } else if am >= 10.0 {
        m /= 10.0;
        e += 1;
    }
    format!("{}e{:+}", format_g(m, Some(6)), e)
}

/// Go's `strconv.FormatFloat(f, 'g', prec, 64)` (`prec` `None` = shortest):
/// `%e` when the decimal exponent is < -4 or >= the precision (6 for the
/// shortest form), else `%f`; trailing zeros are dropped.
fn format_g(f: f64, prec: Option<usize>) -> String {
    if f == 0.0 {
        return if f.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    // Decimal digits and exponent, rounded to `prec` significant digits.
    let e_form = match prec {
        Some(p) => format!("{:.*e}", p.max(1) - 1, f),
        None => format!("{:e}", f),
    };
    let (mant, exp) = e_form.split_once('e').expect("{:e} has an exponent");
    let exp: i32 = exp.parse().expect("{:e} exponent is an integer");
    let neg = mant.starts_with('-');
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let eprec = match prec {
        Some(p) => p.max(1) as i32,
        None => 6,
    };
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if exp < -4 || exp >= eprec {
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if exp < 0 { '-' } else { '+' });
        let a = exp.unsigned_abs();
        if a < 10 {
            out.push('0');
        }
        out.push_str(&a.to_string());
    } else if exp < 0 {
        out.push_str("0.");
        for _ in 0..(-exp - 1) {
            out.push('0');
        }
        out.push_str(digits);
    } else {
        let int_len = exp as usize + 1;
        if digits.len() <= int_len {
            out.push_str(digits);
            for _ in digits.len()..int_len {
                out.push('0');
            }
        } else {
            out.push_str(&digits[..int_len]);
            out.push('.');
            out.push_str(&digits[int_len..]);
        }
    }
    out
}
