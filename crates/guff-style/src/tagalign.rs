//! Port of [`github.com/4meepo/tagalign`](https://github.com/4meepo/tagalign)
//! (golangci-lint wrapper in `pkg/golinters/tagalign`).
//!
//! Defaults match golangci-lint: `align=true`, `sort=true`, `strict=false`, empty `order`
//! (alphabetical tag keys).
//!
//! The fix replaces the whole tag literal with the aligned form. Upstream
//! builds it as `fmt.Sprintf("`%s`", unquoteTag)` and puts the same
//! `unquoteTag` in the message (`tagalign.go:298`), so the replacement is the
//! message's tail in backticks — a string golden already validates.
//!
//! `strict` aligns by **key**, not by position: the group's keys are collected,
//! sorted the same way the tags are, and a field missing one of them emits a
//! column of spaces in its place. ava-labs/avalanchego configures it, and its
//! `validatorMetadata` is exactly that shape — a `v1:"true"` tag padded out to
//! the width of the `v0:"true"` column above it.
//!
//! A malformed tag is reported with `structtag.Parse`'s own error and a fix
//! that replaces the tag by itself (`replaceStr` is `field.Tag.Value`), which
//! still makes upstream rewrite and gofmt the file — the `extras.go`
//! mechanism of 続き 71. `crates/guff-style/tests/testdata/tagalign/errors.go`
//! holds each error shape.

use std::sync::OnceLock;

/// A finding, and the tag literal's replacement when there is one.
type Pending = Vec<(u32, String, Option<(u32, String)>)>;

use guff::ast::{BasicLit, Field, StructType};
use guff::position::FileSet;
use guff::walk::{self, NodeRef};
use guff_analysis::passes::inspect;
use guff_gostd::strconv::quote_bytes;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};

use crate::options::TagalignOptions;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Tag {
    key: String,
    /// Full `key:"value"` string including quotes/options.
    raw: String,
}

/// `strconv.Unquote` over bytes: a `\xNN` or octal escape of 0x80 and up is a
/// raw byte, not a rune, and `Tag.String`'s `%q` prints it back as `\xNN`.
/// `guff_gostd::strconv::unquote` returns a `String`, which cannot hold it.
/// An unescaped byte of a double-quoted string is decoded as a rune instead,
/// invalid ones as U+FFFD.
///
/// Not ported: a key is kept as bytes upstream, so an escaped non-UTF-8 key
/// byte in a double-quoted tag (`"\xff:\"a\""`) is printed raw there and as
/// U+FFFD here; a `String` message cannot hold it.
pub(crate) fn go_unquote_bytes(s: &[u8]) -> Option<Vec<u8>> {
    if s.len() < 2 {
        return None;
    }
    let quote = s[0];
    if quote == b'`' {
        if s[s.len() - 1] != b'`' || s[1..s.len() - 1].contains(&b'`') {
            return None;
        }
        // Carriage returns are dropped from a raw string's value.
        return Some(s[1..s.len() - 1].iter().copied().filter(|&c| c != b'\r').collect());
    }
    if quote != b'"' || s[s.len() - 1] != b'"' {
        return None;
    }
    let body = &s[1..s.len() - 1];
    let mut out = Vec::with_capacity(body.len());
    let mut i = 0;
    while i < body.len() {
        let c = body[i];
        if c == b'"' || c == b'\n' {
            return None;
        }
        if c >= 0x80 {
            // `UnquoteChar`'s `c >= utf8.RuneSelf` arm: `DecodeRuneInString`,
            // so a byte that starts no valid sequence becomes U+FFFD. Source
            // is UTF-8, but structtag unquotes each value a second time, and
            // there a `"\xff"` the outer unquote decoded is a lone byte.
            let chunk = &body[i..(i + 4).min(body.len())];
            let valid = match std::str::from_utf8(chunk) {
                Ok(_) => chunk.len(),
                Err(e) => e.valid_up_to(),
            };
            match std::str::from_utf8(&chunk[..valid]).ok().and_then(|s| s.chars().next()) {
                Some(r) => {
                    out.extend_from_slice(&chunk[..r.len_utf8()]);
                    i += r.len_utf8();
                }
                None => {
                    out.extend_from_slice("\u{fffd}".as_bytes());
                    i += 1;
                }
            }
            continue;
        }
        if c != b'\\' {
            out.push(c);
            i += 1;
            continue;
        }
        let e = *body.get(i + 1)?;
        i += 2;
        let hex = |d: u8| (d as char).to_digit(16);
        match e {
            b'a' => out.push(7),
            b'b' => out.push(8),
            b'f' => out.push(0x0c),
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'v' => out.push(0x0b),
            b'\\' => out.push(b'\\'),
            b'"' => out.push(b'"'),
            b'x' => {
                let hi = hex(*body.get(i)?)?;
                let lo = hex(*body.get(i + 1)?)?;
                out.push((hi << 4 | lo) as u8);
                i += 2;
            }
            b'u' | b'U' => {
                let n = if e == b'u' { 4 } else { 8 };
                let digits = body.get(i..i + n)?;
                let mut v: u32 = 0;
                for &d in digits {
                    v = v << 4 | hex(d)?;
                }
                // utf8.ValidRune: surrogates and out-of-range values fail.
                let r = char::from_u32(v)?;
                let mut buf = [0u8; 4];
                out.extend_from_slice(r.encode_utf8(&mut buf).as_bytes());
                i += n;
            }
            b'0'..=b'7' => {
                let digits = body.get(i..i + 2)?;
                let mut v = u32::from(e - b'0');
                for &d in digits {
                    if !(b'0'..=b'7').contains(&d) {
                        return None;
                    }
                    v = v << 3 | u32::from(d - b'0');
                }
                if v > 255 {
                    return None;
                }
                out.push(v as u8);
                i += 2;
            }
            _ => return None,
        }
    }
    Some(out)
}

/// `structtag.Parse` (alfatraining/structtag v1.0.0, which tagalign v1.4.4
/// imports): the tag's content, already unquoted, into key/value pairs.
///
/// Its three errors are distinct and upstream reports `err.Error()` as is.
/// Only a plain space separates pairs — a tab is a key byte that fails the
/// scan (`tag[i] > ' '`), which is the "key" error, not a separator. The
/// value is `strconv.Unquote`d and printed back with `%q` (`Tag.String`), so
/// `json:"\x41"` aligns as `json:"A"`, at that width.
///
/// `Ok(None)` is upstream's `hasTag && len(tags) == 0` → `nil, nil` (a tag of
/// spaces only): the caller then calls a method on the nil `*Tags` and the
/// analyzer panics, which fails the whole golangci run. guff reports nothing
/// for that field instead.
fn parse_struct_tags(content: &[u8]) -> Result<Option<Vec<Tag>>, &'static str> {
    const PAIR: &str = "bad syntax for struct tag pair";
    const KEY: &str = "bad syntax for struct tag key";
    const VALUE: &str = "bad syntax for struct tag value";
    let has_tag = !content.is_empty();
    let mut tags = Vec::new();
    let mut tag = content;
    while !tag.is_empty() {
        let mut i = 0;
        while i < tag.len() && tag[i] == b' ' {
            i += 1;
        }
        tag = &tag[i..];
        if tag.is_empty() {
            break;
        }
        i = 0;
        while i < tag.len() && tag[i] > b' ' && tag[i] != b':' && tag[i] != b'"' && tag[i] != 0x7f {
            i += 1;
        }
        if i == 0 {
            return Err(KEY);
        }
        if i + 1 >= tag.len() || tag[i] != b':' {
            return Err(PAIR);
        }
        if tag[i + 1] != b'"' {
            return Err(VALUE);
        }
        let key = String::from_utf8_lossy(&tag[..i]).into_owned();
        tag = &tag[i + 1..];
        i = 1;
        while i < tag.len() && tag[i] != b'"' {
            if tag[i] == b'\\' {
                i += 1;
            }
            i += 1;
        }
        if i >= tag.len() {
            return Err(VALUE);
        }
        let Some(value) = go_unquote_bytes(&tag[..i + 1]) else {
            return Err(VALUE);
        };
        tag = &tag[i + 1..];
        tags.push(Tag {
            raw: format!("{key}:{}", quote_bytes(&value)),
            key,
        });
    }
    if has_tag && tags.is_empty() {
        return Ok(None);
    }
    Ok(Some(tags))
}

/// What `Helper.Process` does with one field's literal before aligning it:
/// `strconv.Unquote`, then `structtag.Parse`. `Err` is the message upstream
/// reports, with the tag replaced by itself as the fix; `Ok(None)` is the
/// field upstream panics on (see [`parse_struct_tags`]).
fn field_tags(value: &str) -> Result<Option<Vec<Tag>>, &'static str> {
    let Some(content) = go_unquote_bytes(value.as_bytes()) else {
        return Err("bad syntax for struct tag value");
    };
    parse_struct_tags(&content)
}

fn sort_tags(tags: &mut [Tag], order: &[String]) {
    if order.is_empty() {
        tags.sort_by(|a, b| a.key.cmp(&b.key));
        return;
    }
    tags.sort_by(|a, b| {
        let ai = order.iter().position(|k| k == &a.key);
        let bi = order.iter().position(|k| k == &b.key);
        match (ai, bi) {
            (Some(i), Some(j)) => i.cmp(&j),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.key.cmp(&b.key),
        }
    });
}

/// `sortKeys` — the same comparator `sort_tags` uses, over bare key names.
fn sort_keys(keys: &mut [String], order: &[String]) {
    keys.sort_by(|a, b| {
        let oi = order.iter().position(|o| o == a);
        let oj = order.iter().position(|o| o == b);
        match (oi, oj) {
            (None, None) => a.cmp(b),
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (Some(_), None) => std::cmp::Ordering::Less,
            (Some(x), Some(y)) => x.cmp(&y),
        }
    });
}

fn align_format(width: usize, s: &str) -> String {
    format!("{s:<width$}")
}

fn find_consecutive_groups<'a>(
    fset: &FileSet,
    fields: &'a [Field],
) -> (Vec<&'a Field>, Vec<Vec<&'a Field>>) {
    let mut single = Vec::new();
    let mut groups = Vec::new();
    let mut cur: Vec<&Field> = Vec::new();

    for (i, field) in fields.iter().enumerate() {
        if field.tag.is_none() {
            match cur.len() {
                0 => {}
                1 => single.push(cur[0]),
                _ => groups.push(std::mem::take(&mut cur)),
            }
            cur.clear();
            continue;
        }
        if i > 0 {
            if fields[i - 1].tag.is_none() {
                cur.push(field);
                continue;
            }
            let pre = fset.position(fields[i - 1].tag.as_ref().unwrap().pos()).line;
            let cur_line = fset.position(field.tag.as_ref().unwrap().pos()).line;
            if cur_line - pre > 1 {
                match cur.len() {
                    0 => {}
                    1 => single.push(cur[0]),
                    _ => groups.push(std::mem::take(&mut cur)),
                }
                cur.clear();
                // v1.4.3 skipped a struct-typed field here (`continue`), so a
                // tagged inline struct after a gap was never grouped; v1.4.4
                // starts the next group with it like any other field.
            }
        }
        cur.push(field);
    }
    match cur.len() {
        0 => {}
        1 => single.push(cur[0]),
        _ => groups.push(cur),
    }
    (single, groups)
}

/// A malformed tag's finding. `Helper.report` always attaches a fix, and on
/// this path its `replaceStr` is `field.Tag.Value` — the literal replaced by
/// itself. It still counts as an edit: golangci rewrites (and gofmts) the
/// file, and the edit conflicts with any other on the same range.
fn self_replacing(tag_lit: &BasicLit, msg: &str) -> (u32, String, Option<(u32, String)>) {
    (
        tag_lit.pos().0 as u32,
        msg.to_string(),
        Some((tag_lit.end().0 as u32, tag_lit.value.clone())),
    )
}

fn process_group(fields: &[&Field], options: &TagalignOptions, pending: &mut Pending) {
    let mut tags_group: Vec<Vec<Tag>> = Vec::new();
    let mut not_sorted_group: Vec<Vec<Tag>> = Vec::new();
    let mut kept: Vec<&Field> = Vec::new();

    for field in fields {
        let tag_lit = field.tag.as_ref().unwrap();
        match field_tags(&tag_lit.value) {
            Ok(Some(mut tags)) => {
                not_sorted_group.push(tags.clone());
                if options.sort {
                    sort_tags(&mut tags, &options.order);
                }
                tags_group.push(tags);
                kept.push(field);
            }
            Ok(None) => {}
            // `w.report(pass, field, err.Error(), field.Tag.Value)` and
            // `removeField`: reported, then left out of the alignment.
            Err(msg) => pending.push(self_replacing(tag_lit, msg)),
        }
    }

    if tags_group.is_empty() {
        return;
    }

    // `if h.style == StrictStyle && (!h.align || !h.sort) { h.style = DefaultStyle }`
    // — strict is ignored unless both are on.
    let strict = options.strict && options.align && options.sort;

    // Strict aligns by key: the columns are the group's distinct keys, in the
    // same order the tags themselves are sorted into.
    let mut unique_keys: Vec<String> = Vec::new();
    for tags in &tags_group {
        for tag in tags {
            if !unique_keys.iter().any(|k| k == &tag.key) {
                unique_keys.push(tag.key.clone());
            }
        }
    }
    if strict {
        sort_keys(&mut unique_keys, &options.order);
    }

    let max_tag_num = if strict {
        unique_keys.len()
    } else {
        tags_group.iter().map(|t| t.len()).max().unwrap_or(0)
    };
    let mut max_lens = vec![0usize; max_tag_num];
    for j in 0..max_tag_num {
        for tags in &tags_group {
            let len = if strict {
                tags.iter()
                    .find(|t| t.key == unique_keys[j])
                    .map(|t| t.raw.len())
                    .unwrap_or(0)
            } else {
                tags.get(j).map(|t| t.raw.len()).unwrap_or(0)
            };
            max_lens[j] = max_lens[j].max(len);
        }
    }

    for (i, field) in kept.iter().enumerate() {
        let tags = &tags_group[i];
        let new_tag = if options.align {
            let mut parts = Vec::new();
            if strict {
                // Upstream walks the tags and the columns together: a match
                // writes the tag padded to the column, a miss writes the column
                // as spaces and only advances the column.
                let (mut i, mut n) = (0usize, 0usize);
                while i < tags.len() && n < max_lens.len() {
                    if unique_keys[n] == tags[i].key {
                        parts.push(align_format(max_lens[n] + 1, &tags[i].raw));
                        i += 1;
                    } else {
                        parts.push(align_format(max_lens[n] + 1, ""));
                    }
                    n += 1;
                }
            } else {
                for (j, tag) in tags.iter().enumerate() {
                    parts.push(align_format(max_lens[j] + 1, &tag.raw));
                }
            }
            parts.join("").trim_end().to_string()
        } else {
            // Upstream sort-only: if order unchanged, ignore whitespace diffs.
            if options.sort && not_sorted_group[i] == *tags {
                continue;
            }
            tags.iter()
                .map(|t| t.raw.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        };
        let new_value = format!("`{new_tag}`");
        let tag_lit = field.tag.as_ref().unwrap();
        if tag_lit.value == new_value {
            continue;
        }
        pending.push((
            tag_lit.pos().0 as u32,
            format!("tag is not aligned, should be: {new_tag}"),
            Some((tag_lit.end().0 as u32, new_value)),
        ));
    }
}

fn process_single(field: &Field, options: &TagalignOptions, pending: &mut Pending) {
    let tag_lit = field.tag.as_ref().unwrap();
    let mut tags = match field_tags(&tag_lit.value) {
        Ok(Some(tags)) => tags,
        Ok(None) => return,
        Err(msg) => {
            pending.push(self_replacing(tag_lit, msg));
            return;
        }
    };
    let original: Vec<_> = tags.iter().map(|t| t.raw.clone()).collect();
    if options.sort {
        sort_tags(&mut tags, &options.order);
    }
    let joined = tags
        .iter()
        .map(|t| t.raw.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let new_value = format!("`{joined}`");
    let same_order = original
        .iter()
        .zip(tags.iter())
        .all(|(a, b)| a == &b.raw)
        && original.len() == tags.len();
    if same_order && tag_lit.value == new_value {
        return;
    }
    pending.push((
        tag_lit.pos().0 as u32,
        // The space before the comma is upstream's, not a slip here
        // (`tagalign.go:336`), and golden pins both spellings.
        format!("tag is not aligned , should be: {joined}"),
        Some((tag_lit.end().0 as u32, new_value)),
    ));
}

fn check_struct(
    fset: &FileSet,
    st: &StructType,
    options: &TagalignOptions,
    pending: &mut Pending,
) {
    if st.fields.list.is_empty() {
        return;
    }
    let (singles, groups) = find_consecutive_groups(fset, &st.fields.list);
    for g in groups {
        process_group(&g, options, pending);
    }
    for f in singles {
        process_single(f, options, pending);
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "tagalign requires inspect analyzer".to_string())?;

    let options = pass
        .settings::<TagalignOptions>("tagalign")
        .cloned()
        .unwrap_or_default();

    if !options.align && !options.sort {
        return Ok(None);
    }

    let mut pending: Pending = Vec::new();
    let fset = pass.fset().clone();
    for file in pass.files() {
        walk::inspect(NodeRef::File(file), |n| {
            let Some(n) = n else {
                return true;
            };
            if let NodeRef::StructType(st) = n {
                check_struct(&fset, st, &options, &mut pending);
            }
            true
        });
    }

    for (pos, message, replacement) in pending {
        // `field.Tag.Pos()..field.Tag.End()` — the whole literal, backticks
        // included, which is why the replacement carries its own.
        let Some((end, new_value)) = replacement else {
            pass.reportf(pos, message);
            continue;
        };
        // `Helper.report` (v1.4.4) uses the diagnostic's text as the fix's
        // Message too.
        pass.report(Diagnostic {
            pos,
            message: message.clone(),
            suggested_fixes: vec![SuggestedFix {
                message,
                text_edits: vec![TextEdit {
                    pos,
                    end,
                    new_text: new_value,
                    empty_non_nil: false,
                }],
            }],
            ..Diagnostic::default()
        });
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "tagalign",
        doc: "check that struct tags are well aligned",
        url: "https://github.com/4meepo/tagalign",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}
