# guff ↔ golangci-lint compatibility matrix

Which linters, config keys and output formats guff supports, and where it is
known to differ from golangci-lint.

- **Compatibility target:** golangci-lint **2.16.0** (`guff version` prints it;
  `GOLANGCI_LINT_COMPAT` in the source). guff's own version (0.12.0) is separate.
- **How parity is measured:** the `compat/` harness runs both tools and compares
  every finding (file, line, column, linter, text). The golden tier covers each
  linter with fixtures, many of them copied from the upstream linter's own
  testdata; other tiers run real open-source repositories with their own
  configs. See [`DEVELOPMENT.md`](DEVELOPMENT.md) §8 and
  [`COMPAT-HARDENING.md`](COMPAT-HARDENING.md).
- **Check it on your code:** `guff compare ./...` runs golangci-lint and guff
  with your config and lists every finding only one of them reports. Any
  difference not listed below is a bug; please
  [open an issue](https://github.com/dakimura/guff/issues/new).

_Last reviewed against the code: 2026-12-22 (guff 0.12.0)._

## Legend

| mark | meaning |
|------|---------|
| ✅ | Implemented; no known difference from golangci-lint. |
| 🟡 | Implemented, with the known differences listed in the notes. |
| ❌ | Not implemented. |

---

## 1. Linters

**Summary: all 115 linter names golangci-lint 2.16.0 accepts (112 listed by
`golangci-lint linters`, plus the deprecated `exhaustruct`, `gomodguard` and
`wsl`) are implemented: 104 ✅ and 11 🟡.**

The 🟡 set is also compiled into guff (`KNOWN_PARTIAL_LINTERS`); a unit test
keeps the two in step. An interactive `guff run` mentions them once.

| linter | guff | notes |
|--------|:----:|-------|
| arangolint | ✅ |  |
| asasalint | ✅ |  |
| asciicheck | ✅ |  |
| bidichk | ✅ |  |
| bodyclose | ✅ | Upstream's SSA referrer walk, checked against upstream testdata. |
| canonicalheader | ✅ |  |
| clickhouselint | ✅ |  |
| containedctx | ✅ |  |
| contextcheck | 🟡 | Cross-package facts are shared within one Go module; upstream shares them across the repository root, so a sibling module in the same repository gets no facts. |
| copyloopvar | ✅ |  |
| cyclop | ✅ |  |
| decorder | ✅ |  |
| depguard | 🟡 | `${base-path}` / `${config-path}` placeholders in a rule's `files` are not substituted. |
| dogsled | ✅ |  |
| dupl | ✅ |  |
| dupword | ✅ |  |
| durationcheck | ✅ |  |
| embeddedstructfieldcheck | ✅ |  |
| err113 | ✅ |  |
| errcheck | ✅ | `exclude-functions`, `check-blank`, `check-type-assertions`. |
| errchkjson | ✅ |  |
| errname | ✅ |  |
| errorlint | ✅ | All four checks (`errorf` on by default, as in golangci), `allowed-errors` / `allowed-errors-wildcard`; checked against upstream testdata. |
| exhaustive | ✅ |  |
| exhaustruct | 🟡 | Deprecated (v4). The `//exhaustruct:ignore` / `//exhaustruct:enforce` directives are not supported; `exhaustruct_v5` supports them. |
| exhaustruct_v5 | ✅ | v5.2.0 including comment directives, `Type#Field` patterns and the tag-migration fix; 21 golden cases from upstream testdata. |
| exptostd | ✅ |  |
| fatcontext | ✅ |  |
| forbidigo | ✅ |  |
| forcetypeassert | ✅ |  |
| funcorder | ✅ |  |
| funlen | ✅ |  |
| ginkgolinter | ✅ |  |
| gocheckcompilerdirectives | ✅ |  |
| gochecknoglobals | ✅ |  |
| gochecknoinits | ✅ |  |
| gochecksumtype | ✅ |  |
| gocognit | ✅ | Including `//gocognit:ignore`; checked against upstream testdata. |
| goconst | ✅ |  |
| gocritic | ✅ |  |
| gocyclo | ✅ | Including `//gocyclo:ignore`; checked against upstream testdata. |
| godoclint | 🟡 | `//godoclint:disable` directives are not supported. |
| godot | ✅ |  |
| godox | ✅ |  |
| goheader | ✅ |  |
| gomoddirectives | 🟡 | In a `go.work` run every module's go.mod is checked; golangci-lint checks one, whichever package comes first. |
| gomodguard | ✅ | Deprecated (v1). |
| gomodguard_v2 | ✅ |  |
| goprintffuncname | ✅ |  |
| gosec | 🟡 | 51 of v2.30.0's 60 rules. Not implemented: G113, G116, G121, G307, G408, G701, G707, G708, G709. G122 and G124 are AST approximations of upstream's SSA analyzers; G104 audit mode is not implemented. |
| gosmopolitan | ✅ |  |
| govet | 🟡 | 44 of 46 analyzers (asmdecl and atomicalign are missing; golangci never reports either in practice). Only `findcall.name` and `shadow.strict` are read from settings, so e.g. `printf.funcs` is ignored. Small known differences in unusedwrite (generic method names), structtag (anonymous fields), shadow (dot imports) and lostcancel (`goto` in a no-return helper). |
| grouper | ✅ |  |
| iface | ✅ |  |
| importas | ✅ |  |
| inamedparam | ✅ |  |
| ineffassign | ✅ |  |
| interfacebloat | ✅ |  |
| intrange | ✅ |  |
| iotamixing | ✅ |  |
| ireturn | ✅ |  |
| lll | ✅ |  |
| loggercheck | ✅ |  |
| maintidx | ✅ |  |
| makezero | ✅ |  |
| mirror | ✅ |  |
| misspell | ✅ | `locale`, `ignore-rules`, `extra-words`, `mode`. |
| mnd | ✅ |  |
| modernize | ✅ |  |
| musttag | ✅ |  |
| nakedret | ✅ |  |
| nestif | ✅ |  |
| nilerr | 🟡 | `//lint:ignore nilerr` comments are not honoured (`//nolint` is). |
| nilnesserr | 🟡 | `ChangeInterface` / `MakeInterface` and type-parameter nillability are not fully modelled. |
| nilnil | ✅ |  |
| nlreturn | ✅ |  |
| noctx | ✅ | Checked against upstream v0.5.1 testdata. |
| noinlineerr | ✅ |  |
| nolintlint | ✅ | All five diagnostics, including `require-specific` / `require-explanation` / `allow-no-explanation` and unused directives. |
| nonamedreturns | ✅ |  |
| nosprintfhostport | ✅ |  |
| paralleltest | ✅ |  |
| perfsprint | ✅ |  |
| prealloc | ✅ |  |
| predeclared | ✅ |  |
| promlinter | ✅ |  |
| protogetter | ✅ |  |
| reassign | ✅ |  |
| recvcheck | ✅ |  |
| revive | 🟡 | All 105 rules of v1.17.1. `early-return` with `allowJump` treats only an empty branch as short, so it can over-report under that option. |
| rowserrcheck | ✅ | Upstream's SSA referrer walk, checked against upstream testdata. |
| sloglint | ✅ |  |
| spancheck | ✅ | Port of go-spancheck v0.6.5 over a port of `go/cfg` / ctrlflow; checked against upstream testdata in three configurations. |
| sqlclosecheck | ✅ | Port of v0.6.0's SSA walk; checked against upstream testdata. |
| staticcheck | ✅ | 167 analyzers (S 37, SA 100, ST 18, QF 12). |
| tagalign | ✅ | Including strict style. An escaped non-UTF-8 byte in a tag key prints as U+FFFD. |
| tagliatelle | ✅ |  |
| testableexamples | ✅ |  |
| testifylint | ✅ |  |
| testpackage | ✅ |  |
| thelper | ✅ |  |
| tparallel | ✅ |  |
| unconvert | ✅ |  |
| unparam | ✅ |  |
| unqueryvet | ✅ |  |
| unused | 🟡 | `//go:linkname` and `//go:cgo_export_*` targets are not treated as used. The `exported-fields-are-used`, `parameters-are-used`, `local-variables-are-used` and `generated-is-used` settings are not read (all default to on, which is what guff does). |
| usestdlibvars | ✅ |  |
| usetesting | ✅ |  |
| varnamelen | ✅ |  |
| wastedassign | ✅ |  |
| whitespace | ✅ |  |
| wrapcheck | ✅ |  |
| wsl | ✅ | Deprecated (v4.7.0; use `wsl_v5`). All 14 settings; all of its upstream testdata, including `--fix`. |
| wsl_v5 | ✅ | v5.9.0; all 45 upstream testdata files in 20 configs, including `--fix`. |
| zerologlint | ✅ | Follows dispatch one helper deep, as upstream does. |

> Fix coverage (`--fix`) is still growing: a few linters do not yet produce
> every SuggestedFix upstream does.

### 1.1 Formatters (`formatters` in v2)

Used by `guff fmt` and by `guff run` for formatter findings.

| formatter | guff | notes |
|-----------|:----:|-------|
| gofmt | ✅ | Native Rust, including `simplify` and `rewrite-rules`. No Go toolchain is needed. |
| gofumpt | ✅ | Native. `extra-rules` and the newer `extra.*` keys, `module-path`, `-lang` from `run.go`. |
| goimports | ✅ | Native, with `local-prefixes`. A file whose missing import has to be searched for in the module cache falls back to the system `goimports`. |
| gci | ✅ | Native. `sections`, `custom-order`, `no-lex-order`, `no-inline-comments`, `no-prefix-comments`. As in golangci-lint, a `sections` list shorter than the default `[standard, default]` keeps the rest of it: `[prefix(x)]` is `[prefix(x), default]`. When two sections match an import equally well (`[default]` is `[default, default]`), golangci-lint's `fmt` and `--fix` delete all imports of the file; guff reports the file but leaves it as it is. |
| golines | ✅ | Native. `max-len`, `tab-len`, `shorten-comments`, `reformat-tags`, `chain-split-dots`. |
| swaggo | ✅ | Native. It ends with goimports, so the note there applies. |

`GUFF_NATIVE_FMT=0` makes the native formatters use the system binaries instead.

---

## 2. Config keys (`.golangci.yml`)

guff looks for `.golangci.{json,toml,yaml,yml}` and `.guff.{yml,yaml}`, in that
order, up the directory tree. v1 configs are converted with `guff migrate`. 52 real-world v2 configs
from open-source projects are parsed in CI
(`crates/guff-lint/tests/testdata/config_corpus/`).

Values are converted to the type of the key the way golangci-lint does it: `go: 1.26`,
`timeout: 0`, `tests: "false"` and `enable: errcheck,godot` all work. Keys are
case-insensitive. A value under `linters.settings` that cannot be converted is
a warning and that linter's defaults, where golangci-lint refuses to start.

| key | guff | notes |
|-----|:----:|-------|
| `version` | ✅ | `"2"` selects v2. |
| `run.build-tags` | ✅ | Split as `go list -tags` splits it: `"a b"` is two tags. A comma-separated value (`"a,b"`) works only on its own; next to another value it is an error, as in golangci-lint. |
| `run.tests` | ✅ | Same as `--tests`. |
| `run.allow-parallel-runners` / `allow-serial-runners` | ✅ | Nothing to do: guff takes no lock. The flags are accepted too. |
| `run.go` | ✅ | Type-checker language version and gofumpt `-lang`. As in golangci-lint, a value that is not a version, or is newer than the Go the matching golangci-lint release was built with, is an error; so is a newer `go`/`toolchain` line in go.mod when `run.go` is unset. |
| `run.timeout` | ✅ | No limit by default, like golangci-lint v2. |
| `run.concurrency` | ✅ | Same as `-j`. `0` (the default) or less means every CPU. |
| `run.issues-exit-code` | ✅ | |
| `run.modules-download-mode` | ✅ | Passed to go as `-mod=<mode>` (`mod` / `readonly` / `vendor`). |
| `run.relative-path-mode` | ✅ | |
| `linters.default` | ✅ | `standard` (5 linters), `fast` (46), `all`, `none`. Anything else is refused. |
| `linters.fast-only` | ✅ | Same as `--fast-only`. `--enable-only=a,b` also works as upstream: it replaces the lists and `formatters`, and keeps settings and exclusions. |
| `linters.enable` / `disable` | ✅ | Old names are normalised (e.g. gosimple → staticcheck). |
| `linters.settings.*` | ✅ | Per linter; gaps are in the notes of §1. Unknown keys are ignored without a warning. |
| `linters.exclusions.paths` / `paths-except` | ✅ | |
| `linters.exclusions.rules` | ✅ | `linters` / `path` / `path-except` / `text` / `source`. A rule with fewer than two conditions, or with a pattern Go does not compile, is rejected with upstream's message. The few patterns only Rust's `regex` refuses (`\Q…\E`, `a{,2}`, `[[]`) are skipped with a warning. |
| `linters.exclusions.presets` | ✅ | `comments`, `std-error-handling`, `common-false-positives`, `legacy`. |
| `linters.exclusions.generated` | ✅ | `strict` (the default for `run`), `lax`, `disable`. |
| `linters.exclusions.warn-unused` | ❌ | Parsed and ignored (also `formatters.exclusions.warn-unused`). |
| `formatters.enable` / `settings` / `exclusions` | ✅ | See §1.1. `exclusions.paths` are regular expressions over the path relative to `run.relative-path-mode` (the config's directory), in `run` and `fmt`. |
| `issues.max-issues-per-linter` / `max-same-issues` | ✅ | Defaults 50 / 3. Every `issues` key is also a flag of `run`, as upstream (`--new-from-rev=HEAD~`, `-n`, `--uniq-by-line=false`, …). |
| `issues.uniq-by-line` | ✅ | |
| `issues.new` / `new-from-rev` / `new-from-merge-base` / `new-from-patch` | ✅ | revgrep's reading of the patch, and `$GOLANGCI_DIFF_PROCESSOR_PATCH`. Paths are from the working directory; under a symlinked one (macOS `/tmp`) nothing matches, as upstream. |
| `issues.whole-files` | ✅ | |
| `issues.fix` | ✅ | Same as `--fix`. |
| `severity.default` / `rules` | ✅ | |
| `output.formats` | ✅ | See §3. Something other than a map, or a value that does not convert, is refused as upstream refuses it. |
| `output.formats.text` / `.tab` options | ✅ | `print-linter-name`, `print-issued-lines` (text), `colors`. In a v1 file they are `output.print-*`. |
| `output.sort-order` | ✅ | |
| `output.path-mode` / `path-prefix` | ✅ | Same as `--path-mode` / `--path-prefix`. The prefix is not added to absolute paths. guff's flag also takes `rel`, which upstream refuses. |
| `output.show-stats` | ✅ | |

`guff migrate` moves the linters that became formatters in v2 (gci, gofmt,
gofumpt, goimports, golines, swaggo) and drops the ones v2 removed. It rewrites
`output.formats` and `output.print-*` in v2's form.

---

## 3. Output formats (`output.formats` / `--output.*` / `--out-format`)

| format | guff | notes |
|--------|:----:|-------|
| text | ✅ | With source lines and `^` (`print-issued-lines`). |
| colored-line-number | ✅ | `text` with `colors: true` (the default) on a terminal. |
| json | 🟡 | Issues match upstream's schema, including `SuggestedFixes`. The top-level `Report` is always `null`; upstream fills `Linters`, `Warnings` and `Error`. |
| checkstyle | ✅ | |
| sarif | ✅ | SARIF 2.1.0. |
| tab / colored-tab | ✅ | |
| github-actions | ✅ | |
| teamcity | ✅ | |
| junit-xml | ✅ | Including `extended`. |
| code-climate | ✅ | Including the MD5 fingerprint. |
| html | ✅ | |

golangci-lint's flags work unchanged: `--output.json.path=report.json`,
`--output.text.print-linter-name=false`, `--output.text.colors=false` and the
rest, and `--color always|auto|never`. A format is printed when it has a `path`
(`stdout`, `stderr` or a file; a relative one is under the config file's
directory), and with none the report is text on stdout.

`--out-format format[:path]` is golangci-lint v1's flag, which guff keeps. It
replaces whatever the config and the `--output.*` flags select. `github-actions`
is available only there, as v2 dropped it. Its paths are relative to the working
directory.

---

## 4. Other behaviour

| item | guff | notes |
|------|:----:|-------|
| `//nolint` / `//nolint:linter` | ✅ | |
| `--fix` | 🟡 | Applies SuggestedFixes; per-linter coverage is still growing. |
| Exit codes | ✅ | 0 clean, `--issues-exit-code` (default 1) for findings, 3 failure, 4 timeout, 5 no Go files, 6 `config path` without a config, 7 an error was logged. |
| `linters`, `formatters`, `help linters`, `help formatters` | ✅ | Same text and `--json` as golangci-lint. |
| `config path` | ✅ | `config verify` (JSON schema) is not implemented. |
| `fmt` flags | ✅ | All of golangci-lint's. `--no-color`, and colors for a plain `--diff` on a terminal, are guff's own. |
| Config validation | ✅ | Configs upstream refuses are refused with the same message (gated by `compat/reject/`). Upstream's Go-regexp compile check is not copied. |
| Cache | ✅ | Per-package issues, analyzer facts and type-check data are cached. |
| Parallelism | ✅ | |

---

_When a linter, key or format changes status, update this file and
`KNOWN_PARTIAL_LINTERS` in `crates/guff-lint/src/registry.rs` together._
