# Phase 10 — golangci-lint 2.15.0 → 2.16.0 移植台帳

Phase 8・9（`docs/PHASE8-LEDGER.md`、`docs/PHASE9-LEDGER.md`）と同じ作り方をした。行は出力ではなく**上流のコード差分**から起こし、
`compat/drift.py --candidate 2.16.0` の結果で検算した。

> 作成: 2026-12-09（2.16.0 のリリース当日）。guff は編集せず、読み取りだけで作った。各行は guff のコードを読んで判定した。
> 多くの行は、2.15.0・2.16.0・guff（HEAD 0e140e8 の release ビルド）の 3 バイナリを scratch の fixture に当てて確かめた。
> Go は go1.27.1（CI の `.go-version`）を `PATH` の先頭に置き、`GOTOOLCHAIN=local` で測った。
> 「guff の場所」は `crates/` を省略して書く。凡例は Phase 8・9 と同じ（status = needs-port / already-matches / not-applicable / unsure、effort = S / M / L）。
> 各 module の差分は `go mod download -json <mod>@<ver>` で得た 2 つの Dir を `diff -ruN -x '*.md' -x go.sum -x .github` で比べたもの。

**この台帳の PR では pin（`compat/pins.json`）も `.go-version` も上げない。** pin は台帳の needs-port が片付いてから上げる。

---

## 1. 概要

### 1.1 実測した事実

| 測ったこと | 結果 |
|---|---|
| `compat/drift.py --candidate 2.16.0`（golden 530 case） | 上流の出力が動いたのは **9 case**：errorlint（−6）、exhaustive-upstream-typeswitch（+5 −1）、gosec（+61 −60）、govet（+1）、govet-inline-ioutil-version（±16）、modernize-upstream（−1）、predeclared-declare（+25）、protogetter-settings-scalar（**2.16.0 が config を拒否**）、unparam（−1）。inventory（linter の追加・削除・既定グループ）は**変化なし**。各 case の理由は `compat/drift-ledger.json` の `why` に書いた |
| drift の「guff 対 2.16.0」の残り 5 case（staticcheck-st／-s／-qf／-sa、inline-gofix-sibling） | 2.15.0 と 2.16.0 の出力は同じ（上流の差ではない）。しかも `compat/golden/run.sh --case …` は 5 case とも OK になる。drift.py の guff 側の走らせ方と golden ハーネスの差で、Phase 10 の行ではない。調べる価値はある（§1.3） |
| 2.16.0 バイナリのビルド Go | **go1.27.4**（`go version -m`。2.15.0 は go1.27.0）。影響は 2 つ。(a) inline の文言 `declared using go1.27.N` が go1.27.0 から go1.27.4 に変わる（drift の govet-inline-ioutil-version の 16 行すべて）。guff の `guff-analysis/src/code.rs:1084` `UPSTREAM_BUILD_GO` を pin と同時に上げる（core #14）。(b) `.go-version` の上限は「pin した golangci の importer が読める export data」で決まる（`compat.yml` のコメント）。go1.27.4 の importer は go1.27.2 以降が書く pkgbits V5 を読めるはずだが、**未測定**。pin を上げる PR で、go1.27.4 と go1.27.5 のそれぞれで revive の型依存規則が黙らないかを測ってから `.go-version` を決める |

### 1.2 グループ別の行数

| グループ | needs-port | already-matches | not-applicable | unsure | 計 |
|---|---:|---:|---:|---:|---:|
| golangci-core（runner・nolintlint・cache・teamcity・wrapper のキー）＋ golines・x/mod・structtags・gobwas/glob・x/text | 10 | 3 | 10 | 0 | **23** |
| linters-a（exhaustive v0.15→v0.18・predeclared v0.3→v0.4） | 16 | 8 | 4 | 0 | **28** |
| linters-b（gosec v2.30・depguard v2.3・errchkjson v0.5） | 27 | 2 | 11 | 0 | **40** |
| linters-c（errorlint・bodyclose・funcorder・recvcheck・usetesting・loggercheck・protogetter・canonicalheader） | 11 | 2 | 6 | 2 | **21** |
| xtools（x/tools v0.52→v0.53・unparam） | 20 | 8 | 10 | 2 | **40** |
| **合計** | **84** | 23 | 41 | 4 | **152** |

（Phase 9 は needs-port 111 行。2.16.0 は 1 リリース分だが、errchkjson と exhaustive の作り直し、gosec の定数解決があるので小さくはない。）

### 1.3 測定中に見つかった既存の差（2.16 の差分ではない）

- **exhaustive**: 型パラメータの制約が interface でない（`func f[R t1]()`、`[R *t1]`）とき、その型パラメータを type switch の case（`case R:`）に書くと、guff はパッケージ全体で exhaustive を 0 件にする。2.15.0 は 15 件出す（linters-a exhaustive #20）。Phase 9 P9-4 と似た形。
- **fieldalignment**: guff は GOARCH を無視して amd64 の sizes で計算する（`guff-govet/src/fieldalignment.rs:413`）。core #2 の cache salt を直すときに一緒に直す（core 付記）。→ **done**（P10-cache-salt：`pass.types_sizes()` を使う。fixture 16 行を 2.15.0 の `GOARCH=386` と一致させる単体テスト）。
- **errorlint**: 2.15.0 は type switch の fix が共有 AST を書き換えるので、同じパッケージで buildssa 系の linter が panic して全滅する（2.16.0 で解消。linters-c errorlint の付記）。
- **canonicalheader**: `get := h.Get; get(...)` の形を guff が落とす（linters-c #20）。 → **done**（P10-canonicalheader-methodvalue：go/parser の `Obj.Decl` を「その object を宣言した同じファイルの `:=`」で再現。key の cast peel も上流の `obj.Type().(*types.Signature)` に揃え、func 変数の過剰報告を直した。golden `canonicalheader-methodvalue` 26 keys）。
- **depguard**: `files` の glob は guff の近似マッチャで、2.15.0 とも合っていない形がある（linters-b depguard #4、core glob #4）。
- **modernize minmax**: `nopeMixedFloat`（testdata 205 行）は 2.15.0 の時点から guff だけが報告している過剰報告（xtools #9）。 → **done**（P10-minmax-coretype：`maybeNaN` を v0.52.0 の CoreType 版どおりに移植。if 2 形は代入先の型、user-defined は引数の型で判定。196・205 とも 2.15.0 どおり報告しない。golden `modernize-minmax-coretype` 14 keys。2.16.0 の type set 版は xtools #9 に残る）。
- drift.py の guff 半分と `compat/golden/run.sh` の結果が 5 case で食い違う（§1.1 の 2 行目）。ハーネス側の差。

### 1.4 pin を 2.16.0 に上げた時点の ratchet（P10-pin）

pin は §2 の順 12 から先頭に繰り上げた（Phase 8 と同じ。2.16.0 の挙動を移植した PR が 2.15.0 の golden を赤くしないように）。
golden 534 case・fix・fmt・reject を 2.16.0 で regen し、キー集合で差分を取った。上流の出力が動いたのは drift の 9 case＋その後に足した 2 case（exhaustive-typeparam-case、modernize-minmax-coretype）。
同じ PR で predeclared #1・core #1・core #14・xtools #8–#10・gosec #2（taint 文言）・#18（G404 Shuffle）・#19 の一部（G402 の `*tls.Config` 代入）を移植し（golden gosec は 350/350 一致）、残りを ratchet に記録した:

| case | ratchet（missing/extra） | 台帳の行 |
|---|---|---|
| errorlint | 0/6 → **0/0**（P10-errorlint-cmp。ratchet.json を削除） | linters-c errorlint #1 #2 #5 #6 |
| exhaustive-typeparam-case | 31/14 → 30/0（P10-ts-small）→ **0/0**（P10-ineffectual。ratchet.json を削除） | linters-a exhaustive #9 |
| exhaustive-upstream-typeswitch | 5/1 → 5/0（P10-ts-small）→ **0/0**（P10-ineffectual。ratchet.json を削除） | linters-a exhaustive #9 |
| govet | 1/0 → **0/0**（P10-govet-v053-small。ratchet.json を削除） | xtools #3 #4 |
| unparam | 0/1 → **0/0**（P10-unparam-capturedfuncs。ratchet.json を削除） | xtools unparam U1 U2 |

oss-pr tier では G602（linters-b gosec #10）で gin 1・caddy 2、slicesbackward（xtools #16）で helm 1 が 2.16.0 と食い違うので、`compat/allowlists/{gin,caddy,helm}.txt` に台帳の行つきで置いた。移植したら消す。**helm の 1 行は P10-slicesbackward（xtools #16–#18）で消した**（regress-full の prometheus 2 件も同じ原因）。**gin・caddy の G602 3 行は P10-gosec-g602 で消した**。
fix tier の errorlint 4 case は **P10-errorlint-typeswitch（#8）で pending を全部消した**（以下は経緯）。当時は既存の pending（guff の出力は不変）のまま（P10-errorlint-cmp で testdata を v1.9.1 にして撮り直した。v1.9.1 の errorassert.go の複合条件・else-if では guff の if-init fix が構文を壊し、そのファイルだけ gofmt が掛からない＝#7 で直る）。`.go-version` は go1.27.1 のまま（go1.27.4／1.27.5 での revive の測定は未実施）。golines の pin も v0.16.0 のまま（v0.16.1 は go.mod だけの差）。

---

## 2. PR 順序（全体）

優先度は「上流が 2.16.0 で出すようになった／出さなくなったものが golden に出る」もの、つまり pin を上げたときに golden が赤くなるものを上に置く。

| 順 | PR | 中身（台帳の行） | effort |
|---|---|---|---|
| 1 | **小さい設定・文言** | predeclared #1（mode に常に shadow）、exhaustive #1（`case-nil-required`）、nolintlint column 1（core #1）、funcorder・recvcheck（linters-c #12 #13）、protogetter の config 拒否（linters-c） | S×5 |
| 2 | **gosec の文言と軽い差分**（taint・G404・G402 の pointer は P10-pin で済み） | linters-b gosec の 1 本目（taint の `: <sink>` で golden 59 行、G706 slog、CommandContext、G404、G118） | M |
| 3 | **govet の小粒**（**done：P10-govet-v053-small**） | xtools #2 printf の Errorf 昇格・#3 #4 nilness の type set・#6 tests fuzz の位置 | M |
| 4 | **errorlint 1.9.1** | linters-c #1 #2 #5 #6（比較の判定。**done：P10-errorlint-cmp**）→ #7 #8（fix） | M×2 |
| 5 | **exhaustive v0.18** | expression switch とコメント（#5–#7）、type switch（#8–#13）、enumerated の -i/-B（#2–#4） | M×2＋L |
| 6 | **modernize v0.53** | xtools #8–#21（minmax・rangeint・slicesbackward・stringsbuilder・newexpr・unsafefuncs・cgo）。**#16–#18 slicesbackward は done：P10-slicesbackward**（helm の allowlist 1 行を削除） | M×3 |
| 7 | **gosec の定数解決と新ルール** | linters-b gosec 2 本目（TryResolve 系、G125、G402、G112、G124）、G407・G602 | M×3 |
| 8 | **depguard 2.3 と gobwas/glob v1.0.0** | linters-b depguard #1–#4（**#1–#3 は done：P10-depguard-core、#4 は done：P10-depguard-files**）、core glob #1–#5（**glob #1 #2 は done：P10-glob-syntax、#4 は done：P10-depguard-files、#5 は done：P10-wrapcheck-glob**） | M×2 |
| 9 | **bodyclose・unparam・canonicalheader** | linters-c #9 #10 #20、xtools unparam U1 U2（**U1 U2 は done：P10-unparam-capturedfuncs**） | M×2 |
| 10 | **errchkjson v0.5** | linters-b errchkjson（走査 → 型判定・再帰 → struct tag・json/v2）（**#1 #5 は done：P10-errchkjson-traversal**） | L（3 PR） |
| 11 | **cache salt と core の残り** | core #2（GOOS/GOARCH/CGO_ENABLED）＋ fieldalignment の sizes | S〜M |
| 12 | **pin を 2.16.0 へ**（**done：P10-pin。順序を先頭に繰り上げた**。以降の行は golden の ratchet で進捗を書く。§1.4） | golden / fix / reject の regen、`UPSTREAM_BUILD_GO`（core #14）、`.go-version` の測定（§1.1） | S〜M |

見積もり（Phase 9 の速度で）: 1〜4 で 2〜3 日、5〜11 で 1〜1.5 週。

---

## 3. グループ別の台帳

> 本文中の scratch の実験ディレクトリはリポジトリには無い。


### 3.1 golangci-core

###### golangci-core（golangci-lint v2.15.0 → v2.16.0：goanalysis の facts 参照化・nolintlint の unused fix・cache salt・teamcity・exhaustive の wrapper キー）

コード差分を読んだ範囲: `internal/cache`、`pkg/commands/run.go`、`pkg/config/linters_settings.go`、`pkg/goanalysis/runner*.go`、`pkg/golinters/{nolintlint,exhaustive,canonicalheader}`、`pkg/printers/teamcity.go`、jsonschema と reference.yml。
実測は scratch モジュールで 2.15.0 / 2.16.0 / guff（`target/release/guff`、HEAD 0e140e8）の 3 本を並べて行った。nolintlint は `--fix` 後のファイルを diff、cache salt は同じ cache dir を `GOOS=linux GOARCH=amd64→386` の順に使い回した。exhaustive は新キーを 1 つずつ有効にして測った。
「guff の場所」は `crates/` を省略。読み取りだけで作成し、guff には手を入れていない。

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 1 | pkg/golinters/nolintlint/internal/nolintlint.go（NeedsUnused の removeNolintCompletely） | behavior | unused directive を消す fix で、directive が **column 1** から始まる場合は `End` を `end.Offset+1` にして行末の改行まで消す（行ごと消える）。インデントあり・コードの後ろの場合は従来どおり。**実測**: `var X = 1\n//nolint:errcheck\nvar Y = 2` と const ブロック内の column 1 directive を `--fix` → 2.15.0 は空行が残る / 2.16.0 は行ごと消える / guff は空行が残る（2.15.0 と同じ）。前後がもともと空行のケースは gofmt が空行を畳むので 3 本とも同じ結果になる。端の挙動: 改行なしで EOF にある column 1 directive は `end+1 > size` になり、2.16.0 は fix を捨ててファイルを変えない（2.15.0 と guff は消す）。guff の `edit()` は `end > file.size()` のとき None を返すので、`+1` を足せばこの挙動も自動で揃う | guff-lint/src/nolint.rs `collect_unused`（`d.col == 1` のとき end に +1） | **done (P10-pin)**：golden／fix `nolintlint-fix-v216`（上流 fix/in の全形＋column 1 の 7 形）が完全一致。EOF の形は上流が `Failed to fix issues: … out-of-bounds edits` と警告してファイルを変えないので fix tier に置けない（guff は edit を作らず警告もしない） | S | pkg/golinters/nolintlint/testdata/fix/{in,out}/nolintlint.go（struct フィールド・関数本体・doc comment 末尾・EOF の各形。"(bug)" と注記された空行が残る形も含む）、internal/nolintlint_test.go |
| 2 | pkg/commands/run.go computeGoEnvSalt | substrate | cache salt に `GOOS`・`GOARCH`・`CGO_ENABLED`（`go env` の値）の sha256 を加える。**実測**（govet fieldalignment、`GOOS=linux`、同じ cache で amd64 の後に 386）: 2.15.0 は 386 でも `size 24 …` を返す（古いエントリ）/ 2.16.0 は 386 で `size 16 but the optimal size is 12 …` / guff は `size 24 …` を返す（古いエントリ）。ファイル集合が変わらない package では、GOARCH だけを変えると guff は古い結果を返す | guff-runner/src/cache.rs `build_salt`＋`GoEnvProbe`（`go env -json GOOS GOARCH CGO_ENABLED` を go list と並行に起動）、guff-lint/src/lib.rs `prepare_linter_run` | done（P10-cache-salt：単体テスト＋同じ cache で amd64→386 を e2e 実測） | S | internal/cache/cache_test.go（salt の単体は無い） |
| 3 | internal/cache/cache.go computeFilesHash | substrate | package hash を CompiledGoFiles と IgnoredFiles に分けて `CompiledGoFiles=<f> <h>` / `IgnoredFiles=<f> <h>` の形でラベル付けする（2.15.0 は両方を連結して `file <f> <h>` にしていたので、内容が同じファイルが 2 つの集合の間を移っても hash が変わらないことがあった） | guff-runner/src/cache.rs:543 `self_hash`（compiled_go_files だけを hash する。ファイルが集合の間を移ると compiled の一覧が変わり hash も変わる） | already-matches（結果上同じ。guff は ignored の内容変更では無効化しないが、解析結果は ignored に依存しない） | S | internal/cache/cache_test.go、testdata/world.go |
| 4 | pkg/goanalysis/runner_facts.go（新規）、runner_checker.go、runner_action_cache.go、runner_loadingpackage.go | substrate | dependency の fact を各 action にコピー（inheritFacts）するのをやめ、参照時に引くようにした: 直接の依存は factDeps、間接の依存は runner 全体の factProducers 索引から。可視性はコピー時の `exportedFrom(obj, dep)` の連鎖を、参照時の `exportedFrom(obj, obj.Pkg())`（直接）/ `exportedFrom(obj, nil)`（間接）に置き換えた。上流のコメントどおり見える fact の集合は変わらない（Func・非 field の Var は間接では落ち、TypeName・Const・method・field は残る）。メモリと時間の二乗増加を解消するための変更 | guff-runner/src/action.rs:666 `inherit_facts`（objectpath で写し直してコピーする方式のまま） | not-applicable（結果は変わらないリファクタ。guff のメモリ改善の参考にはなる） | M | pkg/goanalysis/runner_facts_test.go |
| 5 | pkg/goanalysis/runner*.go（debug ログの `isFactsDebug`/`isFactsCacheDebug` ガード、`factsInheritDebugf`・`codeFact` の削除） | other | debug ログの遅延評価と死にコードの削除だけ | — | not-applicable | S | — |
| 6 | pkg/printers/teamcity.go printInspection | message | `file=` 属性にも teamcity のエスケープ（`\|`・`'`・`[`・`]`・改行）を掛ける | guff-lint/src/format/mod.rs:131 `OutputFormatKind::parse`（teamcity が無い。**実測**: guff は `ignoring output format "teamcity": unknown output format` と警告して text で出力する。config.rs:1135 は名前を受理するだけ） | not-applicable（teamcity printer 自体が未実装。既存の欠落で 2.16 の差分ではない。実装するときはこの行と #7 を最初から入れる） | S | pkg/printers/teamcity_test.go |
| 7 | pkg/printers/teamcity.go cutVal | behavior | 長さ制限で切るときに、末尾の `\|` が奇数個続く場合は 1 文字短く切る（エスケープ `\|\|` の途中で切らない）。`limit <= 0` のときは空文字を返す | 同上 | not-applicable（同上） | S | pkg/printers/teamcity_test.go |
| 8 | pkg/config/linters_settings.go `case-nil-required` → wrapper `"casenil"` | new-option | exhaustive の新キー。**実測**（type switch、`check: [switch, typeswitch]`）: 2.15.0 `missing cases in type switch: *S1` / 2.16.0 `… nil, *S1` / guff `*S1`。guff はこのキーを**黙って捨てる** | guff-lint/src/settings.rs:728 `ExhaustiveSettings`（フィールドが無い）、guff-style/src/exhaustive.rs:888（`report_missing_nil = false` に固定。`-casenil` の判定と `nil` の描画（format_missing_types）は移植済み） | done（P10-casenil。golden exhaustive-casenil／-def／-switchonly） | S（配線だけ。exhaustive v0.18 側で casenil の意味が変わっていないかは exhaustive 担当の行で確認） | exhaustive testdata `check/typeswitch/casenil`（guff-style/tests/testdata/exhaustive/upstream-v0.15.0 に既にある） |
| 9 | pkg/config/linters_settings.go `only-iota-constants` → enum config `"i"` | new-option | exhaustive の新キー。**実測**: `A1 A = 1; A2 A = 2`（iota なし）の switch が 2.15.0 では報告される / 2.16.0（キー true）では報告されない / guff では報告される。guff は**黙って捨てる** | guff-lint/src/settings.rs:728、guff-style/src/exhaustive.rs:198 `find_enums`（iota で絞る引数が無い） | done（P10-iota-bitwise。golden exhaustive-v018-iotabitwise-i／-iB） | S（wrapper 側）。enum の判定は exhaustive v0.18 本体の移植が前提（exhaustive 担当） | exhaustive v0.18 の testdata（exhaustive 担当） |
| 10 | pkg/config/linters_settings.go `disregard-constants-bitwise` → enum config `"B"` | new-option | exhaustive の新キー。**実測**: `F1 F = 1 << iota; F2` の switch が 2.15.0 では報告される / 2.16.0（キー true）では報告されない / guff では報告される。guff は**黙って捨てる** | guff-lint/src/settings.rs:728、guff-style/src/exhaustive.rs:198 | done（P10-iota-bitwise。golden exhaustive-v018-iotabitwise-B／-iB） | S（wrapper 側）。本体は exhaustive 担当 | 同上 |
| 11 | jsonschema/golangci.jsonschema.json、.golangci.reference.yml | config | ドキュメントだけの変更。exhaustive の schema が 2.15.0 の設定キー（`explicit-exhaustive`・`only-types`・`ignore-types`・`ignore-constants`、check の値 `mapliteral`/`typeswitch`）にようやく追いついた。predeclared の `mode`、recvcheck の除外 method 名、tagliatelle の `upper`、usestdlibvars の `time-weekday` の既定値（false。guff-style/src/options.rs:473 も false）の記述を修正。補足: #8–#10 の新キーは 2.16.0 の schema にまだ載っておらず（`additionalProperties: false`）、上流の `config verify` では拒否される | —（guff に jsonschema／config verify は無い） | not-applicable | S | — |
| 12 | pkg/golinters/canonicalheader/canonicalheader.go | other | 移植元 module を `github.com/golangci/canonicalheader` から `github.com/lasiar/canonicalheader v1.1.3` に差し替えた。wrapper のキー（`use-default-exclusions`→`useDefaultExclusion`、`exclusions` は `,` で join）は変わっていない。本体の差分は canonicalheader 担当 | guff-lint/src/settings.rs:1316 `CanonicalheaderSettings`（2 つのキーとも受け取る。既定は true） | already-matches（wrapper のキーのみ） | S | — |
| 13 | go.mod の他の bump、assets/github-action-config*.json、.golangci.next.reference.yml、jsonschema（next・v2.14）、pkg/golinters/modernize/testdata/fix/{in,out}/minmax.go | other | 依存の版上げ（各 linter の担当が扱う）、配布物のメタデータ、x/tools 側の testdata の追随 | — | not-applicable | S | — |
| 14 | （バイナリのビルド Go）2.16.0 は go1.27.4 でビルド | message | inline の `cannot inline call to … (declared using go1.27.N)` の N は、golangci をビルドした Go の版。**drift 実測**: golden `govet-inline-ioutil-version` の 16 行すべてが `go1.27.0` から `go1.27.4` に変わる | guff-analysis/src/code.rs `UPSTREAM_BUILD_GO` | **done (P10-pin)**：go1.27.4。gofumpt の `//gofumpt:diagnose` の `(go1.27.N)`（guff-fmt/src/native/gofumpt/fumpter.rs）も同じ理由で go1.27.4 に（fmt case gofumpt-v12-diagnose） | S | golden govet-inline-ioutil-version |

###### golangci/golines（v0.16.0 → v0.16.1：go.mod だけ）

差分は go.mod だけだった（structtags 0.6.2、x/tools 0.52 などへの版上げ）。

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 1 | go.mod | other | 依存の版上げだけ。structtags の影響は下の structtags の節で扱う | — | not-applicable | S | — |

###### golang.org/x/mod（v0.42.0 → v0.43.0：go.mod だけ）

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 1 | go.mod | other | x/tools の require を上げただけ。コードの差分は無い | — | not-applicable | S | — |

###### ldez/structtags（v0.6.1 → v0.6.2：リファクタ）

`go list -deps ./cmd/golangci-lint`（2.16.0）で import している package を調べると、`golines/shorten/internal/tags` の 1 つだけだった。

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 1 | parser/value.go、variant/*/types.go | other | 区切り文字を `valueSeparator` 定数にし、引数名を変え、`WriteString(Sprintf)` を `Fprintf` に置き換えた。挙動は変わらない | — | not-applicable | S | — |

###### gobwas/glob（v0.2.3 → v1.0.0：書き直し。構文エラー・文言・誤最適化）

2.16.0 で import しているのは **depguard v2**（`Compile(exp, '/')`）、**protogetter**（`skip-files`、区切り文字なし）、**wrapcheck**（`ignore-package-globs`、区切り文字なし）の 3 つ（`go list -deps` で確認。misspell は実際のビルドでは import していない）。
v0.2.3 と v1.0.0 をそれぞれ使う小さな Go の main で、約 60 個のパターン × 約 50 個の入力を、区切り文字なし・`'/'` の両方で突き合わせた。その後、3 つの linter を 3 本のバイナリで測った。

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 1 | syntax/ast/parser.go、syntax/lexer | behavior | 閉じていない `{`（`{a,b`・`a{`・`{{a,b}`）と末尾の `\`（`a\`）が構文エラーになった（v0.2.3 は受理していた）。**実測** protogetter `skip-files: ["{a,b"]`: 2.15.0 0 件 / 2.16.0 は `protogetter: invalid glob pattern: glob: syntax error at 4: unclosed \`{\``（run がエラー）/ guff 0 件。depguard（`r: {a,b could not be compiled: …`）と wrapcheck（`unable to compile glob "{a,b": …`）も 2.16.0 では run がエラーになる | guff-style/src/gobwas_glob.rs:11-13（「unclosed `{` is accepted」「trailing `\` is dropped」と v0.2.3 の挙動を書いてある） | **done (P10-glob-syntax)**：parser の末尾で `{` が開いたままなら `unclosed \`{\``、lexer の fetchText が `\` の直後で終われば `trailing backslash`（range 内では後の `unexpected end of input` が上書きする＝上流どおり）。v1.0.0 の小さな main で 26 形のエラーと 10 形の受理を突き合わせた（`gobwas_glob.rs` 単体）。protogetter 経由の run 失敗は 2.16.0 で 7 形を実測し、cli_test でバイト一致 | S | glob_test.go、syntax/ast/parser_test.go、issues_test.go |
| 2 | glob.go SyntaxError、syntax/ast/parser.go | message | エラーが `glob: syntax error at <byte offset>: <reason>` の形になった。`[z-a]` の reason が `hi character 'a' should be greater than lo 'z'` から `range hi character is less than lo` に変わった。他の reason（`unexpected end of input`・`could not parse range`・`expected close range character`）は文言はそのままで offset が付く。**実測** protogetter `[z-a]`: 2.15.0 `invalid glob pattern: hi character 'a' should be greater than lo 'z'` / 2.16.0 `invalid glob pattern: glob: syntax error at 5: range hi character is less than lo` / guff は 2.15.0 と同じ文言 | guff-style/src/gobwas_glob.rs:291、446（単体テストの期待値）。offset を持ち回る仕組みが無い | **done (P10-glob-syntax)**：lexer に文字ごとの byte offset を持たせ、エラーを返した時点の `Lexer.Offset()` で `glob: syntax error at <n>: <reason>` を組む（`é` は 2 byte、range の誤りは `]` の後）。到達しない `unclosed \`[\`` も上流の文言に。range の下限 U+0000 を「未設定」と読む v0.2.3 の判定（`lo != 0`）を `lo >= 0` に | S | syntax/ast/parser_test.go（offset の期待値） |
| 3 | compiler/、match/（書き直し。木を後戻りしながら照合する方式に） | behavior | v0.2.3 の誤最適化が直った: `{a*,b}x` が `aaax` に一致する、`{**/,}x.go` が `x.go`・`/a/x.go` に一致する、`*{,_gen}.go` が `.go` に一致する。区切り文字ありでも同じ。v0.2.3 が `{a,}` 系の照合で panic していた（`match.Row.matchAll` の slice 範囲外）のも解消した。guff の移植は木を正規表現に変換していて、パターンの字義どおりに照合する（DEFERRED の注記で「上流と違う」と書いてあった 3 形）。つまり v1.0.0 と一致する（コードを読んで確認。protogetter での 3 本実測はしていない） | guff-style/src/gobwas_glob.rs:20-27（DEFERRED の注記は v1.0.0 では不要になったので消す。P10-glob-syntax で消し、3 形と `{a,}` を v1.0.0 の `Match` の実測で単体テストに足した） | already-matches | S | glob_test.go、fuzz_test.go（FuzzMatchRegexp。regexp と突き合わせる差分 fuzz） |
| 4 | （利用側）depguard v2.3.0 settings.go `glob.Compile(exp, '/')` | behavior | depguard の `files` は v1.0.0 の glob で照合される。**実測** `files: ["**/{a*,b}x.go"]`（aaax.go が errors を import）: 2.15.0 0 件 / 2.16.0 1 件 / guff 0 件。`**/{**/,}x.go` でも 0 / 1 / 0。guff は gobwas の移植を使わず、`*` の分割と部分文字列で近似している。`{}`・`[]`・`?`・区切り文字の扱いが無く、不正なパターンでもエラーにならない | guff-import/src/depguard.rs:186-260 `file_matches` / `path_glob_match`（「Full glob-library parity is DEFERRED」） | **done (P10-depguard-files)**：`gobwas_glob::compile_with_separators` を足し（`*`→`[^/]*`、`?`→`[^/]`、`**` と `[...]` は区切り文字を見ない＝v1.0.0 の starMatcher/charMatcher/range と同じ。v1.0.0 の `Compile(p, '/')` で 30 形×21 入力を実測して単体テスト）、depguard の近似マッチャ（`file_matches`/`path_glob_match`）を消して `List.compile` の files 処理を逐語移植した：`!` を剥がし、`$all`/`$test` を `**/*.go`/`**/*_test.go` に展開し、`<exp> could not be compiled: <err>` を list mode の後・allow の前に積む。照合は `fileMatch`（files の OR、無ければ全件、negFiles に当たれば除外。guff は AND だった）。既定ルールの files も上流どおり `$all`。新 golden `depguard-v230-files`（17 rule・71 keys、2.16.0 と一致。旧 guff は 17 rule 中 11 rule で集合が違った）と cli_test（2.16.0 で 2 形の run 失敗を実測しバイト一致）。golangci の `${base-path}`/`${config-path}` の置換は DEFERRED のまま | M（gobwas_glob に区切り文字の対応を足して共有 crate に出す。depguard 2.3.0 の本体差分（エラーの `r:` 接頭辞など）は depguard 担当） | depguard v2.3.0 の settings_test.go（depguard 担当） |
| 5 | （利用側）wrapcheck v2.13.0 compileGlobs | behavior | `ignore-package-globs` も v1.0.0 になる（wrapcheck は v0/v1 の両方でビルドできる interface に変わっている）。**実測** `{a,b`: 2.15.0 0 件 / 2.16.0 は run がエラー / guff 0 件。guff は `*`→`.*`、`?`→`.` の自前変換で、`{}`・`[]` はリテラル扱い、コンパイルエラーも出さない | guff-error/src/wrapcheck.rs:124 `package_glob_match` | **done (P10-wrapcheck-glob)**：`package_glob_match` を消し、`guff_style::gobwas_glob::compile` で照合する。最初にコンパイルできない pattern で `unable to compile glob %q: <glob のエラー>` を run の失敗にする（上流 v2.13.0 の `compileGlobs` は `%q` と `%w`。v2.13.0 より前の `%s`＋nil の文言ではない）。2.16.0 で 5 形のエラーを実測し cli_test でバイト一致、受理 8 形は新 golden `wrapcheck-glob`（alternation・class・`?`・`[!…]`、旧 guff は 3 件余分）と単体テストに。regexp 側（`ignore-sig-regexps`・`ignore-interface-regexps` の不正値で run が失敗する）は Go の regexp のエラー文言が未移植なので DEFERRED のまま | S | wrapcheck testdata `config_ignorePackageGlobs` |

###### golang.org/x/text（v0.41.0 → v0.43.0：lint の結果に効く利用者は無い）

変わったのは encoding/japanese、internal/export/idna、secure/bidirule、unicode/bidi、unicode/norm。2.16.0 のビルドで x/text を import しているのは afero（norm・runes・transform。設定ファイルの FS 用）、santhosh-tekuri/jsonschema（language・message。config verify 用）、gosmopolitan（runes。差分なし）、unconvert（width。差分なし）。

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 1 | unicode/norm、unicode/bidi、secure/bidirule、idna、encoding/japanese | other | lint の診断に届く経路が無い（変わった package を linter は import していない） | — | not-applicable | S | — |

###### 付記（2.16 の差分ではないが、測っている途中で見つかったもの）

- **guff の fieldalignment は GOARCH を無視する**: キャッシュなしの `GOOS=linux GOARCH=386` で、2.15.0 と 2.16.0 は `T has size 16 but the optimal size is 12 (allocator size class 16)`、guff は `T has size 24 but the optimal size is 16 …`（amd64 の値）。guff-govet/src/fieldalignment.rs:413 が `guff_types::default_sizes()` に固定している（guff-packages/src/typecheck.rs:124 は GOARCH を読んでいる）。core #2 の salt を直しても、386 の結果が正しくなるのはこれを直してから。
- 上流の `pkg/golinters/nolintlint/testdata/fix` の "(bug)" と注記された形（インデントされた directive・doc の直後）は 2.16.0 でも空行が残る。これは上流の挙動として再現する対象であり、guff 側で直さない。

###### 集計

| status | 行数 |
|---|---|
| needs-port | 9（core #1, #8, #9, #10, #14、glob #1, #2, #4, #5。core #2 は done） |
| already-matches | 3（core #3, #12、glob #3） |
| not-applicable | 10（core #4, #5, #6, #7, #11, #13、golines、x/mod、structtags、x/text） |
| unsure | 0 |

###### needs-port の推奨 PR 順

1. nolintlint: column 1 の directive では end+1（core #1。fix golden に上流の fix/in・out を入れる。EOF で改行が無い形も）。
2. cache salt に GOOS/GOARCH/CGO_ENABLED を足す（core #2）。付記の fieldalignment の sizes も同じ PR で直すと、効果を実測できる。
3. gobwas_glob を v1.0.0 に揃える: unclosed `{`・末尾 `\` をエラーにする、`glob: syntax error at N:` の文言、DEFERRED の注記を消す（glob #1–#3）。続いて wrapcheck をこれに差し替える（glob #5）。
4. gobwas_glob に区切り文字の対応を足し、depguard の `files` を差し替える（glob #4。depguard 2.3.0 の本体差分と同じ PR にする）。
5. exhaustive の 3 キーを配線する（core #8–#10。casenil は今すぐ単独で可能。`i`/`B` は exhaustive v0.18 本体の移植と同じ PR にする）。


### 3.2 linters-a

#### Phase 10 台帳 — linters-a（exhaustive / predeclared）

> 2.15.0 → 2.16.0。読み取り専用で作成（guff は編集・ビルドしていない）。
> 3 バイナリ（golangci-lint 2.15.0 / 2.16.0、`target/release/guff`）を同じ scratch fixture に当てた。go は 1.27.1。golangci には `--allow-parallel-runners --max-same-issues=0`、guff は毎回新しい `GUFF_CACHE`。
> 既存 golden 21 case（`exhaustive*` 17、`predeclared*` 4）を scratch に materialize して 3 バイナリで実測した。2.15.0・2.16.0・guff の 3 つで出力が全部一致したのは 19 case。2.16.0 で出力が動いたのは **`exhaustive-upstream-typeswitch`（41 → 45 件、差 6 行）と `predeclared-declare`（30 → 55 件）の 2 case だけ**。guff は両方とも 2.15.0 と同じ件数。
> 「guff の場所」は `crates/` を省略。

##### 集計

| グループ | needs-port | already-matches | not-applicable | unsure | 計 |
|---|---:|---:|---:|---:|---:|
| exhaustive | 15 | 3 | 2 | 0 | **20** |
| predeclared | 1 | 5 | 2 | 0 | **8** |
| **合計** | 16 | 8 | 4 | 0 | **28** |

---

###### exhaustive（nishanths/exhaustive v0.15.0 → v0.18.0：type switch の作り直し・コメント対応付けを自前実装へ・enumerated の -i/-B を fact 化。golangci は 3 キーを追加）

読んだもの：`diffs/github.com_nishanths_exhaustive.diff`（check.go / comment.go（新規）/ exhaustive.go / enumerated.go / finder.go / cmd・internal/driver）と golangci の `pkg/golinters/exhaustive/exhaustive.go`・`pkg/config/linters_settings.go` の差分。v0.18.0 の testdata は module zip に入っていないので、GitHub のタグ `v0.18.0` から clone した（`passes/exhaustive/testdata/analysis/**`、`passes/exhaustive/testdata/comment{1,2,3}.go`）。
自前の fixture は sw/（directive の位置 13 形と default の順序）、ts/（type switch 10 形）、en/（iota とビット演算）。設定は 6 通り。v0.18 の typeswitch testdata（`typeswitch/**`、`packagedoc/typeswitch/**`）も 3 バイナリに当てた。ただし本体の無い func は golangci の typecheck で落ちるので、`{ panic(0) }` を足してから当てた。件数は 2.15.0 121 件 / 2.16.0 122 件 / guff 106 件。2.16.0 と guff の差は 66 行。

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 1 | golangci linters_settings.go `CaseNilRequired` / golinters/exhaustive `"casenil"` | new-option | 新キー **`case-nil-required`**（mapstructure）。`-casenil` に渡る。nil の case が無い type switch には `missing cases in type switch: nil, …` が出る。**注意**：`.golangci.next.reference.yml` と jsonschema のキー名は `nil-case-required` だが、コードは `case-nil-required` を読む。コードに従う。**実測**（`check: [typeswitch]` + `case-nil-required: true`）：2.15.0 5 件 / 2.16.0 8 件 / guff 5 件。guff はこのキーを黙って捨てる | guff-lint/src/settings.rs:728 `ExhaustiveSettings` にキーが無い。guff-style/src/exhaustive.rs:889 は `report_missing_nil = false` に固定 | done（P10-casenil。settings.rs `case_nil_required`→exhaustive.rs `report_missing_nil` の初期値。golden exhaustive-casenil／-def／-switchonly は 2.16.0 と完全一致） | S | typeswitch/casenil |
| 2 | golangci `OnlyIotaConstants` / enumerated `-i` | new-option | 新キー **`only-iota-constants`** → enumerated `-i`。値の式が iota を使う定数だけを enum のメンバとする。メンバが無くなった型は enum ではなくなる。**実測**（`K9 K = 9`、iota を使わない F 型）：2.15.0 2 件（`K1, K9` と `F2, F3`）/ 2.16.0 1 件（`K1`）/ guff 2 件。guff はキーを黙って捨てる | settings.rs:728、exhaustive.rs:198 `find_enums`（iota の判定が無い） | done（P10-iota-bitwise。settings.rs `only_iota_constants`→exhaustive.rs `find_enums`（`const_expr_uses`、暗黙の繰り返し・同パッケージの定数の連鎖・shadow した `iota`）。メンバが無くなった型は空の EnumMembersFact で依存側にも伝える。golden exhaustive-v018-iotabitwise-i（14 keys）／-iB（11 keys）は 2.16.0 と完全一致。v0.18 の enum/iotavalue/filemode.go を含む） | M | enumerated testdata enum/iotavalue{,/sub}、iotavalue_nobitwise |
| 3 | golangci `DisregardConstantsBitwise` / enumerated `-B` | new-option | 新キー **`disregard-constants-bitwise`** → `-B`。値の式に `& \| ^ &^ << >>`（単項 `^` も）がある定数を外す。同じパッケージの定数を参照していれば、その定数の式までたどる。**実測**（`F3 F = F1 \| F2`）：2.15.0 `F2, F3` / 2.16.0 `F2` / guff `F2, F3`。guff はキーを黙って捨てる | 同上 | done（P10-iota-bitwise。同上。golden exhaustive-v018-iotabitwise-B（17 keys、演算子 6 種と単項 `^`）／-iB） | M | enum/nobitwise{,/sub}、iotavalue_nobitwise |
| 4 | enumerated.go `constantValueFact` / `constantExpressionUses{Iota,Bitwise}` | substrate | -i と -B の判定で、**他パッケージの定数**（`const A T = other.X`）は依存パッケージが export した `constantValueFact{Bitwise, Iota}` で引く（v0.15 は「他パッケージの enum 定数なら真」という別の近似だった）。guff は依存を export data で持つので、依存の定数の値の式を持っていない。依存の AST を読むか、fact を作る経路が要る | exhaustive.rs:301 `enum_members_from_scope`（他パッケージは scope だけを読む） | partial（P10-iota-bitwise。**同じ module** の依存は `ConstValueFact` を export し、`-i`/`-B` のときは same-module の依存を型検査対象に広げる（ルートでない・cache hit の依存も）。golden の dep パッケージで実測一致、`run ./shapes/` でも一致。依存の `_test.go` のメンバは plain importer にだけ見せない（外部テストには見せる）。**残り**：module 外（std を含む）の定数は fact が無く「どちらも使わない」扱い。**実測**（`Y0 Y = Y(fs.ModeDir)`、`Y3 Y = Y(time.Saturday)+3`、`Y4 Y = 77` の switch で `case Y4`）：2.16.0 `-i` は `Y0, Y3`／guff は 0 件（型ごと enum でなくなる）、`-B` は 2.16.0 `Y1, Y2, Y3`／guff `Y0, Y1, Y2, Y3`。依存のソースから fact を作る経路が要る（L）） | M | enum/iotavalue/sub、enum/nobitwise/sub |
| 5 | check.go checkExprSwitch / checkHasDefaultCase | behavior | `missing default case` を出す順番が **`missing cases …` の後**に変わった（v0.15 は先）。位置は同じなので、`uniq-by-line` が既定の true だと**表示される方が入れ替わる**。**実測**（`default-case-required: true`、既定の uniq）：2.15.0 は 5 箇所で `missing default case`、2.16.0 は同じ 5 箇所で `missing cases in expression switch: …`。guff は 2.15.0 と同じ。uniq-by-line を false にすると 3 者とも 2 行とも出る | exhaustive.rs:748-760（default を先に push） | done（P10-defrequire-order。missing cases を先に push。golden exhaustive-defrequire-uniq／-def は既定の uniq-by-line で 2.16.0 と完全一致） | S | exprswitch/defrequire |
| 6 | comment.go `nodeComments` / `switchComments`（exhaustive.go run から `ast.NewCommentMap` を削除） | behavior | switch と type switch の directive を探す範囲が `ast.CommentMap` から自前の規則に変わった。条件は 3 つ：コメントが直前の兄弟ノードの終わりの行（兄弟が無ければ親の開始行）**より後**で始まる、switch の Pos より前で終わる、**switch の直前の行か同じ行**で終わる（間に空行があってはいけない）。**実測**：空行を挟んだ `//exhaustive:ignore`（sw.go:21）と、`func f() { //exhaustive:ignore` の直後の switch（sw.go:47）は、2.15.0 と guff では無視され、2.16.0 では報告される。直上・複数グループ・`switch d { //…` 行末・直前の文の行末は 3 者一致 | exhaustive.rs:1278 `new_comment_map` → `cmap.get(SwitchStmt / TypeSwitchStmt)` | done（P10-nodecomments。exhaustive.rs `NodeDirectives::of` が reparse 上で兄弟・親を追って `nodeComments` を移植。golden exhaustive-v018-comment（comment{1,2,3}.go の全コメントを引数つき directive にしたもの＋自前 shapes、90 keys）は 2.16.0 と完全一致、2.15.0 とは 15 keys 以上違う） | M | passes/exhaustive/testdata/comment{1,2,3}.go と comment_test.go（`TestComment`） |
| 7 | comment.go `compositeLitComments` | behavior | map リテラルの directive も `nodeComments` で探す（AssignStmt / ValueSpec / GenDecl を Enclosing の順にたどり、ValueSpec の Doc・Comment と GenDecl の Doc は従来どおり）。結果、**`m := map[D]int{…} //exhaustive:ignore`（AssignStmt の行末）が効かなくなった**。ノードの後ろで終わるコメントは対象外になったため。`var v = map…{} //exhaustive:ignore` は ValueSpec.Comment なので引き続き効く。**実測**：sw.go:92（行末）は 2.15.0 0 件 / 2.16.0 1 件 / guff 0 件。sw.go:76（空行を挟む）も同じ傾向。sw.go:87（`//exhaustive:ignore L86 …` の行末）は 2.15.0 と guff が `error parsing comment directives: args not allowed`、2.16.0 は `missing keys in map literal: E, S, W` | exhaustive.rs:617 `map_related_comments`（CommentMap ベース） | done（P10-nodecomments。`composite_lit_comments`。guff の parser が括弧なし宣言の spec に写す doc は数えない。golden exhaustive-v018-comment） | M（#6 と同じ PR） | mapliteral/commentassoc |
| 8 | check.go checkTypeSwitchCases（`interfaceTypeOf`） | behavior | case の型が interface（型パラメータは除く）なら、need からその interface を **`types.Implements` する型を全部消す**。**実測**：ts.go:28（`case A: case J:`）は 2.15.0 と guff が `*A or *GA, B, *B, G, *G`、2.16.0 が `*A or *GA[…]`。testdata の caseinterface/file.go は 2.16.0 2 件 / guff 14 件。gostd/file.go:84（`case ast.Decl` などで消える）も 2.16.0 は 0 件、guff は 1 件 | exhaustive.rs:893-912（Named と Pointer の case しか消さない） | done（P10-ts-small。golden exhaustive-v018-typeswitch） | S | typeswitch/general/caseinterface、gostd |
| 9 | check.go `checkTypeSwitchIneff`（新規診断） | behavior | 新しい診断 **`order of cases makes it impossible to match type %s in the case (due to type %s in earlier case)`**。位置は case 式の Pos、型は `types.ExprString`。前の case にある interface 型を後の case の型（`nil` も対象）が Implements すれば出す。前の case が型パラメータなら出さない。前の case 自体が既に ineffectual なら、それを理由にした報告は出さない。**empty interface の switch でも走る**（missing cases の検査は飛ばすが、こちらは飛ばさない）。directive の ignore・`-e`・include/exclude パターンには従う。**実測**：自前 fixture 3 件（ts.go:37/38/45）は 2.16.0 だけが出す。golden `exhaustive-upstream-typeswitch` は 2.15.0 41 件 / 2.16.0 45 件 / guff 41 件（general/file.go:153-157 の 5 行が増え、:149 の missing cases が消える）。v0.18 testdata の impossible/file.go では 30 行 | exhaustive.rs:819 `check_type_switch`（該当処理が無い） | done（P10-ineffectual。exhaustive.rs `check_type_switch_ineff`。missing cases の検査を `check_type_switch_cases` に分け、empty interface・`error` でも ineffectual は走らせる。新 golden `exhaustive-v018-ineffectual`（impossible・packagedoc ineffectual・自前 shapes 25 関数、65 keys）は 2.16.0 と完全一致、2.15.0 は 30 keys。exhaustive-typeparam-case・exhaustive-upstream-typeswitch の ratchet を削除） | M | packagedoc/typeswitch/ineffectual、typeswitch/general/impossible、golden exhaustive-upstream-typeswitch |
| 10 | check.go checkTypeSwitch（empty interface + enforce） | message / behavior | `//exhaustive:enforce` が付いた empty interface の switch は、全型の missing cases を出す代わりに **`enforce directive present and type switch not checked: unsupported switch expression type: empty interface`** を出す（v0.18 の computeImplements は empty interface で panic する）。**実測**：ts.go:51 は 2.15.0 と guff が `missing cases in type switch: *A or *GA, B, …`、2.16.0 は上の文言。testdata の directive/file.go:47 と directive/enforce/file.go:37 も同じ | exhaustive.rs:868-885（enforce なら empty interface でも検査を続ける） | done（P10-casenil。exhaustive.rs の empty interface 判定を `!enforce` の外へ。golden exhaustive-casenil shapes/file.go:109） | S | typeswitch/directive{,/enforce} |
| 11 | check.go checkTypeSwitch（error の特例） | behavior | 組み込み `error` の特例を `hasTypeName(types.Unalias(T))` で判定するようになった。**`type E = error` の switch も検査しない**（v0.15 は alias の名前で比べたので検査していた）。enforce があれば error も検査する（これは v0.15 と同じ）。**実測**：ts.go:57 は 2.15.0 1 件 / 2.16.0 0 件 / guff 1 件。testdata の general/file.go:380（`aliaserror`）は guff だけが出す | exhaustive.rs:879-882（`type_name_of(sw_type)` が alias を剥がさない） | done（P10-ts-small。golden exhaustive-v018-typeswitch shapes） | S | typeswitch/general |
| 12 | check.go computeImplements `maybeAdd` / computeTypeRelations / case 削除の `Origin()` | behavior | **generic な defined type（`TypeParams() != nil`）を実装型の候補から外す**。identical の表にも入れない。case 側の `G[int]` は消すときに無視する。**実測**：ts.go の `G, *G` は 2.16.0 では出ない（2.15.0 と guff は出す）。testdata の generic/file.go は 2.16.0 1 件 `*w or *a00 or *a01[…]`、guff は 4 件（`l0 or b00 or …` の長い列） | exhaustive.rs:931 `need_types`（:956 で generic も `api_implements` にかける）、:987 identical | done（P10-ts-small。golden exhaustive-v018-typeswitch generic・shapes） | S | typeswitch/general/generic |
| 13 | check.go formatMissingTypes `formatType` | message | 型パラメータを持つ alias の名前の後ろに **`[…]`**（U+2026）を付ける：`*A or *GA[…]`。並びの規則（cmp0/cmp1/cmp2）は v0.15 と同じ順序 | exhaustive.rs:1125 `format_missing_types` | done（P10-ts-small） | S（#12 と同じ PR） | typeswitch/general/generic、alias |
| 14 | check.go `aliasDenotesDefinedType`（identical） | behavior | alias の Rhs をたどり、ポインタは 1 段まで、defined type に届けば identical に入れる。interface や generic の defined type は入れない（generic を外す部分は #12）。それ以外は v0.15 の `Unalias` → Named / Pointer→Named と同じ集合 | exhaustive.rs:987-1010（`unalias_readonly`、Pointer の elem が Named） | already-matches | S | typeswitch/general/alias |
| 15 | check.go `canAccessConst` / `canAccessTypeName` | behavior | 他パッケージのオブジェクトは「exported かつ **pkg-level**」のときだけ必要とする（v0.15 は Exported だけを見た）。enum のメンバは型と同じ scope の定数に限られ、finder は top-level の宣言しか拾わないので、見える差は無い。**実測**（依存パッケージの関数内に `const Z T = 2`）：3 者とも `missing cases in expression switch: a.Y` | exhaustive.rs:441 `need_values`、:301 | already-matches | S | — |
| 16 | exhaustive.go `syntaxElementsFlag`（`-check` を flag.Value に） | message | 不正な `check` の値は run の中ではなく **flag を Set する時点で**エラーになる。文言は `failed to pre-run exhaustive: failed to configure analyzers: failed to configure analyzer exhaustive: failed to set analyzer setting "check" with value ["switch" "bogus"]: unknown element "bogus"`（2.15.0 は `exhaustive: invalid value for flag -check: unknown element "bogus"`）。どちらも `Running error` で rc=0。**実測**：guff は bogus を黙って捨て、通常どおり検査した（既存の DEFERRED） | exhaustive.rs:17 DEFERRED、settings.rs:4150 `to_guff_exhaustive` | done（P10-check-invalid。settings.rs `exhaustive_parse_syntax_elements`（v0.18 `parseSyntaxElements` を `,` で join した値に）→ `ExhaustiveOptions::config_error` → guff-lint `pre_run_failure`（名前順で nilnil より先）。null 要素・scalar の分割・`map` の読み替え後の値まで 21 形を 2.16.0 で実測して単体テストに、cli_test で stderr バイト一致と exit 3） | S | — |
| 17 | enumerated.go `genDecls`（`-p`） | behavior | package-scope-only の判定が `isPkgLevel(obj)` から「`file.Decls` 直下の GenDecl だけを走査する」に変わった。拾う集合は同じ。**実測**：golden `exhaustive-upstream-enumerated` は 3 者とも 10 件で一致 | exhaustive.rs:198 `find_enums(…, package_scope_only)` | already-matches | S | enum/pkglevel |
| 18 | check.go の「起こりえない分岐」の文言（`unsupported switch expression type`、`unsupported type switch syntax (node type %T)`） | message | go1.27 では到達しない（上流のコメントにも impossible とある） | — | not-applicable | — | exprswitch/unsupported |
| 19 | cmd/exhaustive（singlechecker に戻した）、internal/driver（削除）、finder.go・exhaustive.go の doc、go.mod（x/tools 0.53） | other | CLI とドキュメントだけの変更 | — | not-applicable | — | — |
| 20 | （既存差・v0.18 testdata で見つけた）型パラメータを type switch の case に使うパッケージ | substrate | **interface でない制約の型パラメータ**（`func f[R t1]()`、`[R *t1]`、`[R t2]`）を `case R:` に書くと、**guff はパッケージ全体で 0 件**になる（exhaustive が何も出さない）。`[P any]`、`[R t1 \| float64]`、`[R interface{comparable; t2}]` は大丈夫。2.15.0 も 2.16.0 も普通に解析する（impossible/file.go で 2.15.0 は 15 件）。Phase 9 P9-4（`switch p {}`）とよく似た、guff-types 側の取りこぼしと見られる。原因は未特定 | guff-types/src/check_lookup.rs `assertable_to`（原因：`IsInterface(T)` の前に型パラメータの暗黙の interface を作っていなかった。`case R:` と `x.(R)` が impossible と判定され、パッケージが ill-typed になっていた） | done（P10-tparam-case：golden `exhaustive-typeparam-case` 23 キー一致） | M | typeswitch/general/impossible（f2） |

###### predeclared（nishanths/predeclared v0.3.0 → v0.4.0：mode を flag.Value に、名前表を Universe から作る、メソッドの判定を Recv に）

読んだもの：`diffs/github.com_nishanths_predeclared.diff` と golangci の `pkg/golinters/predeclared/predeclared.go`（2.16.0 で変更なし）。v0.4.0 の testdata（`testdata/analysis/**`、別 module）は GitHub のタグ `v0.4.0` から取った。field/file.go（`struct{ recover interface{ uint() uint32 } }`、`interface{ new() any }` が増えた）と readmedoc/a.go を、`mode: [shadow, declare]` + `qualified-name: true` で 3 バイナリに当てた。20 行が全部一致した。

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 1 | predeclared.go `modeSet.Set` | behavior | `-mode` が flag.Value になった。Set は **既定値 `{shadow}` を消さずに追加する**。golangci は `mode: [declare]` を `"d"` として Set するので、結果は `{d, s}` になる。つまり **2.16.0 では shadow を外せない**（上流のコードどおりで、golangci 側の変更ではない）。**実測**：golden `predeclared-declare`（`mode: [declare, bogus]`）は 2.15.0 30 件 / 2.16.0 55 件（`…: shadows predeclared identifier` が 25 件増える）/ guff 30 件 | guff-style/src/predeclared.rs `parse_mode`（常に `s` を足す） | **done (P10-pin)** | S | golden predeclared-declare（2.16.0 で regen、55 件一致） |
| 2 | predeclared.go `predeclaredNames`（`types.Universe.Names()`、`go/doc.IsPredeclared` を削除） | behavior | 名前表の出どころが変わった。**実測**：go1.27.1 で `types.Universe.Names()` と `doc.IsPredeclared` を突き合わせると、どちらも同じ 44 個 | predeclared.rs:21 `is_predeclared`（44 個） | already-matches | S | — |
| 3 | predeclared.go check（`Implicits[*ast.Field]` を読まない） | behavior | Field の Implicits は名前の無い引数・結果なので、名前は空。結果は変わらない | predeclared.rs:225 は Field も読む（名前が空なので何も出さない） | already-matches | S | — |
| 4 | predeclared.go handleObject（メソッドの判定を `Parent()==nil` から `Signature().Recv()!=nil` へ） | behavior | predeclared と同じ名前の Func では両者は同値。**実測**：v0.4 の field/file.go（増えた struct リテラルの field、interface method）と golden `predeclared-modes`（83 件）は 3 者一致 | predeclared.rs:147-151（`parent().is_none()`） | already-matches | S | field/file.go、readmedoc/a.go |
| 5 | predeclared.go `reportAtMostOnce`（重複判定のキーを pos から (pos, name) へ） | behavior | 同じ位置に別の名前のオブジェクトが来る形は無く、見える差は無い | predeclared.rs:134 `report`（キーは pos だけ） | already-matches | S | — |
| 6 | predeclared.go `shadowsPredeclared`（lookupWhile を内側のループにした、名前が predeclared でなければ panic せず false） | behavior | 等価な書き換え。**実測**：golden の predeclared / -ignore / -modes は 3 者一致 | predeclared.rs:95 `lookup_while` | already-matches | S | foo/file.go |
| 7 | predeclared.go `isTopLevel`（`-pkglevel`：dot import の PkgName を外す） | behavior | golangci は `pkglevel: false` に固定している | — | not-applicable | — | pkglevel/file.go |
| 8 | predeclared.go（-mode の不正値が Set 時のエラーに）、internal/driver の削除、package doc | other | golangci は `d` と `s` しか渡さない（未知の値は wrapper が警告して落とす）。CLI とドキュメントだけの変更 | — | not-applicable | — | — |

##### needs-port の推奨 PR 順

1. **settings と mode の小修正（S）**：exhaustive #1 `case-nil-required` を `-casenil` に配線する（exhaustive.rs:889 の固定値を外す）。あわせて predeclared #1 の parse_mode に常に `s` を入れる。golden の predeclared-declare を regen し、typeswitch/casenil の golden を足す。
2. **expression switch と map（M）**：exhaustive #5（default を報告する順番）、#6 と #7（nodeComments を移植し、CommentMap をやめる）。testdata は comment{1,2,3}.go と mapliteral/commentassoc。
3. **type switch を v0.18 に合わせる（M〜L）**：#8（interface の case で消す）、#12 と #13（generic を外す、`[…]`）、#11（alias の error）、#10（empty interface に enforce）、#9（ineffectual の診断）。golden の exhaustive-upstream-typeswitch を regen し、caseinterface・generic・ineffectual の testdata を足す。
4. **enumerated の -i/-B（M）**：#2・#3（キー）と #4（依存の定数の fact。export data しか無いので経路の設計から）。
5. **guff-types の調査（M）と #16（S）**：#20 は、interface でない制約の型パラメータを case に書くとパッケージ全体が落ちる件。#16 は `check` の不正値を上流と同じ Running error として出す件。


### 3.3 linters-b

###### github.com/securego/gosec/v2（v2.29.0 → v2.30.0：新ルール G125・taint 文言に sink 名・定数解決を go/types に寄せる）

gosec の diff（非 test 部分）をすべて読んだ。golangci 側の `pkg/golinters/gosec` は 2.15.0→2.16.0 で変更なし（`rules.Generate(false, …)`＝既定で全ルール有効。G125 も既定で走る）。`GoSecSettings` も変更なし。jsonschema の includes/excludes 列挙に G125 が足されただけ。
実測は 3 バイナリ（2.15.0 / 2.16.0 / guff）・go1.27.1。(a) golden case `gosec` を materialize: **2.15.0 349 件 / 2.16.0 350 件 / guff 349 件（guff＝2.15.0 と完全一致）**。差は taint 文言 59 行、G402 +2、G404 −1。(b) scratch fixture（includes なし＝既定ルール全部、`uniq-by-line: false`）で各行の形を測った（件数は各行に書く）。
付記: 同じ行に G303 と G306 が両方立つと、golangci は `uniq-by-line` で残す方が 2.15.0 でも 2.16.0 でも実行ごとに変わる（3 回中 G303/G306 が混在）。guff は常に G306。版の差ではないので行にしていない。

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 1 | rules/url_join.go（新規）、rules/rulelist.go、issue/issue.go | behavior | **新ルール G125**（"Potential path traversal via unescaped url.JoinPath element"、Medium/Medium、CWE-22）。`url.JoinPath(base, elem...)` は 2 番目以降、`(*url.URL)/(url.URL).JoinPath` は全引数を見る。安全とみなすのは文字列リテラル・括弧・`url.PathEscape` 呼び出し・それらの `+`・`Info.Types` の定数。それ以外があれば call 位置で 1 件。2.15.0 0 件 / 2.16.0 3 件 / guff 0 件 | guff-style/src/gosec.rs:299（ルール一覧。G125 なし）、:576 付近（score 表） | **done (P10-gosec-g125)**：`check_g125_call`。パッケージ形は上流どおり名前で file の import を引く `g125_pkg_call`（dot import は出ない。`package url` の素の `JoinPath`/`PathEscape` は net/url 扱い）、メソッド形は `g202_recv_type`（GetCallInfo のレシーバ形。他ファイル宣言の変数・index・メソッド呼び出しの結果・括弧・別名型は出ない）。golden `gosec-g125`（自前 6 ファイル・2 package、約 60 形）は 2.16.0 23 件と一致。`gosec` case の includes にも追加 | S | testutils/g125_samples.go |
| 2 | taint/analyzer.go issueText / NewGosecAnalyzer | message | taint 系の文言の末尾に **`: <sink>`** が付く。書式は `formatSinkKey`: 関数は `pkg.Method`、メソッドは `(pkg.Recv).Method`、pointer なら `(*pkg.Recv).Method`。例 `G705: XSS via taint analysis: (net/http.ResponseWriter).Write`、`G120: …memory exhaustion: (*net/http.Request).ParseMultipartForm`。G120/G702-G706/G710 全部。golden case で 59 行が変わる（2.15.0 と guff は旧文言） | guff-style/src/gosec_taint.rs:216（`TaintRule::message` が `id: what` だけ）、:807-814（push） | **done (P10-pin)**：`TaintRule::message(sink)`＋`Sink::key`。golden gosec の 59 行と isolate gosec が一致 | S | —（golden case の g7xx/g710v/bad がそのまま使える） |
| 3 | taint/taint.go maxCallerEdges・isParameterTainted | behavior | 呼び出し元の上限を **32 → 1024** に。1024 を超えるときだけ caller の `Func.String()`→`Site.Pos()` で安定ソートしてから切る。CHA で呼び出し元が 33〜1024 本ある関数の引数 taint が新しく届く。実測なし（fixture で 33 本以上の caller を作る必要あり） | guff-style/src/gosec_taint.rs:115（`MAX_CALLER_EDGES = 32`）、:1356（`take`）、:543（順序のコメント） | **done (P10-gosec-g118-send)**：上限 1024、1024 超のときだけ `func_string`（`Func.String()`＝RelString(nil) の移植）→呼び出し位置で安定ソート。`edgesChecked` は引数を持つ edge だけ数える。golden `gosec-g118-send-callers` の wide40（caller 41 本）・wide1030m（tainted なメソッド `(*p.T).Zz` はソートで先頭＝報告）・wide1030z（`zTainted` は 1025 番目で切られる＝報告なし）が 2.16.0 と一致。fixture のメソッドが exported なのは、guff-ssa の method set が unexported メソッドを落とす既存の差（COMPAT-HARDENING 2026-12-11 の項）を避けるため。この差は golden `ssa-unexported-methodset` で解消済み | S | taint/analyzer_internal_test.go |
| 4 | taint/analyzer.go hasSinkCalls、taint/taint.go Result.Source 削除 | other | SrcFuncs に sink 呼び出しが 1 つも無ければ早く return する。結果は sink 呼び出し位置にしか出ないので出力は変わらない（性能だけ）。`Result.Source` の削除も内部だけ | — | not-applicable | S | taint/sink_precheck_test.go |
| 5 | analyzers/loginjection.go | behavior | G706 の sink を追加: `slog.{Info,Warn,Error,Debug}Context`（arg1）、`slog.Log`/`LogAttrs`（arg2）、`(*slog.Logger).{Info,Warn,Error,Debug}`（arg1）、`…Context`（arg2）、`Log`/`LogAttrs`（arg3）。2.15.0 1 件 / 2.16.0 5 件 / guff 1 件（文言は #2 の形） | guff-style/src/gosec_taint.rs:335-338（`log/slog` は package 関数 4 つだけ） | **done (P10-gosec-taint-sinks2)**：上流の sink 表を逐語で追加。golden `gosec-taint-sinks2` の G706 25 件が 2.16.0 と一致（method value・method expression（thunk。上流は Pkg が nil で照合しない。guff も合成関数を外した）・slog 以外の interface 経由の invoke は上流でも出ない） | S | testutils/g706_samples.go |
| 6 | analyzers/commandinjection.go | behavior | G702 の `exec.CommandContext` に `CheckArgs: [1, 2]`。ctx（arg0）経由の taint は見なくなる（`r.Context()` や `context.WithValue(…, r.FormValue(..))` を渡しただけでは出ない）。2.15.0 3 件 / 2.16.0 1 件 / guff 3 件 | guff-style/src/gosec_taint.rs:243（`Sink::func("os/exec", "CommandContext", &[])`） | **done (P10-gosec-taint-sinks2)**：`&[1, 2]`。golden `gosec-taint-sinks2` の G702 12 件が一致。ctx だけの taint は出ない。guff は可変長を詰めないので、可変長パラメータの index を「残り全部」と読む | S | testutils/g702_samples.go |
| 7 | analyzers/context_propagation.go isCancelCalled | behavior | G118: `cancels <- cancel`（`*ssa.Send` で X==cancel）を「受け手に渡した」として扱う＝報告しない。2.15.0 1 件 / 2.16.0 0 件 / guff 1 件 | guff-style/src/gosec_g118.rs:815-849（Store / MapUpdate は transfer 扱い。Send の腕が無い） | **done (P10-gosec-g118-send)**：`InstrData::Send(sd) if sd.x == current`。golden `gosec-g118-send-callers` の 10 形（send-only 引数・ローカル chan・`chan func()`（ChangeType）・`chan any`（MakeInterface）・closure 内・コピー経由は 0 件、ctx だけ送る・別の値を送る・`select` の send case（`*ssa.Select`）・struct に包んで送る、は報告）が 2.16.0 と一致 | S | testutils/g118_samples.go |
| 8 | analyzers/insecure_cookie.go cookieBoolValue | behavior | G124: `Secure`/`HttpOnly` に代入される値を `!` の連鎖越しに定数解決する（`t := true; c.Secure = !t` は SSA で `UnOp NOT (Const true)`）。2.15.0 2 件 / 2.16.0 1 件 / guff 2 件（`d.Secure = !f; d.HttpOnly = !f` の 1 件が消える）。guff は AST 近似なので、ローカルの定数代入を追う形で書く必要がある | guff-style/src/gosec.rs:2616（`"Secure"` の腕）、:2568（G124） | **done (P10-gosec-g124)**：`g124_bool_value`（go/types の定数→括弧→`!`→ローカルの到達定義）。到達定義は lift 後の SSA を AST で近似する `G124Writes`（直前の直線の書き込み、分岐・ループ内の書き込みは Phi＝不明、`&t`・closure・named result＋defer は lift されない＝不明）。不明な store は直前の判定を残し（literal が safe でも後続の既知の store は常に畳み込む）、`*http.Cookie` 引数は field store があるときだけ報告。既存差として名前付き定数（`Secure: T`）・`t := true; Secure: t` も 2.15.0 時点から guff だけが報告していた。golden `gosec-g124`（上流 samples 12 本＋自作 `g124_locals.go` 約 80 形、31 keys）が 2.16.0 と一致（2.15.0 は自作分 41 件 / 2.16.0 24 件）。残差: `goto` を含む関数は不明扱い（上流は lift して解く。報告が 1 件多くなる側） | S | testutils/g124_samples.go。後続 store は literal の SSA 値（lift されたローカルの単一到達定義＝literal かそのコピー）に乗るときだけ畳む（`cookieRoot`）。残差: Phi／load／値型変数の Alloc を root とする上流の報告（宣言位置・store 位置）は未移植 |
| 9 | analyzers/hardcoded_nonce.go | behavior | G407: (a) `complit` の配列リテラルを "by passing hardcoded array literal" で報告、(b) 丸ごと代入される前に使われた配列 Alloc（`var nonce [12]byte; gcm.Seal(nil, nonce[:], …)`）を "by passing a zeroed array" / "…an array modified with hardcoded values" で報告、(c) 名前付き結果の Store→Load の循環を visited で止める、(d) 使う側の call 自身（`ref == usage`）を動的な読み込みとして数えない。2.15.0 0 件 / 2.16.0 2 件 / guff 0 件 | guff-style/src/gosec_g407.rs:273（raise_issue。complit／配列 Alloc の腕が無い） | **done (P10-gosec-g407)**：(a)〜(d) を移植（`is_array_alloc`・`is_assigned_before`、`all_tainted_events_covered` の guard を visited に、`collect_covered_ranges` に `r != usage`）。v2.30.0 の g407_samples で増えた 18 本を s73〜s90 に取り込み、golden gosec-g407 は 57 keys で 2.16.0 と一致（旧バイナリは 8 件欠ける） | M | testutils/g407_samples.go |
| 10 | analyzers/slice_bounds.go、analyzers/util.go isSliceInsideBounds | behavior | G602 の大改修: (a) nil slice 定数への index を後回しにし、同じ `*ssa.Const` への `if len(c) == N` guard が 1 本だけで、then 側が dominate していれば消す、(b) `append` の静的な長さ（`staticAppendCallLen`／`staticAppendGrowth`）で index・slice を検査、(c) `len(s) > N` などの不等式 guard は、同じ slice・dominate する区間・最小長で検査してから消す（旧版は無条件に消していた）、(d) 等式 guard は then 側だけを信用する。2.15.0 4 件 / 2.16.0 3 件 / guff 4 件（nil guard と slice 等式の 2 件が消え、`append(b,1,2)` の後の `b[3]` が 1 件増える） | guff-style/src/gosec_g602.rs:113（collect_reports）、:537（suppress_via_ifs）、:588-650（process_suppress_block。`upperUnbounded`/`unbounded` で無条件 delete、`bounded` は両方の successor）、:858（is_slice_inside_bounds） | **done (P10-gosec-g602)**：(a)〜(d) を逐語で移植。append の長さは guff-ssa が可変長を詰めないので「非 spread は引数の数−1、spread の定数は 0」と読み、MakeSlice は go/ssa の `new([M]T)[:n]` として長さを出す。旧 guard の無条件削除に隠れていた `extractIntValueIndexAddr` の fallback（queue search）と `canNormalizeToBase` も移植（gin の `a[length-1]` はこれでしか出ない）。golden `gosec-g602`（上流 testutils 123 本＝68 件＋guff 固有の 33 形）が 2.16.0 と一致。OSS の gin 1・caddy 2 の allowlist 行を削除、nightly grafana の 5 件も 3 package で一致を確認 | L | testutils/g602_samples.go、analyzers/slice_bounds_test.go |
| 11 | analyzers/cors_bypass_pattern.go | behavior | G121: closure が捕まえた `*http.Request`（FreeVar、`**http.Request` も含む）も request source として扱う | —（guff は G121 を実装していない） | not-applicable | — | testutils/g121_samples.go |
| 12 | resolve.go TryResolve | behavior | `Info.Types[expr].Value != nil`（定数式）なら解決済みとする。他パッケージの定数（`os.DevNull`）、型付き定数の変換（`string(base)`）、括弧付き定数が対象。TryResolve を使う G107/G202/G204/G304 で報告が減る。fixture: G204 2.15.0 3 件 / 2.16.0 0 件 / guff 3 件、G202 2 / 0 / 2 | guff-style/src/gosec.rs:3136（try_resolve）、:1028（g202_try_resolve。定数式の腕が無い） | **done (P10-gosec-const)**：両 TryResolve の先頭（再帰の各段）で `Info.Types[expr].Value` を見る。golden `gosec-const-resolve` の G204 5 形・G202 3 形・G304 3 形が 2.16.0 と一致 | S | testutils/g204_samples.go、g202_samples.go |
| 13 | rules/bind.go | behavior | G102: 第 2 引数を `listenAddressValues` で解く（`Info.Types` の文字列定数／ident／括弧／`+` の左オペランド）。regex を `^(0\.0\.0\.0\|\[::\]\|:).*$` に（ドットを escape し、`[::]` を追加）。`"[::]:8080"`・`":"+port`・`("0.0.0.0:1")` が新たに出て、`"0a0b0c0:1"` は出なくなる。2.15.0 2 件 / 2.16.0 4 件 / guff 2 件 | guff-style/src/gosec.rs:1673-1676（bind_all_pattern。旧 regex）、:3595（check_g102_call）、:3636 | **done (P10-gosec-const2)**：regex を更新し、`g102_listen_address_values`（String 定数→ident の literal→括弧→`+` の左）。golden `gosec-const-resolve2` の G102 23 形（2.15.0 6 件 / 2.16.0 15 件）が一致 | S | testutils/g102_samples.go |
| 14 | rules/fileperms.go fileModeValue | behavior | G301/G302/G306/G307 の mode を `Info.Types` の整数定数で解く（名前付き定数・`0o600\|0o066`・`os.FileMode(0o777)`）。2.15.0 0 件 / 2.16.0 5 件 / guff 0 件 | guff-style/src/gosec.rs:4217-4260（G301/G302/G306）、:2071（is_os_mode_perm） | **done (P10-gosec-const)**：`file_mode_value`（Int かつ `Int64Val` が exact のときだけ。それ以外は GetInt）。golden `gosec-const-resolve` の G302 16 形・G301 5 形・G306 6 形（2.15.0 1 件 / 2.16.0 18 件）が一致。G307 は guff に rule 自体が無い（既存の DEFERRED） | S | testutils/g301_samples.go、g302_samples.go、g306_samples.go |
| 15 | rules/rsa.go rsaKeyBits | behavior | G403 の bits を整数定数で解く（`const bits = 1024`、`1<<10`）。2.15.0 1 件 / 2.16.0 3 件 / guff 1 件 | guff-style/src/gosec.rs:4268 | **done (P10-gosec-const2)**：`file_mode_value` と同じ形（Int かつ exact、それ以外は GetInt）。golden `gosec-const-resolve2` の G403 15 形（2.15.0 1 件 / 2.16.0 9 件。負数・rune 定数・`1024.0`・`math.MaxInt8`・`int(typed)` も出る）が一致 | S | —（rules_test.go） |
| 16 | rules/tempfiles.go tempPathValue | behavior | G303 のパスを文字列定数で解く（名前付き定数・`"/tmp/"+"x"`）。2.15.0 1 件 / 2.16.0 3 件 / guff 1 件 | guff-style/src/gosec.rs:2908（findTempDirArgs 相当）、:4283 | **done (P10-gosec-const2)**：先頭で String 定数を見る。`+` は `GetBinaryExprOperands(be)[0]`＝最左の非 BinaryExpr まで降りる（内側の和を定数として解かない。`"/tm"+"p/"+name` は出ない）。golden `gosec-const-resolve2` の G303 21 形（2.15.0 8 件 / 2.16.0 15 件）が一致 | S | testutils/g303_samples.go |
| 17 | rules/templates.go | behavior | G203 の「安全」を `*ast.BasicLit` から「`Info.Types` が定数」に広げる。名前付き定数・括弧付きリテラルは出なくなる。2.15.0 2 件 / 2.16.0 0 件 / guff 2 件 | guff-style/src/gosec.rs:4300 | **done (P10-gosec-const)**：`tv.Value == nil` の引数があれば報告。golden `gosec-const-resolve` の 6 形が一致 | S | testutils/g203_samples.go |
| 18 | rules/rand.go | behavior | G404 の対象から `math/rand.Shuffle` と `math/rand/v2.Shuffle` を外す。golden case で 1 行消える（ok.go:202）。fixture 2.15.0 2 件 / 2.16.0 1 件 / guff 2 件 | guff-style/src/gosec.rs:175、:191 | **done (P10-pin)** | S | testutils/g404_samples.go |
| 19 | rules/tls.go（assign の Match） | behavior | G402: 代入の左辺の型が `*tls.Config` でも elem を見る。さらに代入でも `checkVersion` を呼び（`resetVersion` を defer）、`MinVersion` の代入単独で "TLS MinVersion too low." が出る。golden case で +2 行（g402.go:73 の CipherSuites、ok.go:137 の InsecureSkipVerify）。fixture 2.15.0 0 件 / 2.16.0 3 件 / guff 0 件。golden の fixture コメント（g402.go:70、ok.go:135）は旧挙動を前提にしているので書き直しが要る | guff-style/src/gosec.rs:2521（check_g402_assign）、:2099/:2107（型名の判定） | **一部 done (P10-pin)**：pointer の elem を見る部分（golden gosec の 2 行と OSS caddy の 2 行）。代入での `checkVersion` は guff の G402 に MinVersion/MaxVersion の検査そのものが無い（既存の DEFERRED）ので未移植。fixture コメント（g402.go:70、ok.go:135）は書き直した | S | testutils/g402_samples.go |
| 20 | rules/slowloris.go | behavior | G112: (a) リテラルを束縛した変数／フィールド（`srv :=`、`a.srv =`、`var s = …`）に、リテラルより後ろで `ReadHeaderTimeout`/`ReadTimeout` が代入されていれば報告しない（ファイル単位の `slowlorisFileState`）、(b) 値が 0 以下の整数定数の timeout は「無い」扱い。2.15.0 2 件 / 2.16.0 1 件 / guff 2 件（後から代入する 2 件が消え、`ReadHeaderTimeout: 0` が 1 件増える） | guff-style/src/gosec.rs:2873（check_g112_composite） | **done (P10-gosec-g112)**：`composite_has_timeout_field` に `disablesTimeout`（`Info.Types` の Int 定数 `<= 0`）を足し、ファイル単位の `G112FileState`（`boundLits` を `{` の位置で、`timeoutAssigns` をオブジェクトで）を最初の http.Server literal で遅延構築。golden `gosec-g112`（上流 samples 18 本＋自作 `g112_forms.go`／`g112_otherfile.go`、39 keys）が 2.16.0 と一致 | M | testutils/g112_samples.go |
| 21 | analyzer.go ignores.add / get | behavior | 入れ子の `#nosec`: 旧版は内側の directive を外側の範囲に**合流**させていた（内側の `#nosec G306` が関数全体に効く）。新版は範囲ごとに持ち、重なる全範囲の suppression を合わせる。fixture（uniq-by-line false）2.15.0 4 件 / 2.16.0 6 件 / guff 6 件。**guff は既に 2.16.0 と一致**（2.15.0 とは食い違っていた） | guff-style/src/gosec.rs:2268（suppresses: 重なる範囲を any で見る） | already-matches | S | analyzer_ignores_internal_test.go |
| 22 | analyzer.go updateIgnores（コメントを位置順にソート） | other | suppression の justification の並び順だけ。golangci の text 出力に出ない | — | not-applicable | S | — |
| 23 | analyzer.go（packageFiles を abspath で join） | other | gosec CLI のパッケージ読み込み経路。golangci は pass.Files を渡すので通らない | — | not-applicable | S | — |
| 24 | autofix/*、cmd/gosec、report/sarif、report/html、action.yml、Makefile | other | AI autofix・CLI・SARIF/HTML 出力。golangci は使わない | — | not-applicable | — | — |
| 25 | go.mod（go 1.26.0、x/tools v0.52.0 など） | substrate | 依存の更新だけ。x/tools は別グループ | — | not-applicable | — | — |
| 26 | settings（golangci `GoSecSettings`、jsonschema） | config | golangci 側の settings キーは変化なし。jsonschema の includes/excludes 列挙に G125 が増えただけ。guff は `includes: [G125]` を黙って受け付ける（実測で G102 だけ残り、上流と同じ）。#1 を移植したら golden case の `includes` に G125 を足さないと 0 件のまま | guff-lint/src/settings.rs（gosec） | not-applicable | — | — |

###### github.com/OpenPeeDeeP/depguard/v2（v2.2.1 → v2.3.0：prefix list を圧縮 prefix tree に、$gostd を std の完全一致リストに）

depguard.go・settings.go・internal/utils/{prefix_tree,variables}.go と gobwas/glob v1.0.0 の glob.go・issues_test.go を読んだ。golangci の `pkg/golinters/depguard` と `DepGuardSettings` は変更なし（依存の bump だけ）。
実測は scratch module 4 つ（sort 順のバグ・既定ルール・空のエントリ・files glob 11 種）。golden case `depguard` は今回の差分に掛かる形を持っていない。

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 1 | settings.go importAllowed、internal/utils/prefix_tree.go（新規） | behavior | allow/deny の照合を「ソートして直前の 1 要素だけを見る `strInPrefixList`」から**圧縮 prefix tree の最長一致**に変える。`$` 終端は完全一致で長さ +1。旧版の「`.`/`/` を含まないエントリは `.` を含む import に当たらない」規則も消える。直る形: deny `[x, x/b/c]` で `x/y`・`xy` を取りこぼす（`x/b/c` が直前に来る）。変わる形: strict で allow `example` が `example.com/...` に当たるようになる。fixture 2.15.0 3 件 / 2.16.0 4 件 / guff 3 件（guff＝2.15.0） | guff-import/src/depguard.rs:66（prefix_match＝旧 strInPrefixList の逐語移植）、:126/:133（長さ）、:141（is_allowed） | **done (P10-depguard-core)**：`depguard.rs` に `CompressedPrefixTree` を逐語移植（`PrefixTree`、上流 prefix_tree_test.go の 63 scenario を単体テストに転記）し、`list.importAllowed` の 3 モードをそのまま写した。golangci が deny を map にするので同じ pkg は最後の desc、desc は `TrimSpace`。報告順も上流どおり import 外側・list 内側に直した（guff は rule 外側だった）。golden `depguard-v230-prefix-tree`（3 rule・12 keys、2.16.0 と一致、生出力の順序も一致） | S | internal/utils/prefix_tree_test.go、settings_test.go |
| 2 | internal/utils/variables.go gostdExpander | behavior | `$gostd` を「GOROOT/src 直下のディレクトリ名（prefix）」から「`packages.Load("std")` の各パッケージ `p$`（完全一致）」に変える。cmd・vendor・internal を除く。`GOROOT` が設定されていれば `buildutil.AllPackages` で列挙し、.go（_test 以外）を持つものだけ。既定ルール（allow `$gostd`）で、ドットの無い module の import（`module netx` の `netx/sub`）が旧版では `net` の prefix で通っていた。2.15.0 0 件 / 2.16.0 1 件 / guff 0 件 | guff-import/src/depguard.rs:28（gostd_prefixes: read_dir）、:48（find_goroot）、:97/:111（expand） | **done (P10-depguard-core)**：`GOROOT` 未設定なら `go list -e -find std`（`packages.Load(NeedName)` と同じ集合、build 不能な `syscall/js` などは入らない）、設定済みなら `$GOROOT/src` を `buildutil.allPackages` どおりに歩き非 test の .go を持つ dir。どちらも isStdPkg で cmd・vendor・internal を除き `p$`。golden `depguard-v230-gostd`（既定ルール、module `netx`、6 keys。2.15.0 は 1 件）。GOROOT を立てた run も 2.16.0 と一致 | S | internal/utils/variables_test.go |
| 3 | settings.go List.compile / compile | config | allow/deny の空文字エントリを compile エラーにし、エラーの頭に list 名を付ける（`main: allow contains an empty package`）。`allow: ["", "os"]` の実測: 2.15.0 は panic（index out of range [-1]、exit 3）、2.16.0 は "create analyzer" エラーで exit 3、guff は "0 issues." で exit 0。既存差: guff は不明な list-mode を黙って Original にする（上流はエラー）し、`strings.ToLower` もしないので `Strict` が Original になる | guff-import/src/options.rs:46-53（ListMode::parse）、guff-import/src/depguard.rs:255（effective_rules） | **done (P10-depguard-core)**：`ListMode::parse` を `strings.ToLower` 相当にし、不明値は `Unknown` で保持して `<v> is not a known list mode`。compile エラー（list mode・allow の空文字・deny の空文字・`must have an Allow and/or Deny package list`）を上流の順で集め、rule 名順に `<name>: ` を付けて改行で連結。run の冒頭で `level=error msg="[linters_context] create analyzer: …"` を出し、analyzer の `Run` が同じエラーで失敗して exit 3（cli_test でバイト一致、同じ cache で 2 回）。files の glob エラーは #4（P10-depguard-files で done） | S | settings_test.go |
| 4 | settings.go files（`glob.Compile(exp, '/')`）＋ gobwas/glob v0.2.3 → v1.0.0 | behavior | glob を全面的に書き直した版（`*glob.Pattern`）。issue #33/#41/#43/#50/#51 の修正（空の候補を含む `{…,}`、`?`/`[…]` の多バイト文字など）。files 11 パターンの実測: 2.15.0 9 件 / 2.16.0 10 件 / guff 6 件。2.16.0 で増えたのは `{**/,}use/use.go`。guff は既存差として `**/u?e/*.go`・`**/use/u[s]e.go`・`{,**/}use/*.go`・`**/{use,x}/*.go` を落とし、`*.go`（絶対パスに対して `*` は `/` を越えない）を拾う | guff-import/src/depguard.rs:188（file_matches）、:217（path_glob_match: 近似）。v0.2.3 の逐語移植が guff-style/src/gobwas_glob.rs にある（protogetter 用） | **done (P10-depguard-files)**：core glob #4 と同じ PR | M | gobwas/glob の glob_test.go・issues_test.go |
| 5 | depguard.go（`interface{}`→`any`）、cmd/depguard/main.go | other | 型名の置き換えと CLI だけ | — | not-applicable | — | — |
| 6 | go.mod（go 1.26.0、gobwas/glob v1.0.0、x/tools v0.52.0、yaml の module path） | substrate | 依存の更新。glob の影響は #4 | — | not-applicable | — | — |
| 7 | settings（`List` の listMode/files/allow/deny、golangci `DepGuardSettings`） | config | キーの追加・削除なし | guff-import/src/options.rs:10-60 | not-applicable | — | — |

###### github.com/breml/errchkjson（v0.4.1 → v0.5.0：走査・型判定の全面書き直しと encoding/json/v2 対応）

errchkjson.go は 348 → 2261 行の書き直し。run・handleJSONMarshal・jsonFuncs・struct tag／version の検査部を読んだ。golangci の wrapper と `ErrChkJSONSettings`（check-error-free-encoding / report-no-exported）は変更なし。
実測は上流 testdata を 3 つの module に置いた: standard+loop+jsonv2（check-error-free-encoding: true）、nosafe+jsonv2nosafe（false＝golangci 既定）、noexport+jsonv2noexport（report-no-exported: true）。**2.15.0 は standard と loop で stack overflow で落ちる**（v0.4.1 が再帰型で無限再帰する）。go1.27 では `encoding/json/v2` が既定で使える（GOEXPERIMENT jsonv2 が既定で有効）。

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 1 | errchkjson.go run / inspect / inspectAssignment / jsonFuncCall | behavior | 走査の書き直し。旧版は CallExpr を見たら（`return` 以外）blank 扱いで止めていた。新版: ExprStmt/defer/go は blank、それ以外の位置の呼び出し（関数の引数、比較、composite の要素）は「error を使っている」として safe 報告をしない、return の中でも func literal と入れ子の呼び出しは見る、`var x, err = json.Marshal(v)`（ValueSpec。v1 の Marshal/MarshalIndent は互換のため safe 報告しない）、多値代入 `n, err := 0, json.MarshalWrite(w, v)`、型変換 `error(enc.Encode(v))` を剥がす、method expression `(*json.Encoder).Encode(enc, v)`（argIdx+1）。standard の差の一部（2.16.0 にだけ "checked but passed argument is safe" 10 件、guff にだけ 24 件など） | guff-error/src/errchkjson.rs:423（run）、:393（inspect_args）、:296（evaluate_error_target） | **done（P10-errchkjson-traversal）**：`Inspector`（inspect／inspectAssignment／inspectJSONCall／inspectCall／inspectExprs）と `json_func_call`（型変換を剥がす、method expression は arg_idx+1 と tuple 展開）を v1 の 3 関数について移植。golden `errchkjson`（traversal/traversal.go を追加）・`errchkjson-check-error-free` が 2.16.0 と一致。上流 testdata（2.16.0 との差、gcl-only/guff-only）: standard 89/60 → 64/48、nosafe 10/9 → 8/7。残りは #2・#3 の型判定 | M | testdata/src/standard/a.go、nosafe/a.go |
| 2 | errchkjson.go jsonSafeArg / jsonSafe（型判定） | behavior | 型判定の書き直し。再帰型は "unsafe recursive type `T` found"（旧版は stack overflow）、float は unsafe、pointer receiver の Marshaler、unsupported の格下げ（"Error return value … is not checked: unsupported type …"）、map key の分類。**#2 で一緒に直す既存差**: guff の `peel_pointer` は alias を解いてから pointer を剥がすが、上流の `t.(*types.Pointer)` は解かない（`type P = *T` の引数で isPtr が食い違う。addr／pointer receiver の判定を移植すると効く）。noExported の 2 段目（jsonSafeArg の full pass が昇格フィールドの型で err を置き換える）もここ。loop: 2.15.0 落ちる / 2.16.0 1 件 / guff 0 件。nosafe（golangci 既定）: 2.15.0 115 件 / 2.16.0 120 件 / guff 115 件（`pointerReceiver` の 2 行は guff が既に 2.16.0 と同じ文言） | guff-error/src/errchkjson.rs（json_safe_arg／json_safe／json_safe_struct／TypeCtx） | **done（P10-errchkjson-types）**：encoding/json（v1）側の `jsonSafeArg`（compat の 1 段目と full の 2 段目）・`jsonSafe`（inProgress／results の memo、addr、pointer receiver、長さ 0 の配列、`combineErrors`）・`jsonSafeStruct`（versions ごとの rejected と demoted）・`jsonSafeMapKey`・`implementsMarshaler`（4 interface をシグネチャまで照合。AppendText・MarshalJSONTo を含む）を移植。`t.(*types.Pointer)` は alias を解かない（`peel_pointer` を廃止）。struct の field 収集は #3 の v1 分（collectFieldsV1）も同じ PR。上流 testdata（2.16.0 との差、gcl-only/guff-only）: standard＋loop（check-error-free）64/48 → **0/0**、nosafe（既定）0/0、noexport（report-no-exported）4/3 → **0/0**。golden: `errchkjson` に types.go（alias・シグネチャ違い・map key・再帰）と上流 nosafe、`-check-error-free` に上流 standard＋loop、`-report-no-exported{,-uniq}` に上流 noexport | M | testdata/src/loop/a.go、nosafe/v1.go、standard/a.go |
| 3 | errchkjson.go struct field / tag の検査（goVersions go126/go127、versionsV1） | behavior | struct tag option（`string`・`format`・`inline`・`unknown`・`embed`・`case` など）、JSON object 名（`-`、不正な UTF-8、引用符）、埋め込みフィールド、タグ付き非公開フィールドを、v2 の 2 版（Go 1.26 の GOEXPERIMENT 版と 1.27 版）について検査する。encoding/json（v1）も 1.27 で v2 の上に載るので対象（versionsV1）。新文言 "unsafe struct tag option `o` on field `f` found"、"unsupported JSON object name …"、"unsupported embedded field …" など。standard: 2.15.0 落ちる / 2.16.0 279 件 / guff 250 件（2.16.0 にだけ 89 件・guff にだけ 60 件。うち struct tag option 10 件・unsafe type 31 件・unsupported 29 件） | guff-error/src/errchkjson.rs（collect_fields_v1／new_field_v1／parse_json_tag_v1／format_option_error_v1） | **v1 分 done（P10-errchkjson-types）**：encoding/json の 3 版（legacy・Go 1.26 jsonv2・Go 1.27）の field 収集（BFS の昇格、dominantFields、`inline`／`unknown`／`embed`、非公開型の埋め込み、fallback）と `format` option のエラーを #2 と同じ PR で移植（standard/fields.go が 2.16.0 と一致）。**残り**は encoding/json/v2 の呼び出しにだけ効く `jsonSafeStructV2`・`checkJSONTagV2`・`collectFieldsV2`（v2 の struct tag 文言）で、#4 と一緒に移す | L | testdata/src/standard/fields.go、standard/a.go |
| 4 | errchkjson.go jsonFuncs（encoding/json/v2）、safeConstantArgV2、demoteUnsupported | new-option | `encoding/json/v2.Marshal`・`MarshalWrite`（argIdx 1、常に omit-safe）・`MarshalEncode`（jsontext.Encoder の option があるので unsupported を unsafe に格下げ）を対象に追加。option を渡す呼び出しは "options passed, safety of the encoding can not be determined"。jsonv2（check true）: 2.15.0 20 件（v1 の呼び出しだけ）/ 2.16.0 389 件 / guff 18 件。jsonv2nosafe: 0 / 4 / 0 | guff-error/src/errchkjson.rs:384（marshal_fn_name: v1 の 3 関数だけ） | needs-port | L | testdata/src/jsonv2/a.go、jsonv2nosafe/a.go |
| 5 | errchkjson.go handleJSONMarshal（noExported） | behavior | report-no-exported の報告を型判定の err から切り離す（"Error argument passed to … does not contain any exported field" は err と独立に出す）。v2 では "unsupported struct `T` without exported fields found"。noexport: 2.15.0 17 件 / 2.16.0 24 件 / guff 12 件。**既存差**: guff は 2.15.0 の "…is not checked: struct does not export any field" 5 行を出していない | guff-error/src/errchkjson.rs:311（handle_json_marshal） | **done（P10-errchkjson-traversal）**：NoExported を err として残し、未検査なら "…is not checked: struct does not export any field" も出す（既存差の 5 行）。golden `errchkjson-report-no-exported`（uniq-by-line: false）・`-uniq`（既定）が一致。noexport（report-no-exported＋check-error-free）: gcl-only/guff-only 5/0 → 4/3。残る 3+3 行は同じ位置の 2 件目の文言の差で、上流は 2 段目の検査（jsonSafeArg の full pass）が昇格フィールドの float64・再帰型を見つけて err を置き換える＝#2 の範囲。既定の uniq-by-line では 1 件目しか残らず 13 行とも一致 | S | testdata/src/noexport/a.go、jsonv2noexport/a.go |
| 6 | settings（golangci `ErrChkJSONSettings`、analyzer flags） | config | キーの増減なし（omit-safe / report-no-exported の 2 flag のまま）。guff は 2 キーとも読む（実測: check-error-free-encoding と report-no-exported で guff の出力が変わる） | guff-error/src/errchkjson.rs:30-60（options） | already-matches | — | — |
| 7 | go.mod、errchkjson_internal_test.go ほか test | substrate | 依存の更新と test だけ | — | not-applicable | — | — |

###### 集計（linters-b）

| module | needs-port | already-matches | not-applicable | unsure |
|---|---|---|---|---|
| gosec | 18 | 1 | 7 | 0 |
| depguard | 4 | 0 | 3 | 0 |
| errchkjson | 5 | 1 | 1 | 0 |
| 計 | 27 | 2 | 11 | 0 |

needs-port の推奨 PR 順（1 PR で閉じられる大きさ）:
1. gosec 文言と軽い差分を 1 PR: taint の `: <sink>`（#2）、G706 slog（#5）、CommandContext（#6）、G404 Shuffle（#18）、caller 上限（#3）、G118 Send（#7）。golden の 59 行がこれで揃う。
2. gosec の「定数は go/types で解く」を 1 PR: TryResolve（#12）、G102（#13）、fileperms（#14）、G403（#15）、G303（#16）、G203（#17）。続けて G125（#1。golden の includes に追加）と G402（#19）、G112（#20）、G124（#8）。
3. depguard を 1 PR: prefix tree（#1）、`$gostd`（#2）、空エントリ・list-mode のエラー（#3）。次に gobwas_glob を v1.0.0 に上げて depguard の files で共有する（#4）。
4. G407（#9）を 1 PR、G602（#10）を 1 PR。errchkjson は 3 PR: 走査＋noExported（#1・#5。**done：P10-errchkjson-traversal**）→ 型判定・再帰（#2 と #3 の v1 分。**done：P10-errchkjson-types**）→ json/v2（#4 と #3 の v2 分）。


### 3.4 linters-c

##### linters-c（小さい bug-fix 版：errorlint・protogetter・usetesting・funcorder・recvcheck・bodyclose・loggercheck・canonicalheader）

凡例は PHASE9-LEDGER と同じ。「guff の場所」は `crates/` を省略。読み取り専用で作成（guff は編集・ビルドしていない）。
fixture は scratch モジュール（`go 1.27`、go1.27.1）に上流 testdata（新版で足されたもの）と自作の形を置き、2.15.0 / 2.16.0 / guff（target/release）に `max-same-issues: 0`・`exclusions.generated: disable` で当てた。
1 回目は ./... で回したところ、2.15.0 は errl4 で buildssa が panic（下の #8）、両 golangci は ut2 の compile error で全体が落ちたので、件数はすべてパッケージ単位の run で取った。
golangci 側の `pkg/config/linters_settings.go` の差分（`exhaustive` の 3 キーだけ）と `pkg/golinters/*` の差分（canonicalheader の import 名だけ）も確認した。

###### codeberg.org/polyfloyd/go-errorlint（v1.9.0 → v1.9.1：allow-list を analyzer ごとに持つ・型情報で追跡・fix の作り直し）

errorlint/{allowed,analysis,options,lint,astclone}.go の差分を読み、guff-error/src/errorlint.rs と突き合わせた。fix の差は 3 バイナリで `--fix` をかけたファイルを diff して見た。

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 1 | errorlint/allowed.go defaultAllowedErrors | behavior | 既定の allow-list に `io.EOF` ×3 を追加：`(*encoding/json/jsontext.Decoder).ReadToken`・`.ReadValue`・`encoding/json/v2.UnmarshalDecode`。これらの戻り値との `err == io.EOF` は報告しなくなる。2.15.0 3 件 / 2.16.0 0 件 / guff 3 件（testdata の `// reported` コメントは古い。コードを信じた） | guff-error/src/errorlint.rs:87-88（json v1 の 2 行で止まっている） | done | S | errorlint/testdata/src/issues/codeberg-117.go |
| 2 | errorlint/allowed.go assigningCallExprs | behavior | 入口の `subject.Obj == nil` で打ち切る判定を `TypesInfo.ObjectOf(subject).(*types.Var)` に変更。**同じパッケージの別ファイルで宣言された package 変数も代入元を追うようになる**。allow-list の関数からしか代入されていなければ報告しない。2.15.0 2 件 / 2.16.0 1 件 / guff 2 件（use.go:15 が余分） | guff-error/src/errorlint.rs:225-260（`has_parser_obj` が go/parser のファイル単位の解決を再現している＝v1.9.0 の挙動。これを消して「Var のときだけ」に置き換える。Var 以外は追わない点も合わせる） | done | S | errorlint/testdata/src/allowedcrossfile/{decl,use}.go |
| 3 | errorlint/allowed.go assigningCallExprs（RHS が Ident の枝） | behavior | `assignT.Obj == subject.Obj` を `ObjectOf(assignT) == sobj` に変更（オブジェクトで比べる） | guff-error/src/errorlint.rs:272（既に `object_of(pass, next) != Some(obj)`） | already-matches | S | — |
| 4 | errorlint/{analysis,options,allowed}.go config 化 | config | グローバル変数を analyzer ごとの `config` と `allowList` に移した。flag 登録を option 適用の前にした（v1.9.0 は flag 登録で option の値が既定値に戻っていた）。golangci は 4 つの bool を `WithConfig` で flag として渡し、allow-list は option で渡すので、v1.9.0 の上書きは golangci からは見えなかった。settings キーにも変更なし | guff-lint/src/settings.rs（errorlint の 4 bool と allowed-errors / allowed-errors-wildcard） | not-applicable | S | errorlint/testdata/src/options/isolation/isolation.go（analyzer 間の分離。golangci は analyzer を 1 つしか作らない） |
| 5 | errorlint/lint.go LintErrorComparisons ＋ isPackageLevelVar | behavior | 両辺が error のとき、**左辺だけが package 変数**（`io.EOF == err`・`ErrSentinel == err`）なら fix を `errors.Is(err, io.EOF)` の順にする。診断の位置と文言は同じで、fix だけが変わる。`--fix` の差は 2 箇所（2.16.0 は `errors.Is(err, ErrSentinel)`、guff と 2.15.0 は `errors.Is(ErrSentinel, err)`） | guff-error/src/errorlint.rs:494（`is_error_type` で振り分けるだけ） | done | S | errorlint/testdata/src/errorcompare/errorcompare.go{,.golden}（CompareReversed / CompareReversedQualified） |
| 6 | errorlint/lint.go isErrorsIsMethod | behavior | `Is` メソッドかどうかを AST の FieldList ではなく `types.Signature` で判定する。(a) 結果が無い `func (T) Is(err error)` は v1.9.0 では `Results.List` の nil 参照で **panic** し、errorlint がそのパッケージで全滅していた。(b) `Is(a, b error) bool` は field 1 個・名前 2 個なので v1.9.0 は Is メソッド扱いで黙っていたが、v1.9.1 は引数 2 個として報告する。2.15.0 は panic で 0 件 / 2.16.0 2 件 / guff 1 件（(a) は一致。(b) の is.go:21 を落とす） | guff-error/src/errorlint.rs:393-420（`params.list.len() != 1` は field の数。名前の数ではない。results も同じ） | done | S | errorlint/testdata/src/errorsis/errorsis.go（IsNoResult / IsTwoParams） |
| 7 | errorlint/lint.go LintErrorTypeAssertions（if-init の fix） | behavior | `if x, ok := err.(*T); <cond> {` の fix を、if の頭全体の書き換え（`x := &T{}\nif errors.As(err, &x)`。複合条件と else-if を壊していた）から、**型 assertion だけを `errors.AsType[*T](err)` に置き換える形**に変更。fix の message も `Use errors.AsType() for type assertions on errors` に変わった。Go バージョンでの gate は無い。`--fix` 後の差は 2 箇所（ok && 条件付き・else if） | guff-error/src/errorlint.rs `type_assert_fix`（型 assertion の範囲だけを `errors.AsType[T](x)` に置き換える。fix 4 case の差は type switch #8 と値 switch だけになった。golden `errorlint` に v191/assert.go の 8 形） | done | S | errorlint/testdata/src/errorassert/errorassert.go{,.golden}（TypeAssertionIfInitCompoundCondition / TypeAssertionElseIf） |
| 8 | errorlint/lint.go LintErrorTypeAssertions（type switch の fix）＋ astclone.go | behavior | type switch の fix で case 本体の変数名を変えるとき、v1.9.0 は**共有 AST の Ident.Name を書き換えていた**（名前で照合したので `errHolder{e: e}` のフィールド名や `h.e` も変わる）。v1.9.1 は `Info.Implicits[clause]` のオブジェクトで照合し、`cloneStmts` で作ったコピーの上で変える。実測：2.15.0 では同じパッケージの **buildssa が panic し、bodyclose など SSA 系 linter がそのパッケージで全滅**（rc=1）。fix は `errHolder{e1: e1}`/`h.e1` に壊れる。2.16.0 は `errHolder{e: e1}`/`h.e`。**guff は type switch に fix を出していない**（診断 5 件は 3 者で一致。`--fix` で guff だけ switch が残る） | guff-error/src/errorlint_switch_fix.rs `type_switch_fix`（空の FileSet で printer に掛ける。case 本体はコピーし、`Info.Implicits[clause]` の object を使う ident だけ改名。値 switch の `errors.Is` fix も同時に移植。golden `errorlint` に v191/switch.go（13 形）・switchnested.go（重なる fix でファイルごと skip）。fix 4 case が 2.16.0 とバイト一致し、pending 4 本を削除） | done | M（v1.9.1 の fix 生成を移植。`{ var e *T; var e1 *U; switch { case errors.As(...) } }` を printer で書く） | errorlint/testdata/src/errorassert/errorassert.go{,.golden}（TypeSwitchWithAssignmentFieldName） |

###### github.com/timakin/bodyclose（857993a → 8bb60b1：HEAD は対象外・gzip.NewReader を消費とみなす）

passes/bodyclose/bodyclose.go の差分を読み、PR #213 の SSA 逐語移植（guff-context/src/bodyclose.rs）と突き合わせた。**新版の差分はどちらも移植に入っていない**。

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 9 | passes/bodyclose/bodyclose.go isHeadCall（isopen と getReqCall の 2 箇所） | behavior | static callee が `net/http.Head`、または受け手が `http.Client`／`*http.Client` の `Head` なら、その呼び出しを response の生成元として扱わない（HEAD の body は空）。埋め込み（`CustomClient{*http.Client}` の `cc.Head`）と `http.DefaultClient.Head` も外れる。**method value `head := client.Head; head(u)` は `$bound` wrapper の `Pkg == nil` で外れず、報告が残る**（自作の形を 2.16.0 で確かめた）。既定：2.15.0 14 件 / 2.16.0 3 件 / guff 14 件。check-consumption: true：15 / 3 / 15 | guff-context/src/bodyclose.rs:131（req_call）、413（isopen）。guff-ssa は依存関数の `pkg` を空にするので、package は callee の object の pkg path で見る（289-296 の consumption と同じやり方）。`$bound`/`$thunk` を除く条件は 309-340 の httptest 例外を参考にする | done（P10-bodyclose-head。`req_call` に `is_head_call`（上流の 2 箇所は、`isopen` が `getReqCall` の唯一の呼び出し元なので 1 箇所で同じ）。golden bodyclose-upstream に issue78.go、bodyclose に head.go（method value／method expression／非 Client／自前 `Head` は報告、`h := http.Head` と値埋め込みは外れる、5 keys）。2.16.0 と完全一致） | S | passes/bodyclose/testdata/src/a/issue78.go |
| 10 | passes/bodyclose/bodyclose.go isConsumptionFunction | behavior | `compress/gzip.NewReader(resp.Body)` を消費とみなす（check-consumption: true のときだけ効く）。2.15.0 1 件 / 2.16.0 0 件 / guff 1 件 | guff-context/src/bodyclose.rs:300-305（`matches!` に gzip が無い） | done（P10-bodyclose-head。golden bodyclose-upstream-consumption を 8bb60b19bea4 に更新、7 keys で 2.16.0 と一致） | S | passes/bodyclose/testdata/src/consumption/consumption.go（consumedWithGzipReader） |
| 11 | passes/bodyclose/bodyclose.go calledInFunc の switch→if-continue、getResVal の不要な型 assertion 削除 | other | 書き換えだけで挙動は同じ（元の switch も FieldAddr の case しか無かった） | — | not-applicable | S | — |

###### github.com/manuelarte/funcorder（0.6.0 → 0.6.1）

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 12 | internal/struct_constructor.go NewStructConstructor | behavior | constructor 判定の長さ条件を `len(name) > len(prefix)` から `>=` に変更。**`New()`・`Must()` という名前だけの関数も constructor になる**（struct 宣言より前にあれば報告）。2.15.0 2 件 / 2.16.0 4 件 / guff 2 件 | guff-style/src/funcorder.rs:61-63（`fd.name.name.len() > p.len()`） | done（P10-funcorder-recvcheck。`>=` に。golden funcorder-bare-ctor（5 keys）は 2.16.0 と完全一致） | S | analyzer/testdata/src/constructor-check/different-constructors-reported.go |

###### github.com/raeperd/recvcheck（0.3.1 → 0.3.2）

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 13 | analyzer.go NewAnalyzer（built-in の除外） | behavior | 既定の除外に `*.UnmarshalJSONFrom`（encoding/json/v2）を追加（`MarshalJSONTo` は足されていない）。値レシーバの `MarshalJSONTo` とポインタレシーバの `UnmarshalJSONFrom` だけを持つ型は報告しなくなる。2.15.0 1 件 / 2.16.0 0 件 / guff 1 件。`disable-builtin: true` のときは引き続き報告する | guff-style/src/recvcheck.rs:25-32（BUILTIN_EXCLUSIONS。上の doc comment も更新する） | done（P10-funcorder-recvcheck。golden recvcheck-jsonfrom（2 keys）／-disable（4 keys）は 2.16.0 と完全一致） | S | testdata/src/builtinmethods/json.go、testdata/src/disablebuiltin/json.go |

###### github.com/ldez/usetesting（0.5.0 → 0.5.1）

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 14 | usetesting.go checkFunc | behavior | 本体の無い関数（`//go:linkname` で宣言した test 関数など）では `ast.Inspect(nil)` の前に戻る。v0.5.0 は nil 参照で **panic** し、usetesting がそのパッケージで全滅していた。linkname の testdata：2.15.0 panic（rc=3）0 件 / 2.16.0 1 件 / guff 1 件 | guff-style/src/usetesting.rs:255（`fd.body.as_ref()` が None なら飛ばす） | already-matches | S | testdata/src/bodyless/linkname/bodyless_test.go |
| 15 | report.go | other | `[]byte(fmt.Sprintf(...))` を `fmt.Appendf` にしただけ | — | not-applicable | S | — |
| 16 | （差分の外：testdata/src/bodyless/typecheck を当てて見つかった） | substrate | linkname 無しの bodyless 関数があると、両 golangci は compiler の `missing function body (typecheck)`（＋`# example.com/m/ut2 [..test]` 行）だけを出して linter を走らせない。guff は typecheck を出さず usetesting 1 件を出す。go/types はこのエラーを出さない（generic の場合だけ）。`//go:debug` と同じ「go list の compile error」系と思われる。2.15.0・2.16.0 で同じなので版の差ではない | guff の typecheck／go list の build error 経路（今回は特定していない） | unsure | M | testdata/src/bodyless/typecheck/bodyless_test.go |

###### github.com/timonwong/loggercheck（0.13.0 → 0.13.1）

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 17 | loggercheck.go processConfig → loadConfig（sync.Once） | other | v0.13.0 は package ごとに processConfig を走らせ、custom rules を `rulesetList` に足し続けていた。並行実行だと古い slice を新しい index で引いて panic しうる。照合は先頭一致で返るので、重複しても findings は変わらない。v0.13.1 は 1 回だけ処理する | guff-style/src/loggercheck.rs:45（static rules は OnceLock。custom rules は run ごとに組み立てるので肥大も競合も無い） | not-applicable | S | loggercheck_internal_test.go（TestLoadConfigOnce） |

###### github.com/ghostiam/protogetter（1.0.1 → 1.0.2）

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 18 | protogetter.go（skip-files）＋ go.mod の gobwas/glob v0.2.3 → v1.0.0 | substrate | コードの差は型名（`glob.Glob` → `*glob.Pattern`）だけ。`glob.Compile(s)` は区切り文字なしのまま。ただし gobwas/glob v1.0.0 は matcher を全面的に書き直している（diffs/github.com_gobwas_glob.diff、約 1 万行）ので、`skip-files` の照合結果は glob 側の差しだいで変わりうる。照合結果は実測していない（proto 生成型が要る）。ただし drift で、golden `protogetter-settings-scalar` の `skip-files: "…,{brace,curly}s.go"`（golangci が `,` で分けた `{brace`）を **2.16.0 は config ごと拒否する**ことが分かった（core glob #1 の閉じていない `{`）。gobwas/glob の担当グループの結論に従う | guff-style/src/protogetter.rs:91-105、guff-style/src/gobwas_glob.rs | unsure（P10-pin：golden `protogetter-settings-scalar` の config を `"skip_*.go,braces.go"` に変えた。分割そのものは測り続ける。`{` を含む scalar は 2.16.0 では config エラーなので、core glob #1 を移植したら reject case にする） | S（glob 側が直れば追加作業なし） | — |

###### canonicalheader（golangci/canonicalheader fork e18e5c5 → lasiar/canonicalheader v1.1.3）

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 19 | module path の変更（golangci-lint pkg/golinters/canonicalheader の import も） | other | fork から本家に戻した。**analyzer.go・configure.go などのコードは fork と同じ**（diff 無し）。差分は test・testdata・go.mod・cmd の import だけ | guff-style/src/canonicalheader.rs | not-applicable | S | — |
| 20 | analyzer.go run の `*types.Var` の枝（版の差ではない。新しい testdata で見つかった既存の差） | behavior | `get := h.Get; get("X-HEADER")` の形：`ident.Obj.Decl` の AssignStmt から同じ名前の LHS に対応する RHS の SelectorExpr を探し、`sel.X` の Ident の型が http.Header なら報告する。**guff は `call.fun` が SelectorExpr の形しか見ず、この形を落とす**。generic.go：2.15.0 4 / 2.16.0 4 / guff 3（38 行 `headerGet(...)`）。responsewriter.go：7 / 7 / 6（17 行 `get(...)`）。`ident.Obj` は go/parser のファイル単位の解決なので、`var get = h.Get`（ValueSpec）や別ファイルの宣言は対象外。errorlint の `has_parser_obj` と同じ再現が要る | guff-style/src/canonicalheader.rs（assigned_header_method） | done | S | testdata/src/generic/generic.go、testdata/src/responsewriter/responsewriter.go、analyzer_test.go TestAnalyzerMissingAssignedSelector |

###### グループ共通

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 21 | golangci-lint pkg/config/linters_settings.go | config | このグループの linter（errorlint・bodyclose・funcorder・recvcheck・usetesting・loggercheck・protogetter・canonicalheader）には、新しい settings キーも mapstructure タグの変更も無い（今回の差分は exhaustive の 3 キーだけ）。pkg/golinters 側の変更も canonicalheader の import 名だけ。guff が黙って捨てる新キーは無い | guff-lint/src/settings.rs | not-applicable | S | — |

###### 集計（linters-c）

| status | 行数 |
|---|---|
| needs-port | 11（#1 #2 #5 #6 #7 #8 #9 #10 #12 #13 #20） |
| already-matches | 2（#3 #14） |
| not-applicable | 6（#4 #11 #15 #17 #19 #21） |
| unsure | 2（#16 #18） |

###### needs-port の推奨 PR 順

1. **done（P10-errorlint-cmp）** errorlint の比較判定：#1（allow-list 3 行）＋#2（`has_parser_obj` を外して `*types.Var` で判定）＋#6（Is メソッドを Signature で判定）＋#5（fix の引数順）。errorcompare・errorsis・allowedcrossfile・codeberg-117 を golden case に入れる。
2. bodyclose：#9（isHeadCall。method value の `$bound` は外さない）＋#10（gzip）。issue78.go と consumption.go を golden case に入れる。
3. funcorder #12 ＋ recvcheck #13（どちらも 1 行の修正と testdata）。
4. errorlint の fix：#7（errors.AsType）＋#8（type switch の fix を新しく移植。Implicits で照合し、元の AST は変えない）。fix のベースラインも撮り直す。
5. canonicalheader #20（method value。parser の Obj の再現には、#2 で errorlint から外す `has_parser_obj` を共通ヘルパに移して使う）。


### 3.5 xtools

###### golang.org/x/tools（v0.52.0 → v0.53.0：type set API の置き換えと modernize・nilness・printf の挙動修正）

`diffs/golang.org_x_tools.diff` の非テストファイル 82 本を全部読み、golangci-lint v2.16.0 が使う範囲（pkg/golinters/govet の allAnalyzers、modernize.Suite、go/ssa・go/packages・gcimporter・typesinternal 等の基盤）だけを行にした。gopls・cmd・unitchecker 系は末尾の not-applicable 1 行にまとめた。
挙動差が疑わしい行は v0.53.0 の testdata（modernize の 9 dir 32 ファイル、nilness d、tests a/go118_test.go、printf issue77638）を scratch モジュールに置き、2.15.0 / 2.16.0 / guff（target/release/guff）で `--max-same-issues=0` を付けて測った。件数は sort 後の行数。
govet・modernize・unparam の settings キー、analyzer の flag、modernize.Suite の構成は 2.15.0 から変わっていない（#36）。
「guff の場所」は `crates/` を省略。読み取り専用で作成（guff は編集していない）。

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| 1 | internal/typeparams/typeset.go（新設 TypeSetOf）、coretype.go・normalize.go・free.go（NormalTerms/StructuralTerms/InterfaceTermSet 削除）、passes/{composite,copylock,shift,printf/types.go}、internal/analysis/intconv、go/types/typeutil/map.go | substrate | `NormalTerms(T)`（err あり）を `TypeSetOf(T)`（失敗しない。ill-formed は Unrestricted）に置き換えた。well-typed なコードでは composite・copylock・shift・stringintconv・CoreType の結果は同じ。違いは ill-typed／term が 100 を超える場合だけ（printf types.go は旧 `return true`→新 `return false`）。golangci は ill-typed なパッケージを解析しないので、見える差はない。typeutil の変更は hash だけ | guff-types/src/typeset.rs:185,391（MAX_TERM_COUNT）、guff-govet/src/printf_types.rs:120-160 | already-matches（実測: 下の各行の fixture で composite/copylock/shift の差 0） | S | internal/typeparams/typeset_test.go |
| 2 | go/analysis/passes/printf/printf.go propagate | behavior | fmt.Errorf と fmt.Sprintf の両方に転送する wrapper は、呼び出し順に関係なく Errorf 扱いになる（`%w` を受け付ける）。v0.52 では最後に見た呼び出しの kind で決まっていた。2.15.0 5 件 / 2.16.0 3 件 / guff 5 件（`Errorf`・`Wrap` の "does not support error-wrapping directive %w" 2 件が guff にだけ残る） | guff-govet/src/printf_wrappers.rs:713-741（propagate に `kind==Printf && 既存==Errorf → Errorf` が無い） | **done (P10-govet-v053-small)**：propagate で `kind==Printf` かつ既存が Errorf なら Errorf。golden `govet-printf-errorf-v053`（issue77638＋自前 5 形）6 keys 一致 | S | printf/testdata/src/issue77638/issue77638.go |
| 3 | go/analysis/passes/nilness/nilness.go IndexAddr | behavior / message | CoreType の代わりに type set の全 term を見る。*array と slice が混在する型パラメータ（`P *[4]int \| []int`）は新しい文言 "nil dereference in index operation"。*array 同士で underlying が違う場合（`*[4]int \| *myArray`）は "nil dereference in array index operation"。2.15.0 0 件 / 2.16.0 2 件 / guff 0 件（d.go:61, 68） | guff-govet/src/nilness.rs:309-326（IndexAddr）、:881（index_core）、:935 core_class | **done (P10-govet-v053-small)**：`index_kinds`（TypeSetOf の underlying を ptrs/slices で数える）。golden `govet-nilness-typeset`（v0.53 の d.go＋自前 22 形）20 keys 一致。term set は go/types の type set ではなく x/tools の computeTermSet（comparable で term を落とさない）＝`guff_types::typeset::typeparams_type_set_of` | S | nilness/testdata/src/d/d.go:57-75 |
| 4 | nilness.go isNillable | behavior | (a) interface 型の zero 値を nil とみなす（旧 CoreType は method だけの interface に対して nil を返し、false になっていた）。(b) 型パラメータは type set の全 term が nillable なら true。失敗した型アサーション `x.(interface{ Read() })` や `x.(P)` の後の `!= nil` に "impossible condition: nil != nil" を出す。2.15.0 0 件 / 2.16.0 2 件 / guff 0 件（d.go:79, 87） | guff-govet/src/nilness.rs:900（assert_nillable）← :935 core_class | **done (P10-govet-v053-small)**：`is_nillable`（interface は true、型パラメータは全 term が nillable）。govet の bad.go:218 も出るようになり ratchet 1/0 を削除 | S | nilness/testdata/src/d/d.go:77-97（assertUnrestrictedTParam は no-report のまま） |
| 5 | nilness.go MakeInterface（#66835） | other | `NormalTerms(tparam.Constraint())` を `TypeSetOf(tparam).Len()>0` に変えた。値は同じ | guff-govet/src/nilness.rs:895 | already-matches | S | — |
| 6 | go/analysis/passes/tests/tests.go validateFuzzArgs | behavior | f.Fuzz に渡す関数リテラルで不正な引数を報告する位置の数え方を `astutil.Fields` に変えた。**名前の無い**パラメータも 1 個と数えるので、`func(*testing.T,\n complex64)` は型の位置で報告する（旧版は名前の数で数えていたため FuncLit の位置）。2.15.0 68:9 / 2.16.0 69:3 / guff 68:9 | guff-govet/src/testpass.rs:244-256（`curr += field.names.len()`＝旧版のまま） | **done (P10-govet-v053-small)**：無名フィールドを 1 個と数える。golden `govet-tests-fuzz-v053`（v0.53 の go118_test.go＋自前 7 形）29 keys 一致 | S | tests/testdata/src/a/go118_test.go:65-71 |
| 7 | go/analysis/passes/loopclosure/loopclosure.go、internal/analysis/analyzerutil/version.go（FileGoVersion 新設） | behavior | loopclosure は「版が既知で go1.22 未満」のファイルだけを見るようになった（旧版は版が不明でも走査した）。FileUsesGoVersion は不正な版も unknown として扱う。golangci では版が常に既知になる: go 行の無い go.mod は 1.16、GOPATH モードは toolchain の版。また go≥1.22 のときは loopclosure 自体を無効にする。実測: go 行なし 0/0/0 件、`go 1.21` 1/1/1 件 | guff-govet/src/loopclosure.rs:278-281、guff-analysis/src/code.rs:1069（版が空なら go1.21 扱い＝旧挙動） | not-applicable（golangci 経由では unknown にならない） | S | — |
| 8 | modernize/minmax.go（pattern 2） | behavior | `x := a; if x < b { x = b }` で、if の後ろに x の use が無ければ報告しない（置換すると x が unused になる）。2.15.0 報告 / 2.16.0 0 件 / guff 報告（minmax.go:143 nopeUnusedVar） | guff-style/src/modernize.rs:1257-1364 check_minmax_block（DEFINE 分岐 :1327 付近に uses 判定が無い） | **done (P10-pin)** | S | modernize/testdata/src/minmax/minmax.go:141-146 |
| 9 | modernize/minmax.go maybeNaN | behavior | CoreType ではなく type set を見る。全 term が非 float なら NaN にならないとみなす（`~int \| ~int64` は報告、`~int \| ~float64` は報告しない）。2.15.0: 196 無し・205 無し / 2.16.0: 196 報告・205 無し / guff: 196 も 205 も報告。**2.15 時点の既存差（205 などの過剰報告 12 形・user-defined の取りこぼし 4 形）は P10-minmax-coretype で解消**。guff は今 v0.52.0 の CoreType 版（`minmax_core_type`）で、2.15.0 と同じく 196 も 205 も報告しない。pin を 2.16.0 に上げるときは `minmax_maybe_nan` を type set 版（Unrestricted なら true、term に float が 1 つでもあれば true）に差し替える | guff-style/src/modernize.rs minmax_maybe_nan・minmax_core_type | **done (P10-pin)**：`minmax_type_set`（TypeSetOf の読み取り専用版）。golden `modernize-minmax-coretype` は 2.16.0 で 18 keys 一致 | S | minmax/minmax.go:193-210（mixedInts / nopeMixedFloat） |
| 10 | modernize/minmax.go checkUserDefinedMinMax | behavior | ユーザー定義 min/max のすべての参照が「直接呼び出し（括弧可）で、結果を捨てない」ときだけ報告する。関数値として使う・明示的に instantiate する・ExprStmt/defer/go で呼ぶ場合は除外。2.15.0 11 件 / 2.16.0 0 件 / guff 9 件（generic の 2 件は #9 の近似で guff も出さない） | guff-style/src/modernize.rs:1533-1636（uses の検査が無い） | **done (P10-pin)**：`minmax_user_func_only_called_directly`。golden／fix `modernize-minmax-v053`（v0.53.0 の minmax testdata 全体）が完全一致 | S | minmax/userdefined/{deferstmt,exprstmt,funcslice,funcvalues,generic,gostmt}/*.go |
| 11 | modernize/modernize.go hasCgoType ＋ errorsastype.go・reflect.go・rangeint.go | behavior | `_Ctype_*`/`_Cfunc_*` を含む型を書き出す fix を出さない（cgo の cooked ファイル対策）。errorsastype・reflecttypefor は報告しない。rangeint は limit の型変換を書く必要があるときだけ報告しない。2.15.0 6 件 / 2.16.0 0 件 / guff 4 件（errorsastype.go:118、reflecttypefor.go:47、rangeint.go:451/455）。guff が errorsastype.go:128/138（interface・struct 型）を出さないのは型の書き出しが失敗するためで、別の理由 | guff-style/src/modernize.rs:7224 check_errorsastype、:4606 check_reflecttypefor、:1048 rangeint_limit_conversion | done（rangeint 分は P10-rangeint、errorsastype・reflecttypefor 分は **P10-cgo-types**：`has_cgo_type` を errorsastype の v.Type()、reflecttypefor の TypeOf の型と `.Elem()` の要素型に適用。新 golden／fix `modernize-cgo-types-v053` 54 keys 一致。errorsastype の fix は DeleteStmt の行削除・freshName を上流どおりにし、`G[int]` 等の instance も書けるようにした。DEFERRED: func／struct／interface の型引数と `[N]T` の配列長は書けず黙る。`.Elem()` 腕を Named/Alias/TypeParam の operand で取っていた差は **P10-reflecttypefor-elem** で上流どおり通常腕に（golden／fix `modernize-reflecttypefor-elem-named` 31 keys 一致）） | S | errorsastype/errorsastype.go:112-140、reflecttypefor/reflecttypefor.go:47、rangeint/rangeint.go:446-462 |
| 12 | modernize/newexpr.go | behavior | (a) 引数は定数に限らず必ず `types.CheckExpr(pass.Fset, pass.Pkg, call.Pos(), …)` で単独に再型検査し、その default 型で判定する（untyped の非定数 `1<<n`・`n>0` を除外。go.dev/issue/83039）。(b) 引数に FuncType を含むものは除外（scope tree の race 回避。go.dev/issue/83063）。(c) 呼び出し位置の scope で検査するので、ローカル定数・import した定数も解決される（旧版は NoPos で失敗して continue していた）。2.15.0 → 2.16.0 で 46/47/54/58 が消え、63/65/66 が増えた。guff は 2.15.0 と同じ | guff-style/src/modernize.rs:6961 check_newexpr_call | **done (P10-newexpr)**：`CheckExpr` は持たず、引数単独の型を形で読む `newexpr_standalone`（Untyped(default)／Typed／Invalid）に置換。比較・`<<`・`&&`/`!`（typed 被演算子なら typed）・修飾名の定数・builtin の min/max/real/imag/complex・定数 shift の float→int、`nil`・推論される generic 関数・型省略の composite literal は Invalid（部分 instantiate は制約の core type だけで残りが埋まれば Typed）、FuncType を含む引数は除外。package scope の gate は削除。golden `modernize-newexpr-v053`（上流 testdata＋自作 `newexpr_untyped.go`＋`newexpr_shapes.go`、120 keys）と fix tier が 2.16.0 と一致 | M | newexpr/newexpr.go:40-67 |
| 13 | modernize/newexpr.go・internal/refactor/inline（inferred composite literal `{…}`） | behavior | Type の無い CompositeLit（go1.28 の型推論リテラル）を new/inline の引数・戻り値で特別扱いする。go1.27 の parser では関数引数の位置に現れない | — | not-applicable（go1.28 以降） | S | newexpr/newexpr_go128.go |
| 14 | modernize/rangeint.go（go.dev/issue/77161） | behavior | `for i = 0; …`（既存の変数）で、i が (a) loop より前のクロージャに捕捉されている、(b) loop の外で代入・アドレス取得されている、(c) 外側ブロックの後で使われている、のいずれかなら報告しない。use の探索を祖先 1 段の Preorder から typeindex.Uses に変えた。2.15.0 → 2.16.0 で 410/417/425/432 が消えた。guff は 2.15.0 と同じ | guff-style/src/modernize.rs:678 index_used_after_loop（祖先 1 段と defer だけ） | **done (P10-rangeint)**：`index_aliased_or_used_after_loop` がファイル内の全 use を見て (a)(b)(c) を判定する。旧版の「defer 文の中の use」は上流に無い規則（`defer println(i)` は FuncLit でなければ報告する）なので消えた。golden／fix `modernize-rangeint-v053`（v0.53 testdata 全体＋自前 29 形）56 keys 一致 | S | rangeint/rangeint.go:402-444 |
| 15 | modernize/rangeint.go（型パラメータの loop 変数） | other | `NormalTerms`＋`log.Fatalf` を TypeSetOf＋Every(Identical) に変えた。判定は同じ | guff-style/src/modernize.rs:741 rangeint_index_type_ok | already-matches（rangeint.go の issue78571 系は 3 者一致） | S | rangeint/rangeint.go:380-400 |
| 16 | modernize/slicesbackward.go（判定） | behavior | (a) `s[i]` を構文ではなく object で照合する（body 内で shadow された s は別物）。(b) slice 式の中の変数が body 内で代入・アドレス取得されていれば報告しない（`s = …`、`replace(&s)`、`ptr.items = …`、`j++` など）。2.15.0 → 2.16.0 で 453/560/573/582/598/607/615/623 の 8 件が消えた。guff は 2.15.0 と同じ（453 は #18 の配列スライス規則による） | guff-style/src/modernize.rs:3966 check_slicesbackward | **done (P10-slicesbackward)**：`code::equal_with`＋`slicesbackward_slice_vars_mutated`。golden／fix `modernize-slicesbackward-v053`（v0.53.0 の testdata 全体＋自前 17 形）が 2.16.0 と完全一致 | M | slicesbackward/slicesbackward.go:445-640 |
| 17 | modernize/slicesbackward.go（fix の値変数名） | behavior（fix のみ） | `v := s[i]` の名前は、置換する箇所で shadow されておらず、かつ（他に置換する箇所があるなら）変更されていないときだけ採用する。それ以外は `chooseValueName`＋fresh の検査（置換で消える use は数えない）で選ぶ。単数形が universe 名か `_` なら使わない。先頭文字が `_` なら `v` | guff-style/src/modernize.rs:4172 slicesbackward_value_name（first_assign の名前を無条件に採用。universe/`_` の検査が無い） | **done (P10-slicesbackward)**：`slicesbackward_value_name`（shadowed／mutated／fresh を逐語）。fix tier で一致 | S | slicesbackward/slicesbackward.go.golden |
| 18 | internal/typesinternal/assignedaddress.go IsAssignedOrAddressTaken | substrate | 配列に対する `x[i:j]` は暗黙に &x を取るので true を返す（旧版は外側へ昇り続けていた）。型が無い ill-typed なコードと `(x) := 1` では保守的に true。slicesbackward の `s[i][:][0]++`（453）がこれで消える。guff は 2.15.0 と同じで報告する | guff-analysis/src/typesinternal.rs:83-87（SliceExpr でも配列なら昇り続ける） | **done (P10-slicesbackward)**：配列の x[i:j] は true、型が無い／Invalid と `(x) := 1` は true | S | slicesbackward.go:451-455、internal/typesinternal/assignedaddress_test.go |
| 19 | modernize/stringsbuilder.go | behavior | `s := expr` / `var s = expr` の初期化式が外側の同名 object を参照するなら報告しない（Builder を先に宣言すると shadow するため）。空文字列の初期化は除外しない。2.15.0 6 件 / 2.16.0 0 件 / guff 6 件 | guff-style/src/modernize.rs:7899 check_stringsbuilder | **done (P10-unsafefuncs)**：`stringsbuilder_init_uses_outer`（`lookup` は宣言位置での lookup_parent、`uses` は初期化式内の info.uses）。golden／fix `modernize-stringsbuilder-v053`（initializer.go＋自前 10 形）9 keys が 2.16.0 と完全一致 | S | stringsbuilder/initializer.go |
| 20 | modernize/unsafefuncs.go（定数 offset） | behavior | `uintptr(p) + C` で定数 C が MaxInt32 を超えるなら報告しない（32bit int で unsafe.Add の引数が溢れる）。2.15.0 3 件 / 2.16.0 0 件 / guff 3 件（44/48/52） | guff-style/src/modernize.rs:5393 check_unsafefuncs | **done (P10-unsafefuncs)**：`constant.Compare(v, GTR, MaxInt32)`。あわせて `typesinternal.Imports(pass.Pkg, "unsafe")`（別パッケージの alias 経由で unsafe.Pointer を書くだけのパッケージは skip）と fix の `deleteConv`（親・引数が二項／単項なら括弧を残す）を逐語化。golden／fix `modernize-unsafefuncs-v053`（v0.53.0 testdata 全体＋自前 28 形）28 keys が 2.16.0 と完全一致 | S | unsafefuncs/unsafefuncs.go:42-53 |
| 21 | modernize/unsafefuncs.go（offset の変換を外す fix） | behavior（fix のみ） | `uintptr(n)` を外す条件を「変換先が整数」から「被変換式の type set が全部整数」に変えた（`~int\|~float64` は残し、`~int\|~int64` は外す）。guff は非型パラメータについては新しい形だが、型パラメータは underlying が interface なので常に残す | guff-style/src/modernize.rs:5443-5459 | **done (P10-unsafefuncs)**：`unsafefuncs_type_set_all_integer`（`typeparams_type_set_of`。comparable 埋め込み・named 制約・単一 term・float 混在を fixture に）。fix tier で一致 | S | unsafefuncs/unsafefuncs.go.golden:38-40 |
| 22 | modernize/fmtappendf.go・bloop.go | behavior | fmtappendf: `fmt.Sprint(42)` のように定数が文字列でないときの panic を修正。bloop: helper を移しただけ。どちらも modernize.Suite に入っていない（golangci も "removed from the modernize suite"）。実測 0/0/0 件 | — | not-applicable | S | fmtappendf/fmtappendf.go:78-79 |
| 23 | modernize/{reflect,reflecttypeassert,stringsbuilder}.go、typesinternal/typeindex、go/ast/inspector/cursor.go | other | `cursorutil.UnparenEnclosing(c)` を新 API `Cursor.UnparenEnclosing()`／`Unparen()` に置き換えただけ。Enclosing の mask 計算を遅延させた | — | not-applicable | S | — |
| 24 | internal/refactor/imports.go AddImport | behavior（fix のみ） | 複数の位置（poses）すべてで import 名が shadow されていないことを確かめる。既存の import も「ident が file scope に解決されること」で判定する。pos が EOF のとき FileEnd-1 で scope を引く（go.dev/issue/82678）。freshName も複数 scope に対応 | guff-analysis/src/refactor.rs:37 add_import、:198 fresh_name | unsure（fix の import 名が変わる形は未実測） | S | internal/refactor/imports_test.go |
| 25 | internal/refactor/delete.go DeleteVar | behavior | `+=` を消さない。`_ = f()` を `f()` に縮める、など。呼び出し元は gopls だけ（go/analysis/passes からは DeleteStmt しか使っていない） | — | not-applicable | S | internal/refactor/delete_test.go |
| 26 | internal/refactor/inline（falcon.go の型パラメータ定数、escape.go の ill-typed で panic しない、inline.go の explicitType） | behavior | govet inline analyzer の関数 inliner の内部。guff の inline は const/alias と既知の generic の "cannot inline" だけを移植していて、関数の inliner を持たない | guff-govet/src/inline.rs:1-20（関数 inlining は省略と明記） | not-applicable（既存の欠落。この差分で新しい乖離は生じない） | — | internal/refactor/inline/testdata |
| 27 | go/ssa/typeset.go indexType | substrate | type set の index mode を合成する関数が meet（実装は **max** を返していた）から `min` に変わった。`~string\|~[]byte` は旧 ixVar（IndexAddr＋Load）→新 ixValue（Index）、`~[N]T\|~[]T` は旧 ixVar → 新 ixArrVar。Map が混ざるものは Map | guff-ssa/src/typeset.rs:244-256（meet＝旧版の max）、:262-300 index_type | **done (P10-ssa-indextype)**：v0.53 の indexType（TypeSetOf の term を min で畳む。Map の term があれば即 ixMap、specific term が無ければ ixInvalid）を逐語移植。honnef go/ir v0.8.2 は旧 meet（max）のままなので、staticcheck と共有する `buildir` は新フラグ `IR_INDEX_MEET_MAX` で旧形を保つ（go/ssa だけの build＝gosec・wastedassign・loggercheck は新形）。あわせて型パラメータの map 添字で key 型が invalid になっていた既存差（`changetype invalid type <- int`）を CoreType 相当で直した。24 形 × rvalue/lvalue/&x[i]/呼び出し結果を ssadump v0.53.0／v0.52.0 と突き合わせ（`guff-ssa/tests/index_type_typeparam_v053_test.rs`）。診断は 2.15.0／2.16.0 とも govet 全 analyzer・staticcheck・unparam・nilerr・nilnesserr・wastedassign・ineffassign・gosec で 0 件同士（変わる形はどれも string か array の term を持つので nil にならず、Alloc も配列型にならない） | S | go/ssa/builder_generic_test.go |
| 28 | go/ssa/builder.go `len`/`cap`（arrayLen） | substrate | type set が全部「同じ長さの array または *array」なら、len/cap を定数に畳む（引数は副作用のためだけに評価）。旧版は CoreType(Deref(t)) が array のときだけ畳んだ | guff-ssa/src/builder/call.rs（builtin は panic/new/make しか名前で分岐しておらず、len の畳み込み箇所が見つからない） | unsure（非型パラメータの基本形も guff-ssa にあるか未確認） | S | go/ssa/builder_test.go |
| 29 | go/ssa/{const.go soleTypeKind・nillable, emit.go emitConv, util.go isBasicConvTypes, typeset.go isBytestring・typeset/underIs 削除, func.go createSyntacticParams, print.go multiconvert, ssa.go コメント} | other | underIs/typeset を TypeSetOf に置き換えた。well-typed なコードでは同値（空・無制限の type set の扱いも結果は同じ）。createSyntacticParams は astutil.Fields を使う書き換え | guff-ssa/src/typeset.rs:127-200、emit.rs:267、const_val.rs:15 | already-matches | S | — |
| 30 | internal/typesinternal/element.go ForEachElement（go/ssa methods.go RuntimeTypes） | behavior | f を呼ぶ前に Unalias する。旧版は alias A=S が先に seen 登録され、S・*S の method と field 型の降下が切られていた | guff-ssa/src/methods.rs:353（seen の前に unalias_readonly） | already-matches | S | internal/typesinternal/element_test.go |
| 31 | internal/gcimporter/ureader.go param(kind) | substrate | 輸入した signature の params/results/recv に VarKind（ParamVar/ResultVar/RecvVar）を設定する。旧版は全部 ParamVar | guff-exportdata/src/ureader.rs:857-877（new_param＝Param 固定。:513 の interface method の recv だけ Recv） | needs-port（Var.Kind を輸入 object で読む analyzer はまだ見つけていない） | S | — |
| 32 | internal/gcimporter/{iimport,iexport}.go | substrate | indexed 形式の v4（float 定数を有理数で書く）と Unknown 定数。gcexportdata.Write 系の形式で、go list -export（unified IR）の読み込みには使われない | — | not-applicable | — | — |
| 33 | go/packages/packages.go tc.GoVersion | behavior | module に属さないパッケージ（std、GOPATH モード）にも driver の go version（go1.N）を GoVersion として渡す（旧版は外部 driver のときだけ）。実測（GO111MODULE=off で rangeint＋any）: 2.15.0 2 件 / 2.16.0 2 件 / guff 2 件 | guff-analysis/src/code.rs:1069 | already-matches | S | go/packages/packages_test.go |
| 34 | go/analysis/passes/asmdecl/asmdecl.go | behavior | wasm32 アーキテクチャを追加（retPCSize=8、wasm の小文字 opcode）。results の先頭の揃えを maxAlign から ptrSize に変えた（32bit アーキテクチャで offset が変わる） | —（guff-govet に asmdecl が無い。guff-lint/src/settings.rs:3569 は既定の名前一覧だけ） | not-applicable（asmdecl は既存の未実装） | — | asmdecl/testdata/src/{a,wasm32} |
| 35 | cmd/{deadcode,goimports,stringer}、go/analysis/{analysistest,doc.go,unitchecker,singlechecker,multichecker}、go/callgraph/vta、go/gcexportdata（doc）、go/types/internal/play、refactor/{eg,satisfy}、internal/{expect,diff,collection,cursorutil,astutil,facts,typeparams/common.go,typesinternal/recv.go}、go.mod（x/mod 0.43・x/net 0.63 ほか） | other | gopls・CLI・テスト基盤・doc の変更と helper の移動。golangci の lint 経路と guff の移植対象に入らない（internal/imports と go/cfg は変更なし） | — | not-applicable | — | — |
| 36 | golangci-lint pkg/config（Govet/Modernize/UnparamSettings）、analyzer flags、modernize.Suite | config | 3 つの settings 構造体、passes の `Flags.*` 定義、modernize.Suite の構成と analyzer 名はどれも変わっていない。guff が新しいキーを黙って捨てる心配は無い | guff-lint/src/settings.rs:3561 GOVET_DEFAULT_ANALYZERS | already-matches | S | — |

###### mvdan.cc/unparam（v0.0.0-20260823230713 → v0.0.0-20261102141913：closure 変数の追跡と bound method value）

check/check.go の差分を読み、testdata/script の closure・extractparams・usedas（新しい版）を txtar から展開して（go.mod に `go 1.25` を追加）3 バイナリで測った。

| # | upstream_path | kind | 要約 | guff の場所 | status | effort | upstream testdata |
|---|---|---|---|---|---|---|---|
| U1 | check/check.go capturedFuncs・findFunction | behavior | closure に捕捉された func 変数を、Alloc と各 FreeVar（入れ子の closure も辿る）をキーにして関数に解決する。アドレスが逃げず、同じ関数（別の変数のコピーも可）しか代入されないときに限る。closure.txtar: 2.15.0 5 件（5/20/97/116/118）/ 2.16.0 4 件（5/39/81/107＝golden どおり）/ guff 3 件（5/116/118）。guff は 2.15 時点でも 20/97 を出しておらず、2.16 とは 39/81/107 の 3 件が足りず、116/118 の 2 件が余る（116/118 は U2） | guff-style/src/unparam.rs `captured_funcs`・`find_function`・`CallSites::build` | **done**（P10-unparam-capturedfuncs：capturedFuncs を逐語移植し、`(関数, Alloc/FreeVar)` をキーにした。localCallSites も findFunction で callee を解く。golden `unparam-capturedfuncs` 20 keys が 2.16.0 と一致、`unparam` の ratchet 0/1 を削除） | M | testdata/script/closure.txtar |
| U2 | check/check.go Store の sign-required | behavior | 関数を Store したら、closure が辿る変数への代入以外はすべて「signature を固定する」とみなす: `*p = fn` は "pointer"、escape した局所変数（Alloc/FreeVar）は "local variable"。旧版は Global/FieldAddr/IndexAddr だけ。usedas.txtar:297 usedAsPointer は 2.15.0 1 件 / 2.16.0 0 件 / guff 0 件。closure.txtar:116/118 NestedClosureTwoFuncs は 2.15.0 2 件 / 2.16.0 0 件 / guff 2 件 | guff-style/src/unparam.rs collect_required の Store | **done**（P10-unparam-capturedfuncs：関数の Store は、同じ関数に解決済みの captured 変数への代入以外すべて pin。closure 116/118 の余剰が消えた） | S | testdata/script/usedas.txtar:297-310、closure.txtar:114-122 |
| U3 | check/check.go paramArgs（receiver の扱い） | behavior | bound method value（`f := x.M; f(a, b)`）の呼び出しには receiver 引数が無いので、引数の位置ずれ（`pos--` と `args[1:]`）を `paramArgs` にまとめた。anyConst と receivesExtractedArgs の両方で使う。extractparams.txtar:75 は 2.15.0 1 件 / 2.16.0 0 件 / guff 0 件。**別件（2.15 時点からの差）**: guff は同じ fixture の 9:28 funcResultAsParams と 14:42 methodResultAsParams を余分に出す（`Sink = f(generateResults())` の extract を認識しない） | guff-style/src/unparam.rs:1627（call_extract） | already-matches（:75 について。9/14 は既存差として別に扱う） | S | testdata/script/extractparams.txtar:75-83 |
| U4 | go.mod、testdata | other | 依存の更新と testdata だけ | — | not-applicable | — | — |

###### 集計

| status | x/tools | unparam | 計 |
|---|---|---|---|
| needs-port | 18 | 2 | 20 |
| already-matches | 7 | 1 | 8 |
| not-applicable | 9 | 1 | 10 |
| unsure | 2 | 0 | 2 |

推奨 PR 順（それぞれ 1 PR で閉じられる大きさ）:
1. govet の小粒をまとめる: #2 printf の Errorf 昇格、#6 tests fuzz の位置、#3・#4 nilness の type set（3 本とも fixture は上流 testdata をそのまま使える）。
2. #18 IsAssignedOrAddressTaken（配列スライス）＋ #14 rangeint 77161 ＋ #11 hasCgoType ＋ #20・#21 unsafefuncs（どれも modernize の S。#18 を先に入れて rangeint・slicesbackward の baseline を撮り直す）。**#18 は P10-slicesbackward、#20・#21 は P10-unsafefuncs、#14 と #11 の rangeint 分は P10-rangeint、#11 の残りは P10-cgo-types で done**。
3. #8・#9・#10 minmax（#9 は guff だけの既存過剰報告 205 も同時に消える）＋ #19 stringsbuilder。**#19 は P10-unsafefuncs で done**。
4. #16・#17 slicesbackward（M）。#12 newexpr（CheckExpr 相当が要る M）は単独の PR にする。**#12 は P10-newexpr で done**。
5. unparam U1・U2（同じ collect_required を触るので 1 本で）。基盤の #27 ssa indexType・#31 VarKind は、見える fixture を作ってから入れる。

付記（他グループ向け）: 2.16.0 のバイナリは **go1.27.4** でビルドされている（2.15.0 は go1.27.0）。guff-analysis/src/code.rs:1084 の `UPSTREAM_BUILD_GO = "go1.27.0"` は inline の stdlib 側の版比較に使われるが、`version_compare` は major.minor しか見ないので、この差は今は見えない。

