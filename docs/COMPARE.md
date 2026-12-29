# guff vs golangci-lint (honest comparison)

**Tagline:** Same config. Same findings (with documented gaps). Much faster.

guff is a Rust-native reimplementation of the golangci-lint v2 analyzer set. It reads `.golangci.yml` and aims for finding-set parity, not a new lint philosophy.

## Headline numbers

Cold-cache wall time, median of 3, each repository's own config. Measured 2026-10-02 on Apple Silicon (Darwin arm64) with guff 0.8.0 and golangci-lint 2.12.2 (see [`benchmarks/results/SCOREBOARD.md`](../benchmarks/results/SCOREBOARD.md); reproduce with `benchmarks/run.sh --oss`):

| Repository | golangci-lint | guff | Speedup |
|---|---:|---:|---:|
| grafana | 358.0s | 28.8s | 12× |
| consul | 33.7s | 4.5s | 7× |
| helm | 17.0s | 1.4s | 12× |
| caddy | 8.7s | 0.96s | 9× |

## Compatibility snapshot

| Area | Status |
|---|---|
| golangci-lint v2 linters | **115 / 115 implemented** (101 full ✅, 14 partial 🟡) |
| Config files | `.golangci.yml` / `.guff.yml` (v2; v1 via `guff migrate`) |
| Output formats | text, json, checkstyle, sarif, github-actions, … |
| Formatters | gofmt, gofumpt, goimports, gci, golines, swaggo |
| Autofix | `--fix` where SuggestedFix exists (coverage still growing) |
| Cache / watch | package issues cache, `guff run --watch` |

Full matrix with the known gap of each partial linter: [COMPATIBILITY.md](COMPATIBILITY.md).

## Partial (🟡) areas worth knowing

These ship, but can differ from golangci-lint in the cases listed in
[COMPATIBILITY.md](COMPATIBILITY.md):

| Linter / area | What may differ |
|---|---|
| gosec | 9 of 60 rules not implemented; G122 / G124 approximated |
| govet | asmdecl / atomicalign missing; only two analyzer flags read from settings |
| unused | `//go:linkname` / `//go:cgo_export_*` targets reported as unused |
| revive | `early-return` with `allowJump` |
| contextcheck | facts shared per module, not per repository |
| depguard, gomodguard(_v2) | some settings not read |
| gomoddirectives | in a `go.work` run, every module is checked instead of one |
| exhaustruct, godoclint, nilerr | some comment directives not honoured (`//nolint` always works) |
| nilnesserr | some interface conversions not modelled |
| wsl (deprecated v4) | only the core rules; use `wsl_v5` |
| JSON output | the top-level `Report` is `null` |

**Check your own repository with `guff compare ./...`**: it runs both tools with
your config and lists every finding only one of them reports. A difference
outside this table is a bug; please open an issue with a minimal repro.

## When guff is the better default

- CI or local lint is a multi-minute wait.
- AI coding agents re-run lint constantly ([AGENTS.md](AGENTS.md)).
- You already have a golangci-lint v2 config and want drop-in speed.

## When to keep golangci-lint

- You need an upstream-only plugin or behavior marked ❌ / blocking 🟡 in the matrix.
- Your org’s security process has not yet accepted guff’s release artifacts ([SUPPLY-CHAIN.md](SUPPLY-CHAIN.md)).
- You are debugging a parity bug and need a known-good oracle (this is also how guff’s `compat/` suite works).

## Migration

Five-minute path: [MIGRATION.md](MIGRATION.md). Rollback: [INSTALL.md](INSTALL.md#uninstall--rollback).

## License note

guff is **GPL-3.0**. Using the CLI in CI/local does not GPL your Go code. Linking guff as a library into a proprietary binary is a different question — see [LICENSE-FAQ.md](LICENSE-FAQ.md).
