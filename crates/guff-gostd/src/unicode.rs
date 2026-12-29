//! `unicode.SimpleFold` and `strings.EqualFold`.
//!
//! Two crates need simple case folding: `guff-staticcheck`'s `regexp/syntax`
//! port walks fold orbits for `(?i)`, and `guff-types` compares names with
//! `strings.EqualFold` wherever go/types looks a name up ignoring case
//! (`Object.sameId` with `foldCase`, `Named.lookupMethod`,
//! `Scope.lookupIgnoringCase`). That is folding over all of Unicode, not ASCII:
//! `ſ` is fold-equal to `s`, the Kelvin sign to `k`, and Σ σ ς are one orbit —
//! while `İ` is not fold-equal to `i` although `ToLower(İ)` is `i`, so neither
//! `eq_ignore_ascii_case` nor a `to_lowercase` comparison is the same function.
//!
//! The table is `compat/oracles/regen.sh gofold-table`, generated with the Go
//! that built the pinned golangci-lint; `tests/equal_fold.rs` replays the
//! `gofold` oracle's `strings.EqualFold` answers against [`equal_fold`].

use crate::simplefold_table::SIMPLE_FOLD;

const MAX_RUNE: i32 = 0x10_FFFF;

/// `unicode.SimpleFold`: the smallest rune `> r` in `r`'s fold orbit, or the
/// smallest in the orbit if there is none. Runes outside `0..=MaxRune` and
/// runes with no case mapping map to themselves.
pub fn simple_fold(r: i32) -> i32 {
    if !(0..=MAX_RUNE).contains(&r) {
        return r;
    }
    let key = r as u32;
    match SIMPLE_FOLD.binary_search_by_key(&key, |&(k, _)| k) {
        Ok(i) => SIMPLE_FOLD[i].1 as i32,
        Err(_) => r,
    }
}

/// The runes of `lo..=hi` that [`simple_fold`] does not map to themselves.
pub(crate) fn folding_runes(lo: i32, hi: i32) -> impl Iterator<Item = i32> {
    let from = SIMPLE_FOLD.partition_point(|&(r, _)| i64::from(r) < i64::from(lo));
    SIMPLE_FOLD[from..].iter().map(|&(r, _)| r as i32).take_while(move |&r| r <= hi)
}

/// `strings.EqualFold`: whether `s` and `t` are equal under simple Unicode
/// case folding.
///
/// Go walks the strings rune by rune (with an ASCII fast path that answers the
/// same), so a `&str` — always valid UTF-8 — needs no `RuneError` handling.
pub fn equal_fold(s: &str, t: &str) -> bool {
    if s.is_ascii() && t.is_ascii() {
        return s.eq_ignore_ascii_case(t);
    }
    let mut ti = t.chars();
    for sc in s.chars() {
        let Some(tc) = ti.next() else {
            return false;
        };
        let (mut sr, mut tr) = (sc as i32, tc as i32);
        if sr == tr {
            continue;
        }
        // Make sr < tr to simplify what follows.
        if tr < sr {
            std::mem::swap(&mut sr, &mut tr);
        }
        // Fast check for ASCII.
        if tr < 0x80 {
            // ASCII only, sr/tr must be upper/lower case.
            if (b'A' as i32..=b'Z' as i32).contains(&sr) && tr == sr + (b'a' - b'A') as i32 {
                continue;
            }
            return false;
        }
        // General case. SimpleFold(x) returns the next equivalent rune > x
        // or wraps around to smaller values.
        let mut r = simple_fold(sr);
        while r != sr && r < tr {
            r = simple_fold(r);
        }
        if r == tr {
            continue;
        }
        return false;
    }
    ti.next().is_none()
}
