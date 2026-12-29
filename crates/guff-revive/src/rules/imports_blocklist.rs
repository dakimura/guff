//! `imports-blocklist` — warn when importing block-listed packages.

use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::config;
use crate::failure::Failure;
use crate::util::{go_regex, import_spec_pos, GoRegex};

pub struct Checker {
    patterns: Vec<GoRegex>,
    failures: Vec<Failure>,
}

impl Checker {
    pub fn try_new(pass: &Pass<'_>) -> Option<Self> {
        let entries = config::imports_blocklist_entries(pass);
        if entries.is_empty() {
            return None;
        }
        let patterns: Vec<GoRegex> = entries
            .iter()
            .filter_map(|entry| compile_blocklist_pattern(entry))
            .collect();
        if patterns.is_empty() {
            return None;
        }
        Some(Self {
            patterns,
            failures: Vec::new(),
        })
    }

    pub fn visit(&mut self, n: NodeRef<'_>) {
        let NodeRef::ImportSpec(imp) = n else {
            return;
        };
        let path = imp.path.value.as_str();
        if self.patterns.iter().any(|re| re.is_match(path)) {
            self.failures.push(Failure {
                rule: "imports-blocklist",
                pos: import_spec_pos(imp),
                message: format!("should not use the following blocklisted import: {path}"),
                ..Failure::default()
            });
        }
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let Some(mut c) = Checker::try_new(pass) else {
        return Vec::new();
    };
    for file in pass.files() {
        walk::inspect(NodeRef::File(file), |n| {
            if let Some(n) = n {
                c.visit(n);
            }
            true
        });
    }
    c.into_failures()
}

/// The rest of an entry is a regular expression: `.` stands for any character,
/// and one `*` repeats what is before it.
fn compile_blocklist_pattern(entry: &str) -> Option<GoRegex> {
    let double_star = guff_analysis::regex_cache::cached_regex(r"/?\*\*/?").ok()?;
    let entry = double_star.replace_all(entry, regex::NoExpand(r"(\W|\w)*"));
    go_regex(&format!(r#"(?m)"{entry}"$"#))
}
