//! CamelCase / initialism naming (revive `var-naming`).

use std::collections::HashSet;

use guff::doc::comment::is_digit;

const COMMON_INITIALISMS: &[&str] = &[
    "ACL", "API", "ASCII", "CPU", "CSS", "DNS", "EOF", "GUID", "HTML", "HTTP", "HTTPS", "ID",
    "IDS", "IP", "JSON", "LHS", "QPS", "RAM", "RHS", "RPC", "SLA", "SMTP", "SQL", "SSH", "TCP",
    "TLS", "TTL", "UDP", "UI", "UID", "UUID", "URI", "URL", "UTF8", "VM", "XML", "XMPP", "XSRF",
    "XSS",
];

/// Returns the canonical name for `name` (golint/revive `rule.Name`).
pub fn canonical_name(name: &str) -> String {
    canonical_name_with_lists(name, &[], &[], false)
}

pub fn canonical_name_with_lists(
    name: &str,
    allowlist: &[&str],
    blocklist: &[&str],
    skip_initialism_checks: bool,
) -> String {
    if name == "_" {
        return name.into();
    }
    if name.chars().all(is_lower) {
        return name.into();
    }

    let mut runes: Vec<char> = name.chars().collect();
    let mut allow: HashSet<&str> = allowlist.iter().copied().collect();
    let mut block: HashSet<&str> = blocklist.iter().copied().collect();
    let _ = (&mut allow, &mut block);

    let mut w = 0usize;
    let mut i = 0usize;
    while i + 1 <= runes.len() {
        let mut eow = i + 1 == runes.len();
        if !eow {
            if runes[i + 1] == '_' {
                eow = true;
                let mut n = 1usize;
                while i + n + 1 < runes.len() && runes[i + n + 1] == '_' {
                    n += 1;
                }
                if i + n + 1 < runes.len()
                    && is_digit(runes[i])
                    && is_digit(runes[i + n + 1])
                    && n > 0
                {
                    n -= 1;
                }
                runes.drain(i + 1..i + 1 + n);
            } else if is_lower(runes[i]) && !is_lower(runes[i + 1]) {
                eow = true;
            }
        }
        i += 1;
        if !eow {
            continue;
        }

        let word: String = runes[w..i].iter().collect();
        let upper = to_upper_str(&word);
        let is_init = COMMON_INITIALISMS.contains(&upper.as_str()) || block.contains(upper.as_str());
        let ignore = allow.contains(upper.as_str());
        if !skip_initialism_checks && is_init && !ignore {
            let mut u = upper;
            if w == 0 && is_lower(runes[w]) {
                u = u.chars().map(to_lower).collect();
            }
            if u == "IDS" {
                u = "IDs".into();
            }
            let uchars: Vec<char> = u.chars().collect();
            runes.splice(w..w + word.chars().count(), uchars);
            i = w + u.chars().count();
        } else if w > 0 && word.chars().all(|c| to_lower(c) == c) {
            runes[w] = to_upper(runes[w]);
        }
        w = i;
    }
    runes.into_iter().collect()
}

/// Go `unicode.IsLower`: category Ll. `char::is_lowercase` also answers yes for
/// Other_Lowercase, of which these are the letters (`ª`, the modifier letters).
fn is_lower(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_lowercase();
    }
    c.is_lowercase()
        && !matches!(
            c as u32,
            0xAA | 0xBA
                | 0x2B0..=0x2B8
                | 0x2C0..=0x2C1
                | 0x2E0..=0x2E4
                | 0x345
                | 0x37A
                | 0x10FC
                | 0x1D2C..=0x1D6A
                | 0x1D78
                | 0x1D9B..=0x1DBF
                | 0x2071
                | 0x207F
                | 0x2090..=0x209C
                | 0x2170..=0x217F
                | 0x24D0..=0x24E9
                | 0x2C7C..=0x2C7D
                | 0xA69C..=0xA69D
                | 0xA770
                | 0xA7F1..=0xA7F4
                | 0xA7F8..=0xA7F9
                | 0xAB5C..=0xAB5F
                | 0xAB69
                | 0x10780
                | 0x10783..=0x10785
                | 0x10787..=0x107B0
                | 0x107B2..=0x107BA
                | 0x1E030..=0x1E06D
        )
}

/// Go `unicode.ToUpper`: one rune for one rune. `char::to_uppercase` is the full
/// mapping (`ß` is `SS`); where it is longer, the simple one is the title-case
/// Greek letter or nothing.
fn to_upper(c: char) -> char {
    let mut full = c.to_uppercase();
    if full.len() == 1 {
        return full.next().unwrap_or(c);
    }
    let simple = match c as u32 {
        u @ (0x1F80..=0x1F87 | 0x1F90..=0x1F97 | 0x1FA0..=0x1FA7) => u + 8,
        u @ (0x1FB3 | 0x1FC3 | 0x1FF3) => u + 9,
        u => u,
    };
    char::from_u32(simple).unwrap_or(c)
}

/// Go `unicode.ToLower`. Only `İ` has a longer full mapping, starting with the
/// simple one.
pub fn to_lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// Go `strings.ToUpper`.
pub fn to_upper_str(s: &str) -> String {
    s.chars().map(to_upper).collect()
}

/// Go `strings.EqualFold`.
pub fn equal_fold(a: &str, b: &str) -> bool {
    a.chars().map(fold).eq(b.chars().map(fold))
}

/// One rune for each orbit of Go's `unicode.SimpleFold`. The dotted and the
/// dotless `i` fold to nothing else.
fn fold(c: char) -> char {
    match c {
        'İ' | 'ı' => c,
        // Pairs with neither a simple upper nor a simple lower case.
        '\u{1FD3}' => '\u{390}',
        '\u{1FE3}' => '\u{3B0}',
        '\u{FB06}' => '\u{FB05}',
        _ => to_lower(to_upper(c)),
    }
}

pub fn is_upper_underscore(s: &str) -> bool {
    if !s.contains('_') || s.len() <= 5 {
        return false;
    }
    s.chars()
        .all(|c| c == '_' || c.is_ascii_uppercase() || c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::{canonical_name, equal_fold};

    /// Measured on golangci-lint 2.16.0 (golden `revive-naming-shapes`).
    #[test]
    fn letters_outside_ascii_have_case() {
        for (name, want) in [
            ("Été_name", "ÉtéName"),
            ("a_é", "aÉ"),
            ("éId", "éID"),
            // One rune for one rune: no `SS`, but the title-case letter.
            ("a_ß", "aß"),
            ("a_ᾳ", "aᾼ"),
            // Not category Ll, so not "all lower case" and nothing to raise.
            ("x_ª", "xª"),
            ("ªb", "ªb"),
            // An underscore between two digits stays.
            ("a٣__٤b", "a٣_٤b"),
            ("日本_語", "日本語"),
        ] {
            assert_eq!(canonical_name(name), want, "{name}");
        }
    }

    #[test]
    fn equal_fold_is_simple_folding() {
        for (a, b, want) in [
            ("Http", "hTTP", true),
            ("ÉTÉ", "été", true),
            ("\u{212A}", "k", true),
            ("ſ", "S", true),
            ("ς", "Σ", true),
            ("ß", "SS", false),
            ("İ", "i", false),
            ("ı", "I", false),
            ("ab", "abc", false),
        ] {
            assert_eq!(equal_fold(a, b), want, "{a} {b}");
        }
    }
}
