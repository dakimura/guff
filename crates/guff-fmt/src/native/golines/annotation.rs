//! The comments golines puts above the lines it wants to shorten.

use super::line_length;

const PREFIX: &str = "//golines:shorten:";

fn trim(line: &str) -> &str {
    line.trim_matches([' ', '\t'])
}

/// Whether a line is a line comment.
pub(super) fn is_comment(line: &str) -> bool {
    trim(line).starts_with("//")
}

pub(super) fn is(line: &str) -> bool {
    trim(line).starts_with(PREFIX)
}

fn create(length: i64) -> String {
    format!("{PREFIX}{length}")
}

/// The length an annotation notes, or -1.
fn parse(line: &str) -> i64 {
    if !is(line) {
        return -1;
    }
    // strconv.Atoi, which takes a sign as well.
    line.splitn(3, ':').nth(2).and_then(|n| n.parse().ok()).unwrap_or(-1)
}

/// `annotateLongLines`: the annotated text, and how many lines are too long.
pub(super) fn annotate(content: &str, max_len: i64, tab_len: i64) -> (String, usize) {
    let mut out: Vec<std::borrow::Cow<'_, str>> = Vec::new();
    let mut long = 0;
    let mut previous = -1;
    for line in content.split('\n') {
        let length = line_length(line, tab_len);
        if previous > -1 {
            if length <= max_len {
                out.pop();
            } else if length < previous {
                *out.last_mut().expect("the annotation") = create(length).into();
                long += 1;
            }
        } else if length > max_len && !is_comment(line) {
            out.push(create(length).into());
            long += 1;
        }
        out.push(line.into());
        previous = parse(line);
    }
    (out.join("\n"), long)
}

pub(super) fn remove(content: &str) -> String {
    content.split('\n').filter(|line| !is(line)).collect::<Vec<_>>().join("\n")
}
