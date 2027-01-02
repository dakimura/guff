//! `CheckPath` of `golang.org/x/mod/module`, for gomoddirectives'
//! `check-module-path`.

use guff_gostd::strconv::quote;

const BAD_WINDOWS_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2",
    "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// `module.CheckPath`; the error is the text of its `InvalidPathError`.
pub fn check_path(path: &str) -> Result<(), String> {
    check(path).map_err(|err| format!("malformed module path {}: {err}", quote(path)))
}

fn check(path: &str) -> Result<(), String> {
    check_elements(path)?;
    let first = path.split('/').next().unwrap_or_default();
    // "leading slash" and "leading dash" are both refused above.
    if !first.contains('.') {
        return Err("missing dot in first path element".into());
    }
    if let Some(c) = first.chars().find(|c| !matches!(c, '-' | '.' | '0'..='9' | 'a'..='z')) {
        return Err(format!("invalid char {} in first path element", quote_rune(c)));
    }
    if !has_valid_version(path) {
        return Err("invalid version".into());
    }
    Ok(())
}

/// `checkPath` for a module path.
fn check_elements(path: &str) -> Result<(), String> {
    let refused = [
        (path.is_empty(), "empty string"),
        (path.starts_with('-'), "leading dash"),
        (path.contains("//"), "double slash"),
        (path.ends_with('/'), "trailing slash"),
    ];
    if let Some((_, err)) = refused.iter().find(|(is, _)| *is) {
        return Err((*err).into());
    }
    path.split('/').try_for_each(check_element)
}

/// `checkElem` for a module path.
fn check_element(elem: &str) -> Result<(), String> {
    if elem.is_empty() {
        return Err("empty path element".into());
    }
    if elem.bytes().all(|c| c == b'.') {
        return Err(format!("invalid path element {}", quote(elem)));
    }
    if elem.starts_with('.') {
        return Err("leading dot in path element".into());
    }
    if elem.ends_with('.') {
        return Err("trailing dot in path element".into());
    }
    if let Some(c) = elem.chars().find(|c| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '.' | '_' | '~')) {
        return Err(format!("invalid char {}", quote_rune(c)));
    }
    let short = elem.split('.').next().unwrap_or_default();
    if BAD_WINDOWS_NAMES.iter().any(|bad| bad.eq_ignore_ascii_case(short)) {
        return Err(format!("{} disallowed as path element component on Windows", quote(short)));
    }
    let after_tilde = short.rsplit_once('~').map_or("", |(_, digits)| digits);
    if !after_tilde.is_empty() && after_tilde.bytes().all(|c| c.is_ascii_digit()) {
        return Err("trailing tilde and digits in path element".into());
    }
    Ok(())
}

/// The third result of `SplitPathVersion`.
fn has_valid_version(path: &str) -> bool {
    if path.starts_with("gopkg.in/") {
        let before = path.strip_suffix("-unstable").unwrap_or(path).trim_end_matches(|c: char| c.is_ascii_digit());
        // With the suffix: `.v-unstable` passes and `.v0-unstable` does not.
        let version = &path[before.len()..];
        return before.ends_with(".v") && !version.is_empty() && (version == "0" || !version.starts_with('0'));
    }
    let before = path.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    let version = &path[before.len()..];
    if version.is_empty() || !before.ends_with("/v") {
        return true;
    }
    !version.contains('.') && !version.starts_with('0') && version != "1"
}

/// `%q` of a rune.
fn quote_rune(c: char) -> String {
    let quoted = quote(&c.to_string());
    match c {
        '"' => "'\"'".into(),
        '\'' => r"'\''".into(),
        _ => format!("'{}'", &quoted[1..quoted.len() - 1]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `x/mod` v0.43.0 answers.
    #[test]
    fn paths() {
        for good in ["example.com/m", "example.com/M", "a.b/v2", "a.b/xv1", "gopkg.in/a.v0", "gopkg.in/a.v2-unstable", "gopkg.in/a.v-unstable", "v.2"] {
            assert_eq!(check_path(good), Ok(()), "{good}");
        }
        for (bad, err) in [
            ("", "empty string"),
            ("-a.b", "leading dash"),
            ("/a", "empty path element"),
            ("a.b//c", "double slash"),
            ("a.b/", "trailing slash"),
            ("a.b/..", "invalid path element \"..\""),
            ("a.b/.c", "leading dot in path element"),
            ("a.b/c.", "trailing dot in path element"),
            ("a.b/c+d", "invalid char '+'"),
            ("a.b/é", "invalid char 'é'"),
            ("a.b/'", r"invalid char '\''"),
            ("a.b/\"", "invalid char '\"'"),
            ("a.b/con.x", "\"con\" disallowed as path element component on Windows"),
            ("a.b/x~1.y", "trailing tilde and digits in path element"),
            ("m", "missing dot in first path element"),
            ("A.b", "invalid char 'A' in first path element"),
            ("a.b/v1", "invalid version"),
            ("a.b/v0", "invalid version"),
            ("a.b/v02", "invalid version"),
            ("a.b/v1.2", "invalid version"),
            ("gopkg.in/a", "invalid version"),
            ("gopkg.in/a.v01", "invalid version"),
            ("gopkg.in/a.v0-unstable", "invalid version"),
        ] {
            assert_eq!(check_path(bad), Err(format!("malformed module path {}: {err}", quote(bad))));
        }
    }
}
