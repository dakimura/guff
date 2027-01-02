//! Branches and labels, map keys that cannot be compared, and declarations with
//! the wrong number of values, each in go/types' words and the compiler's.
//!
//! The sources are those of the `typecheck-goto`, `-labels`,
//! `-misplaced-branch`, `-map-key`, `-local-arity`, `-package-arity` and
//! `-unchecked-body` golden cases, which see the first ten errors only. `<name>.gotypes` is what
//! golangci-lint 2.16.0 prints for the file as an argument, `<name>.compiler`
//! what `go tool compile -e` (go1.27.5) does; file names are left out.

use std::path::PathBuf;

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos, Position};
use guff_types::{Checker, Config};

fn errors(src: &[u8], go_types_positions: bool) -> Vec<String> {
    let fset = FileSet::new();
    let file = parse_file(&fset, "p.go", src, Mode::NONE).expect("parse");
    let mut check = Checker::new(Config { go_types_positions, ..Config::default() });
    check.check_files(vec![file]);
    let at = |p: u32| -> Position { fset.position(Pos(p.into())) };
    let mut lines: Vec<String> = Vec::new();
    for e in &check.errors {
        let pos = at(e.pos);
        let end = at(e.at);
        let tail = match e.at {
            0 => String::new(),
            _ if e.at_line => format!(" at line {}", end.line),
            _ => format!(" at {}:{}", end.line, end.column),
        };
        let msg = e.msg.strip_prefix('\t').unwrap_or(&e.msg);
        lines.push(format!("{}:{}: {msg}{tail}", pos.line, pos.column));
    }
    // An argument `f(m[k])` is evaluated twice, as in go/types; both tools print
    // an error once.
    lines.sort();
    lines.dedup();
    lines
}

fn check(name: &str) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let source = dir.join(format!("../guff-packages/tests/testdata/compile_errors/{name}/{name}.go"));
    let source = std::fs::read(source).expect("source");
    for (kind, go_types_positions) in [("gotypes", true), ("compiler", false)] {
        let want = dir.join(format!("tests/testdata/jumps_mapkeys_arity/{name}.{kind}"));
        let want = std::fs::read_to_string(want).expect("expected errors");
        let mut want: Vec<&str> = want.lines().collect();
        want.sort();
        assert!(want.len() > 5, "{name}.{kind} is short");
        assert_eq!(errors(&source, go_types_positions), want, "{name}.{kind}");
    }
}

#[test]
fn goto_over_declarations_and_into_blocks() {
    check("goto");
}

#[test]
fn labels() {
    check("labels");
}

#[test]
fn misplaced_branches() {
    check("misplacedbranch");
}

#[test]
fn map_keys() {
    check("mapkey");
}

#[test]
fn local_declarations() {
    check("localarity");
}

#[test]
fn package_declarations() {
    check("packagearity");
}

/// Functions the type checker never gets to, or that it evaluates twice.
#[test]
fn unchecked_bodies() {
    check("uncheckedbody");
}

/// The declaration of `chans` is resolved while the argument is evaluated, and
/// only then are the function bodies it leads to queued.
#[test]
fn a_declaration_reached_from_an_indexed_argument() {
    let src = "package p\n\nimport \"unsafe\"\n\nvar _ = f(chans[0])\n\nvar chans = func() []uintptr {\n\
               \treturn []uintptr{unsafe.Sizeof(0)}\n}()\n\nfunc f(any) int { return 0 }\n";
    for go_types in [true, false] {
        assert_eq!(errors(src.as_bytes(), go_types), Vec::<String>::new());
    }
}

/// An instance whose expansion does not end has no underlying type. That is an
/// error of its own; it is not a map key that cannot be compared.
#[test]
fn endless_map_key() {
    let src = "package p\n\ntype T[P any] struct{ f *T[[]P] }\n\nvar x map[T[int]]bool\n";
    for go_types in [true, false] {
        let got = errors(src.as_bytes(), go_types);
        assert!(got.iter().all(|e| !e.contains("map key")), "{got:?}");
    }
}
