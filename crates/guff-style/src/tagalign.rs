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
//! DEFERRED: the no-op fix upstream emits on a malformed tag (`replaceStr` is
//! `field.Tag.Value`, the tag replaced by itself, which still makes upstream
//! rewrite and gofmt the file — the `extras.go` mechanism of 続き 71). No
//! fixture reaches it.

use std::sync::OnceLock;

/// A finding, and the tag literal's replacement when there is one.
type Pending = Vec<(u32, String, Option<(u32, String)>)>;

use guff::ast::{Field, StructType};
use guff::position::FileSet;
use guff::walk::{self, NodeRef};
use guff_analysis::passes::inspect;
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

fn unquote_tag_lit(value: &str) -> Option<String> {
    let s = value.trim();
    if s.len() < 2 {
        return None;
    }
    let bytes = s.as_bytes();
    if bytes[0] == b'`' && bytes[s.len() - 1] == b'`' {
        return Some(s[1..s.len() - 1].to_string());
    }
    if bytes[0] == b'"' && bytes[s.len() - 1] == b'"' {
        // Best-effort for uncommon double-quoted tags.
        return Some(s[1..s.len() - 1].replace("\\\"", "\""));
    }
    None
}

/// Parse Go struct tag content (already unquoted) into key/value pairs.
fn parse_struct_tags(content: &str) -> Result<Vec<Tag>, String> {
    let mut tags = Vec::new();
    let bytes = content.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let key_start = i;
        while i < bytes.len() && bytes[i] != b':' && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i == key_start || i >= bytes.len() || bytes[i] != b':' {
            return Err("bad syntax for struct tag value".into());
        }
        let key = String::from_utf8_lossy(&bytes[key_start..i]).into_owned();
        i += 1; // ':'
        if i >= bytes.len() || bytes[i] != b'"' {
            return Err("bad syntax for struct tag value".into());
        }
        i += 1; // opening '"'
        let val_start = i;
        while i < bytes.len() && bytes[i] != b'"' {
            if bytes[i] == b'\\' {
                i += 1;
            }
            i += 1;
        }
        if i >= bytes.len() {
            return Err("bad syntax for struct tag value".into());
        }
        let value = String::from_utf8_lossy(&bytes[val_start..i]).into_owned();
        i += 1; // closing '"'
        tags.push(Tag {
            raw: format!("{key}:\"{value}\""),
            key,
        });
    }
    Ok(tags)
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

fn process_group(fields: &[&Field], options: &TagalignOptions, pending: &mut Pending) {
    let mut tags_group: Vec<Vec<Tag>> = Vec::new();
    let mut not_sorted_group: Vec<Vec<Tag>> = Vec::new();
    let mut kept: Vec<&Field> = Vec::new();

    for field in fields {
        let tag_lit = field.tag.as_ref().unwrap();
        let Some(content) = unquote_tag_lit(&tag_lit.value) else {
            pending.push((
                tag_lit.pos().0 as u32,
                "bad syntax for struct tag value".into(),
                None,
            ));
            continue;
        };
        match parse_struct_tags(&content) {
            Ok(mut tags) => {
                not_sorted_group.push(tags.clone());
                if options.sort {
                    sort_tags(&mut tags, &options.order);
                }
                tags_group.push(tags);
                kept.push(field);
            }
            Err(e) => {
                pending.push((tag_lit.pos().0 as u32, e, None));
            }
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
    let Some(content) = unquote_tag_lit(&tag_lit.value) else {
        pending.push((
            tag_lit.pos().0 as u32,
            "bad syntax for struct tag value".into(),
            None,
        ));
        return;
    };
    let Ok(mut tags) = parse_struct_tags(&content) else {
        pending.push((
            tag_lit.pos().0 as u32,
            "bad syntax for struct tag value".into(),
            None,
        ));
        return;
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
