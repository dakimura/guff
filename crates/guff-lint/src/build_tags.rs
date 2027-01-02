//! `run.build-tags` and `--build-tags`, read the way cmd/go reads them.
//!
//! golangci-lint 2.16.0's `makeBuildFlags` joins every value with a space and
//! passes the result as one `-tags` argument, so what a value means is decided
//! by cmd/go's `tagsFlag.Set` on the *joined* string.

/// `strings.Join(BuildTags, " ")`, the argument upstream gives `-tags`.
pub(crate) fn joined(values: &[String]) -> String {
    values.join(" ")
}

/// The build tags `values` turn on: `tagsFlag.Set`, without repeats and without
/// the words no `//go:build` line can name (`a b` out of `'a b'`, `!x`, `"x`).
///
/// `None` when cmd/go refuses the value: a quote is not closed, or a word of
/// a space-separated list contains a comma (`work.NewBuilder`).
pub(crate) fn split(values: &[String]) -> Option<Vec<String>> {
    let joined = joined(values);
    // A space or a `'` anywhere selects the pre-Go 1.13 list, where a comma no
    // longer separates. A tab or a `"` alone does not.
    let words: Vec<&str> = if joined.contains([' ', '\'']) {
        let words = split_quoted(&joined)?;
        if words.iter().any(|w| w.contains(',')) {
            return None;
        }
        words
    } else {
        joined.split(',').collect()
    };
    let mut tags: Vec<String> = Vec::new();
    for word in words {
        if is_tag(word) && !tags.iter().any(|t| t == word) {
            tags.push(word.to_string());
        }
    }
    Some(tags)
}

/// go/build/constraint's `isValidTag`, or slightly wider: Rust's alphanumerics
/// include a few characters Go's letters and digits do not.
fn is_tag(word: &str) -> bool {
    !word.is_empty() && word.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.')
}

/// `cmd/internal/quoted.Split`: quotes count only at the start of a word, and
/// nothing is unescaped. `None` for an unterminated quote.
fn split_quoted(mut s: &str) -> Option<Vec<&str>> {
    const SPACE: [char; 4] = [' ', '\t', '\n', '\r'];
    let mut words = Vec::new();
    loop {
        s = s.trim_start_matches(SPACE);
        let Some(first) = s.chars().next() else {
            return Some(words);
        };
        if first == '"' || first == '\'' {
            let (word, rest) = s[1..].split_once(first)?;
            words.push(word);
            s = rest;
        } else {
            let end = s.find(SPACE).unwrap_or(s.len());
            words.push(&s[..end]);
            s = &s[end..];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::split;

    /// Every row was measured against golangci-lint 2.16.0 with a file behind
    /// `//go:build custom`.
    #[test]
    fn values_split_as_cmd_go_splits_them() {
        let rows: &[(&[&str], Option<&[&str]>)] = &[
            (&["custom", "other"], Some(&["custom", "other"])),
            (&["custom other"], Some(&["custom", "other"])),
            (&["custom,other"], Some(&["custom", "other"])),
            (&["custom,,custom,"], Some(&["custom"])),
            // One comma-separated value stops being one next to another value.
            (&["custom,other", "x"], None),
            (&["x", "custom,"], None),
            (&["x", "'a,b'"], None),
            (&[", x"], None),
            (&["'custom'"], Some(&["custom"])),
            (&["\"custom\" other"], Some(&["custom", "other"])),
            (&["\"a b\" custom"], Some(&["custom"])),
            (&["'a", "custom'"], Some(&[])),
            (&["'x'custom'y'"], Some(&["x"])),
            (&["cus'tom'"], Some(&[])),
            (&["'' custom"], Some(&["custom"])),
            (&["'custom"], None),
            (&["x \"custom"], None),
            // Without a space or a `'` a double quote and a tab are ordinary.
            (&["\"custom"], Some(&[])),
            (&["\"custom\""], Some(&[])),
            (&["custom\tother"], Some(&[])),
            (&["\tcustom"], Some(&[])),
            (&["custom\tother", "x"], Some(&["custom", "other", "x"])),
            (&["x custom\nother"], Some(&["x", "custom", "other"])),
            (&["\u{a0}custom"], Some(&[])),
            (&["!x custom"], Some(&["custom"])),
            (&[" custom "], Some(&["custom"])),
            (&[""], Some(&[])),
            (&["", "custom"], Some(&["custom"])),
        ];
        for (values, want) in rows {
            let values: Vec<String> = values.iter().map(|v| v.to_string()).collect();
            let want = want.map(|w| w.iter().map(|t| t.to_string()).collect::<Vec<_>>());
            assert_eq!(split(&values), want, "{values:?}");
        }
    }
}
