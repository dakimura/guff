//! Port of `constant.MakeFromLiteral` and its helpers.
//!
//! Parses a Go literal string (as produced by the lexer / `go/scanner`) into
//! a [`Value`]. The literal-kind tag (`tok`) is one of [`Token::INT`],
//! [`Token::FLOAT`], [`Token::IMAG`], [`Token::CHAR`], or [`Token::STRING`].
//!
//! The Go implementation defers parsing to the `strconv` package; here we
//! hand-roll the parts of `strconv.ParseInt`, `strconv.Unquote`, and float
//! parsing that are relevant to Go literal syntax. Invalid input produces
//! [`Value::Unknown`], matching Go's behavior.

use dashu::base::BitTest;

use dashu::integer::{IBig, UBig};
use dashu::rational::RBig;
use guff::token::Token;

use crate::helpers::{make_complex, make_int};
use crate::value::{make_int64, make_string_bytes, BinFloat, Value, PREC};

/// Parses a Go literal string into a constant [`Value`].
///
/// `tok` selects the literal kind. The trailing `_zero` argument exists for
/// API parity with Go's `MakeFromLiteral(lit, tok, zero uint)` — Go panics if
/// it's non-zero, and we mirror that.
///
/// Returns [`Value::Unknown`] when the literal string is syntactically
/// invalid for the given kind.
///
/// # Panics
/// Panics when `_zero` is non-zero (Go API parity), or when `tok` is not one
/// of the valid literal token kinds.
pub fn make_from_literal(lit: &str, tok: Token, _zero: u32) -> Value {
    assert!(_zero == 0, "make_from_literal called with non-zero last argument");
    match tok {
        Token::INT => parse_int_lit(lit).unwrap_or(Value::Unknown),
        Token::FLOAT => parse_float_lit(lit).unwrap_or(Value::Unknown),
        Token::IMAG => {
            // Strip trailing 'i' and parse as float.
            if let Some(stripped) = lit.strip_suffix('i') {
                if let Some(im) = parse_float_lit(stripped) {
                    return make_complex(make_int64(0), im);
                }
            }
            Value::Unknown
        }
        Token::CHAR => parse_char_lit(lit).unwrap_or(Value::Unknown),
        Token::STRING => parse_string_lit(lit).unwrap_or(Value::Unknown),
        other => panic!("{} is not a valid literal token", other.as_str()),
    }
}

// ----------------------------------------------------------------------------
// Number scanning: ports of math/big's `scanSign`, `nat.scan` (base 0) and
// `scanExponent`, which go/constant reaches through `Int.SetString(lit, 0)`,
// `Float.SetString` and `Rat.SetString`. They decide which spellings are
// numbers: a base prefix (`0b`, `0o`, `0x`, or a legacy-octal `0` for
// integers), `_` only after a digit or the prefix and before a digit, and a
// radix point in any base for floats.

/// The literal as Go's `strings.Reader` used as an `io.ByteScanner`.
struct Reader<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Reader<'a> {
    fn new(s: &'a str) -> Self {
        Reader { s: s.as_bytes(), i: 0 }
    }

    fn read(&mut self) -> Option<u8> {
        let c = *self.s.get(self.i)?;
        self.i += 1;
        Some(c)
    }

    /// Only after a successful [`Reader::read`], as Go's `UnreadByte`.
    fn unread(&mut self) {
        self.i -= 1;
    }

    fn at_eof(&self) -> bool {
        self.i >= self.s.len()
    }
}

/// `scanSign`: an optional `+` or `-`. `None` on an empty string (Go's EOF
/// error).
fn scan_sign(r: &mut Reader) -> Option<bool> {
    match r.read()? {
        b'-' => Some(true),
        b'+' => Some(false),
        _ => {
            r.unread();
            Some(false)
        }
    }
}

/// `nat.scan(r, 0, frac_ok)`: the magnitude, the base it was written in, and
/// the digit count — or, when a radix point was seen, `-(digits after it)`.
/// `None` is any of Go's errors (no digits, a misplaced `_`).
fn nat_scan(r: &mut Reader, mut frac_ok: bool) -> Option<(UBig, u32, i64)> {
    let mut prev = b'.';
    let mut inval_sep = false;
    let mut ch = r.read();
    let (mut b, mut prefix) = (10u32, 0u8);
    let mut count: i64 = 0;
    if ch == Some(b'0') {
        prev = b'0';
        count = 1;
        ch = r.read();
        if let Some(c) = ch {
            match c {
                b'b' | b'B' => (b, prefix) = (2, b'b'),
                b'o' | b'O' => (b, prefix) = (8, b'o'),
                b'x' | b'X' => (b, prefix) = (16, b'x'),
                _ if !frac_ok => (b, prefix) = (8, b'0'),
                _ => {}
            }
            if prefix != 0 {
                count = 0; // the prefix is not counted
                if prefix != b'0' {
                    ch = r.read();
                }
            }
        }
    }
    let mut digits = String::new();
    let mut dp: i64 = -1;
    while let Some(c) = ch {
        if c == b'.' && frac_ok {
            frac_ok = false;
            if prev == b'_' {
                inval_sep = true;
            }
            prev = b'.';
            dp = count;
        } else if c == b'_' {
            if prev != b'0' {
                inval_sep = true;
            }
            prev = b'_';
        } else {
            let d1 = match c {
                b'0'..=b'9' => u32::from(c - b'0'),
                b'a'..=b'z' => u32::from(c - b'a') + 10,
                b'A'..=b'Z' => u32::from(c - b'A') + 10,
                _ => u32::MAX,
            };
            if d1 >= b {
                r.unread(); // not part of the number
                break;
            }
            prev = b'0';
            count += 1;
            digits.push(c as char);
        }
        ch = r.read();
    }
    if inval_sep || prev == b'_' {
        return None;
    }
    if count == 0 {
        if prefix == b'0' {
            // A lone legacy-octal `0`.
            return Some((UBig::ZERO, 10, 1));
        }
        return None;
    }
    let z = if digits.is_empty() {
        // Only the leading `0` (`0`, `0.`).
        UBig::ZERO
    } else {
        UBig::from_str_radix(&digits, b).ok()?
    };
    if dp >= 0 {
        count = dp - count;
    }
    Some((z, b, count))
}

/// `scanExponent(r, true, true)`: an optional `e`/`E` (base 10) or `p`/`P`
/// (base 2) exponent with `_` separators. `(0, 10)` when there is none.
fn scan_exponent(r: &mut Reader) -> Option<(i64, u32)> {
    let Some(ch) = r.read() else {
        return Some((0, 10));
    };
    let base = match ch {
        b'e' | b'E' => 10,
        b'p' | b'P' => 2,
        _ => {
            r.unread();
            return Some((0, 10));
        }
    };
    let mut digits = String::new();
    let mut ch = r.read();
    if let Some(c @ (b'+' | b'-')) = ch {
        if c == b'-' {
            digits.push('-');
        }
        ch = r.read();
    }
    let mut prev = b'.';
    let mut inval_sep = false;
    let mut has_digits = false;
    while let Some(c) = ch {
        if c.is_ascii_digit() {
            digits.push(c as char);
            prev = b'0';
            has_digits = true;
        } else if c == b'_' {
            if prev != b'0' {
                inval_sep = true;
            }
            prev = b'_';
        } else {
            r.unread();
            break;
        }
        ch = r.read();
    }
    if !has_digits {
        return None;
    }
    // strconv.ParseInt: an exponent past int64 is an error.
    let exp: i64 = digits.parse().ok()?;
    if inval_sep || prev == b'_' {
        return None;
    }
    Some((exp, base))
}

// ----------------------------------------------------------------------------
// Integer literals

/// `strconv.ParseInt(lit, 0, 64)`, else `Int.SetString(lit, 0)`: both accept
/// the same spellings, so one scan serves.
fn parse_int_lit(lit: &str) -> Option<Value> {
    let mut r = Reader::new(lit);
    let neg = scan_sign(&mut r)?;
    let (mag, _, _) = nat_scan(&mut r, false)?;
    if !r.at_eof() {
        return None;
    }
    let v = IBig::from(mag);
    Some(make_int(if neg { -v } else { v }))
}

// ----------------------------------------------------------------------------
// Float literals

/// A scanned float literal: `mant * 2^exp2 * 5^exp5`, the exponents being
/// the radix point's and the exponent's contributions (Go splits `10^e` into
/// `2^e * 5^e`).
struct FloatLit {
    neg: bool,
    mant: UBig,
    exp2: i64,
    exp5: i64,
}

/// The scan shared by `Float.SetString` and `Rat.SetString`: sign, mantissa
/// with an optional radix point in its base, exponent, end of string.
fn scan_float_lit(lit: &str) -> Option<FloatLit> {
    let mut r = Reader::new(lit);
    let neg = scan_sign(&mut r)?;
    let (mant, base, fcount) = nat_scan(&mut r, true)?;
    let (exp, ebase) = scan_exponent(&mut r)?;
    if !r.at_eof() {
        return None;
    }
    let (mut exp2, mut exp5) = (0i64, 0i64);
    if fcount < 0 {
        let d = fcount;
        match base {
            10 => (exp5, exp2) = (d, d),
            2 => exp2 = d,
            8 => exp2 = d.wrapping_mul(3),
            _ => exp2 = d.wrapping_mul(4),
        }
    }
    if ebase == 10 {
        exp5 = exp5.wrapping_add(exp);
    }
    exp2 = exp2.wrapping_add(exp);
    Some(FloatLit { neg, mant, exp2, exp5 })
}

/// `makeFloatFromLiteral`: parse as a 512-bit big.Float first, and only when
/// that float is small (`smallFloat`) re-parse the literal exactly as a
/// rational. A float that underflowed to zero re-parses as `0` (Go's issue
/// 20228) — the exact rational of `6e-1886451601` would never finish. The
/// rational is kept as `ratVal` even when it is an integer (`0x1p2` is a
/// Float-kind `4`).
fn parse_float_lit(lit: &str) -> Option<Value> {
    let l = scan_float_lit(lit)?;
    let f = big_float_from_lit(&l)?;
    let v = if f.repr().is_infinite() {
        Value::Unknown
    } else if crate::helpers::small_float(&f) {
        if f.repr().is_zero() {
            Value::Rat(RBig::ZERO)
        } else {
            match rat_from_lit(&l) {
                Some(r) => Value::Rat(r),
                None => Value::Float(f),
            }
        }
    } else {
        Value::Float(f)
    };
    Some(apply_sign(v, l.neg))
}

/// Apply a leading minus sign by negating the numeric `Value`.
fn apply_sign(v: Value, negative: bool) -> Value {
    if !negative {
        return v;
    }
    match v {
        Value::Int64(n) => match n.checked_neg() {
            Some(m) => Value::Int64(m),
            None => make_int(-IBig::from(n)),
        },
        Value::Int(n) => make_int(-n),
        Value::Rat(r) => Value::Rat(-r),
        Value::Float(f) => Value::Float(f.with_precision(PREC).value().neg()),
        other => other,
    }
}

/// The rest of `big.Float.scan` at precision [`PREC`]: the normalised
/// binary exponent must fit big.Float's int32 (`None` is Go's `exponent
/// overflow`); with no decimal exponent the exact mantissa is rounded once,
/// otherwise `5^|exp5|` from [`big_float_pow5`] is multiplied or divided in
/// with a single rounding. Past the exponent range the result is ±0 or ±Inf.
///
/// The exponent never becomes an exact power here, so a literal like
/// `1e-600000000` or `0x1p-2000000000` parses in microseconds.
fn big_float_from_lit(l: &FloatLit) -> Option<BinFloat> {
    let bits = l.mant.bit_len() as i64;
    if bits == 0 {
        return Some(BinFloat::ZERO.with_precision(PREC).value());
    }
    let top = bits.wrapping_add(l.exp2);
    if top < i32::MIN as i64 || top > i32::MAX as i64 {
        return None;
    }
    let e = isize::try_from(l.exp2).ok()?;
    let m = IBig::from(l.mant.clone());
    Some(if l.exp5 == 0 {
        crate::helpers::round_exact(m, e)
    } else {
        let x = BinFloat::from_parts(m, e);
        let p = big_float_pow5(l.exp5.unsigned_abs());
        if l.exp5 < 0 {
            crate::helpers::fbig_quo(&x, &p)
        } else {
            crate::helpers::fbig_mul(&x, &p)
        }
    })
}

/// The exact `Rat.SetString` of a scanned literal, or `None` where Go gives
/// up on an excessively large exponent (`|exp5| > 1e6`, `|exp2| > 1e7`).
fn rat_from_lit(l: &FloatLit) -> Option<RBig> {
    let mut num = IBig::from(l.mant.clone());
    let mut den = UBig::ONE;
    if l.exp5 != 0 {
        let n = l.exp5.checked_abs()?;
        if n > 1_000_000 {
            return None;
        }
        let p = UBig::from(5u32).pow(n as usize);
        if l.exp5 > 0 {
            num *= IBig::from(p);
        } else {
            den = p;
        }
    }
    if !(-10_000_000..=10_000_000).contains(&l.exp2) {
        return None;
    }
    if l.exp2 > 0 {
        num <<= l.exp2 as usize;
    } else if l.exp2 < 0 {
        den <<= (-l.exp2) as usize;
    }
    Some(RBig::from_parts(num, den))
}

/// `big.Float.pow5` on a float of precision `PREC + 64`: `5^n` exactly from
/// the table up to `5^27`, beyond it repeated squaring of a `PREC + 128`-bit
/// `5` multiplied into the `5^27` start. The rounding of each step is Go's,
/// so the last bits of a huge-exponent literal match go/constant.
fn big_float_pow5(n: u64) -> BinFloat {
    const M: u64 = 27;
    // Exact product, one rounding to `prec` (dashu's `Context::mul` can
    // leave an extra bit, and its rounding misjudges some halves; see
    // `round_to_prec`).
    let mul = |x: &BinFloat, y: &BinFloat, prec: usize| {
        let (x, y) = (x.repr(), y.repr());
        crate::helpers::round_to_prec(
            x.significand() * y.significand(),
            x.exponent() + y.exponent(),
            prec,
        )
    };
    let exact = |k: u64| BinFloat::from(dashu::integer::UBig::from(5u32).pow(k as usize));
    if n <= M {
        return exact(n).with_precision(PREC + 64).value();
    }
    let mut z = exact(M).with_precision(PREC + 64).value();
    let mut f = exact(1).with_precision(PREC + 128).value();
    let mut n = n - M;
    while n > 0 {
        if n & 1 != 0 {
            z = mul(&z, &f, PREC + 64);
        }
        f = mul(&f, &f, PREC + 128);
        n >>= 1;
    }
    z
}

// ----------------------------------------------------------------------------
// Char and String literals

fn parse_char_lit(lit: &str) -> Option<Value> {
    // Must be `'<content>'` with at least 2 chars.
    if lit.len() < 2 {
        return None;
    }
    let inner = lit.strip_prefix('\'')?.strip_suffix('\'')?;
    let (decoded, rest) = decode_escape(inner.as_bytes(), b'\'')?;
    if !rest.is_empty() {
        return None; // char literal must contain exactly one rune
    }
    // A rune constant is the code point, so `'\xff'` is 255 — the same number
    // the byte escape contributes to a string.
    Some(make_int64(match decoded {
        Escaped::Byte(b) => i64::from(b),
        Escaped::Rune(ch) => ch as i64,
    }))
}

fn parse_string_lit(lit: &str) -> Option<Value> {
    // Two forms: interpreted `"..."` with escapes, or raw `` `...` ``.
    // (`\r` inside a raw string is already stripped by the scanner, as in
    // go/scanner — `strconv.Unquote` would otherwise do it here.)
    if let Some(inner) = lit.strip_prefix('`').and_then(|s| s.strip_suffix('`')) {
        return Some(make_string_bytes(inner.as_bytes()));
    }
    let inner = lit.strip_prefix('"')?.strip_suffix('"')?;
    let mut out: Vec<u8> = Vec::with_capacity(inner.len());
    let mut remaining = inner.as_bytes();
    while !remaining.is_empty() {
        let (decoded, rest) = decode_escape(remaining, b'"')?;
        match decoded {
            Escaped::Byte(b) => out.push(b),
            Escaped::Rune(ch) => {
                let mut buf = [0u8; 4];
                out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
            }
        }
        remaining = rest;
    }
    Some(make_string_bytes(out))
}

/// What one escape sequence contributes to a string literal.
///
/// Go's `strconv.UnquoteChar` returns a `multibyte` flag alongside the rune
/// for exactly this reason: `\xff` and `\377` name a **byte**, and appending
/// them as a rune would UTF-8 encode 0xFF into the two bytes 0xC3 0xBF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Escaped {
    Byte(u8),
    Rune(char),
}

/// Decode one rune from `s`, handling a single Go escape sequence if `s`
/// starts with `\`. The `quote` argument is the surrounding quote character
/// (`'` or `"`) and must be escaped inside the literal.
///
/// Bytes rather than `&str` so that `\xff` survives; the non-escape path still
/// decodes a whole rune, because the caller's input came from a `&str` and is
/// therefore well-formed UTF-8 there.
///
/// Returns `(decoded, remaining_bytes)` on success.
fn decode_escape(s: &[u8], quote: u8) -> Option<(Escaped, &[u8])> {
    let first = *s.first()?;
    if first != b'\\' {
        if first == quote {
            // An unescaped quote character is invalid inside the literal body.
            return None;
        }
        // Bounded: `decode_rune` looks at the leading sequence only, so a long
        // literal is not re-validated once per character.
        let (ch, width) = crate::utf8::decode_rune(s);
        return Some((Escaped::Rune(ch?), &s[width..]));
    }
    // Escape sequence: \x..
    let after_backslash = &s[1..];
    let esc = *after_backslash.first()?;
    let after_esc = &after_backslash[1..];
    let (decoded, rest) = match esc {
        b'a' => (Escaped::Rune('\x07'), after_esc),
        b'b' => (Escaped::Rune('\x08'), after_esc),
        b'f' => (Escaped::Rune('\x0c'), after_esc),
        b'n' => (Escaped::Rune('\n'), after_esc),
        b'r' => (Escaped::Rune('\r'), after_esc),
        b't' => (Escaped::Rune('\t'), after_esc),
        b'v' => (Escaped::Rune('\x0b'), after_esc),
        b'\\' => (Escaped::Rune('\\'), after_esc),
        b'\'' | b'"' => (Escaped::Rune(esc as char), after_esc),
        b'x' => decode_hex_byte_escape(after_esc)?,
        b'u' => decode_unicode_escape(after_esc, 4)?,
        b'U' => decode_unicode_escape(after_esc, 8)?,
        b'0'..=b'7' => decode_octal_escape(esc, after_esc)?,
        _ => return None,
    };
    Some((decoded, rest))
}

/// `\xNN` — two hex digits naming one raw byte, not a code point.
fn decode_hex_byte_escape(s: &[u8]) -> Option<(Escaped, &[u8])> {
    let digits = s.get(..2)?;
    let value = hex_value(digits)?;
    Some((Escaped::Byte(value as u8), &s[2..]))
}

/// `\uNNNN` / `\UNNNNNNNN` — a code point, UTF-8 encoded by the caller. Go
/// rejects surrogate halves and anything above U+10FFFF, and so does
/// `char::from_u32`.
fn decode_unicode_escape(s: &[u8], n: usize) -> Option<(Escaped, &[u8])> {
    let digits = s.get(..n)?;
    let code = hex_value(digits)?;
    let ch = char::from_u32(code)?;
    Some((Escaped::Rune(ch), &s[n..]))
}

/// `\NNN` — three octal digits naming one raw byte. Go rejects values above
/// 255 ("octal escape value > 255"), which is why this cannot reuse the
/// code-point path.
fn decode_octal_escape(first: u8, rest: &[u8]) -> Option<(Escaped, &[u8])> {
    let next2 = rest.get(..2)?;
    let mut value = u32::from(first - b'0');
    for &b in next2 {
        if !(b'0'..=b'7').contains(&b) {
            return None;
        }
        value = value * 8 + u32::from(b - b'0');
    }
    if value > 255 {
        return None;
    }
    Some((Escaped::Byte(value as u8), &rest[2..]))
}

/// Parse `digits` as hex. `None` unless every byte is an ASCII hex digit —
/// `u32::from_str_radix` would accept a leading `+`, and slicing a `&str` at a
/// fixed offset would panic on a multi-byte char.
fn hex_value(digits: &[u8]) -> Option<u32> {
    let mut value: u32 = 0;
    for &b in digits {
        if !b.is_ascii_hexdigit() {
            return None;
        }
        value = value * 16 + u32::from((b as char).to_digit(16)?);
    }
    Some(value)
}

// ----------------------------------------------------------------------------
// Glue for f.neg() on BinFloat — Std's `Neg` is available via the `-` op too.

trait NegInplace: Sized {
    fn neg(self) -> Self;
}
impl NegInplace for BinFloat {
    fn neg(self) -> Self {
        -self
    }
}
