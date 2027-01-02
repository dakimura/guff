//! Go's `time.ParseDuration`, for `--timeout` / `run.timeout`.

use std::time::Duration;

/// Package `time`'s own `quote`, which writes out the bytes of anything that is
/// not printable ASCII.
fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for b in s.bytes() {
        match b {
            b'"' | b'\\' => out.extend(['\\', char::from(b)]),
            b' '..=0x7f => out.push(char::from(b)),
            _ => out.push_str(&format!("\\x{b:02x}")),
        }
    }
    out.push('"');
    out
}

/// `time.ParseDuration`. A negative duration comes back as zero: both mean no
/// timeout (`if c.cfg.Run.Timeout > 0`).
pub fn parse_go_duration(s: &str) -> Result<Duration, String> {
    let nanos = parse_nanos(s)?;
    Ok(Duration::from_nanos(u64::try_from(nanos).unwrap_or(0)))
}

const MAX: u64 = 1 << 63;

/// `leadingInt`: the digits at the start of `s`, or `None` on overflow.
fn leading_int(s: &str) -> Option<(u64, &str)> {
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let mut x: u64 = 0;
    for b in s[..end].bytes() {
        x = x.checked_mul(10)?.checked_add(u64::from(b - b'0'))?;
        if x > MAX {
            return None;
        }
    }
    Some((x, &s[end..]))
}

/// `leadingFraction`: digits past the precision of an `i64` are dropped.
fn leading_fraction(s: &str) -> (u64, f64, &str) {
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let (mut x, mut scale) = (0u64, 1.0);
    for b in s[..end].bytes() {
        let Some(y) = x.checked_mul(10).map(|y| y + u64::from(b - b'0')).filter(|&y| y <= MAX) else {
            break;
        };
        x = y;
        scale *= 10.0;
    }
    (x, scale, &s[end..])
}

fn parse_nanos(orig: &str) -> Result<i64, String> {
    let invalid = || format!("time: invalid duration {}", quote(orig));
    let neg = orig.starts_with('-');
    let mut s = orig.strip_prefix(['-', '+']).unwrap_or(orig);
    if s == "0" {
        return Ok(0);
    }
    if s.is_empty() {
        return Err(invalid());
    }
    let mut total: u64 = 0;
    while !s.is_empty() {
        if !s.starts_with(|c: char| c == '.' || c.is_ascii_digit()) {
            return Err(invalid());
        }
        let (mut v, rest) = leading_int(s).ok_or_else(invalid)?;
        let mut digits = rest.len() != s.len();
        s = rest;
        let (mut f, mut scale) = (0, 1.0);
        if let Some(after) = s.strip_prefix('.') {
            let rest;
            (f, scale, rest) = leading_fraction(after);
            digits |= rest.len() != after.len();
            s = rest;
        }
        if !digits {
            return Err(invalid());
        }
        let end = s.find(|c: char| c == '.' || c.is_ascii_digit()).unwrap_or(s.len());
        if end == 0 {
            return Err(format!("time: missing unit in duration {}", quote(orig)));
        }
        let name = &s[..end];
        s = &s[end..];
        let unit: u64 = match name {
            "ns" => 1,
            // U+00B5, the micro sign, and U+03BC, the Greek letter.
            "us" | "\u{b5}s" | "\u{3bc}s" => 1_000,
            "ms" => 1_000_000,
            "s" => 1_000_000_000,
            "m" => 60_000_000_000,
            "h" => 3_600_000_000_000,
            _ => {
                return Err(format!(
                    "time: unknown unit {} in duration {}",
                    quote(name),
                    quote(orig)
                ))
            }
        };
        v = v.checked_mul(unit).filter(|&v| v <= MAX).ok_or_else(invalid)?;
        if f > 0 {
            v += (f as f64 * (unit as f64 / scale)) as u64;
        }
        total = total.checked_add(v).filter(|&t| t <= MAX).ok_or_else(invalid)?;
    }
    if neg {
        return Ok((total as i64).wrapping_neg());
    }
    i64::try_from(total).map_err(|_| invalid())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_what_go_parses() {
        for (s, nanos) in [
            ("0", 0),
            ("-0", 0),
            ("+0", 0),
            ("0s", 0),
            ("30s", 30_000_000_000),
            ("+5m", 300_000_000_000),
            ("-1.5s", -1_500_000_000),
            ("1h30m", 5_400_000_000_000),
            (".5s", 500_000_000),
            ("1.s", 1_000_000_000),
            ("1\u{b5}s", 1_000),
            ("1\u{3bc}s", 1_000),
            ("2us3ns", 2_003),
            ("0.3333333333333333333h", 1_200_000_000_000),
            ("9223372036854775807ns", i64::MAX),
            ("-9223372036854775808ns", i64::MIN),
        ] {
            assert_eq!(parse_nanos(s), Ok(nanos), "{s}");
        }
        assert_eq!(parse_go_duration("-1s"), Ok(Duration::ZERO));
        assert_eq!(parse_go_duration("5m"), Ok(Duration::from_secs(300)));
    }

    #[test]
    fn rejects_what_go_rejects() {
        for (s, err) in [
            ("", "time: invalid duration \"\""),
            ("-", "time: invalid duration \"-\""),
            (".s", "time: invalid duration \".s\""),
            (" 5m", "time: invalid duration \" 5m\""),
            ("1h 30m", "time: unknown unit \"h \" in duration \"1h 30m\""),
            ("\u{e9}\n\"", "time: invalid duration \"\\xc3\\xa9\\x0a\\\"\""),
            ("5", "time: missing unit in duration \"5\""),
            ("5x", "time: unknown unit \"x\" in duration \"5x\""),
            ("5M", "time: unknown unit \"M\" in duration \"5M\""),
            ("9223372036854775808ns", "time: invalid duration \"9223372036854775808ns\""),
            ("3000000h", "time: invalid duration \"3000000h\""),
        ] {
            assert_eq!(parse_go_duration(s), Err(err.to_string()), "{s}");
        }
    }
}
