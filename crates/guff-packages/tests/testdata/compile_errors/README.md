# Packages that do not compile (issue #332)

golangci-lint asks `go list -export` to compile a root when a linter needs
export data; a type error then becomes the package's `go list` error, printed
as one `typecheck` issue on line 1 of the first file, and every other finding
of the run is dropped. guff rebuilds that text from its own type checker
(`compile_error` in `crates/guff-packages/src/typecheck.rs`). For a package that
does not parse it asks the compiler (`compiler_syntax_errors`).

| dir | shape | golden case |
|---|---|---|
| `assign` | one type error, plus an errcheck finding the typecheck issue removes | `typecheck-compile-assign` |
| `testfile` | the error is in a `_test.go` file: only `P [P.test]` fails | `typecheck-compile-testfile` |
| `order` | two files; the package-level error in `b.go` is reported before the body errors in `a.go` | `typecheck-compile-order` |
| `toomany` | twelve errors: the compiler stops at the tenth with `too many errors` | `typecheck-compile-toomany` |
| `syntaxonly` | a type error under `fast` linters only: nothing is compiled, nothing reported | `typecheck-compile-syntaxonly` |
| `parse` | a syntax error under `fast` linters only: the `go/parser` issue | `typecheck-parse-syntaxonly` |
| `goversion` | version errors under `go 1.20` in go.mod, in files with and without `//go:build` (issue #350) | `typecheck-compile-goversion` |
| `instcycletype`, `instcyclemethod` | unbounded recursive instantiation through a type and through generic methods | `typecheck-instcycle-type`, `typecheck-instcycle-method` |
| `callposition` | constraint errors for inferred type arguments, reported at the call's `(` | `typecheck-call-position` |
| `argcount` | argument counts, `...`, `make` and sends, reported at the last argument or the start of the call or statement | `typecheck-arg-count` |
| `startpos` | operands that start with a slice expression, `cannot index`, and one message twice on a line | `typecheck-start-position` |
| `redeclaredparam` | a receiver, parameter or result whose name is taken by a type parameter or by one before it | `typecheck-redeclared-param` |
| `duplicatemember` | a field and a method of one name; a method an interface declares twice or embeds with two signatures | `typecheck-duplicate-member` |
| `redeclared` | the `other declaration of x` line for package-level, local, field, type parameter and import names; `already declared at` for methods | `typecheck-redeclared` |
| `nolint` | `//nolint` on the line the compiler's report is placed on, next to a package that compiles | `typecheck-nolint` |
| `nolintimport` | `//nolint` on imports that cannot be resolved, one per form of the directive | `typecheck-nolint-import` |
| `generated` | a type error in a generated file | `typecheck-generated` |
| `excluded` | a type error covered by every kind of exclusion | `typecheck-exclusions` |
| `syntax` | syntax errors in two files, with a type error that is not reached and a `//line` directive | `typecheck-syntax` |
| `syntaxtest` | a syntax error in a `_test.go` file | `typecheck-syntax-testfile` |
| `syntaxline` | a syntax error on line 1, with `uniq-by-line` | `typecheck-syntax-line` |
| `syntaxcgo` | a syntax error next to a file that uses cgo | `typecheck-syntax-cgo` |
| `lexical` | a malformed number and a type error: the compiler goes on to check the types | `typecheck-syntax-lexical` |
| `params` | parameter lists where a name or a type is missing | `typecheck-params` |
| `instvalid` | recursive generic types that compile, one of them with 5040 instances | `recursive-instances` |
| `validgenerics` | code that compiles: generic types declared through each other, `f(g)` with both generic, `iota` in a function literal | `typecheck-valid-generics-iota` |
| `goto`, `labels`, `misplacedbranch` | branches: `goto` over a declaration and into a block; labels; `break`, `continue` and `fallthrough` in the wrong place | `typecheck-goto`, `typecheck-labels`, `typecheck-misplaced-branch` |
| `branches` | branch errors and type errors in two files: the parser finds the branch errors, so they count first | `typecheck-branches` |
| `mapkey` | map types whose key cannot be compared | `typecheck-map-key` |
| `localarity`, `packagearity` | `const` and `var` with more or fewer values than names | `typecheck-local-arity`, `typecheck-package-arity` |
| `uncheckedbody` | branch errors in functions the type checker never gets to (a value too many), and arguments evaluated twice | `typecheck-unchecked-body` |
| `validjumps`, `validmapkeys` | jumps and map keys that compile | `typecheck-valid-jumps-map-keys` |

Not covered by a golden case, because guff does not phrase them: what only the
compiler's parser refuses, in a package go/parser accepts (`switch t = t.(type)`),
the `other declaration of X` line when `X` comes
from another package (a dot-import), the `X refers to Y` lines of a cycle. A
broken package that is only imported is reported on its
importers as `could not import …` (issue #351, `typecheck-dep-compile`,
`typecheck-dep-syntax`). The importer's other errors are
go/types' (`typecheck-dep-own-errors`), and so are all errors of a package made
of `.go` arguments (`cli_run_reports_type_errors_in_files_given_as_arguments`).
There the missing pieces are the `X refers to Y` lines, each an issue of its own,
and the wording of a type argument that cannot be inferred.

The golden cases see the first ten errors of a package. All of `goto`, `labels`,
`misplacedbranch`, `mapkey`, `localarity`, `packagearity` and `uncheckedbody`, in
go/types' words and the compiler's: `crates/guff-types/tests/jumps_mapkeys_arity.rs`.

Also different, in either form: `~x` in an expression has another text and
position, and the compiler adds the physical position in brackets to a position
inside a message when there is a `//line` directive.
