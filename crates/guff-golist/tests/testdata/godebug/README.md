# `//go:debug` shapes

Each directory is one package whose `//go:debug` lines `cmd/go` rejects in its
build action (`work/exec.go` `checkDirectives`), which `go list -compiled` — and
so golangci-lint's `typecheck` — reports. Measured against golangci-lint 2.15.0
built with go1.27.1. The `compat/golden/cases/godebug-*` cases lint them with
both tools. No `go.mod`, for the same reason as `../embed`.

| Dir | Shape |
|-----|-------|
| `unknown/` | an unknown setting, linted from a subdirectory (`cmd/x/main.go`, not `./main.go`) |
| `removed/` | two settings removed in go1.27 set to their old value — both lines in one error |
| `repeated/` | the same key in two files (the second indented): `repeated //go:debug for …` with its `previous` line |
| `testonly/` | the directive only in `_test.go`: only the `[P.test]` variant fails |
| `depfailed/` | `b` imports `a`; both invalid. Only `a` is reported: `(*Builder).Do` never runs the build action of a package whose dependency failed |
| `xtestafterprod/` | the package and its external test both invalid. Only the package is reported (the xtest's build depends on it) |

The last two import their golden case's module path, so they only build there.
