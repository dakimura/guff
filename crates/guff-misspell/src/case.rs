//! Word casing helpers (port of `misspell/case.go`).

use std::borrow::Cow;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseStyle {
    Lower,
    Upper,
    Title,
    Unknown,
}

/// Returns what case style a word is in.
pub fn case_style(word: &[u8]) -> CaseStyle {
    let mut upper_count = 0usize;
    let mut lower_count = 0usize;

    for &ch in word {
        match ch {
            b'a'..=b'z' => lower_count += 1,
            b'A'..=b'Z' => upper_count += 1,
            _ => {}
        }
    }

    match (upper_count, lower_count) {
        (u, 0) if u > 0 => CaseStyle::Upper,
        (0, l) if l > 0 => CaseStyle::Lower,
        (1, l) if l > 0 => {
            if word.first().is_some_and(u8::is_ascii_uppercase) {
                CaseStyle::Title
            } else {
                CaseStyle::Unknown
            }
        }
        _ => CaseStyle::Unknown,
    }
}

/// The replacement `val`, cased like the text it replaces (the `switch` in
/// `genericReplacer.WriteString`).
pub fn apply_case(val: &str, style: CaseStyle) -> Cow<'_, str> {
    match style {
        CaseStyle::Unknown => Cow::Borrowed(val),
        CaseStyle::Upper => Cow::Owned(go_upper(val)),
        CaseStyle::Lower => Cow::Owned(go_lower(val)),
        CaseStyle::Title => {
            let Some(first) = val.chars().next() else {
                return Cow::Borrowed(val);
            };
            // `val[:1]` is a byte. Cutting a multi-byte character there leaves
            // invalid UTF-8, and `strings.ToUpper` writes U+FFFD for each byte.
            let mut out = if first.is_ascii() {
                String::from(first.to_ascii_uppercase())
            } else {
                "\u{fffd}".repeat(first.len_utf8())
            };
            out.push_str(&go_lower(&val[first.len_utf8()..]));
            Cow::Owned(out)
        }
    }
}

/// `strings.ToUpper`: one character for one, so `ß` stays.
fn go_upper(s: &str) -> String {
    s.chars().map(upper_char).collect()
}

/// `strings.ToLower`.
pub fn go_lower(s: &str) -> String {
    s.chars().map(lower_char).collect()
}

/// A key for `strings.EqualFold`: equal for strings that differ only in case.
pub fn fold(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            // Folds to nothing else, although it has a lower case.
            '\u{130}' => c,
            // Through the upper case, for U+017F (`s`) and U+03C2 (final sigma).
            _ => lower_char(upper_char(c)),
        })
        .collect()
}

/// `unicode.ToUpper`. Rust has only the full mapping, which expands some
/// characters; Go's stays with one character.
fn upper_char(c: char) -> char {
    let mut full = c.to_uppercase();
    match (full.next(), full.next()) {
        (Some(upper), None) => upper,
        _ => match c {
            // Greek with iota subscript.
            '\u{1f80}'..='\u{1f87}' | '\u{1f90}'..='\u{1f97}' | '\u{1fa0}'..='\u{1fa7}' => {
                char::from_u32(c as u32 + 8).unwrap_or(c)
            }
            '\u{1fb3}' | '\u{1fc3}' | '\u{1ff3}' => char::from_u32(c as u32 + 9).unwrap_or(c),
            _ => c,
        },
    }
}

/// `unicode.ToLower`. U+0130 is the only character Rust expands here.
fn lower_char(c: char) -> char {
    match c {
        '\u{130}' => 'i',
        _ => c.to_lowercase().next().unwrap_or(c),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_maps_are_one_to_one() {
        assert_eq!(go_lower("\u{130}STANBUL"), "istanbul");
        assert_eq!(go_upper("stra\u{df}e \u{1fb3}\u{1f80}\u{1fa7}"), "STRA\u{df}E \u{1fbc}\u{1f88}\u{1faf}");
        assert_eq!(apply_case("\u{e9}cole", CaseStyle::Title), "\u{fffd}\u{fffd}cole");
        assert_eq!(apply_case("fOO", CaseStyle::Title), "Foo");
    }

    #[test]
    fn fold_is_equal_fold() {
        assert_eq!(fold("\u{17f}epeRate"), "seperate");
        assert_eq!(fold("\u{3a3}\u{3c2}"), fold("\u{3c3}\u{3c3}"));
        assert_ne!(fold("\u{130}"), fold("i"));
    }
}
