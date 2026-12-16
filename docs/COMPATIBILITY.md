# guff ↔ golangci-lint 互換性マトリクス

> このファイルは **R23（互換性マトリクスの公開）** の成果物です。
> 「どの linter・どの設定キー・どの出力フォーマットが対応済/部分/未対応か」を一覧にして、
> guff が「golangci-lint 互換の高速 linter」を名乗る根拠を可視化します。
>
> - **互換ピン**: golangci-lint **2.12.2**（`guff version` / `GOLANGCI_LINT_COMPAT`）。guff 自体の SemVer とは独立。
> - 対象: **golangci-lint v2**（linter 一覧の出典: <https://golangci-lint.run/docs/linters/> / キャプチャ 2026-07-17）。
> - 実装の一次情報は各クレートのコードと [`DEVELOPMENT.md`](DEVELOPMENT.md) §3。細かな DEFERRED は
>   各 analyzer のコード内 `// DEFERRED:` を参照。
> - 差分の**実測**（precision/recall）は `compat/` ハーネス（[`DEVELOPMENT.md`](DEVELOPMENT.md) §8 R21）で継続検証。

## 凡例

| 記号 | 意味 |
|------|------|
| ✅ | **対応** — 検出を実装済みで golangci-lint 相当の指摘が出る |
| 🟡 | **部分対応** — 実装済みだが既知のパリティ差あり（AST 近似 / サブセット / whole-program 未 / 一部設定 DEFERRED など）。詳細はコード内 `// DEFERRED:` |
| ❌ | **未対応** — 未実装（理由を併記） |

---

## 1. Linter 互換性（golangci-lint v2 全 114 linter）

**サマリ: 114 / 114 実装（✅ 97 + 🟡 17）。golangci-lint v2 全 linter 対応。**

| linter | guff | 備考 |
|--------|:----:|------|
| arangolint | ✅ | |
| asasalint | ✅ | |
| asciicheck | ✅ | |
| bidichk | ✅ | |
| bodyclose | ✅ | 上流 `isopen`/`calledInFunc`/`isCloseCall` を buildir SSA の referrer 走査としてそのまま移植（DebugRef は除外）。上流 857993a testdata（`a`・`consumption`）を golden 化（`bodyclose-upstream`・`bodyclose-upstream-consumption`） |
| canonicalheader | ✅ | |
| clickhouselint | ✅ | |
| containedctx | ✅ | |
| contextcheck | 🟡 | SSA + パッケージ内 facts。HTTP handler / cross-pkg facts 完全パリティは DEFERRED |
| copyloopvar | ✅ | |
| cyclop | ✅ | |
| decorder | ✅ | |
| depguard | 🟡 | パッケージ import 判定は対応。allowed modules/domains 等の一部設定は DEFERRED |
| dogsled | ✅ | |
| dupl | ✅ | `dupl.threshold` 配線済み |
| dupword | ✅ | |
| durationcheck | ✅ | |
| embeddedstructfieldcheck | ✅ | |
| err113 | ✅ | |
| errcheck | ✅ | excludes / blank / assert 対応 |
| errchkjson | ✅ | |
| errname | ✅ | |
| errorlint | 🟡 | comparison / type assertion 対応。errorf は既定オフ。allowed-errors は上流の 64 行の表を `(センチネル, それを返した関数)` の対で引く移植（2026-08-12） |
| exhaustive | ✅ | |
| exhaustruct | 🟡 | 検出は対応。`//exhaustruct:ignore` コメントディレクティブは DEFERRED |
| exhaustruct_v5 | ✅ | go-exhaustruct v5.2.0。コメントディレクティブ（依存パッケージ側も）、`Type#Field` パターン、explicit-mode、tag 移行の fix。上流 testdata の golden 21 case で一致 |
| exptostd | ✅ | |
| fatcontext | ✅ | |
| forbidigo | ✅ | |
| forcetypeassert | ✅ | |
| funcorder | ✅ | |
| funlen | ✅ | |
| ginkgolinter | ✅ | |
| gocheckcompilerdirectives | ✅ | |
| gochecknoglobals | ✅ | |
| gochecknoinits | ✅ | |
| gochecksumtype | ✅ | |
| gocognit | ✅ | 計測・閾値・`//gocognit:ignore`（FuncDecl doc の完全一致、上流 v1.3.0 どおり）に対応。上流 testdata を golden 化（`gocognit-upstream`） |
| goconst | ✅ | |
| gocritic | ✅ | |
| gocyclo | ✅ | 計測・閾値・`//gocyclo:ignore`（FuncDecl と GenDecl の doc）に対応。上流 v0.6.0 testdata を golden 化（`gocyclo-upstream-min-*`） |
| godoclint | ✅ | strict / extra rules は一部 DEFERRED |
| godot | ✅ | |
| godox | ✅ | |
| goheader | ✅ | |
| gomoddirectives | 🟡 | replace/retract/exclude 判定は対応。version constraints 等は DEFERRED |
| gomodguard | 🟡 | v2 で deprecated（`gomodguard_v2` の別名）。allow/block は対応、一部設定 DEFERRED |
| gomodguard_v2 | 🟡 | `gomodguard` と同一 analyzer を駆動 |
| goprintffuncname | ✅ | |
| gosec | 🟡 | 主要ルール対応（G115 = 整数オーバーフロー変換はレンジ解析ごと、G101 = zxcvbn のエントロピー推定ごと移植済み）。G113 / G116–G121 / G123 / G201 / G304–G305 / G307 / G601 と G7xx の完全な taint エンジンは DEFERRED |
| gosmopolitan | ✅ | |
| govet | 🟡 | 上流 46 pass のうち **44 を実装**。printf は引数個数・型照合まで `go vet` 一致。32 pass は `compat/golden/cases/govet` で位置・文言まで完全一致（cgocall / framepointer は環境依存で golden に載せられない）。既定で無効の fieldalignment / httpmux / nilness / reflectvaluecompare / sortslice / deepequalerrors / findcall / shadow / unusedwrite は個別の golden case で突合済み（findcall は `settings.findcall.name` を与えたときだけ報告する。shadow は `settings.shadow.strict` も読む。`govet.settings` は今のところこの 2 つの flag だけを読み、他の analyzer の flag は無視する）。未実装 2: asmdecl（golangci-lint は `.s` の診断を 1 件も出さないので観測できない。2.15.0 でも再測定して 0 件） / atomicalign（`enable-all` か明示 enable 専用。64bit の `uintptr` では即 return するので常に 0 件）。unusedwrite の array index の文言が違うのは 2 つの形だけ（DEFERRED）。型パラメータからの変換は上流が `multiconvert …` と出す（guff-ssa に MultiConvert が無い）。多値の呼び出しを可変長引数に渡す `f(g())` の後ろは番号が違う（guff-ssa は tuple を展開しない）。`...` の無い可変長引数を slice に詰める分の番号は上流に合わせてある |
| grouper | ✅ | |
| iface | ✅ | |
| importas | ✅ | |
| inamedparam | ✅ | |
| ineffassign | ✅ | gordonklaus CFG + generated 除外 |
| interfacebloat | ✅ | |
| intrange | ✅ | |
| iotamixing | ✅ | |
| ireturn | ✅ | |
| lll | ✅ | |
| loggercheck | ✅ | |
| maintidx | ✅ | |
| makezero | ✅ | |
| mirror | ✅ | |
| misspell | ✅ | locale / ignore-words / extra-words / mode 配線済み |
| mnd | ✅ | |
| modernize | ✅ | |
| musttag | ✅ | |
| nakedret | ✅ | |
| nestif | ✅ | |
| nilerr | ✅ | SSA。`//lint:ignore nilerr`（commentmap）は DEFERRED（`//nolint` は runner 層） |
| nilnesserr | ✅ | SSA nilness 事実走査。variadic は flat Call args でメッセージ分類（go/ssa Alloc+Slice 完全一致は DEFERRED） |
| nilnil | ✅ | |
| nlreturn | ✅ | |
| noctx | ✅ | 上流どおり buildir SSA の静的呼び出し先で判定（関数値のローカル経由・defer/go のキーワード位置・到達不能コード・直接 import のゲート）。上流 v0.5.1 testdata を golden 化（`noctx-upstream`） |
| noinlineerr | ✅ | |
| nolintlint | ✅ | `--enable nolintlint`。5 種の診断すべて（先頭空白 / 不正形式 / `require-specific` / `require-explanation` + `allow-no-explanation` / unused）|
| nonamedreturns | ✅ | |
| nosprintfhostport | ✅ | |
| paralleltest | ✅ | |
| perfsprint | ✅ | fiximports は golangci が常に false を渡す（設定なし）ので対象外 |
| prealloc | ✅ | |
| predeclared | ✅ | |
| promlinter | ✅ | |
| protogetter | ✅ | |
| reassign | ✅ | |
| recvcheck | ✅ | |
| revive | 🟡 | golint-default 23 + extended 76 = **99 rules**（`multiline-if-init` は上流 v1.15.0 に無いため `enable-all-rules` の集合外）。未実装 rule あり。99 rule を `compat/golden/cases/revive/` で有効化し、うち 91 が実際に発火して位置・メッセージまで突合済み |
| rowserrcheck | ✅ | 上流 `errCallMissing`/`isErrCalledVisited`/`calledInFunc` を buildir SSA の referrer 走査としてそのまま移植（DebugRef は除外、可変長の末尾は go/ssa どおり詰めた扱い）。上流 e0740d5 testdata（`a`・`b`）を golden 化（`rowserrcheck-upstream`）＋形 33 件（`rowserrcheck-shapes`、interface の `Rows` を含む） |
| sloglint | ✅ | |
| spancheck | 🟡 | AST 近似（`defer End` / 関数内 `End`）。x/tools ctrlflow 完全パリティは DEFERRED |
| sqlclosecheck | 🟡 | AST 近似。SSA 完全パリティは DEFERRED |
| staticcheck | ✅ | 167 analyzers（S* 37 + SA* 100 + ST* 18 + QF* 12） |
| tagalign | 🟡 | 整列チェック対応。StrictStyle は DEFERRED |
| tagliatelle | ✅ | |
| testableexamples | ✅ | |
| testifylint | ✅ | |
| testpackage | ✅ | |
| thelper | ✅ | |
| tparallel | ✅ | |
| unconvert | ✅ | |
| unparam | ✅ | |
| unqueryvet | ✅ | |
| unused | 🟡 | 単一パッケージ（型・定数・メソッド・const グループ）。到達可能性は honnef と同じく根からのグラフ彩色。whole-program 版と `//go:linkname` / `//go:cgo_export_*` の根は DEFERRED |
| usestdlibvars | ✅ | |
| usetesting | ✅ | |
| varnamelen | ✅ | |
| wastedassign | ✅ | NaiveForm SSA（有効時のみ別ビルド） |
| whitespace | ✅ | |
| wrapcheck | ✅ | |
| wsl | 🟡 | v2 で deprecated（`wsl_v5` の別名）。完全パリティは DEFERRED |
| wsl_v5 | ✅ | v5.9.0 の `wsl.go`／`cursor.go` を関数単位で移植。上流 testdata 全 45 ファイルを 20 config で golden＋`--fix` 照合 |
| zerologlint | ✅ | SSA（buildir）。ネストしたヘルパ経由の dispatch 追跡は部分対応 |

> **共通の DEFERRED**: 各 linter の `SuggestedFix`（`--fix` の完全網羅）と、`//<linter>:ignore` 系の
> コメントディレクティブは linter ごとに順次対応中。詳細はコード内 `// DEFERRED:`。

### 1.1 Formatter（golangci-lint v2 `formatters`）

`guff fmt` サブコマンドおよび `guff run` 時の formatter 診断で対応（システムバイナリ経由）。

| formatter | guff | 備考 |
|-----------|:----:|------|
| gofmt | ✅ | `simplify` / `rewrite-rules` |
| gofumpt | ✅ | `extra-rules` / `module-path` / `-lang`（`run.go` から注入） |
| goimports | ✅ | `local-prefixes` |
| gci | ✅ | `sections` / `custom-order` / `no-lex-order` / `no-inline-comments` / `no-prefix-comments` |
| golines | ✅ | `max-len` / `tab-len` / `shorten-comments` / `reformat-tags` / `chain-split-dots` |
| swaggo | ✅ | `swag fmt` 経由 |

---

## 2. 設定キー互換性（`.golangci.yml` v1 / v2）

`.golangci.{yml,yaml}` / `.guff.{yml,yaml}` を上位ディレクトリまで探索。v1 は `guff migrate` で v2 へ移行。
実 OSS の v2 設定 **52 件** を CI でパース検証（R22）。

| セクション / キー | guff | 備考 |
|-------------------|:----:|------|
| `version` | ✅ | `"2"` で v2 判定 |
| `run.build-tags` | ✅ | load へ配線 |
| `run.tests` | ✅ | |
| `run.go` | ✅ | 型チェッカ言語バージョン + gofumpt `-lang` |
| `run.timeout` | ✅ | 既定 `1m` |
| `run.concurrency` | ✅ | `-j` と同義 |
| `run.issues-exit-code` | ✅ | |
| `run.modules-download-mode` | 🟡 | パースのみ（外部 module 解決は DEFERRED） |
| `linters.default`（standard/fast/all/none） | 🟡 | `standard`==`all`（standard 5 系統）。100+ linter を跨ぐ本来の `all`/`fast` は未 |
| `linters.enable` / `disable` | ✅ | 別名正規化（gosimple→staticcheck ほか） |
| `linters.settings.*` | ✅ | 各 analyzer に配線（キー詳細は §3.3）。一部キーは DEFERRED |
| `linters.exclusions.paths` / `paths-except` | ✅ | |
| `linters.exclusions.rules` | ✅ | linters / path / path-except / text / source。`linters` は linter 名を逐語で比較（analyzer 名では一致しない）、`text` / `source` は大文字小文字を区別。条件 1 個の規則を上流は設定エラーにするが guff は受け入れる |
| `linters.exclusions.presets` | ✅ | comments / std-error-handling / common-false-positives / legacy（上流の 13 規則。camelCase 別名も受ける） |
| `linters.exclusions.warn-unused` | ❌ | 未実効（DEFERRED） |
| `linters.exclusions.generated` | ✅ | `strict`（**`run` の既定**。`config.Loader.Load` が空値を書き換える）/ `lax`（`formatters.exclusions.generated` の既定）/ `disable`。`lax` はパッケージ節の直下のコメントまで見る |
| `formatters.enable` / `settings` / `exclusions` | ✅ | §1.1 |
| `issues.exclude` / `exclude-rules` | ✅ | |
| `issues.exclude-dirs` / `exclude-files` | ✅ | |
| `issues.exclude-use-default` / `-case-sensitive` | ✅ | v2 は既定 exclusion 無し |
| `issues.max-issues-per-linter` / `max-same-issues` | ✅ | 既定 50 / 3 |
| `issues.uniq-by-line` | ✅ | 既定 true |
| `issues.include` | ✅ | 既定 exclusion の打ち消し |
| `issues.new` / `new-from-rev` / `new-from-merge-base` / `new-from-patch` | ✅ | git diff（subprocess）。失敗時は警告してスキップ。revgrep と同じく `git ls-files --others --exclude-standard` の**未追跡ファイルは全行が新規**（`new-from-patch` だけは対象外 — patch が変更集合を自分で表している） |
| `issues.whole-files` | ✅ | `new*` と併用。変更ファイル全体の issue を残す |
| `severity.default-severity` / `rules` / `case-sensitive` | ✅ | |
| `output.formats` / `format`（deprecated） | ✅ | §3 |
| `output.print-linter-name` | ✅ | 既定 `true`。text / tab / colored-* に配線 |
| `output.print-issued-lines` | ✅ | 既定 `true`。text / colored-line-number でソース行 + `^` |
| `output.sort-order` | ✅ | 既定 `[linter, file]`。`linter` / `file` / `severity`、不正名・重複は設定エラー（v1 の `sort-results` は v2 に無い） |
| `output.path-prefix` | 🟡 | パースのみ（未実効） |
| `output.show-stats` | ✅ | 既定 `true`。報告の後に stdout へ `0 issues.`／`N issues:`＋`* linter: n`（linter 名順）。JSON を stdout に出すときもその後ろに出る。`--show-stats[=bool]` が config より優先 |

v1 → v2 移行（`guff migrate`）では、`formatters` へ移った linter（gci/gofmt/gofumpt/goimports/golines/swaggo）と
v2 で削除された linter（deadcode / structcheck / varcheck / golint / interfacer / maligned / scopelint /
exhaustivestruct / exportloopref / ifshort / nosnakecase / tenv / execinquery）を自動で仕分けます。

---

## 3. 出力フォーマット互換性（`--out-format` / `output.formats`）

| フォーマット | guff | 別名 |
|--------------|:----:|------|
| text | ✅ | `line-number`。既定でソース行 + `^`（`print-issued-lines`） |
| colored-line-number | ✅ | `colored`。TTY 時の暗黙デフォルト（golangci 互換） |
| json | ✅ | golangci-lint スキーマ準拠（`{"Issues":[...],"Report":...}`）。Go の encoder と同じく `<>&` を `\u003c` などにエスケープ。`SuggestedFixes` は `buildIssues` 後の形（ファイル内バイトオフセット、`NewText` は base64）で出力。linter ごとの `Message` や edit の分け方の差は COMPAT-HARDENING 2026-12-17 の項を参照 |
| checkstyle | ✅ | Checkstyle XML |
| sarif | ✅ | SARIF 2.1.0 |
| tab | ✅ | |
| colored-tab | ✅ | |
| github-actions | ✅ | `github`（`::error file=…`） |
| teamcity | ✅ | TeamCity service messages（`##teamcity[inspection …]`）。エスケープ・長さ制限・severity の大文字化まで上流と同じ |
| junit-xml | ✅ | JUnit XML。config の `output.formats.junit-xml.extended` で `file`/`line` 属性を足す |
| code-climate | ✅ | GitLab Code Quality 向けの Code Climate JSON。`fingerprint`（MD5）・severity の既定 `critical`・`<>&` のエスケープまで上流と同じ |
| html | ✅ | 上流と同じ静的ページ（React・highlight.js を cdnjs から読む）。`const data = …` は `html/template` と同じ JSON（`<>&`・U+2028/2029 をエスケープ、0 件は `null`） |

- `format:path` / config の `path`（例 `json:report.json`）でファイル書き出し。`stdout` / `stderr` も可。
- 複数フォーマットの同時出力に対応（例: text を stdout、json をファイル）。
- **DEFERRED**: JSON `Report` への warnings 埋め込み。

---

## 4. その他の互換性

| 項目 | guff | 備考 |
|------|:----:|------|
| `//nolint` / `//nolint:linter` | ✅ | 同一行・直前行の AST 展開。書式/説明必須は DEFERRED |
| `--fix`（autofix） | 🟡 | SuggestedFix / TextEdit を適用。linter ごとの fix 網羅は継続 |
| 終了コード | 🟡 | 0=クリーン / `--issues-exit-code`（既定 1）=指摘あり / 2=エラー / 3=設定が何も走らせない・**不明な linter 名**（上流 `exitcodes.Failure` に一致）。上流が 3 を返す他の設定エラーは 2 のまま — `compat/reject/` は「両者が拒む」ことを見ており、番号は見ていない |
| 設定の検証 | ✅ | 上流が起動を拒む config は guff も拒み、**理由の文言も同じ**（除外規則の条件数 / `path`+`path-except` / preset 名 / `severity.default` / `output.path-mode` / gocritic の組み合わせ / linter と formatter の取り違え / **不明な linter 名**）。ゲートは `compat/reject/`。上流の regexp コンパイル検証だけは方言差のため写していない |
| キャッシュ | ✅ | パッケージ単位の issues 永続キャッシュ。facts 永続化は DEFERRED（→ R24） |
| 並列実行 | ✅ | action DAG を rayon で並列。型チェックも並列 |
| プリセット | 🟡 | `standard` / `fast` / `all` / `none`（`standard`==`all`） |

### 意図的に一致させていない差分

上流の欠陥に追従すると**真陽性を捨てることになる**ため、guff の方が多く報告する箇所。

| 対象 | 差 | 理由 |
|------|----|------|
| revive `time-equal` / `epoch-naming` | guff は報告し、golangci-lint は報告しない | revive は `importer.Default()`（gc の export data importer）で型検査するが、いまの Go には `.a` が無いので import が全部 invalid になる。`time.Time` かどうかを判定する rule は上流では常に黙る。詳細は [`COMPAT-HARDENING.md`](COMPAT-HARDENING.md) §6 |
| revive `context-keys-type` | 文言が `string` / 上流は `untyped string` | 同じ原因。上流は `context.WithValue` のシグネチャを解決できず、untyped 定数が defaulting されない |

---

_最終更新: 2026-07-17（R23）。linter 一覧は golangci-lint v2 に追随。追加・変更時はこの表と
[`DEVELOPMENT.md`](DEVELOPMENT.md) §3 を同時に更新すること。_
