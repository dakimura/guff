//! golines' `shorten-comments`: line comments that are too long are wrapped.

use super::{annotation, line_length};

/// Consecutive long comments are one paragraph; the indentation is that of the
/// last. Upstream measures lines in characters and words in bytes.
pub(super) fn shorten(content: &str, max_len: i64, tab_len: i64) -> String {
    if content.is_empty() {
        return String::new();
    }
    let mut out: Vec<String> = Vec::new();
    let mut words: Vec<&str> = Vec::new();
    let mut prefix = "";
    for line in content.split('\n') {
        let wrap = annotation::is_comment(line)
            && line_length(line, tab_len) > max_len
            && !annotation::is(line)
            && !is_directive(line);
        if wrap {
            let start = line.find("//").expect("a comment") + 2;
            prefix = &line[..start];
            words.extend(line[start..].trim_matches(' ').split(' '));
            continue;
        }
        let room = max_len - line_length(prefix, tab_len);
        let mut length = 0;
        let mut current: Vec<&str> = Vec::new();
        for word in words.drain(..) {
            if length > 0 && length + 1 + word.len() as i64 > room {
                out.push(format!("{prefix} {}", current.join(" ")));
                current.clear();
                length = 0;
            }
            current.push(word);
            length += 1 + word.len() as i64;
        }
        if length > 0 {
            out.push(format!("{prefix} {}", current.join(" ")));
        }
        out.push(line.to_owned());
    }
    out.join("\n")
}

/// `\s*//(line |extern |export |[a-z0-9]+:[a-z0-9])`, anywhere in the line.
fn is_directive(line: &str) -> bool {
    let word = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    line.match_indices('/').any(|(i, _)| {
        let Some(rest) = line[i..].strip_prefix("//") else { return false };
        if ["line ", "extern ", "export "].iter().any(|w| rest.starts_with(w)) {
            return true;
        }
        let name = rest.bytes().take_while(|&b| word(b)).count();
        let rest = &rest.as_bytes()[name..];
        name > 0 && rest.first() == Some(&b':') && rest.get(1).copied().is_some_and(word)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directives() {
        for line in ["//go:generate x", "\t//line x", "// a //export f", "// http://a:b c", "///x:y"] {
            assert!(is_directive(line), "{line}");
        }
        for line in ["// go:generate x", "//line", "// http://example.com", "//Go:x", "//:x"] {
            assert!(!is_directive(line), "{line}");
        }
    }
}
