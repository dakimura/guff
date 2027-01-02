//! golines' `reformat-tags`: the keys of the struct tags of neighbouring
//! fields are put into columns.

use std::collections::HashMap;
use std::sync::LazyLock;

use guff::ast::{ChanDir, Expr, Field, FieldList};
use guff_gostd::strconv::{quote_bytes, unquote_char};
use regex::Regex;

use super::decorate::{Decoration, Decorations, Space};
use super::visit::{key, Kind, Point};
use super::annotation;

/// Whether a line has a tag with more than one entry.
pub(super) fn has_multiple_entries(content: &str) -> bool {
    static TAG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new("`([ ]*[a-zA-Z0-9_-]+:\".*\"[ ]*){2,}`").expect("valid pattern")
    });
    content.split('\n').any(|line| line.contains('`') && TAG.is_match(line))
}

pub(super) fn format(fields: &mut FieldList, decorations: &Decorations) {
    let mut list = &mut fields.list[..];
    while !list.is_empty() {
        // An empty line or a comment ends a block.
        let end = list[1..]
            .iter()
            .position(|f| starts_block(f, decorations))
            .map_or(list.len(), |i| i + 1);
        let (block, rest) = list.split_at_mut(end);
        align(block);
        list = rest;
    }
}

fn starts_block(field: &Field, decorations: &Decorations) -> bool {
    let key = key(field, Kind::Field);
    decorations.nodes[decorations.id(key)].before == Space::EmptyLine
        || decorations.at(key, Point::Start).iter().any(|d| match d {
            Decoration::NewLine => true,
            Decoration::Comment(c) => !annotation::is(&decorations.comments[*c]),
        })
}

fn align(fields: &mut [Field]) {
    // The width of each key, in the order in which they come up.
    let mut widths: Vec<(String, usize)> = Vec::new();
    let mut type_width = 0;
    let mut unknown_type = false;
    let mut tags: Vec<Option<HashMap<String, String>>> = Vec::with_capacity(fields.len());
    for field in &*fields {
        if !field.names.is_empty() {
            match field.ty.as_ref().and_then(width) {
                Some(w) => type_width = type_width.max(w),
                None => unknown_type = true,
            }
        }
        let raw = field.tag.as_ref().and_then(|t| t.value.strip_prefix('`')?.strip_suffix('`'));
        let Some(raw) = raw else {
            tags.push(None);
            continue;
        };
        // One that is wrong leaves the block as it is.
        let Some(entries) = parse(raw) else { return };
        for (key, content) in &entries {
            let w = content.chars().count();
            match widths.iter_mut().find(|(k, _)| k == key) {
                Some((_, known)) => *known = w.max(*known),
                None => widths.push((key.clone(), w)),
            }
        }
        tags.push((!entries.is_empty()).then(|| entries.into_iter().collect()));
    }

    for (field, tag) in fields.iter_mut().zip(tags) {
        let (Some(tag), Some(lit)) = (tag, &mut field.tag) else { continue };
        let mut columns = Vec::new();
        if field.names.is_empty() && type_width > 0 && !unknown_type {
            // An embedded field: over to the tags of the others.
            columns.push(" ".repeat(type_width));
        }
        for (key, w) in &widths {
            let mut column = tag.get(key).cloned().unwrap_or_default();
            if !field.names.is_empty() || !unknown_type {
                let used = column.chars().count();
                column.extend(std::iter::repeat_n(' ', w - used));
            }
            columns.push(column);
        }
        lit.value = format!("`{}`", columns.join(" ").trim_end_matches(' '));
    }
}

/// `parser.Tag` of `github.com/ldez/structtags`, with golines' filler: the
/// entries of one key are joined.
fn parse(mut tag: &str) -> Option<Vec<(String, String)>> {
    let mut entries: Vec<(String, String)> = Vec::new();
    loop {
        tag = tag.trim_start_matches(' ');
        if tag.is_empty() {
            return Some(entries);
        }
        let end = tag.bytes().position(|b| b <= b' ' || matches!(b, b':' | b'"' | 0x7f))?;
        let (key, rest) = tag.split_at(end);
        let quoted = rest.strip_prefix(':')?;
        if key.is_empty() || !quoted.starts_with('"') {
            return None;
        }
        let bytes = quoted.as_bytes();
        let mut i = 1;
        while *bytes.get(i)? != b'"' {
            i += if bytes[i] == b'\\' { 2 } else { 1 };
        }
        let value = unquote(&quoted[1..i])?;
        tag = &quoted[i + 1..];
        let content = format!("{key}:{}", quote_bytes(&value));
        match entries.iter_mut().find(|(k, _)| k == key) {
            Some((_, known)) => {
                known.push(' ');
                known.push_str(&content);
            }
            None => entries.push((key.to_owned(), content)),
        }
    }
}

/// `strconv.Unquote` of what stands between double quotes. The value may not
/// be UTF-8.
fn unquote(mut s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len());
    while !s.is_empty() {
        if s.starts_with('\n') {
            return None;
        }
        let (c, multibyte, rest) = unquote_char(s, b'"').ok()?;
        if multibyte {
            out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        } else {
            out.push(c as u8);
        }
        s = rest;
    }
    Some(out)
}

/// The width of a type as printed, of the types upstream knows.
fn width(ty: &Expr) -> Option<usize> {
    Some(match ty {
        Expr::ArrayType(t) => 2 + width(&t.elt)?,
        // The value is separated by a space, and an arrow takes two.
        Expr::ChanType(t) if t.dir == ChanDir(ChanDir::SEND.0 | ChanDir::RECV.0) => {
            5 + width(&t.value)?
        }
        Expr::ChanType(t) => 7 + width(&t.value)?,
        Expr::Ident(t) => t.name.len(),
        Expr::MapType(t) => 5 + width(&t.key)? + width(&t.value)?,
        Expr::StarExpr(t) => 1 + width(&t.x)?,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values are quoted anew; expected: upstream's.
    #[test]
    fn entries_are_joined_and_requoted() {
        let entries = |tag| {
            let entries = parse(tag)?;
            Some(entries.into_iter().map(|(_, content)| content).collect::<Vec<_>>())
        };
        assert_eq!(entries(r#" a:"1"  b:"2" a:"3" "#).unwrap(), [r#"a:"1" a:"3""#, r#"b:"2""#]);
        assert_eq!(entries(r#"a:"\x41\xff\u00e9\'""#), None);
        assert_eq!(entries(r#"a:"\x41\xff\u00e9""#).unwrap(), [r#"a:"A\xffé""#]);
        for wrong in ["json", "json:", "json:q", r#"json:"a"#, r#":"a""#, r#"a:"\é""#, "a:\"b\"\tc:\"d\""] {
            assert_eq!(entries(wrong), None, "{wrong}");
        }
    }
}
