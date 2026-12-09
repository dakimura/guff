# チェック単位カバレッジ台帳（COMPAT-HARDENING Phase 0）

> 自動生成: `./compat/coverage.py inventory && ./compat/coverage.py observe && ./compat/coverage.py report`。
> 手で編集しない。計画は [`COMPAT-HARDENING.md`](COMPAT-HARDENING.md)。

**`never` = どのテストでも一度も発火していない = 完全未検証。**
recall バグがあっても既存のどのゲートにも現れない。ここが Phase 3 のターゲットリスト。

| 状態 | 意味 | 件数 | 割合 |
|------|------|-----:|-----:|
| `fired` | golden / isolate / OSS / regress の実行で発火した | 584 | 99.8% |
| `unit-only` | Rust 単体テストが ID に言及するのみ（静的スキャン。golangci-lint との突合なし） | 0 | 0.0% |
| `never` | **どこでも発火していない** | 1 | 0.2% |
| — | **合計** | **585** | 100.0% |

## linter 別

| linter | checks | fired | unit-only | never |
|--------|-------:|------:|----------:|------:|
| arangolint | 1 | 1 | 0 | 0 |
| asasalint | 1 | 1 | 0 | 0 |
| asciicheck | 1 | 1 | 0 | 0 |
| bidichk | 1 | 1 | 0 | 0 |
| bodyclose | 1 | 1 | 0 | 0 |
| canonicalheader | 1 | 1 | 0 | 0 |
| clickhouselint | 1 | 1 | 0 | 0 |
| containedctx | 1 | 1 | 0 | 0 |
| contextcheck | 1 | 1 | 0 | 0 |
| copyloopvar | 1 | 1 | 0 | 0 |
| cyclop | 1 | 1 | 0 | 0 |
| decorder | 1 | 1 | 0 | 0 |
| depguard | 1 | 1 | 0 | 0 |
| dogsled | 1 | 1 | 0 | 0 |
| dupl | 1 | 1 | 0 | 0 |
| dupword | 1 | 1 | 0 | 0 |
| durationcheck | 1 | 1 | 0 | 0 |
| embeddedstructfieldcheck | 1 | 1 | 0 | 0 |
| err113 | 1 | 1 | 0 | 0 |
| errcheck | 1 | 1 | 0 | 0 |
| errchkjson | 1 | 1 | 0 | 0 |
| errname | 1 | 1 | 0 | 0 |
| errorlint | 1 | 1 | 0 | 0 |
| exhaustive | 1 | 1 | 0 | 0 |
| exhaustruct | 1 | 1 | 0 | 0 |
| exhaustruct_v5 | 1 | 1 | 0 | 0 |
| exptostd | 1 | 1 | 0 | 0 |
| fatcontext | 1 | 1 | 0 | 0 |
| forbidigo | 1 | 1 | 0 | 0 |
| forcetypeassert | 1 | 1 | 0 | 0 |
| funcorder | 1 | 1 | 0 | 0 |
| funlen | 1 | 1 | 0 | 0 |
| gci | 1 | 1 | 0 | 0 |
| ginkgolinter | 1 | 1 | 0 | 0 |
| gocheckcompilerdirectives | 1 | 1 | 0 | 0 |
| gochecknoglobals | 1 | 1 | 0 | 0 |
| gochecknoinits | 1 | 1 | 0 | 0 |
| gochecksumtype | 1 | 1 | 0 | 0 |
| gocognit | 1 | 1 | 0 | 0 |
| goconst | 1 | 1 | 0 | 0 |
| gocritic | 107 | 107 | 0 | 0 |
| gocyclo | 1 | 1 | 0 | 0 |
| godoclint | 1 | 1 | 0 | 0 |
| godot | 1 | 1 | 0 | 0 |
| godox | 1 | 1 | 0 | 0 |
| gofmt | 1 | 1 | 0 | 0 |
| gofumpt | 1 | 1 | 0 | 0 |
| goheader | 1 | 1 | 0 | 0 |
| goimports | 1 | 1 | 0 | 0 |
| golines | 1 | 1 | 0 | 0 |
| gomoddirectives | 1 | 1 | 0 | 0 |
| gomodguard | 1 | 1 | 0 | 0 |
| gomodguard_v2 | 1 | 1 | 0 | 0 |
| goprintffuncname | 1 | 1 | 0 | 0 |
| gosec | 52 | 52 | 0 | 0 |
| gosmopolitan | 1 | 1 | 0 | 0 |
| govet | 44 | 43 | 0 | 1 |
| grouper | 1 | 1 | 0 | 0 |
| iface | 1 | 1 | 0 | 0 |
| importas | 1 | 1 | 0 | 0 |
| inamedparam | 1 | 1 | 0 | 0 |
| ineffassign | 1 | 1 | 0 | 0 |
| interfacebloat | 1 | 1 | 0 | 0 |
| intrange | 1 | 1 | 0 | 0 |
| iotamixing | 1 | 1 | 0 | 0 |
| ireturn | 1 | 1 | 0 | 0 |
| lll | 1 | 1 | 0 | 0 |
| loggercheck | 1 | 1 | 0 | 0 |
| maintidx | 1 | 1 | 0 | 0 |
| makezero | 1 | 1 | 0 | 0 |
| mirror | 1 | 1 | 0 | 0 |
| misspell | 1 | 1 | 0 | 0 |
| mnd | 1 | 1 | 0 | 0 |
| modernize | 1 | 1 | 0 | 0 |
| musttag | 1 | 1 | 0 | 0 |
| nakedret | 1 | 1 | 0 | 0 |
| nestif | 1 | 1 | 0 | 0 |
| nilerr | 1 | 1 | 0 | 0 |
| nilnesserr | 1 | 1 | 0 | 0 |
| nilnil | 1 | 1 | 0 | 0 |
| nlreturn | 1 | 1 | 0 | 0 |
| noctx | 1 | 1 | 0 | 0 |
| noinlineerr | 1 | 1 | 0 | 0 |
| nolintlint | 1 | 1 | 0 | 0 |
| nonamedreturns | 1 | 1 | 0 | 0 |
| nosprintfhostport | 1 | 1 | 0 | 0 |
| paralleltest | 1 | 1 | 0 | 0 |
| perfsprint | 1 | 1 | 0 | 0 |
| prealloc | 1 | 1 | 0 | 0 |
| predeclared | 1 | 1 | 0 | 0 |
| promlinter | 1 | 1 | 0 | 0 |
| protogetter | 1 | 1 | 0 | 0 |
| reassign | 1 | 1 | 0 | 0 |
| recvcheck | 1 | 1 | 0 | 0 |
| revive | 105 | 105 | 0 | 0 |
| rowserrcheck | 1 | 1 | 0 | 0 |
| sloglint | 1 | 1 | 0 | 0 |
| spancheck | 1 | 1 | 0 | 0 |
| sqlclosecheck | 1 | 1 | 0 | 0 |
| staticcheck | 161 | 161 | 0 | 0 |
| swaggo | 1 | 1 | 0 | 0 |
| tagalign | 1 | 1 | 0 | 0 |
| tagliatelle | 1 | 1 | 0 | 0 |
| testableexamples | 1 | 1 | 0 | 0 |
| testifylint | 1 | 1 | 0 | 0 |
| testpackage | 1 | 1 | 0 | 0 |
| thelper | 1 | 1 | 0 | 0 |
| tparallel | 1 | 1 | 0 | 0 |
| unconvert | 1 | 1 | 0 | 0 |
| unparam | 1 | 1 | 0 | 0 |
| unqueryvet | 1 | 1 | 0 | 0 |
| unused | 1 | 1 | 0 | 0 |
| usestdlibvars | 1 | 1 | 0 | 0 |
| usetesting | 1 | 1 | 0 | 0 |
| varnamelen | 1 | 1 | 0 | 0 |
| wastedassign | 1 | 1 | 0 | 0 |
| whitespace | 1 | 1 | 0 | 0 |
| wrapcheck | 1 | 1 | 0 | 0 |
| wsl | 1 | 1 | 0 | 0 |
| wsl_v5 | 1 | 1 | 0 | 0 |
| zerologlint | 1 | 1 | 0 | 0 |

## 一度も発火していない check（1 件）

- **govet** (1): `govet/framepointer`

## `#[ignore]` されたテストが言及する check（1 件）

`never` / `unit-only` の行が **その check を無効化されたテストが名指ししている**
という意味なので、まずそこを読むこと。`fired` なら別のゲートが見ている。

| check | 状態 | `#[ignore]` されたテスト |
|-------|------|--------------------------|
| `govet/tests` | fired | crates/guff-packages/tests/cgo_test_variant_files.rs:40 — requires go (and a C toolchain) on PATH; run with cargo test -p guff-packages -- --ignored<br>crates/guff-packages/tests/embed_multiroot.rs:11 — requires go on PATH; run with cargo test -p guff-packages -- --ignored |

## インベントリ外の check ID（3 件）

実行結果には出たが、インベントリ抽出が拾えていない ID。抽出器のバグか、
guff が宣言していない名前を描画している。

`revive/specify-disable-reason`, `revive/specify-disable-rule`, `typecheck`

## 集計の元データ

- 走査した実行アーティファクト: `{'golden': 156600, 'isolate': 103245, 'oss': 3953, 'regress': 1230}`
- インベントリ: 585 checks / 115 linters
- `unit` は Rust テストソースの静的スキャン（下限値）。ID に言及していることの証明であって、
  golangci-lint と突き合わせている証明ではない。
