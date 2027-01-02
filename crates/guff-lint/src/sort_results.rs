//! golangci `processors.SortResults` — the last processor, which puts the
//! report in `output.sort-order` order (default `[linter, file]`).
//!
//! It runs after `PathPrettifier`, so `file` compares the path *as printed*
//! (relative, `path-prefix`ed or absolute), and after `Severity`, so `severity`
//! compares the assigned severity. In guff that is the end of
//! `LintResult::filter_issues_fixing`.
//!
//! The comparator is not a total order: `numericCompare` calls a line or column
//! `<= 0` equal to anything, so `(5:0)` equals both `(5:1)` and `(5:3)`, which
//! do not equal each other. Rust's `sort_by` may panic on such a comparator and
//! would in any case resolve ties differently, so the sort is a port of the one
//! upstream runs, `slices.SortFunc` (pdqsort, unstable): with the same input
//! order it leaves equal issues where golangci leaves them.

use std::cmp::Ordering;

use guff::gosort::sort_func;

use crate::exclude::Issue;

/// `config.Output.validateSortOrder`.
pub fn validate_sort_order(order: &[String]) -> Result<(), String> {
    const VALID: [&str; 3] = ["linter", "file", "severity"];
    // Upstream counts substrings of the space-joined list, not list entries.
    // With only these three names the two agree, and an unknown name fails
    // the second check anyway, but the repeated-name check comes first.
    let all = order.join(" ");
    for name in order {
        if all.matches(name.as_str()).count() > 1 {
            return Err(format!("the sort-order name {name:?} is repeated several times"));
        }
        if !VALID.contains(&name.as_str()) {
            return Err(format!("unsupported sort-order name {name:?}"));
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Key {
    FileName,
    Line,
    Column,
    Linter,
    Severity,
}

/// `SortResults.Process`. `order` has passed [`validate_sort_order`]; an
/// unknown name is skipped (upstream returns an error that the validator has
/// already made unreachable).
pub fn sort_results(issues: &mut [Issue], order: &[String]) {
    let default = ["linter".to_string(), "file".to_string()];
    let order: &[String] = if order.is_empty() { &default } else { order };
    let mut keys = Vec::new();
    for name in order {
        match name.as_str() {
            "file" => keys.extend([Key::FileName, Key::Line, Key::Column]),
            "linter" => keys.push(Key::Linter),
            "severity" => keys.push(Key::Severity),
            _ => {}
        }
    }
    sort_func(issues, |a, b| {
        for k in &keys {
            let c = match k {
                Key::FileName => a.filename.cmp(&b.filename),
                Key::Line => numeric_compare(a.line, b.line),
                Key::Column => numeric_compare(a.column, b.column),
                Key::Linter => a.from_linter.cmp(&b.from_linter),
                Key::Severity => severity_compare(&a.severity, &b.severity),
            };
            if c != Ordering::Equal {
                return c;
            }
        }
        Ordering::Equal
    });
}

/// `severityCompare`: the classic names in importance order, then anything
/// else — which sorts *before* every classic name — by string.
fn severity_compare(a: &str, b: &str) -> Ordering {
    const CLASSIC: [&str; 5] = ["low", "medium", "high", "warning", "error"];
    let ia = CLASSIC.iter().position(|c| *c == a);
    let ib = CLASSIC.iter().position(|c| *c == b);
    match (ia, ib) {
        (Some(x), Some(y)) => x.cmp(&y),
        (Some(_), None) => Ordering::Greater,
        (None, Some(_)) => Ordering::Less,
        (None, None) => a.cmp(b),
    }
}

/// `numericCompare`: a value `<= 0` (unknown line or column) equals anything.
fn numeric_compare(a: i64, b: i64) -> Ordering {
    if a <= 0 || b <= 0 {
        return Ordering::Equal;
    }
    a.cmp(&b)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A splitmix-style generator, so the property test needs no crate.
    fn rng(seed: &mut u64) -> u64 {
        *seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = *seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    #[test]
    fn sort_func_sorts_every_shape() {
        let mut seed = 7;
        for n in [0usize, 1, 2, 11, 12, 13, 49, 50, 51, 200, 1000, 5000] {
            for shape in 0..5 {
                let mut v: Vec<u64> = (0..n as u64)
                    .map(|i| match shape {
                        0 => rng(&mut seed) % 1_000_000,
                        1 => rng(&mut seed) % 4, // many duplicates
                        2 => i,                  // ascending
                        3 => n as u64 - i,       // descending
                        _ => (i % 37) * 3,       // sawtooth
                    })
                    .collect();
                let mut want = v.clone();
                want.sort();
                sort_func(&mut v, |a, b| a.cmp(b));
                assert_eq!(v, want, "n={n} shape={shape}");
            }
        }
    }

    /// The comparator upstream sorts with is not a total order; the port must
    /// still terminate and keep every element.
    #[test]
    fn sort_func_survives_a_non_transitive_comparator() {
        let mut seed = 3;
        let mut v: Vec<(i64, i64)> =
            (0..3000).map(|_| ((rng(&mut seed) % 5) as i64, (rng(&mut seed) % 4) as i64)).collect();
        let mut before = v.clone();
        sort_func(&mut v, |a, b| {
            a.0.cmp(&b.0).then_with(|| numeric_compare(a.1, b.1))
        });
        let mut after = v.clone();
        before.sort();
        after.sort();
        assert_eq!(before, after);
        assert!(v.windows(2).all(|w| w[0].0 <= w[1].0));
    }

    #[test]
    fn severity_order_matches_upstream() {
        // `TestSortResults_bySeverity`-style: unknown names first (by string),
        // then the classic names in importance order.
        let mut v = vec!["error", "low", "zzz", "warning", "abc", "high", "medium"];
        sort_func(&mut v, |a, b| severity_compare(a, b));
        assert_eq!(v, ["abc", "zzz", "low", "medium", "high", "warning", "error"]);
    }

    #[test]
    fn validate_sort_order_matches_upstream_messages() {
        let s = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(validate_sort_order(&s(&[])).is_ok());
        assert!(validate_sort_order(&s(&["file", "linter", "severity"])).is_ok());
        assert_eq!(
            validate_sort_order(&s(&["a"])).unwrap_err(),
            "unsupported sort-order name \"a\""
        );
        assert_eq!(
            validate_sort_order(&s(&["file", "linter", "file"])).unwrap_err(),
            "the sort-order name \"file\" is repeated several times"
        );
    }
}
