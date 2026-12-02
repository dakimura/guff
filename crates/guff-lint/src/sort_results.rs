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

// ---------------------------------------------------------------------------
// `slices.SortFunc` — Go's `pdqsortCmpFunc` (src/slices/zsortanyfunc.go),
// transcribed branch for branch. Only `cmp(..) < 0` is ever asked, as there.

/// `slices.SortFunc(data, cmp)`.
pub fn sort_func<T>(data: &mut [T], mut cmp: impl FnMut(&T, &T) -> Ordering) {
    let n = data.len();
    let limit = usize::BITS - n.leading_zeros();
    let mut less = |x: &T, y: &T| cmp(x, y) == Ordering::Less;
    pdqsort(data, 0, n, limit as usize, &mut less);
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum SortedHint {
    Unknown,
    Increasing,
    Decreasing,
}

fn insertion_sort<T>(data: &mut [T], a: usize, b: usize, less: &mut impl FnMut(&T, &T) -> bool) {
    for i in a + 1..b {
        let mut j = i;
        while j > a && less(&data[j], &data[j - 1]) {
            data.swap(j, j - 1);
            j -= 1;
        }
    }
}

fn sift_down<T>(
    data: &mut [T],
    lo: usize,
    hi: usize,
    first: usize,
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    let mut root = lo;
    loop {
        let mut child = 2 * root + 1;
        if child >= hi {
            break;
        }
        if child + 1 < hi && less(&data[first + child], &data[first + child + 1]) {
            child += 1;
        }
        if !less(&data[first + root], &data[first + child]) {
            return;
        }
        data.swap(first + root, first + child);
        root = child;
    }
}

fn heap_sort<T>(data: &mut [T], a: usize, b: usize, less: &mut impl FnMut(&T, &T) -> bool) {
    let first = a;
    let lo = 0;
    let hi = b - a;
    let mut i = (hi as isize - 1) / 2;
    while i >= 0 {
        sift_down(data, i as usize, hi, first, less);
        i -= 1;
    }
    let mut i = hi as isize - 1;
    while i >= 0 {
        data.swap(first, first + i as usize);
        sift_down(data, lo, i as usize, first, less);
        i -= 1;
    }
}

fn pdqsort<T>(
    data: &mut [T],
    mut a: usize,
    mut b: usize,
    mut limit: usize,
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    const MAX_INSERTION: usize = 12;
    let mut was_balanced = true;
    let mut was_partitioned = true;
    loop {
        let length = b - a;
        if length <= MAX_INSERTION {
            insertion_sort(data, a, b, less);
            return;
        }
        if limit == 0 {
            heap_sort(data, a, b, less);
            return;
        }
        if !was_balanced {
            break_patterns(data, a, b);
            limit -= 1;
        }
        let (mut pivot, mut hint) = choose_pivot(data, a, b, less);
        if hint == SortedHint::Decreasing {
            data[a..b].reverse();
            pivot = (b - 1) - (pivot - a);
            hint = SortedHint::Increasing;
        }
        if was_balanced
            && was_partitioned
            && hint == SortedHint::Increasing
            && partial_insertion_sort(data, a, b, less)
        {
            return;
        }
        if a > 0 && !less(&data[a - 1], &data[pivot]) {
            a = partition_equal(data, a, b, pivot, less);
            continue;
        }
        let (mid, already) = partition(data, a, b, pivot, less);
        was_partitioned = already;
        let (left_len, right_len) = (mid - a, b - mid);
        let balance_threshold = length / 8;
        if left_len < right_len {
            was_balanced = left_len >= balance_threshold;
            pdqsort(data, a, mid, limit, less);
            a = mid + 1;
        } else {
            was_balanced = right_len >= balance_threshold;
            pdqsort(data, mid + 1, b, limit, less);
            b = mid;
        }
    }
}

fn partition<T>(
    data: &mut [T],
    a: usize,
    b: usize,
    pivot: usize,
    less: &mut impl FnMut(&T, &T) -> bool,
) -> (usize, bool) {
    data.swap(a, pivot);
    // Signed: `j` reaches `a` (and Go's loop conditions read `i <= j`).
    let (mut i, mut j) = (a as isize + 1, b as isize - 1);
    while i <= j && less(&data[i as usize], &data[a]) {
        i += 1;
    }
    while i <= j && !less(&data[j as usize], &data[a]) {
        j -= 1;
    }
    if i > j {
        data.swap(j as usize, a);
        return (j as usize, true);
    }
    data.swap(i as usize, j as usize);
    i += 1;
    j -= 1;
    loop {
        while i <= j && less(&data[i as usize], &data[a]) {
            i += 1;
        }
        while i <= j && !less(&data[j as usize], &data[a]) {
            j -= 1;
        }
        if i > j {
            break;
        }
        data.swap(i as usize, j as usize);
        i += 1;
        j -= 1;
    }
    data.swap(j as usize, a);
    (j as usize, false)
}

fn partition_equal<T>(
    data: &mut [T],
    a: usize,
    b: usize,
    pivot: usize,
    less: &mut impl FnMut(&T, &T) -> bool,
) -> usize {
    data.swap(a, pivot);
    let (mut i, mut j) = (a as isize + 1, b as isize - 1);
    loop {
        while i <= j && !less(&data[a], &data[i as usize]) {
            i += 1;
        }
        while i <= j && less(&data[a], &data[j as usize]) {
            j -= 1;
        }
        if i > j {
            break;
        }
        data.swap(i as usize, j as usize);
        i += 1;
        j -= 1;
    }
    i as usize
}

fn partial_insertion_sort<T>(
    data: &mut [T],
    a: usize,
    b: usize,
    less: &mut impl FnMut(&T, &T) -> bool,
) -> bool {
    const MAX_STEPS: usize = 5;
    const SHORTEST_SHIFTING: usize = 50;
    let mut i = a + 1;
    for _ in 0..MAX_STEPS {
        while i < b && !less(&data[i], &data[i - 1]) {
            i += 1;
        }
        if i == b {
            return true;
        }
        if b - a < SHORTEST_SHIFTING {
            return false;
        }
        data.swap(i, i - 1);
        // Shift the smaller one to the left. Go's bound is `j >= 1`, not
        // `j > a` — kept.
        if i - a >= 2 {
            let mut j = i - 1;
            while j >= 1 {
                if !less(&data[j], &data[j - 1]) {
                    break;
                }
                data.swap(j, j - 1);
                j -= 1;
            }
        }
        // Shift the greater one to the right.
        if b - i >= 2 {
            let mut j = i + 1;
            while j < b {
                if !less(&data[j], &data[j - 1]) {
                    break;
                }
                data.swap(j, j - 1);
                j += 1;
            }
        }
    }
    false
}

fn break_patterns<T>(data: &mut [T], a: usize, b: usize) {
    let length = b - a;
    if length >= 8 {
        let mut random = length as u64; // xorshift(length)
        // nextPowerOfTwo: 1 << bits.Len(uint(length))
        let modulus: u64 = 1 << (usize::BITS - length.leading_zeros());
        let start = a + (length / 4) * 2 - 1;
        for idx in start..=a + (length / 4) * 2 + 1 {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            let mut other = (random & (modulus - 1)) as usize;
            if other >= length {
                other -= length;
            }
            data.swap(idx, a + other);
        }
    }
}

fn choose_pivot<T>(
    data: &mut [T],
    a: usize,
    b: usize,
    less: &mut impl FnMut(&T, &T) -> bool,
) -> (usize, SortedHint) {
    const SHORTEST_NINTHER: usize = 50;
    const MAX_SWAPS: usize = 4 * 3;
    let l = b - a;
    let mut swaps = 0usize;
    let mut i = a + l / 4;
    let mut j = a + l / 4 * 2;
    let mut k = a + l / 4 * 3;
    if l >= 8 {
        if l >= SHORTEST_NINTHER {
            i = median(data, i - 1, i, i + 1, &mut swaps, less);
            j = median(data, j - 1, j, j + 1, &mut swaps, less);
            k = median(data, k - 1, k, k + 1, &mut swaps, less);
        }
        j = median(data, i, j, k, &mut swaps, less);
    }
    match swaps {
        0 => (j, SortedHint::Increasing),
        MAX_SWAPS => (j, SortedHint::Decreasing),
        _ => (j, SortedHint::Unknown),
    }
}

fn order2<T>(
    data: &[T],
    a: usize,
    b: usize,
    swaps: &mut usize,
    less: &mut impl FnMut(&T, &T) -> bool,
) -> (usize, usize) {
    if less(&data[b], &data[a]) {
        *swaps += 1;
        return (b, a);
    }
    (a, b)
}

fn median<T>(
    data: &[T],
    a: usize,
    b: usize,
    c: usize,
    swaps: &mut usize,
    less: &mut impl FnMut(&T, &T) -> bool,
) -> usize {
    let (a, b) = order2(data, a, b, swaps, less);
    let (b, c) = order2(data, b, c, swaps, less);
    let _ = c;
    let (_a, b) = order2(data, a, b, swaps, less);
    b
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
