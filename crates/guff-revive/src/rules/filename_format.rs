//! `filename-format` — enforce source filename conventions.

use guff_analysis::Pass;

use crate::failure::Failure;

const DEFAULT_FORMAT: &str = r"^[_A-Za-z0-9][_A-Za-z0-9-]*\.go$";

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    // `Configure`: one regular expression, searched for in the base name.
    let pattern = crate::config::rule_arg_string(pass, "filename-format", 0);
    let Some(format) = crate::util::go_regex(pattern.as_deref().unwrap_or(DEFAULT_FORMAT)) else {
        return Vec::new();
    };
    let mut failures = Vec::new();
    let pkg = pass.pkg();
    for (i, file) in pass.files().iter().enumerate() {
        let Some(path) = pkg.compiled_go_files.get(i) else {
            continue;
        };
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown.go");
        if format.is_match(filename) {
            continue;
        }
        let extra = non_ascii_message(filename);
        failures.push(Failure {
            rule: "filename-format",
            pos: file.name.name_pos.0 as u32,
            message: format!(
                "Filename {filename} is not of the format {}.{extra}",
                format.as_str()
            ),
            ..Failure::default()
        });
    }
    failures
}

fn non_ascii_message(filename: &str) -> String {
    let mut out = String::new();
    for ch in filename.chars() {
        if ch.is_ascii() {
            continue;
        }
        out.push_str(&format!(" Non ASCII character {ch} (U+{:04X}) found.", ch as u32));
    }
    out
}
