//! Import path literals (Go: `validatedImportPath` in resolver.go).
//!
//! Every expectation below was measured with go1.27.1's go/types: a small
//! program checks `package p; import _ <lit>` with an importer that prints
//! the path it is asked for.

use std::sync::{Arc, Mutex};

use guff::parser::{parse_file, Mode};
use guff::position::FileSet;
use guff_types::importer::{ImportCtx, Importer};
use guff_types::{Checker, Config, PackageId};
use guff_types_errors::Code;

/// Records every path it is asked for and resolves none.
struct Recording(Arc<Mutex<Vec<String>>>);

impl Importer for Recording {
    fn import(&mut self, _ctx: &mut ImportCtx<'_>, path: &str) -> Option<PackageId> {
        self.0.lock().unwrap().push(path.to_string());
        None
    }
}

/// `(paths asked of the importer, BadImportPath messages)`.
fn check(lit: &str) -> (Vec<String>, Vec<String>) {
    let src = format!("package p\nimport _ {lit}\n");
    let fset = FileSet::new();
    let file = parse_file(&fset, "x.go", src.as_bytes(), Mode::NONE).expect("parses");
    let asked = Arc::new(Mutex::new(Vec::new()));
    let mut check = Checker::new(Config::default());
    check.set_importer(Box::new(Recording(asked.clone())));
    check.check_files(vec![file]);
    let errs = check
        .errors
        .iter()
        .filter(|e| e.code == Code::BadImportPath)
        .map(|e| e.msg.clone())
        .collect();
    let asked = asked.lock().unwrap().clone();
    (asked, errs)
}

/// `\xNN` and octal escapes are bytes, so two of them spell one UTF-8 rune;
/// `\u` is a rune. All three ask for `café` (a Latin-1 widening would ask
/// for `cafÃ©`).
#[test]
fn byte_escapes_are_bytes_not_latin1() {
    for lit in [r#""caf\xc3\xa9""#, r#""caf\303\251""#, r#""caf\u00e9""#] {
        assert_eq!(check(lit), (vec!["caf\u{e9}".to_string()], vec![]), "{lit}");
    }
}

#[test]
fn raw_literal_drops_carriage_returns() {
    assert_eq!(check("`a\rb`"), (vec!["ab".to_string()], vec![]));
}

#[test]
fn invalid_import_paths_are_reported_and_not_imported() {
    let cases = [
        (r#""a\x00b""#, "invalid import path (invalid character U+0000)"),
        (r#""\xff""#, "invalid import path (invalid character U+FFFD '\u{fffd}')"),
        (r#""a b""#, "invalid import path (invalid character U+0020 ' ')"),
        (r#""a!b""#, "invalid import path (invalid character U+0021 '!')"),
        (r#""a\tb""#, "invalid import path (invalid character U+0009)"),
        (r#""a\u00a0b""#, "invalid import path (invalid character U+00A0)"),
        (r#""a\u200bb""#, "invalid import path (invalid character U+200B)"),
    ];
    for (lit, want) in cases {
        assert_eq!(check(lit), (vec![], vec![want.to_string()]), "{lit}");
    }
}
