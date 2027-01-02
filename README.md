# guff

<p align="center">
  <a href="README.md">English</a> |
  <a href="README.zh-CN.md">简体中文</a> |
  <a href="README.es.md">Español</a> |
  <a href="README.pt-BR.md">Português (Brasil)</a> |
  <a href="README.ja.md">日本語</a> |
  <a href="README.hi.md">हिन्दी</a>
</p>

<p align="center">
  <b>⚡ A blazing-fast golangci-lint compatible Go linter</b>
</p>

<p align="center">
  <a href="https://github.com/dakimura/guff/actions/workflows/compat.yml"><img src="https://github.com/dakimura/guff/actions/workflows/compat.yml/badge.svg?branch=main" alt="Compat CI" /></a>
  <a href="https://github.com/dakimura/guff/releases"><img src="https://img.shields.io/github/v/release/dakimura/guff" alt="Latest release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-blue.svg" alt="GPL-3.0 license" /></a>
</p>

<p align="center">
  Run your Go linters in seconds, not minutes.
</p>

<p align="center">
  guff is GPL-3.0; running the CLI on your Go project does not make your application GPL. See the <a href="docs/LICENSE-FAQ.md">license FAQ</a>.
</p>

<p align="center">
  <img src="assets/demo.gif" alt="golangci-lint run finishes in 22.1s; guff run finishes in 1.7s (helm cold-cache)." width="820" />
</p>

<p align="center">
  <a href="docs/MIGRATION.md">Migrate in 5 minutes</a>
  ·
  <a href="docs/INSTALL.md">Install / uninstall</a>
  ·
  <a href="docs/COMPARE.md">vs golangci-lint</a>
  ·
  <a href="docs/AGENTS.md">AI agents</a>
</p>

---

## Why guff?

`golangci-lint` is the standard Go linter aggregator — and it is excellent.

But as Go repositories grow, linting becomes one of the slowest parts of the development loop.

Every local change.  
Every pull request.  
Every AI coding agent iteration.

Waiting matters.

**guff makes Go linting fast again.**

```
grafana, golangci-lint: 358s
grafana, guff:           29s

Same repository.
Same config.
103 linters at full parity; 12 partial.
```

---

## 🚀 Performance

Real-world open-source repositories with their existing `golangci-lint v2` configurations:

| Repository | golangci-lint | guff | Speedup |
|---|---:|---:|---:|
| grafana | 358.0s | **28.8s** | **12× faster** |
| consul | 33.7s | **4.5s** | **7× faster** |
| helm | 17.0s | **1.4s** | **12× faster** |
| k9s | 15.0s | **2.7s** | **6× faster** |
| caddy | 8.7s | **0.96s** | **9× faster** |
| containerd | 5.0s | **0.41s** | **12× faster** |
| gin | 3.8s | **0.44s** | **9× faster** |
| cobra | 1.4s | **0.26s** | **5× faster** |

Cold cache, median of 3 runs, each repository's own config. Measured 2026-10-02 on Apple Silicon (Darwin arm64) with guff 0.8.0 and golangci-lint 2.12.2; reproduce with `benchmarks/run.sh --oss`.

Full benchmark results:

[`benchmarks/results/SCOREBOARD.md`](benchmarks/results/SCOREBOARD.md)

---

## Why is guff fast?

Traditional lint pipelines repeatedly pay the cost of:

- starting processes
- loading packages
- parsing source code
- building analysis state

guff keeps the entire analysis pipeline inside a single Rust process.

```
Go source
   |
   v
Package loading
   |
   v
Type checking
   |
   v
Shared analysis pipeline
   |
   v
All linters
```

One pipeline.  
Many analyzers.  
Less waiting.

---

## Drop-in golangci-lint compatibility

Already have a `.golangci.yml`?

Good.

Keep it.

```bash
guff run ./...
```

guff automatically reads:

```
.golangci.json
.golangci.toml
.golangci.yaml
.golangci.yml
.guff.yml
.guff.yaml
```

Compatibility:

- ✅ 115 / 115 golangci-lint v2 linters implemented (103 at full parity, 12 partial)
- ✅ Existing configurations supported
- ✅ Multiple output formats
- ✅ GitHub Actions annotations

Honest comparison (including known partial gaps):

[`docs/COMPARE.md`](docs/COMPARE.md)

Full compatibility matrix:

[`docs/COMPATIBILITY.md`](docs/COMPATIBILITY.md)

Five-minute migration + rollback:

[`docs/MIGRATION.md`](docs/MIGRATION.md)

---

## Built for AI coding agents

AI coding agents run tools constantly.

A slow lint command becomes a slow development loop.

guff is designed for:

- Claude Code
- Cursor
- GitHub Copilot
- CI pipelines
- local development

Copy-paste agent instructions: [`docs/AGENTS.md`](docs/AGENTS.md) — drop them into `CLAUDE.md` for Claude Code, `.cursor/rules` for Cursor, or your agent's system prompt.

---

## Try it now

### Install (prebuilt binary)

The prebuilt binary does not require Rust. A Go toolchain on `PATH` is
required at runtime for package resolution.

```bash
curl -sSfL https://raw.githubusercontent.com/dakimura/guff/main/scripts/install.sh | sh
```

Installs to `~/.local/bin` by default. Then:

```bash
guff run ./...
```

That's it. Your existing `.golangci.yml` works.

### Check it on your repository

If golangci-lint v2 is installed, compare the two on your own code first:

```bash
guff compare ./...
```

It runs both tools with your config and lists every finding only one of them
reports (exit code 0 when they agree). guff aims to report exactly what
golangci-lint reports; [14 linters have known gaps](docs/COMPATIBILITY.md).
Any other difference is a bug, and the output says how to report it.

Other installers:

```bash
# Homebrew
brew tap dakimura/guff https://github.com/dakimura/guff
brew install guff

# Go (downloads the matching release binary on first run)
go install github.com/dakimura/guff/cmd/guff@latest
```

Docker, aqua, Actions, cargo: [`docs/INSTALL.md`](docs/INSTALL.md).

### Uninstall / rollback

```bash
curl -sSfL https://raw.githubusercontent.com/dakimura/guff/main/scripts/uninstall.sh | sh
```

Configs are untouched — point CI back at golangci-lint anytime. Details: [`docs/INSTALL.md`](docs/INSTALL.md#uninstall--rollback).

---

## Common commands

```bash
# Run configured linters
guff run ./...

# Show enabled linters
guff linters

# Use fast preset
guff run --preset fast ./...

# Enable additional linters
guff run \
  --enable revive \
  --enable misspell \
  ./...

# Apply suggested fixes
guff run --fix ./...

# Formatters (gofmt / goimports / … from config)
guff fmt .

# Re-lint on change (keeps analysis warm)
guff run --watch ./...

# Issues cache
guff cache status
guff cache clean
```

The type-checking part of the cache looks after itself: once a day guff drops
entries unused for five days and brings the rest under 10 GB, spending at most
about two seconds per run on it.

Editors, pre-commit, lefthook: [`docs/EDITORS.md`](docs/EDITORS.md).

---

## GitHub Actions

```yaml
name: lint

on:
  pull_request:

jobs:
  guff:
    runs-on: ubuntu-latest

    steps:
      - uses: actions/checkout@v4

      - uses: actions/setup-go@v5
        with:
          go-version: stable

      - uses: dakimura/guff@v0.12.1
        with:
          args: run --out-format=github-actions ./...
```

The Action persists guff's analysis cache between runs, so a pull request
re-lints only what it changed. On a GitHub-hosted runner over a 113-package
module, a cold run is 7.9s, an unchanged tree 0.2s, and a real edit to a
widely-imported file 4.2s. Matrices, the cache size knob, and self-hosted
runners: [`docs/CI.md`](docs/CI.md).

---

## Docker

guff requires a Go toolchain for package resolution.

The official Docker image already includes Go.

```bash
docker run --rm \
  -v "$PWD":/app \
  -w /app \
  ghcr.io/dakimura/guff:0.12.1 \
  run ./...
```

Optional: persist Go caches between runs:

```bash
docker run --rm \
  -v "$PWD":/app \
  -w /app \
  -v "$(go env GOMODCACHE)":/go/pkg/mod \
  -v "$(go env GOCACHE)":/root/.cache/go-build \
  -e GOMODCACHE=/go/pkg/mod \
  -e GOCACHE=/root/.cache/go-build \
  ghcr.io/dakimura/guff:0.12.1 \
  run ./...
```

---

# Configuration

guff supports existing `golangci-lint` configuration files.

Search order:

```
.golangci.json
.golangci.toml
.golangci.yaml
.golangci.yml
.guff.yml
.guff.yaml
```

Example:

```yaml
version: "2"

linters:
  default: standard

  enable:
    - revive
    - misspell

  disable:
    - unused

  settings:
    errcheck:
      check-blank: true

formatters:
  enable:
    - gofmt
    - goimports
```

Run with:

```bash
guff run .
```

or specify a config:

```bash
guff run -c .golangci.yml .
```

v1 → v2: `guff migrate`.

---

# Supported Linters

guff implements the golangci-lint v2 linter set: 103 linters are at full
parity and 12 are partial. Partial linters ship, but can diverge from
golangci-lint on edge cases; see [`docs/COMPARE.md`](docs/COMPARE.md).

Current compatibility:

```
115 / 115 linters implemented
103 full parity, 12 partial
```

Examples:

| Linter | Description |
|---|---|
| staticcheck | Static analysis suite |
| govet | Go vet analyzers |
| errcheck | Unchecked errors |
| ineffassign | Ineffectual assignments |
| unused | Unused declarations |
| revive | Go style checker |
| gosec | Security checks |
| misspell | Spelling mistakes |
| gocritic | Code quality checks |
| dupl | Duplicate code detection |

Enable additional linters:

```bash
guff run \
  --enable revive \
  --enable gosec \
  ./...
```

Full matrix:

[`docs/COMPATIBILITY.md`](docs/COMPATIBILITY.md)

---

# Output formats

Supported formats:

- text
- colored-line-number
- json
- checkstyle
- sarif
- tab
- colored-tab
- github-actions
- teamcity
- junit-xml
- code-climate
- html

Example:

```bash
guff run \
  --out-format github-actions \
  ./...
```

GitHub Actions will automatically annotate pull requests.

---

# Architecture

guff is built around one shared analysis pipeline.

```
go list
  |
  v
Package loading
  |
  v
Type checking
  |
  v
Analysis passes
  |
  v
Dependency-aware execution graph
  |
  v
Diagnostics
```

Unlike traditional lint aggregators, guff avoids repeatedly rebuilding analysis state for every tool.

The result:

- less startup overhead
- lower memory usage
- faster feedback loops

---

# Development

Requirements:

- Go
- Rust (edition 2021)

Build:

```bash
cargo build
```

Test:

```bash
cargo test
```

Run locally:

```bash
cargo run -p guff-lint -- run ./...
```

---

## Benchmarking

Build release binary:

```bash
cargo build --release -p guff-lint
```

Run benchmarks:

```bash
./benchmarks/smoke.sh

./benchmarks/run.sh
```

OSS repository benchmarks:

```bash
./benchmarks/run.sh \
  --oss \
  --tier pr,nightly,weekly
```

Results:

[`benchmarks/results/SCOREBOARD.md`](benchmarks/results/SCOREBOARD.md)

---

## Compatibility Testing

guff continuously compares findings against golangci-lint.

Run compatibility checks:

```bash
./compat/run.sh \
  --oss \
  --tier pr
```

Per-linter isolate (one linter enabled at a time):

```bash
./compat/run.sh --isolate --smoke
./compat/run.sh --isolate
```

The goal:

> Same config. Finding-set parity as the goal, with known gaps documented. Much faster execution.

---

## Prometheus Regression Gate

guff includes a regression suite against Prometheus.

It checks:

- execution time
- peak RSS memory
- finding differences

Run:

```bash
./regress/run.sh
```

Full profile:

```bash
./regress/run.sh \
  --profile full
```

---

# Source Layout

Cargo workspace structure:

```
guff/
├── crates/
│   ├── guff-lint/
│   ├── guff-runner/
│   ├── guff-analysis/
│   ├── guff-packages/
│   ├── guff-types/
│   ├── guff-ast/
│   ├── guff-ssa/
│   └── ...
│
├── benchmarks/
├── compat/
├── regress/
├── packaging/          # aqua registry draft
├── Formula/            # Homebrew tap formula
└── docs/
```

Main components:

| Layer | Responsibility |
|---|---|
| CLI | Config, commands, output |
| Runner | Parallel analyzer execution |
| Analysis | Shared analysis framework |
| Packages | Go package loading |
| Types | Type checking |
| SSA | Go SSA implementation |
| AST | Go parser/token support |

---

# License

GPL-3.0

Using the `guff` CLI in CI or locally does **not** GPL your Go application. Details: [`docs/LICENSE-FAQ.md`](docs/LICENSE-FAQ.md).

Release verification / SBOM: [`docs/SUPPLY-CHAIN.md`](docs/SUPPLY-CHAIN.md).

guff includes ports and adaptations of analyzers from multiple upstream Go projects.

See:

- [`LICENSE`](LICENSE)
- [`THIRD_PARTY_LICENSES.md`](THIRD_PARTY_LICENSES.md)

for attribution and license information.
