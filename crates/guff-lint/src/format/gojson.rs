//! JSON bytes as Go's `json.NewEncoder(w).Encode(v)` writes them.
//!
//! golangci's json, sarif and code-climate printers all use a default
//! `json.Encoder`, and the html printer's `html/template` calls
//! `json.Marshal`. Both (unlike `serde_json`) have `EscapeHTML` on: `<`, `>`
//! and `&` inside strings become `\u003c`, `\u003e` and `\u0026`. It also
//! always escapes U+2028 and U+2029, and ends the value with one newline.
//! Everything else serde_json already writes the way Go does (`\n` `\r` `\t`
//! `\b` `\f`, other control characters as lowercase `\u00xx`, the rest as
//! raw UTF-8).

use std::io::{self, Write};

use serde::Serialize;

/// Serialize `value` and write it, plus the trailing newline, Go-style.
pub(crate) fn encode<T: Serialize + ?Sized>(w: &mut dyn Write, value: &T) -> io::Result<()> {
    let mut out = marshal(value)?;
    out.push(b'\n');
    w.write_all(&out)
}

/// The bytes of Go's `json.Marshal(v)`: the same escaping as [`encode`],
/// without the trailing newline.
pub(crate) fn marshal<T: Serialize + ?Sized>(value: &T) -> io::Result<Vec<u8>> {
    let raw = serde_json::to_vec(value).map_err(io::Error::other)?;
    let mut out = Vec::with_capacity(raw.len() + 1);
    escape_html_into(&raw, &mut out);
    Ok(out)
}

/// Rewrite serde_json output so it matches Go's `EscapeHTML` encoding.
///
/// `<`, `>`, `&`, U+2028 and U+2029 are never JSON syntax, so in serialized
/// output they only occur inside string literals and can be rewritten without
/// tracking string state.
fn escape_html_into(raw: &[u8], out: &mut Vec<u8>) {
    let mut i = 0;
    while i < raw.len() {
        match raw[i] {
            b'<' => out.extend_from_slice(b"\\u003c"),
            b'>' => out.extend_from_slice(b"\\u003e"),
            b'&' => out.extend_from_slice(b"\\u0026"),
            // U+2028 / U+2029 are E2 80 A8 / E2 80 A9 in UTF-8.
            0xE2 if i + 2 < raw.len() && raw[i + 1] == 0x80 && (raw[i + 2] == 0xA8 || raw[i + 2] == 0xA9) => {
                out.extend_from_slice(if raw[i + 2] == 0xA8 {
                    b"\\u2028"
                } else {
                    b"\\u2029"
                });
                i += 3;
                continue;
            }
            b => out.push(b),
        }
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enc<T: Serialize + ?Sized>(v: &T) -> String {
        let mut buf = Vec::new();
        encode(&mut buf, v).unwrap();
        String::from_utf8(buf).unwrap()
    }

    #[test]
    fn escapes_html_and_line_separators_like_go() {
        // Go: json.NewEncoder(os.Stdout).Encode("a<b>&c\u2028\u2029d")
        assert_eq!(
            enc("a<b>&c\u{2028}\u{2029}d"),
            "\"a\\u003cb\\u003e\\u0026c\\u2028\\u2029d\"\n"
        );
    }

    #[test]
    fn leaves_other_text_alone() {
        assert_eq!(
            enc("日本語 \"q\" \\ \t\n\u{1}\u{7f}é\u{2027}"),
            "\"日本語 \\\"q\\\" \\\\ \\t\\n\\u0001\u{7f}é\u{2027}\"\n"
        );
        assert_eq!(enc(&Vec::<u8>::new()), "[]\n");
    }
}
