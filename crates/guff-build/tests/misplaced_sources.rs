//! `cmd/go`'s errors for C, C++, Objective-C and Fortran sources in a package
//! without cgo or SWIG. Each row was measured with `go list -e` 1.27.5.

use std::fs;

use guff_build::Context;

const X: &str = "int x;\n";

#[test]
fn sources_that_take_cgo_are_named_in_a_package_without_it() {
    let cgo = "package p\n\n// int f(void);\nimport \"C\"\n\nvar Z = C.f()\n";
    let rows: &[(&str, &[(&str, &str)], Option<&str>, Option<&str>)] = &[
        // What, the files next to `a.go`, with cgo enabled, without.
        ("none", &[("a.h", X), ("a.s", "TEXT\n"), ("a.syso", ""), ("c", X), ("a.C", X)], None, None),
        ("C", &[("main.c", X), ("b.c", X)], Some("C: b.c main.c"), None),
        ("C++", &[("a.cc", X), ("b.cpp", X), ("c.cxx", X)], Some("C++: a.cc b.cpp c.cxx"), None),
        ("Objective-C", &[("a.m", X)], Some("Objective-C: a.m"), None),
        ("Fortran", &[("a.f90", X), ("b.f", X), ("c.F", X), ("d.for", X)], Some("Fortran: a.f90 b.f c.F d.for"), Some("Fortran: a.f90 b.f c.F d.for")),
        ("the first language alone", &[("a.f", X), ("a.m", X), ("z.c", X)], Some("C: z.c"), Some("Fortran: a.f")),
        ("with cgo", &[("b.go", cgo), ("f.c", X), ("a.f", X)], None, Some("Fortran: a.f")),
        ("with SWIG", &[("a.swig", "%module x\n"), ("a.c", X), ("a.f", X)], None, Some("Fortran: a.f")),
        ("with SWIG for C++", &[("a.swigcxx", "%module x\n"), ("a.cc", X)], None, None),
        ("left out by a constraint", &[("a.c", "//go:build ignore\n\nint x;\n"), ("b.c", "// +build ignore\n\nint x;\n")], None, None),
        ("a constraint that holds", &[("a.c", "/* c */\n//go:build linux\n\nint x;\n")], Some("C: a.c"), None),
        ("a constraint too late", &[("a.c", "int x;\n//go:build ignore\n")], Some("C: a.c"), None),
        ("left out by its name", &[("a_windows.c", X), ("_b.c", X), (".c.c", X)], None, None),
        ("for this system", &[("a_linux.c", X)], Some("C: a_linux.c"), None),
        ("a directory", &[("d.c/README", "")], None, None),
        ("bytes that are no text", &[("a.c", "// \u{fffd}\n#include <x.h>\n")], Some("C: a.c"), None),
        // `cmd/go` reads these through its module index, which it makes for a
        // directory that has not changed for two seconds.
        ("two constraints", &[("z.c", "//go:build ignore\n//go:build linux\n\nint x;\n")], Some("C: z.c"), None),
        ("a byte order mark", &[("z.c", "\u{ef}\u{bb}\u{bf}//go:build ignore\n\nint x;\n")], None, None),
        ("no blank line, but an indent", &[("z.c", "// +build ignore\n  int x;\n")], None, None),
        ("no blank line", &[("z.c", "// +build ignore\nint x;\n")], Some("C: z.c"), None),
        ("a NUL before the constraint", &[("y.c", "// \0\n//go:build ignore\n\nint x;\n")], Some("C: y.c"), None),
        ("a NUL after the header", &[("y.c", "//go:build ignore\n\nint x;\0\n")], None, None),
        ("a comment without an end", &[("y.c", "//go:build ignore\n\n/* int x;\n")], Some("C: y.c"), None),
        ("a lone slash", &[("y.c", "//go:build ignore\n\n/ int x;\n")], Some("C: y.c"), None),
        ("a +build line with an empty term", &[("y.c", "// +build ,\n\nint x;\n")], None, None),
        ("a semicolon", &[("y.c", "; //go:build ignore\n\nint x;\n")], Some("C: y.c"), None),
    ];
    for (i, (what, files, with, without)) in rows.iter().enumerate() {
        let dir = std::env::temp_dir().join(format!("guff-build-misplaced-{}-{i}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for (name, body) in files.iter().chain(&[("a.go", "package p\n")]) {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            // Latin-1, for the last row.
            let body: Vec<u8> = body.chars().map(|c| if c == '\u{fffd}' { 0xe9 } else { c as u8 }).collect();
            fs::write(path, body).unwrap();
        }
        for (cgo_enabled, want) in [(true, with), (false, without)] {
            let ctxt = Context { goos: "linux".into(), goarch: "amd64".into(), cgo_enabled, ..Context::default() };
            let pkg = ctxt.scan_dir(&dir, true).unwrap();
            let got = pkg.misplaced_sources.map(|(language, files)| format!("{language}: {}", files.join(" ")));
            assert_eq!(got.as_deref(), *want, "{what}, cgo={cgo_enabled}");
        }
        let _ = fs::remove_dir_all(&dir);
    }
}

/// `UsesSwig`: the build of such a package has Go files though it lists none.
/// Measured with `go build` 1.27.5 on a package that has test files only.
#[test]
fn a_package_uses_swig_when_a_source_of_it_is_built() {
    let ignored = "//go:build ignore\n\n%module s\n";
    let rows: &[(&str, &str, bool, bool)] = &[
        // The file, what is in it, whether cgo is enabled, the answer.
        ("s.swig", "%module s\n", true, true),
        ("s.swigcxx", "%module s\n", true, true),
        ("s.swig", "%module s\n", false, false),
        ("s.swig", ignored, true, false),
        ("s_windows.swig", "%module s\n", true, false),
        ("_s.swig", "%module s\n", true, false),
        ("s.i", "%module s\n", true, false),
    ];
    for (i, (name, body, cgo_enabled, want)) in rows.iter().enumerate() {
        let dir = std::env::temp_dir().join(format!("guff-build-swig-{}-{i}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("s_test.go"), "package s\n").unwrap();
        fs::write(dir.join(name), body).unwrap();
        let ctxt =
            Context { goos: "linux".into(), goarch: "amd64".into(), cgo_enabled: *cgo_enabled, ..Context::default() };
        let pkg = ctxt.scan_dir(&dir, true).unwrap();
        assert_eq!(pkg.uses_swig, *want, "{name}, cgo={cgo_enabled}");
        let _ = fs::remove_dir_all(&dir);
    }
}

/// `z.c: parsing //go:build line: …`, with cgo and without: left to `go list`.
#[test]
fn a_constraint_that_does_not_parse_is_an_error() {
    let dir = std::env::temp_dir().join(format!("guff-build-misplaced-{}-parse", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("a.go"), "package p\n").unwrap();
    fs::write(dir.join("z.c"), "//go:build ((\n\nint x;\n").unwrap();
    for cgo_enabled in [true, false] {
        let ctxt = Context { goos: "linux".into(), goarch: "amd64".into(), cgo_enabled, ..Context::default() };
        assert!(ctxt.scan_dir(&dir, true).is_err(), "cgo={cgo_enabled}");
    }
    let _ = fs::remove_dir_all(&dir);
}
