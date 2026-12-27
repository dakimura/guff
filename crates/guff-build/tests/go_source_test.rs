//! Unit tests for Go source header parsing.

use guff_build::go_source::{header_is_plain, parse_go_file_info};

#[test]
fn parse_package_and_cgo_import() {
    let src = br#"package main

import "C"

func main() {}
"#;
    let info = parse_go_file_info(src).unwrap();
    assert_eq!(info.package_name, "main");
    assert!(info.imports_c);
    assert_eq!(info.imports, vec!["C"]);
}

#[test]
fn parse_package_without_cgo() {
    let src = b"package foo\n\nimport \"fmt\"\n";
    let info = parse_go_file_info(src).unwrap();
    assert_eq!(info.package_name, "foo");
    assert!(!info.imports_c);
    assert_eq!(info.imports, vec!["fmt"]);
}

#[test]
fn parse_named_and_block_imports() {
    let src = br#"package foo

import (
	f "fmt"
	. "strings"
	"os"
)
"#;
    let info = parse_go_file_info(src).unwrap();
    assert_eq!(info.imports, vec!["fmt", "strings", "os"]);
}

#[test]
fn parse_import_alias_starting_with_import() {
    // Regression: `importCmd` must not be mistaken for the `import` keyword
    // (guff-build skip_import_spec; cli pkg/cmd/alias OOM).
    let src = br#"package alias

import (
	importCmd "github.com/cli/cli/v2/pkg/cmd/alias/imports"
	"fmt"
)
"#;
    let info = parse_go_file_info(src).unwrap();
    assert_eq!(
        info.imports,
        vec![
            "github.com/cli/cli/v2/pkg/cmd/alias/imports",
            "fmt"
        ]
    );
}

#[test]
fn parse_backquoted_import_paths() {
    // Regression: go/build's `importReader.readString` accepts a raw string
    // literal as well as an interpreted one, and asm2asm-generated files use
    // the backquoted form (bytedance/sonic `internal/native/avx2/*_subr.go`).
    // guff read neither the path nor a byte past it, so `skip_import_spec`
    // returned the same slice and the scan spun forever: cosmos-sdk never
    // finished (golangci-lint: 70.7s for the whole repo).
    let src = br#"package m

import (
	`example.com/m/a`
	"fmt"
	e `errors`
	. `strings`
	_ `embed`
)
"#;
    let info = parse_go_file_info(src).unwrap();
    assert_eq!(
        info.imports,
        vec!["example.com/m/a", "fmt", "errors", "strings", "embed"]
    );
    assert!(!info.imports_c);
}

#[test]
fn parse_backquoted_single_import() {
    let src = b"package single\n\nimport `fmt`\n";
    let info = parse_go_file_info(src).unwrap();
    assert_eq!(info.imports, vec!["fmt"]);
}

#[test]
fn parse_backquoted_named_single_import() {
    let src = b"package alias\n\nimport f `fmt`\n";
    let info = parse_go_file_info(src).unwrap();
    assert_eq!(info.imports, vec!["fmt"]);
}

#[test]
fn parse_backquoted_cgo_import() {
    // `go list -f '{{.CgoFiles}}'` puts this file in CgoFiles, so the raw
    // string form has to set `imports_c` too.
    let src = b"package cgo\n\nimport `C`\n";
    let info = parse_go_file_info(src).unwrap();
    assert_eq!(info.imports, vec!["C"]);
    assert!(info.imports_c);
}

#[test]
fn unparsable_import_spec_terminates_the_scan() {
    // Defence in depth for the shape above: any spec that `skip_import_spec`
    // cannot advance past must end the scan, never repeat.
    let src = b"package m\n\nimport (\n\t$$$\n\t\"fmt\"\n)\n";
    let info = parse_go_file_info(src).unwrap();
    assert_eq!(info.package_name, "m");
    assert!(info.imports.is_empty());
}

/// What `go list` (go1.27.5) finds no error in, and what it does. The second
/// list also has files `go/build` stops reading before the error, which do not
/// compile either; `go list` is asked about those as well.
#[test]
fn a_plain_header_is_one_go_list_accepts() {
    for src in [
        "package p",
        "package p\n",
        "\u{feff}package p\n",
        "package p;",
        "package p; import \"a\"; var X = 1\n",
        "package\n\np\n",
        "// c\n\n/* c\n*/ package p // c\n",
        "package p /* c\n*/ import \"a\"\n",
        "package p\r\n\r\nimport \"a\"\r\n",
        "package h\u{e9}\n",
        "// \u{e9}\npackage p\n",
        "package p\n\nimport()\n",
        "package p\n\nimport (\n)\n",
        "package p\n\nimport (\"a\"; \"b\")\n",
        "package p\n\nimport (\"a\"; \"b\";)\n",
        "package p\n\nimport (\n\tx \"a.b/c-d/v2\" // c\n\t. \"e\"\n\t_ `f`\n\n\t/* c */ \"g\" /* c */\n)\n\nfunc f() {}\n",
        "package p\n\nimport\n\"a\"\nimport . /* c */ \"b\"\n",
        "package p\n\nimported\n",
        "package p\n\nfunc {\n",
        "package p\n\nvar X = 1\n\0\n",
    ] {
        assert!(header_is_plain(src.as_bytes()), "{src:?}");
    }
    for src in [
        "",
        "\n",
        "// c\n",
        "pakage p\n",
        "<<<<<<< HEAD\npackage p\n",
        "package\n",
        "package 1p\n",
        "package func\n",
        "package _\n",
        "package \"p\"\n",
        "package p x\n",
        "package my-p\n",
        "package p;;\n",
        "package p\n;import \"a\"\n",
        ";package p\n",
        "package p import \"a\"\n",
        "/* c\npackage p\n",
        "package p\n\n/* c\n",
        "/ c\npackage p\n",
        "#!/bin/sh\npackage p\n",
        "\0package p\n",
        "// \0\npackage p\n",
        "package p\n\0",
        "\x0cpackage p\n",
        "package p\n\x0c\nimport \"a\"\n",
        "// \u{feff}\npackage p\n",
        "package p\n\nimport\n\nvar X = 1\n",
        "package p\n\nimport a\n",
        "package p\n\nimport x\n\"a\"\n",
        "package p\n\nimport func \"a\"\n",
        "package p\n\nimport \"a\n",
        "package p\n\nimport \"\"\n",
        "package p\n\nimport \"a b\"\n",
        "package p\n\nimport \"a\\x62\"\n",
        "package p\n\nimport \"a\" \"b\"\n",
        "package p\n\nimport (\n\t\"a\"\n\nvar X = 1\n",
        "package p\n\nimport (\"a\", \"b\")\n",
        "package p\n\nimport (\"a\" \"b\")\n",
        "package p\n\nimport (\n\t\"a\"\n<<<<<<< HEAD\n\t\"b\"\n)\n",
    ] {
        assert!(!header_is_plain(src.as_bytes()), "{src:?}");
    }
    assert!(!header_is_plain(b"// \xe9\npackage p\n"));
}
