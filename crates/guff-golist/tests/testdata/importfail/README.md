# Dependencies that fail to list

Each directory is a module whose root imports a package that `go list`
reports an error for, while that package is **not** linted itself (it lives in
a nested module pulled in with `replace … => ./dep`, which `./...` does not
enter). golangci-lint type-checks the root with an
importer that returns the dependency's first error, and go/types reports it at
the import's path literal: `could not import P (…)`. Measured against
golangci-lint 2.15.0 built with go1.27.1; the `compat/golden/cases/typecheck-dep-*`
cases lint them with both tools.

| Dir | Shape |
|-----|-------|
| `depgodebug/` | `r` → `dep/b` → `dep/a`, and `a` has an invalid `//go:debug`. Nested: `could not import …/b (dep/b/b.go:3:8: could not import …/a (-: # …/a⏎…))`, the middle position shortened by `PathShortener`. `r` also imports a clean `dep/c` in a grouped import |
| `depembed/` | `r` imports `dep/e`, whose `//go:embed` pattern matches nothing |
| `depcompile/` | `r` → `dep/b` → `dep/a`, and `a` lists but does not compile (issue #351). With export data `go list -export` compiles `a`, and its report nests the same way. Measured with golangci-lint 2.16.0 / go1.27.5 |
| `depsyntax/` | `r` → `dep/b` → `dep/a`, and `a` does not parse: the nested report has the compiler's syntax errors. Measured with golangci-lint 2.16.0 / go1.27.5 |
| `depgoversion/` | `r` → `dep/b` → `dep/a`, and `dep`'s `go.mod` has no `go` line, so `a` is compiled as go1.16: generics, `any`, `comparable`, explicit and implicit instantiation, `min` and `range 1_0` are all refused. Measured with golangci-lint 2.16.0 / go1.27.5 |
| `depcgo/` | `r` → `dep/b` → `dep/a`, and cgo fails on `a` (an unknown `C.name`) |
| `depcgounrun/` | the same chain, all three with cgo, and `a` does not compile: cgo never runs on `b` and `r`, so both have a raw `import "C"` left (`could not import C (cgo preprocessing failed)`), and `r`'s own cgo error does not show |
| `depownerrors/` | `r` imports `dep/a`, which does not compile, twice, and `dep/none.v3`, which does not exist, and has some forty errors of its own: each is an issue, at go/types' position. Nothing is said of what the failed packages lack, except that `none` is undefined (the name is guessed from the path). `dep/b` and `dep/c` both fail over `dep/a`: `extractErrors` keeps one of them, the shorter |
| `depownline/` | both imports fail and both names are declared again, under the default `uniq-by-line`. `dep/a`'s failure shows on its line; on `dep/b`'s the `other declaration of b` does, because `extractErrors` appends an error that wraps another one last |
| `depowndot/` | the same import as `.` and, in a `_test.go` file, as `_` |
| `depowncgo/` | the same under cgo: cgo never ran, though it would have succeeded, so `C.x` is not looked up either |
| `cgoroot/` | not a dependency: cgo fails on the root `p` (`typecheck-cgo`) |
| `cgoflag/` | the same with a flag cmd/go refuses, under a linter that type-checks nothing (`typecheck-cgo-syntaxonly`) |
| `cgotest/` | an in-package test for `cgoflag`'s `p`: the error moves to the test file (same case) |

The go.mod files are the golden cases' (`compat/golden/cases/typecheck-dep-*/`).

A root importing a package that does not exist, an import cycle among
dependencies, a main-module dependency that does not compile, the `./...` form (the failing package is a root and cancels the
importer) and a syntax-only run are covered by
`crates/guff-lint/tests/cli_test.rs` (`cli_run_reports_a_failing_dependency_on_its_importer`):
the first two make the root ill-typed in guff as well, which a golden case may
not be.
