# `missing function body` shapes

Each directory is one package with a function declared without a body. When
golangci-lint's linters need export data, go/packages runs `go list -export`,
which compiles the package; `cmd/compile` (`noder/writer.go funcExt`) rejects
such a function unless a `//go:linkname` names it or a non-Go file (`.s`, `.c`,
`.syso`, cgo) keeps `cmd/go` from passing `-complete`. The error is the
package's `Error`, and golangci-lint's one `typecheck` issue. Measured against
golangci-lint 2.16.0 built with go1.27.4, Go 1.27.1 on `PATH`. The
`compat/golden/cases/funcbody-*` cases lint them with both tools. No `go.mod`,
for the same reason as `../embed`.

| Dir | Shape |
|-----|-------|
| `testfile/` | (also `funcbody-go116`, where `go list` lists the module) ldez/usetesting's `testdata/src/bodyless/typecheck`: only `P [P.test]` fails, and usetesting's finding goes with the rest of the report |
| `order/` | errors in three files and a method: line order within a file; files in the order of their alphabetically first failing declaration (the writer visits `scope.Names()`) |
| `toomany/` | twelve errors: the tenth in visit order (a type's methods come with the type, and `T` sorts before `h01`) ends the compile with `too many errors` |
| `xtestasm/` | an empty `a.s`: `P` and `P [P.test]` are not `-complete`, `P_test [P.test]` is built without it and fails |
| `linkname/` | linknamed functions (one from another file), a linknamed variable and `func _()` pass; `unlinked` and a method of a generic type fail |
| `syntaxonly/` | misspell only: a syntax load asks for no export data, so nothing is compiled and the finding stays |

Shapes guff leaves alone because the compiler says something else (measured,
not golden cases — guff prints nothing for them): a generic function without a
body and a body-less `init` (type errors), a `//go:linkname` it refuses (no
`import "unsafe"`, an undeclared or constant name, not on its own line), any
`//go:` comment after code (`misplaced compiler directive`), a `//line`
directive. Also left alone where the order is not known: two errors on one
line (the compiler keeps one), and errors in two files (or ten of them) when a
failing name is mentioned outside its declarations — the writer emits a
referenced object early. A package that is also ill-typed gets the compiler's
type errors, from both tools.

A dependency that is not linted is compiled as well, and the error is part of
the importer's `could not import`: the `funcbody-dep*` cases, whose sources are
in the case directories. guff looks at the dependencies in the user's own
modules (the main ones, and those replaced by a directory), not at the module
cache or `vendor/`.
