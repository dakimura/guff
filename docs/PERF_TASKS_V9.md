# guff 高速化タスク 第9弾 — 第8弾の見立ては 3 つとも外れていた。AST のノードが太かった

> **前提**: `docs/PERF_TASKS.md` §0 の絶対ルール10個、`docs/PERF_TASKS_V2.md` §0 のルール11〜15、
> `docs/PERF_TASKS_V3.md` §3 の検証プロトコルは**すべてそのまま有効**です。再掲しません。
>
> **このファイルの立ち位置**: 第8弾が出した V8-2 / V8-3 / V8-4 の 3 タスクを実際に着手した回です。
> **3 つとも、着手前の見積もりが実測と合いませんでした**（0.69s の律速 → 実は 0.00s、
> 0.3〜0.5s → 実は 0.01s、analyze CPU の 20〜30% → 実は 0.7%）。
> そして**誰も見ていなかった場所に、wall −12% / CPU −18% / RSS −23% が落ちていました**。
>
> **着手前に §0 と §1 を必ず読んでください。**

**計測日**: 2026-08-17 / Darwin 25.2.0 arm64（Apple M4, 10 core, 24 GiB） / go1.26.4
**対象**: `prometheus ./...`（`.golangci.yml`, 118 roots / 1616 pkgs）
**ベース**: `b18da95`（第8弾着手前の main）

---

## 📌 セッションを引き継いだ人はここから

> ### いちばん重要な結論 — **AST のノード 1 個が太かった**
>
> `Expr` は **192 バイト**、`Stmt` は **656 バイト**ありました。Rust の enum は
> **一番太いヴァリアントに全ヴァリアントが揃えられる**ので、24 バイトの `StarExpr` も
> 16 バイトの `EmptyStmt` も、その値段を払っていました。
>
> 太らせていた犯人は 2 つだけです: `FuncLit`（192B）と `FuncType`（136B）。
> この 2 つを `Box` に入れると:
>
> | | before | after |
> |---|---:|---:|
> | `Expr` | 192 B | **80 B** |
> | `Stmt` | 656 B | **320 B** |
> | `Spec` | 360 B | **248 B** |
>
> `Stmt` は 1 行も触っていません。`SendStmt = {Expr, Pos, Expr}` のように
> **`Expr` を埋め込んでいるものが全部連鎖して縮んだ**からです。
>
> 実測（prometheus `./...`、交互 A/B 6 ラウンド）。**この表は `Expr` の
> boxing だけの効果**です（型アリーナのぶんは後述、合計は §1）:
>
> | | before | after | |
> |---|---:|---:|---|
> | cold wall | 2.275s | **2.130s** | −6.4% |
> | cold CPU | 12.78s | **11.48s** | −10.2% |
> | seed warm wall | 1.54s | **1.36s** | −12% |
> | seed warm CPU | 8.70s | **7.15s** | −18% |
> | peak RSS | 2490 MiB | **1926 MiB** | −23% |
> | `-j 1` wall | 5.35s | **4.93s** | −7.9% |
> | `-j 1` RSS | 2272 MiB | **1776 MiB** | −22% |
>
> **壊れた呼び出し箇所はワークスペース全体で 12 個**でした。パターンマッチは
> match ergonomics でそのまま通り、直す必要があったのは
> `Expr::FuncLit(FuncLit { body, .. })` 形の分解束縛と構築箇所だけです。
>
> ### 同じ話が型アリーナにもありました — `TypeData` 112 → 72 B
>
> RSS の最大項は **type slot 545.6 MiB**で、`rss.rs` はこれを
> `capacity × size_of::<TypeData>()` として数えています。**約 5.1M slot** です。
> 埋めているのは `Slice`（**4 バイト**）や `Pointer`（**4 バイト**）のような小さい種類なのに、
> `Interface`(112B) と `Named`(96B) がインラインなせいで全部が 112 バイト払っていました。
>
> この 2 つを `Box` に入れて **peak RSS さらに −150 MiB**（wall / CPU は中立）。
> **壊れた呼び出しは 2 箇所**。`Box` は serde に透過なので seed overlay の
> ディスク表現は変わりません。詳細は §V9-3。
>
> ### つまり、この回で本当に学ぶべきこと
>
> **要素数が百万単位の配列に入る型は、`std::mem::size_of` を測ってください。**
> 第1〜8弾の 8 回、誰も測っていませんでした。**同じ話が 3 回続けて出ました**:
>
> | | before | after | 壊れた箇所 | 効果 |
> |---|---:|---:|---:|---|
> | `Expr` | 192 B | 80 B | 12 | wall −12% / CPU −18% / RSS −23% |
> | `TypeData` | 112 B | 72 B | 2 | RSS −150 MiB（wall/CPU 中立） |
> | `ObjectData` | 104 B | 64 B | 1 | RSS −38 MiB（wall/CPU 中立） |
> | `Stmt`（V9-2） | 320 B | 168 B | 3 | RSS −66 MiB（wall/CPU 中立） |
| SSA `Function`（V9-7） | 1152 B | 696 B | 7 | RSS −33 MiB（wall/CPU 中立。`instr_pos` の密配列化を含む） |
| AST の早期解放（V9-9。サイズではなく寿命） | — | — | 2 | RSS −103〜112 MiB（−7.5%。instructions +0.6〜0.9%、wall 中立） |
| Info maps の早期解放（V9-10。寿命） | — | — | 8（本番。ほかはテストの struct リテラル） | RSS −43〜49 MiB（−3.5%。instructions・wall 中立） |
| printer の size probe 打ち切り（V9-11。仕事量） | — | — | 0（printer 内で完結） | formatter の instructions −22〜25%、prometheus `run` −5.6%（wall・RSS 中立） |
| 依存ファイルの読み直しをやめる（V9-12。syscall） | — | — | 0（analyzer 2 つに guard 1 行ずつ） | instructions cold −2.4% / warm −3.3%、wall −0.04〜0.05s（全ペア同符号）、RSS 中立 |
| 呼び出し先の名前を作らずに比べる（V9-13。確保） | — | — | 0（`code` と `ssa_util` の比較関数を差し替え、直接比較 11 箇所） | instructions cold −1.3% / warm −1.7%（全ペア同符号）、wall・RSS 中立 |
| 名前の描画から `format!` を外す（V9-14。確保） | — | — | 0（`func_name` / `type_func_name` の本体だけ） | instructions cold −1.2% / warm −1.7%（全ペア同符号）、wall・RSS 中立 |
| scanner の literal を検証し直さない・keyword を引く表をやめる（V9-15。仕事量） | — | — | 0（`scanner.rs` と `token::lookup` だけ） | instructions cold −1.6% / warm −1.5%（全ペア同符号）、wall・RSS 中立 |
| 熱い 4 箇所の `HashMap` を SipHash から FxHash に（V9-16。仕事量） | — | — | 0（型と構築子の差し替えだけ） | instructions cold −2.0% / warm −2.8%（全ペア同符号）、wall・RSS 中立 |
| scanner の ASCII を byte 単位で読み飛ばす（V9-17。仕事量） | — | — | 0（`scanner.rs` だけ） | instructions cold −3.7% / warm −2.3%（全ペア同符号）、wall・RSS 中立 |
| scanner の block コメントも byte 単位で読み飛ばす（V9-18。仕事量） | — | — | 0（`scanner.rs` だけ） | instructions cold −0.35%（全ペア同符号）/ seed warm 中立、wall・RSS 中立 |
| scanner の raw string も byte 単位で読み飛ばす（V9-19。仕事量） | — | — | 0（`scanner.rs` だけ） | instructions cold −0.3%（全ペア同符号）/ seed warm 中立、wall・RSS 中立 |
| fact の持ち主パッケージを呼び出しごとに 1 回だけ引く（V9-20。仕事量） | — | — | 0（`decode_facts_into` の中だけ） | instructions cold −3.2% / warm −4.2%（全ペア同符号）、wall −0.1s 前後（揺れの内側）、RSS 中立 |
| listing が丸ごと読んだ `.go` を型検査に渡す（V9-21。syscall） | — | — | 0（新モジュール `source_stash` と読み手 3 箇所） | instructions cold `--no-cache` −3.2〜−4.9% / cache 有効の cold −4.7〜−6.6%（全ペア同符号）、cache 有効の cold wall −8%、seed warm 中立、cold の peak RSS +10 MiB 前後（+0.8%） |
| modernize の importcomment が再パースしない（V9-22。仕事量） | — | — | 0（modernize の前置フィルタ 2 つ） | instructions cold −2.5〜−3.7% / seed warm −3.7〜−3.9%（全ペア同符号）、wall・RSS 中立 |
| printer の位置からファイル名の `String` を外す（V9-23。確保） | — | — | 0（printer 内の型 1 つと `FileSet::with_position`） | instructions cold −1.4〜−1.9% / seed warm −1.9〜−2.0%（全ペア同符号）、wall・RSS 中立 |
| printer の行探索を直前の行から始める（V9-24。二分探索） | — | — | 0（`search_ints_hinted` と `FileSet` の hinted 版 2 つ） | instructions cold −1.0〜−1.2% / seed warm −1.5〜−1.7%（全ペア同符号）、wall・RSS 中立 |
| godot の再パースで関数本体を作らない（V9-25。仕事量） | — | — | 0（godot の reparse mode と guard 1 つ） | instructions seed warm −0.9〜−1.1%（全 5 ペア同符号）/ cold −0.7〜−1.7%（11 ペア中 9）、wall・RSS 中立 |
| misspell の正規表現で capture を取らない（V9-26。仕事量） | — | — | 0（`notwords.rs` の置換ヘルパ 1 つ） | instructions seed warm −0.6〜−0.9%（全 6 ペア同符号）/ cold は順序効果で ±2% 揺れて判定不能、wall・RSS 中立 |
| testifylint で testify 以外の呼び出しと同じ implements を早く捨てる（V9-27。仕事量） | — | — | 0（`testifylint.rs` の前置判定 2 つと memo 1 つ） | instructions seed warm −1.7〜−2.2% / cold −1.4〜−2.9%（どちらも全 6 ペア同符号）、RSS 中立 |
| callcheck の呼び出し箇所を 1 回だけ解決し、stdversion の memo キーで `String` を作らない（V9-29。仕事量） | — | — | 0（`BuildIrResult` の lazy index 1 つと memo キー） | instructions seed warm −0.8〜−1.0% / cold −0.5〜−1.8%（どちらも全 6 ペア同符号）、RSS 中立 |
| whitespace はコメント無しで候補が出たファイルだけコメントを走査し、行番号でファイル名を複製しない（V9-30。仕事量） | — | — | 0（`whitespace.rs` だけ） | instructions seed warm −0.05〜−0.18%（全 5 ペア同符号）、whitespace 単体の run で −0.56%。cold は揺れの内側、RSS 中立 |
| AST の node id をスレッドごとに 1024 個ずつ予約し、ノードごとの共有 `fetch_add` をやめる（V9-31。競合） | — | — | 0（`ast.rs` の採番と、parser／stamp がブロックを持つこと） | cycles seed warm −0.7〜−1.9% / cold −1.1〜−1.5%（どちらも全 6 ペア同符号）、instructions は中立（±0.1%） |
| revive の `//revive:` 指令の収集は、`revive:` も `\r` も含まないファイルを再パースしない（V9-32。仕事量） | — | — | 0（`directives.rs` だけ） | instructions seed warm −1.15〜−1.33%、revive 単体の run で −4.0〜−4.2%（どちらも全 5 ペア同符号）。cycles −0.7〜−1.8%、RSS 中立 |
| gocritic のコメント検査の再パースで node id の stamp を省く（V9-33。仕事量） | — | — | 0（`gocritic.rs` の parse mode 2 箇所） | instructions seed warm −0.06〜−0.32%、gocritic 単体の run で −0.24〜−0.67%（どちらも全 5 ペア同符号）。cycles はフル config では判定不能、RSS 中立 |
| formatter（gofmt／gofumpt／gci）のパースで node id の stamp を省く（V9-34。仕事量） | — | — | 0（parse mode 4 箇所） | instructions は formatter だけの run で −0.57〜−0.62%（全 5 ペア同符号）、フル config で −0.02〜−0.30%（全 7 ペア同符号）。`guff fmt` 単体では −0.9〜−2.0%。RSS 中立 |
| sa1019 の依存ファイル再パースで node id の stamp を省く（V9-35。仕事量） | — | — | 0（`sa1019.rs` の parse mode 1 箇所） | instructions は SA1019 だけの run で平均 −0.1%（15 ペア中 12 ペアが減少）、フル config は誤差内（−0.06%、5 ペア中 4 ペア減少）。RSS 中立 |
| native goimports が import を書き換えない出口で、同じバイトを gofmt のために再パースしない（V9-36。仕事量） | — | — | 0（`goimports/mod.rs` の出口 2 箇所） | instructions はフル config で −1.8〜−1.9%、goimports だけの run で −5.0%（どちらも全 5 ペア同符号）。`guff fmt -E goimports` 単体では −11〜−15%。RSS 中立 |
| errorlint の識別子索引を使うときだけ作る／gofumpt は書き換え対象の行が無いコメント群を試しパースしない（V9-37。仕事量） | — | — | 0（`errorlint.rs` の索引、`fumpter.rs` の述語 1 つ） | instructions はフル config で −0.80〜−1.02%、cycles −0.7〜−1.5%（どちらも全 5 ペア同符号）。errorlint 単体 −1.0〜−1.5%、gofumpt 単体 −1.5〜−1.8%。`guff fmt -E gofumpt -E gci` 単体（16,879 本）で −2.8%。RSS 中立 |
| loggercheck は callee の名前がどの規則の末尾とも一致しない呼び出しで、完全名を組み立てない（V9-38。仕事量） | — | — | 0（`loggercheck.rs` の述語 1 つ） | instructions は loggercheck だけの run で −1.0〜−1.3%（全 3 ペア同符号）、フル config で −0.11〜−0.34%（5 ペア中 4 ペア減少、1 ペア +0.02%）。RSS 中立 |
| typeindex は誰も読まない `uses`／`def` 索引を作らない（V9-39。仕事量） | — | — | 0（`typeindex.rs` の 2 フィールドと参照メソッド 3 つを削除） | instructions は staticcheck＋modernize だけの run で −0.55〜−0.61%（全 3 ペア同符号）、フル config で −0.17〜−0.31%（全 5 ペア同符号）。RSS 中立 |
| modernize の stringscut／testingcontext／atomictypes は、対象 package を import していないファイルを走査しない（V9-40。仕事量） | — | — | 0（`modernize.rs` の述語 1 つと前置判定 4 箇所） | instructions は modernize だけの run で −2.4〜−2.6%（全 3 ペア同符号）、フル config で −0.62〜−0.78%（全 5 ペア同符号）。RSS 中立 |
| unused の `run` は、ファイルごとに別々だった全 AST 走査 4 本（interface のメソッド名・書き込み位置の識別子・関数内の `type`／`const`・struct の type spec）を decl ごとの 1 本にまとめ、関数内宣言の 2 本目の走査は集めた `DeclStmt` を使い回す（V9-41。仕事量） | — | — | 0（`guff-unused/src/lib.rs` の `run` だけ） | instructions は unused だけの run で −1.0〜−1.1%（warm の全 2 ペア同符号）、フル config で −0.24〜−0.42%（5 ペア全部で減少、1 ペア目は −1.8% の外れ値）。RSS 中立 |
| stdversion の `TooNewStdSymbols` で、std の全シンボルについて版を `format!` して文字列パースし直すのをやめ、ファイルの版を 1 回だけ数に直して比べる（V9-42。仕事量） | — | — | 0（`stdversion.rs` の比較 2 箇所、表 2 つを `FxHashMap` に、`code::parse_go_version` を pub に） | instructions は stdversion だけの run で −1.7%（全 6 ペア同符号）、フル config で −0.46〜−0.54%（全 5 ペア同符号）。RSS 中立 |
| modernize の stringsbuilder の候補収集を minmax の else-if 収集と同じ走査にまとめ、stringscut の `freshName` 用の全識別子の使用位置表をやめて該当 block だけを歩く（V9-43。仕事量） | — | — | 0（`modernize.rs` の走査 2 箇所） | instructions は modernize だけの run で −0.10〜−0.28%（全 4 ペア同符号）、フル config で −0.03〜−0.13%（5 ペア中 4 ペア減少、1 ペア +0.04%）。RSS 中立 |
| typeindex の索引作成で、自パッケージの object への使用は package-level 判定（scope 引き）より先に外し、別パッケージの import path の `String` は package ごとに 1 回だけ作る（V9-44。仕事量） | — | — | 0（`typeindex.rs` の `Index::new` 2 箇所） | instructions は modernize だけの run で −0.17〜−0.46%（全 6 ペア同符号）、フル config で平均 −0.05%（6 ペア中 5 ペア減少、1 ペア +0.08%）。RSS 中立 |
| testifylint の require-error／go-require（2 本）がファイルごとに別々に歩いていた AST 走査を、他の `CallExpr` checker の走査 1 本にまとめ、呼び出しごとの `new_call_meta` も 1 回にする（V9-45。仕事量） | — | — | 0（`testifylint.rs` の `run` と、2 つの checker を per-file の状態＋`visit`／`finish` に分割） | instructions は testifylint だけの run で −1.9〜−2.1%（全 3 ペア同符号）、フル config で −0.28〜−0.36%（warm の全 4 ペア同符号。cold の 1 ペア目は −1.4%）。RSS 中立 |
| unused の帰属で、同じ部分木を同じ剪定で続けて歩いていた 2 本（識別子の `Info.Uses` と、field の選択・複合リテラル・変換）を 1 本にまとめる（V9-46。仕事量） | — | — | 0（`guff-unused/src/lib.rs` の `attribute_uses`／`attribute_field_uses` を node 単位の `note_uses`／`note_field_uses` と共有の `attribute` に） | instructions は unused だけの run で −0.34〜−0.43%（warm の全 4 ペア同符号）、フル config で平均 −0.09%（7 ペア中 6 ペア減少、1 ペア +0.01%）。RSS 中立 |
| fatcontext がファイルごとに必ず歩いていた前計算の走査 2 本（run-once の関数リテラル、`*testing.T` 系の引数）を、本体の走査が候補の代入を見つけたときだけ遅延で作る（V9-47。仕事量） | — | — | 0（`fatcontext.rs` の `run` と `is_empty_context`） | instructions は fatcontext だけの run（cold）で prometheus −0.07〜−0.15%・buildkit −0.3%・dapr −0.1%（全 8 ペア同符号）、フル config で −0.06〜−0.07%（warm の 2 ペア。cold の 1 ペア目は −1.2% の外れ値）。RSS 中立 |
| debug 用の環境変数（`GUFF_DEBUG_CACHE`・`GUFF_DEBUG_ILL_TYPED`・`GUFF_DBG_CALLFUNC`）を action ごと・SSA の selector 呼び出しごとに `getenv` していたのを、`LazyLock` で 1 回だけ読む（V9-48。仕事量） | — | — | 0（`action.rs` の 3 箇所、`guff-ssa` の `call.rs` の 2 箇所） | instructions はフル config で prometheus −0.22〜−0.34%（全 5 ペア同符号）、buildkit −0.58〜−0.69%・cluster-api −0.56〜−0.66%（全 3 ペア同符号）。cycles −0.5〜−1.0%。RSS 中立 |
| SA4009 で名前付き param ごとに全関数の param を線形探索していたのを、`ObjectId → (FuncId, ParamId)` の索引を 1 回だけ作って引く（V9-49。仕事量） | — | — | 0（`sa4009.rs` の探索 1 箇所） | instructions はフル config で prometheus −0.08〜−0.22%（全 4 ペア同符号）、buildkit −0.32〜−0.76%（全 3 ペア同符号）、cluster-api は誤差内（−0.47%／+0.04%／−0.06%） |
| gocritic のコメント検査で、コメントのグループしか読まない check（commentFormatting・todoCommentWithoutDetail・whyNoLint）はスキャナだけでグループを作り、宣言の doc と import しか読まない check（codegenComment・deprecatedComment・commentedOutImport）は関数本体を省いてパースする（V9-50。仕事量） | — | — | 0（`gocritic.rs` の `run_comment_checks` と `scan_comment_groups`） | instructions は gocritic だけの run（prometheus と同じ有効 check）で −0.41〜−1.04%（全 5 ペア同符号）、フル config で prometheus 平均 −0.31%（5 ペア中 4 ペア減少、1 ペア ±0）、cluster-api は誤差内（3 ペア中 2 ペア減少）。RSS 中立 |
| revive の exported・package-comments は関数本体を省いて再パースし（`//line`・`/*line` を含むファイルと、empty-lines か comments-density が有効な run はフル）、blank-imports は blank import の無いファイルを再パースしない（V9-51。仕事量） | — | — | 0（`util.rs` の `reparse_decls_with_comments`） | instructions は revive だけの run（既定ルール＋exported・blank-imports・var-naming、prometheus）で −0.29〜−0.62%（全 5 ペア同符号）、フル config prometheus 平均 −0.35%（5 ペア中 4 ペア減少）。enable-all-rules は中立（経路が変わらない）。RSS 未測定 |
| govet `inline` の `package_has_go_fix_inline` は、`compiled_go_files` と重複する `go_files` を読み直さない（V9-52。仕事量） | — | — | 0（`inline.rs` の `package_has_go_fix_inline`） | instructions はフル config で prometheus −0.18〜−0.25%（全 4 ペア同符号。1 ペア目 −1.1%）、buildkit・cluster-api も全ペア減少（予備測定）。inline の包含 0.19s → 0.10s。RSS 中立 |
| ineffassign は package 全体の `Info.defs`／`Info.uses` を絞り込んだ写しを作り、さらにファイルごとに clone していたのを、借用して引くたびに絞り込む（V9-53。仕事量） | — | — | 0（`guff-ineffassign` の `cfg::Objs`） | instructions は ineffassign だけの run で prometheus −0.53〜−1.32%・buildkit −0.48〜−1.74%・cluster-api −0.30〜−2.18%（全 9 ペア同符号）、フル config で prometheus −0.12〜−0.33%・buildkit −0.13〜−0.42%・cluster-api −0.05〜−0.16%（全 9 ペア同符号）。ineffassign の包含 0.133s → 0.092s |
| SA4006 の `branch_redef_is_unconditional` は問いごとに package の全ファイルを歩いていたのを、`redef_pos` を含むファイル・関数宣言・`if` の連鎖だけに絞る。`ExprValueIndex::build` の 24 バイト要素の stable sort を、`(expr id << 32) | 走査順` の u64 キーの unstable sort に替える（V9-54。仕事量） | — | — | 0（`sa4006.rs` の走査 1 箇所、`guff-ssa` `source.rs` の sort 1 箇所） | instructions は SA4006 だけの run で prometheus −0.33〜−0.47%・buildkit −0.08〜−0.89%・cluster-api −0.02〜−1.42%、フル config で prometheus −0.07〜−0.31%・buildkit −0.02〜−0.43%・cluster-api −0.14〜−0.23%（全 18 ペア同符号） |
| sa4032 と `facts::deprecated` は、型検査が保持した `source_files` があり、`file` の名前が従来読んでいたパスと一致すればそれを使い、ディスクから読み直さない（V9-55。仕事量） | — | — | 0（`sa4032.rs` の `file_build_tags`、`deprecated.rs` の `deprecated_docs_by_offset`） | instructions はフル config で prometheus −0.21〜−1.10%・buildkit −0.37〜−0.66%・cluster-api −0.32〜−0.91%（全 12 ペア同符号）。包含は sa4032 0.058s → 0.022s、deprecated 0.050s → 0.017s |
| govet `inline` の依存 package 探索（`DepDecls::get`）は、process キャッシュに無い依存ごとに import グラフを root から DFS し直していたのを、pass ごとに 1 本の DFS を途中から再開する形にする（V9-56。仕事量） | — | — | 0（`inline.rs` の `ImportWalk`） | instructions はフル config で prometheus −0.08〜−1.06%・cluster-api −0.08〜−0.70%（全 8 ペア同符号）、buildkit −0.84〜+0.08%（中立）。inline の包含 0.142s → 0.110s |
| directive の前置フィルタ（共有の `comments::file_source_contains` と、unused・bodyclose・revive・gosec・exhaustruct・gochecksumtype の 6 か所）の部分文字列検索を、`windows().any()` の 1 バイトずつの memcmp から `memchr::memmem` に替える。govet `nilness` の支配木の走査は、事実スタックを子ごとに複製せず `&mut Vec` に push して戻ったら truncate する。ブロックの命令列・dominee 列も複製せず借用し、`block_of`・`extracts` の索引は使うときだけ作る（V9-58。仕事量） | — | — | 0（前置フィルタ 8 行、`nilness.rs` の `Ctx`） | instructions はフル config で prometheus −0.78〜−2.33%・buildkit −1.29〜−1.95%・cluster-api −1.43〜−1.83%（全 12 ペア同符号）。出力は全 24 run と corpus 125 repo（nilness のみ）で一致 |
| 結果を bool でしか読まない `Implements`／`Satisfies` の呼び出し（`api_implements`・`api_satisfies`・API 版 `AssignableTo`／`ConvertibleTo` の閉包・`Checker::implements_bool`・staticcheck／gosec／unused の `.is_ok()`）は、失敗の理由（型の文字列）を組み立てない。上流が `check.implements(V, T, constraint, nil)` と cause を nil で呼ぶのと同じ（V9-59。仕事量） | — | — | 0（`check_lookup.rs` の `implements_ok`／`missing_method_impl`、呼び出し元 9 か所） | instructions はフル config で prometheus −0.02〜−0.18%・buildkit −0.15〜−1.23%・cluster-api −0.07〜−0.57%（全 12 ペア同符号）。出力は全 24 run で一致 |
| seed キャッシュの overlay ファイルを一時ファイル＋rename で書かず、最終名に `O_EXCL` で直接書いて末尾に長さとマジックのフッタを付ける。読み手はフッタが合わないファイルを miss として消す。ディレクトリ作成はファイルごとではなく `NotFound` のときだけ（V9-60。仕事量・syscall） | — | — | 0（`seed_cache.rs` の書き込みと読み込み。ファイル名は `.sealed.bin`） | instructions は cold のフル config で prometheus −1.84〜−1.95%・buildkit −2.00〜−2.89%・cluster-api −1.49〜−2.23%（全 12 ペア同符号）、sys 約 −0.1s。wall はほぼ中立（書き出しは別スレッド）。出力は全 24 run と warm（1,603/1,603 hit）で一致 |
| seed キャッシュの書き出しスレッドに overlay を 1 ファイルずつではなく wave ごとにまとめて渡し（起床 1,603 回 → 47 回）、フッタは worker 側で本体に付けて `write` を 1 ファイル 1 回にする（V9-61。syscall・起床） | — | — | 0（`seed_cache.rs` の `OverlayWriter`・`seal`・`write_sealed`、`typecheck.rs` の wave ループ。ディスク上のバイト列は同じ） | 書き出しスレッドの CPU は cold prometheus の profile で 0.226／0.228s → 0.175／0.181s（`semaphore_wait_trap` 0.09s → 0.02s）、sys は 3 repo × 4 ラウンドの 12 ペア中 10 ペアで減少（約 −0.05〜−0.1s）。instructions は ±0.3% のノイズ内（符号がそろわない）。出力は全 24 run・warm（1,603/1,603 hit）・main↔new のキャッシュ相互読みで一致 |
| issue キャッシュの dep-hash registry で、グラフ鍵（全 package の全ファイルの stat＋SHA-256）を package ごとに並列に digest し、registry miss のときの全 package の self-hash（全ファイルの読み込み＋blake3）も並列に回す（V9-62。直列区間の並列化） | — | — | 0（`guff-runner/src/cache.rs` の `graph_key_for_packages`・`package_graph_digest`・`set_dep_hashes`。registry の schema は v2→v3、中身は同一） | キャッシュの効いた run の wall が prometheus 0.16→0.11s・buildkit 0.14→0.11s・cluster-api 0.19→0.14s、1 ファイル編集直後の run が 1.64〜1.69→1.40〜1.43s・0.89〜0.93→0.79〜0.84s・1.06〜1.32→0.89〜1.13s（全ペア同符号）。user CPU と instructions は中立。出力は 3 repo の cold／warm で一致、registry の 1,731 entries も一致 |
| `//nolint` の索引（`NolintIndex::build`）は全ファイルを 1 スレッドで読み直して comment パースしていたのを、ファイルごとの読み込み・パース・範囲抽出を rayon で並列にし、package と test variant で重複するパスは 1 回だけ読む。マージは元のファイル順で逐次に行い、unknown linter の集合（`nolint:x,all` で clear される順序依存）は出現ごとの操作列として再生する（V9-63。直列区間の並列化） | — | — | 0（`guff-lint/src/nolint.rs` の `build`・`scan_file`） | `issues+filter` 段が prometheus 0.03→0.02s・buildkit 0.03→0.01s・cluster-api 0.04→0.02s、キャッシュの効いた run の wall が 0.11→0.10s・0.11→0.09s・0.14→0.12s（3 repo × 5 ラウンドの全ペア同符号）。出力は 3 repo の cold／warm／`--no-cache` と stderr で一致 |
| キャッシュの効いた run の `load_graph` 段で、(a) `connect_imports` が一時的に握る `Arc` のせいで `make_mut` が全 `Package` を複製していたのをやめ、(b) 消すものが無い package では `clear_unrequested_fields` が `make_mut` を呼ばないようにし、(c) native list キャッシュの `deps` を graph 全体の文字列表＋添字にし、`go_files` と等しい `compiled_go_files` を省き（v8→v9。prometheus 15.7→5.4 MB）、(d) キー計算の走査で symlink 以外の stat を省く（V9-64。直列区間の仕事量） | — | — | 0（`guff-packages/src/load.rs` の `connect_imports`・`clear_unrequested_fields`・`has_unrequested_fields`、`native_cache.rs`） | キャッシュの効いた run の wall が prometheus 0.10→0.08s・buildkit 0.09→0.08s・cluster-api 0.12→0.09s、`load_graph` 段 0.04〜0.06→0.03s、instructions −4〜−7%（3 repo × 5 ラウンドの全ペア同符号）。出力は 3 repo の warm／`--no-cache` で一致 |
| SHA-256 を sha2 0.10→0.11（SHA-1 も sha1 0.10→0.11）にして、aarch64 で ARMv8 の SHA 命令を使う。0.10 は aarch64 で C の `asm` feature が無いとソフトウェア実装で、キャッシュの効いた run の CPU の 16% が `compress256` だった。0.11 は実行時検出（`cpufeatures`）で純 Rust の intrinsics を使い、Windows や SHA 拡張の無い CPU では従来どおりソフトウェアに落ちる（V9-65。依存の更新だけ） | — | — | 0（`Cargo.toml` 6 本と `Cargo.lock`。digest 0.10 系の重複依存も消えた。コード変更なし） | キャッシュの効いた run の instructions が prometheus 3.30〜3.67→2.51〜2.53G（−24%）・buildkit 3.22〜3.55→2.54〜2.56G（−21%）・cluster-api 4.43〜4.93→3.27〜3.31G（−26%）、user CPU 0.14→0.10s・0.13→0.09s・0.18〜0.20→0.12s、wall 0.08→0.07s・0.08→0.07s・0.09〜0.10→0.08s（全ペア同符号）。編集直後の run −2.5〜−5%、`--no-cache` −0.4〜−0.8%（instructions）。出力は 3 repo の warm／編集直後／`--no-cache` で一致、キャッシュのファイル名（SHA-256 の鍵）も main と同一 |
| 生成ファイル判定（`generated::is_generated`。formatter と `exclusions.generated` の両方が呼ぶ）が、ファイル全体を `String::from_utf8_lossy` で検証してから行に分けていたのを、`\n` で分けて 1 行ずつ lossy にする。走査は package 句の数行先で止まるので、残りの検証が丸ごと無駄だった（V9-66。仕事量） | — | — | 0（`generated.rs` の `lossy_lines` と呼び出し 2 箇所） | キャッシュの効いた run の instructions が prometheus 2.50〜2.52→2.43〜2.45G（−2.5%）・buildkit 2.53〜2.55→2.48〜2.50G（−1.8%）・cluster-api 3.25〜3.29→3.17〜3.21G（−2.2%）（全 15 ペア同符号）。wall は 0.07〜0.08s で中立。出力は 3 repo の warm と cold で一致 |
| 複数 formatter の check キャッシュを、formatter ごとのレコード（1 ファイルにつき formatter 数だけ open／create）から、formatter の組とソースを鍵にした 1 本の合成レコードにまとめる（V9-67。仕事量） | — | — | 0（`fmt_cache.rs` の `get_multi`／`put_multi`、`check_file_multi`） | キャッシュの効いた run の instructions が prometheus 2.40〜2.77→2.12〜2.13G（−12%）・buildkit 2.42〜2.75→2.22〜2.23G（−8%）・cluster-api 3.13〜3.61→2.73〜2.75G（−13%）（全 15 ペア同符号）。cache 有りの cold も 102.9〜103.1→101.6〜101.8G（−1.3%、作るファイル 1,992→664）。wall は中立。出力は 3 repo の warm と cold で一致 |
| issue キャッシュの鍵（グラフ鍵の package digest・self-hash・action id・direct/all の依存 hash）を、行ごとの `format!` で String を作ってから hasher に渡していたのを、同じバイト列を断片のまま渡す（整数は stack 上で 10 進化）。`deps` と `compiled_go_files` の複製、依存 hash の `String` 複製もやめる（V9-68。仕事量） | — | — | 0（`guff-runner/src/cache.rs` の `sha_line`・`decimal`） | キャッシュの効いた run の instructions が prometheus 2.12〜2.13→1.89〜1.90G（−11%）・buildkit 2.32〜2.33→2.08〜2.09G（−10%）・cluster-api 2.80→2.40〜2.41G（−14%）（r2〜r6 の全 15 ペア同符号）。wall は中立。出力と、キャッシュディレクトリのファイル名集合（＝鍵）は 3 repo で main と一致 |
| キャッシュ鍵（グラフ鍵の package digest と self-hash）でファイルを並べるとき、全ファイルが同じディレクトリの素の名前なら `Path` の component 比較ではなくバイト比較で並べる（順序は同じ。V9-69。仕事量） | — | — | 0（`guff-runner/src/cache.rs` の `sort_paths`） | キャッシュの効いた run の instructions が prometheus 1,917〜1,922→1,906〜1,910M（−0.55%）・buildkit 2,089〜2,095→2,081〜2,084M（−0.48%）・cluster-api 2,397〜2,399→2,391〜2,394M（−0.23%）（全 24 ペア同符号）。wall は中立。出力とキャッシュのファイル名集合（＝鍵）は 3 repo で main と一致。同じ回に `stat` を減らす 2 案（`statat`、`getattrlistbulk`）は NO-GO |
| `Package.deps` を `Vec<String>` から `Vec<Arc<str>>` にし、native list キャッシュの復元（`into_driver_response`）と native lister の変換（`DepInterner`）で、同じ id を 1 つの `Arc` で共有する。キャッシュの効いた run は 36.8 万本の String 確保と memmove が消え、以降の `Package` 複製もポインタのコピーになる（V9-70。仕事量） | — | — | 0（`guff-packages` の `package.rs`・`native_cache.rs`・`native.rs`、読み手は `&str` で受ける） | キャッシュの効いた run の instructions が prometheus 1,894〜1,899→1,842〜1,849M（−2.7%）・buildkit 2,064〜2,068→2,016〜2,021M（−2.3%）・cluster-api 2,377〜2,381→2,283〜2,287M（−4.0%）（全 24 ペア同符号）。cold（空の GUFF_CACHE）は 101.7〜101.9G で中立。出力とキャッシュのファイル名集合（＝鍵）は 3 repo で main と一致 |
>
> どれも「一番太いヴァリアント 1〜2 個が、全ヴァリアントの値段を決めていた」で、
> 直し方も同じ（`Box` に入れる）、壊れる箇所も 1〜12 個と小さい。
> **`Expr` と `TypeData` には const assert を置いて再膨張を build エラーにしてあります。**
>
> **効果は逓減しています**（−23% → −150 MiB → −38 MiB）。
> 4 つ目を探す前に §4.1 の注意書きを読んでください。
>
> ### 2 番目に重要な結論 — **`preorder CPU` は走査のコストではありません**
>
> 第5弾以降ずっと引用されてきた「preorder が analyze CPU の 28.7%」は、
> **走査 + 全アナライザのコールバック本体**の合計です。カウンタが計っているのは
> `visit_masked` で、`visit_masked` はコールバックを呼ぶからです。
>
> `GUFF_DEBUG_PREORDER_NULL=1` で走査だけを計り直すと:
>
> ```
> inspect preorder: 16744 calls, 9620311 scanned, 7375746 delivered,
>                   1.61s total CPU (27.9% of analyze CPU)
>   of which traversal only: 0.04s (2.3%); callbacks 1.58s
> ```
>
> **走査は 0.04s。** V8-4（ruff 方式の融合トラバーサル）の上限は
> analyze CPU の **0.7%** であって 20〜30% ではありません。**やらないでください。**

---

## 0. 第8弾のタスクがどうなったか

| タスク | 第8弾の見積もり | 実測 | 判定 |
|---|---|---|---|
| V8-1 アーム別カウンタ | — | — | **DONE**（landed） |
| V8-2 `format_checks` の内訳 | 「wall に効く唯一の大物」 | wall 効果 **0.00s** | **測って確定 / 部分的に着手** |
| V8-3 wide scan の 3 本 | preorder CPU −0.3〜0.5s | **−0.01s** | **実装済み・効果は誤差以下** |
| V8-4 融合トラバーサル | analyze CPU −20〜30% | 上限 **0.7%** | **NO-GO** |
| V8-5 依存型情報の遅延化 | peak RSS の主因 | seed 866 MiB < root 型検査 768+ MiB | **前提を訂正 / 別解で −23%** |
| V8-6 `--watch` に型を保持 | 1.51s → 0.05〜0.1s | 未着手 | **§4 に再掲** |

### 0.1 V8-2 — `format_checks` は律速ではありませんでした

第8弾は phase 表の `analyze 0.66s` と `format_checks 0.69s` が並んでいるのを見て
「format が analyze を追い越した」と読みました。**format は analyze とだけ重なるのではなく、
`go list` を含む run 全体と重なります**（`run_and_write_inner` がプロセス開始直後に
spawn する）。phase 行が自分で報告している `waited` がその答えです:

| fmt threads | phase ran | wall waited |
|---:|---:|---:|
| 1 | 2.03s | 0.54s |
| 2 | 1.15s | 0.00s |
| **3（既定）** | **0.64s** | **0.00s** |
| 6 | 0.43s | 0.00s |

**既定の 3 スレッドで 0.00s。約 0.9s の余裕があります。**
`format_checks` を速くしても wall は 1 ミリ秒も縮みません。

内訳は `GUFF_DEBUG_CACHE=2` で出るようになりました（V8-2 の本来の宿題）:

```
guff:     format stage CPU (summed over 3 fmt threads, not wall):
             read+filter   0.023s (1.3%)
            shared parse   0.139s (7.9%)
                     gci   0.634s (33.6%)
                 gofumpt   0.745s (40.7%)
      format (own parse)   0.312s (17.8%)   ← goimports（別モードで自前 parse）
                    diff   0.000s (0.0%)
```

gci の 3 分の 1 は**全ファイルの 2 回目の parse** でした。gci は import ブロックを
組み直して gofmt に渡し、gofmt がそれをもう一度 parse します。組み直した結果が
元のバイト列と同一でも、です。そして**必ず同一になりませんでした** —
`reconstruct` が最初の spec だけインデントせず gofmt に任せていたので、
`dist == src` は 589 ファイル全部で成立しませんでした。
最初の spec も字下げすると（gofmt がどのみち字下げし直すので gci の出力は不変）
589/589 が共有 parse を再利用します。**format CPU 1.886s → 1.750s。**

**残りをやる価値**: wall にはゼロ。CPU で ~1.7s（全体 8.7s の 20%）。
`gofumpt` の 0.745s は「fumpt ルール適用 + 印字」で、印字は避けられません。
**CPU/電力を目的に明示して着手するなら、次は goimports の自前 parse を
共有 parse に寄せる**（parser mode が `ALL_ERRORS | SKIP_STAMP_NODE_IDS` で違うので、
そこを揃えられるかの調査から）。

> **やらなかったこと（意図的）**: 「gofumpt の出力が src と一致するなら
> `gofmt(src) == src` も言えるので gci の印字は丸ごと省ける」という推論は成立します
> （gofumpt は gofmt と同じ printer config で印字し、printer は自分の出力に対して冪等）。
> ですが**gci の答えが gofumpt の結果に依存する**構造になり、
> 依存先が「printer の冪等性」という、どこにも強制されていない性質です。
> wall 効果ゼロのために入れる複雑さではないと判断しました。

### 0.2 V8-3 — アーム選択は正しくなりましたが、賞金がありませんでした

`MAX_MERGE_KINDS = 4` を「グループの実サイズで選ぶ」に変えるのは**正しい**です。
`errcheck`（6 kind / 窓の 5%）が `gocritic`（20+ kind / 窓の 42%）と同じアームに
落ちていたのは、kind の**個数**を見ていたからで、定数を上げれば gocritic が 17 倍遅くなります。

直した結果、errcheck の scanned は **1,606,518 → 88,210**（delivered は 84,173 で不変）。
copylocks と gocritic は算数どおり scan に残ります。

**ただし whole-run では見えません。** 交互 A/B 6 ラウンドで CPU **−0.3%**、
median と min が符号で食い違う＝ノイズです。第8弾は「1.6M ノードを scan するのは高い」
という前提で 0.3〜0.5s と見積もりましたが、**1.6M ノードの scan は 0.05s** でした。

副産物として `Events` を `{ptr, kind}` の配列から **2 本の配列**に分けました。
`{*const (), NodeKind}` は 8 + 1 + パディング 7 = 16 バイトで、
wide scan は kind しか読みません。分けると scan は 1 ノード 1 バイトになり、
配列自体も 44% 小さくなります。

### 0.3 V8-4 — 上限が 0.04s なので作りませんでした（ルール14）

§📌 のとおり。`GUFF_DEBUG_PREORDER_NULL=1` で走査だけを計れます。

> **実装上の注意**: この計測の最初の版はコールバックを `|_| {}` にしていました。
> LLVM は「副作用のないコールバック」を見て `NodeRef` の再構築ごと削除し、
> アームの 1 本を `group.len()` に畳みます。**0.02s と出ますが、それは
> 「走らなかった走査」の値段です。** `black_box(n)` で
> 「イベントを訪ね、使える `NodeRef` を手渡す」までを固定してください。

### 0.4 V8-5 — RSS の主因は依存の型情報ではありませんでした

`GUFF_DEBUG_RSS=1` の実測（改善前）:

```
rss now  187 MiB (seed build start)
rss now  896 MiB (seed build done, +709 MiB)   ← 依存の型情報（V8-5 の狙い）
rss now 2083 MiB (post typecheck_roots, +1186 MiB)  ← root の型検査。こちらが大きい
rss now 2445 MiB (post analyze, +363 MiB)
```

**seed が積むのは 709 MiB、root の型検査が積むのは 1186 MiB。**
V8-5 は小さい方の半分を狙っていました。そして内訳:

```
type arenas: types=545.6MiB objects=230.0MiB scopes=35.5MiB … (types_total=843.4MiB)
Info maps:   136.2MiB
AST est:     294.2MiB envelope (1606518 nodes × ~192B)
```

この `× ~192B` が §📌 の入り口です。しかも `Stmt` は 656B なので
**実際の AST はこの見積もりより大きい**（実測でも `Expr` の縮小は
envelope 見積もりの −171 MiB に対して RSS を −418 MiB 動かしました）。

`Expr`/`Stmt` を縮めた後:

```
rss now  866 MiB (seed build done)
rss now 1634 MiB (post typecheck_roots, +768 MiB)
rss now 1931 MiB (post analyze, +297 MiB)
type arenas: 843.4MiB（不変） / Info maps 136.2MiB（不変）
AST est:     122.6MiB envelope (1606518 nodes × ~80B)
```

**型アリーナ 843 MiB は 1 バイトも動いていません。** V8-5 が本当に狙うべきはここで、
それは `types=545.6MiB` の中身の話です。そして開けてみると
**`Expr` とまったく同じ問題**でした（§V9-3）: `capacity × size_of::<TypeData>()` の
`TypeData` が 112 バイトあり、`Interface` と `Named` を `Box` に入れて 72 バイト、
**peak RSS さらに −150 MiB**。残りは `ObjectData`（104 B × 約 2.3M）と、
intern の重複率（未計測）です。

---

## 1. この回のベースライン（次回はこの数字を基準に）

この回のぶん（#10 / #11 / #12）を全部入れた main を `cargo build --release` した直後、
静かなマシンで prometheus `./...`（3 回の中央値）:

| 条件 | wall | CPU | peak RSS |
|---|---:|---:|---:|
| cold（`GUFF_CACHE` 空 + `--no-cache`） | **1.98s** | 10.5s | **1779 MiB** |
| seed warm / issue cold | **1.36s** | 8.5s | **1717 MiB** |
| 完全 warm（無変更） | 0.13s | 0.14s | **121 MiB** |
| cold `-j 1` + `RAYON_NUM_THREADS=1` | **4.90s** | — | **1590 MiB** |

第8弾の同じ表（`b18da95`）との差:

| | 第8弾 | 第9弾 | |
|---|---:|---:|---|
| cold wall | 2.33s | 1.98s | −15% |
| seed warm wall | 1.51s | 1.36s | −10% |
| seed warm peak RSS | 2517 MiB | 1717 MiB | **−32%** |
| `-j 1` wall | 5.48s | 4.90s | −11% |

RSS の内訳（`GUFF_DEBUG_RSS=1`, post analyze）:

```
type arenas: types=350.7MiB objects=145.1MiB scopes=35.5MiB names=8.5MiB
             intern=23.5MiB  (types_total=563.8MiB)
Info maps:   136.2MiB
AST est:     122.6MiB envelope (1606518 nodes × ~80B)
attributed:  839.6MiB of 1743 MiB
```

> **次に大きいのは、attribution が名前を付けられていない 900 MiB です**
> （SSA IR / allocator / stack）。`types=350.7MiB` はまだ大きいですが、
> slot サイズで削れる分はもう取り切りました — 次は**本数**（intern の重複率）の話で、
> それは §V9-3 のとおり未計測です。

seed warm の phase 内訳と、**wall のクリティカルパス**:

```
load_graph      0.23s ┐
typecheck_roots 0.57s ├ この 3 本は直列。合計がほぼ wall。
analyze         0.53s ┘   （うち seed dep check 0.33s は typecheck_roots の内数）
issues+filter   0.03s
────────────────────────
format_checks   0.55s  ← 直列ではない。プロセス開始から重なり、waited 0.00s
wall            1.36s
```

> **phase 表の読み方（第8弾がここで転びました）**: `format_checks` の行は
> **クリティカルパスの上にありません**。wall を足し算で確かめるときは
> `load_graph + typecheck_roots + analyze + issues` を足してください。

---

## 2. 次にやると効くこと（優先順）

### V9-1 — `Ident` の `name: String` をインライン化する（**測って NO-GO / 2026-11-28。§3.5**）

`Expr` を 80 バイトにした今、いちばん多いノードは `Ident`（**64 バイト**）です:

```rust
pub struct Ident {
    pub name_pos: Pos,                                            //  8
    pub name: String,                                             // 24 + ヒープ確保 1 回
    pub obj: Mutex<Option<Arc<crate::scope::Object>>>,            // 16
    pub id: u32,                                                  //  4
}
```

**識別子 1 つにつきヒープ確保が 1 回**走ります。`err` / `x` / `ctx` / `nil` のような
短い名前が大半なので、22 バイト以下をインラインに持つ文字列型にすれば
確保がまるごと消えます。プロファイルでは `mi_malloc_aligned` + `mi_free` +
`mi_page_free_list_extend` + `_mi_theap_realloc_zero` で **CPU の 6.7%** です。

**GO/NO-GO の測り方**: `Ident` の生成数（= parse したノードのうち Ident の数）を
`GUFF_DEBUG_CACHE=2` に出し、`mi_malloc` の呼び出し数と突き合わせる。
`Deref<Target = str>` を持つ型にすれば `.name == "foo"` も `format!` も通るので、
壊れるのは `ident.name = ...` の代入だけのはずです（V8 の boxing と同じ形の調査から）。

> **2026-11-28 追記 — 作って測ったら効きませんでした（§3.5）。** 代わりにプロファイルで
> 見つかった **AST の deep clone（CPU の 4.8%）** を §V9-6 にまとめ、一部を直しています。

### V9-6 — 熱い経路で AST を deep clone しない（**一部完了 / 2026-11-28**）

V9-1 の確認のために `samply` で seed warm を取り直したところ、`mi_malloc` / `mi_free` 系の
6.8% は**どこか 1 箇所に集まっていません**（呼び出し元の最大が printer の 0.47%）。
代わりに、`Expr` / `Stmt` / `FuncDecl` などの `Clone::clone` を**包含時間**で数えると
**CPU の 4.8%** ありました。呼び出し元の上位:

| 呼び出し元 | 包含 CPU | 何を clone していたか | 状態 |
|---|---:|---|---|
| `parser_resolver::{declare, walk_func_decl, short_var_decl, …}` | 約 1.5% | `ObjDecl` に入れる宣言ノード。`declare` が**識別子ごとに `decl.clone()` して元を捨てる**ので、`FuncDecl` は本体ごと 2 回、`var a, b, c` は 4 回、`x, err :=` は文が 2 回 | **完了**: `ObjDecl` を `Box` → `Arc`。1 宣言 1 clone |
| `guff_ssa::builder::build_syntactic_body` / `if` / `for` | 約 0.5% | `self.stmt(&Stmt::BlockStmt(s.body.clone()))`。入れ子の本体を**深さの回数だけ**コピー | **完了**: `Builder::block_stmt(&BlockStmt)` |
| `guff_types::return_check::{is_terminating, has_break}` の `if` | 小 | 同じ `Stmt::BlockStmt(s.body.clone())` の形 | **完了** |
| `ssautil::load::build_package_for_analysis` | 0.51% | `builder/mod.rs` の `f.syntax_decl = Some(fd.clone())`（全関数の `FuncDecl` を本体ごと） | **完了**: 読み直すのはジェネリック関数のインスタンス化だけなので、型パラメータを持つ関数だけ `Arc` で保持。他の読み手 2 つ（purity の「ソースがあるか」と nilness の `func` 位置）は新設の `syntax_pos` を見る。prometheus cold で instructions −0.53%、peak RSS −46 MiB（交互 3 ペア、全ペア同符号）、findings 同一 |
| `guff_ssa::builder::Builder::address` | 約 0.55% | `emit_call` / `assign` から来る `Expr` の clone | **完了**: lvalue（`Address` / `LazyAddress` / `LazyIndexAddr`）が `Option<Expr>` の代わりに `Copy` の `DebugExpr`（id・pos・reflect 名・blank か）を持つ。`emit_debug_ref` が読むのはこれだけ。staticcheck の SA4006/SA4031 が有効だと buildir は `GLOBAL_DEBUG` で組むので「debug 無効時だけ clone を省く」では主経路に効かない。prometheus cold 交互 3 ペア: instructions −0.3%（全ペア同符号、1 回目の A は warm-up で除外）、RSS 中立、findings 58 件同一。DebugRef 列は全 lvalue 形の単体テストで main と一致（そのテストの doc に、以前からある go/ssa との差を書いた: 合成リテラル要素スロットの DebugRef が出ない） |
| `gofumpt::fumpter::apply_file` | 0.39% | `FuncDecl` の clone | **完了**: 出どころは `join_lone_decls` の `old[i].clone()`。結合しない宣言（`FuncDecl` の本体ごと）も含め**ファイルの全宣言**を毎回コピーしていた。`old` を `Vec<Option<Decl>>` にして各宣言を 1 回だけ move（`break` で抜ける経路は取らずに残すので、止めた宣言が次の起点になる）。結合する `GenDecl` の二重 clone も消えた。prometheus cold 交互 4 ラウンド（gofumpt 有効）: instructions −0.4%（138.9G→138.4G、warm-up の 1 回目を除く全ペア同符号）、RSS 中立、findings 58 件同一。全分岐の形を `gofumpt_join_lone_decls.*.go` の単体テストで旧実装とバイト一致 |
| `facts::deprecated::run` | 約 0.5% | `Decl` の clone と `File` の drop | **完了**: 出どころは `run` の `pass.files().to_vec()`（`&mut pass` を呼びながら歩くために**パッケージの全 AST を毎回 deep clone**）。`Pass::files()` を `&self` ではなく pass の寿命 `'a` で借用を返すようにして、コピーをやめた。prometheus cold 交互 4 ラウンド（1 回目の A は warm-up で除外）: instructions −0.35%（146.9G→146.4G、全ペア同符号）、peak RSS −35 MiB（全ペア同符号）、findings 174 行バイト一致 |
| `govet::loopclosure::walk_stmt` | — | `Stmt::BlockStmt(s.body.clone())` の同じ形（プロファイル上位には出ていない） | **完了（互換修正として）**: 手書きの walk ごと、上流の `ast.Inspect` 相当（`preorder_prune`）に置き換えた。fixture を書いたら walk が 24 件中 11 件を取りこぼしていたため。詳細は COMPAT-HARDENING §4 2026-11-29 |

**完了分の効果**（prometheus `./...`、main `3e44c88` 比、`/usr/bin/time -l` の
**instructions retired**、交互 3 ラウンド。ばらつきは ±0.1G）:

| | before | after | |
|---|---:|---:|---|
| seed warm | 105.6 G | **103.4 G** | **−2.1%** |
| cold | 142.2 G | **139.9 G** | **−1.6%** |

wall / CPU / peak RSS は交互 6 ラウンドで向きは揃っていますが（seed warm CPU −3.9%、
cold CPU −1.7%）、計測時の load average が 3.5 前後あり、この差は揺れの幅に入ります。
findings は 174 行でバイト一致。

> **測り方のメモ**: macOS の `/usr/bin/time -l` は `instructions retired` を出します。
> 負荷のある機械でも 3 ラウンドで ±0.1%（wall は ±10%）に収まるので、
> **「仕事を減らす」変更の GO/NO-GO にはこれを先に見てください。**
> 並列度・ロックの変更は instructions に出ないので、そちらは従来どおり wall で。

### V9-2 — `Stmt` を 320 バイトからさらに縮める（**完了 / 2026-11-28。320 → 168 B、RSS −66 MiB**）

**見立ては半分外れていました。** 「`RangeStmt` を `Box` に入れれば次点まで落ちる」と
書いていましたが、ヴァリアント別に測ると次点は `SendStmt` ではなく **`DeclStmt`（312 B）**でした。
`Decl` が `FuncDecl`（`FuncType` をインラインで持つ）を抱えているからで、
**文の位置の `DeclStmt` は `GenDecl` しか持てない**のにその値段を払っていました。
`RangeStmt` だけ箱に入れても 320 → 312 B にしかなりません。

| ヴァリアント | size | | ヴァリアント | size |
|---|---:|---|---|---:|
| **`RangeStmt`** | **320** | | `IncDecStmt` | 96 |
| **`DeclStmt`** | **312** | | `LabeledStmt` / `ExprStmt` / `BranchStmt` / `TypeSwitchStmt` | 80 |
| `SendStmt` | 168 | | `GoStmt` / `DeferStmt` / `CaseClause` | 72 |
| `IfStmt` / `ForStmt` | 160 | | `AssignStmt` | 64 |
| `SwitchStmt` | 152 | | ほか | ≤ 56 |

2 つを `Box` に入れて **`Stmt` 320 → 168 B**（`ast.rs` に `STMT_STAYS_SMALL` ≤ 176 を追加）。
**壊れた箇所は 3 つ**（parser の構築 2、`s1021` の分解束縛 1）。

実測（prometheus `./...` cold、`--no-cache` + 毎回新しい `GUFF_CACHE`、交互 A/B 6 ラウンド・順序を毎回反転、
load 2.5〜3 の状態で）:

| | A（main） | B | |
|---|---:|---:|---|
| peak RSS（平均） | 1890 MiB | **1824 MiB** | **−66 MiB（−3.5%）**、6 ペアすべて同符号 |
| instructions retired（初回除く平均） | 138.47 G | 138.18 G | −0.2% |
| wall / user+sys | | | 中立（ラウンドごとの機械のドリフトの方が大きい） |

issue 集合は 12 回とも同一（`Pos.Offset` はファイルセット内の位置で実行ごとに変わるので除いて比較）。

**この先は割に合いません。** 次点の `SendStmt`（168）を箱に入れても 160、その下の
`IfStmt` / `ForStmt` は数が多く、1 文ごとの確保に見合わない。`Stmt` はここで打ち止めとします。
`Decl`（312 B）自体はファイル直下の `Vec<Decl>` にしか並ばないので触っていません。

### V9-3 — 型アリーナの slot（**`TypeData` 112 → 72 B。さらに 2026-11-29、seed の丸ごとコピーを要素単位にして peak RSS −300 MiB**）

V8-5 の正しい入口です。型アリーナ 843 MiB のうち 545.6 MiB が type slot で、
`rss.rs` はこれを **`capacity × size_of::<TypeData>()`** として数えています。
つまり `Expr` とまったく同じ形の問題でした:

| | before | after |
|---|---:|---:|
| `TypeData` | 112 B | **72 B** |

`545.6 MiB / 112 B` ＝ **約 5.1M slot**。そしてアリーナを埋めているのは
**小さい種類**です（`Slice` は 4 バイト、`Pointer` も 4）。
それが 112 バイトを占めていたのは、`Interface`(112) と `Named`(96) が
インラインだったからです。この 2 つを `Box` に入れて **peak RSS −150 MiB**
（`-j N` 1932 → 1782 MiB、`-j 1` 1785 → 1643 MiB）。attribution でも:

```
before: type arenas: types=545.6MiB objects=230.0MiB … (types_total=843.4MiB)
after:  type arenas: types=350.7MiB objects=230.0MiB … (types_total=648.6MiB)
```

**壊れた呼び出しは 2 箇所だけ**でした（アリーナがよく閉じている）。
wall と CPU は交互 A/B 2 回でどちらも符号が安定せず＝中立。
`Box` は serde に透過なので **seed overlay のディスク表現は不変**です。

**残り**:

- **`ObjectData` も同じでした（104 → 64 B、1 行 / 呼び出し 1 箇所）。**
  ヴァリアント別に測ると `Const` だけが 104 で、他は全部 ≤ 56:

  | | Var | Func | TypeName | **Const** | Nil | Builtin | PkgName |
  |---|---:|---:|---:|---:|---:|---:|---:|
  | size | 56 | 48 | 48 | **104** | 48 | 56 | 56 |

  `Const` を `Box` に入れて `ObjectData` は **64 バイト**、
  attribution の `objects` は **230.0 → 145.1 MiB**。

  > **ただし peak RSS は −38 MiB しか動きません**（1760 → 1722 MiB）。
  > **retained と peak は別物です。** 箱に出た `Const` 本体は 3.6 MiB しかなく
  > （attribution が数えるようにしました）、差の大半は
  > 「peak は analyze 中の一過性の確保で決まる」ことによります。
  > **`objects=` の減り幅を peak RSS の減り幅として引用しないでください。**
- ~~種類ごとの重複率は依然未計測~~ **測ってありました**（第2弾 B-5、`GUFF_DEBUG_CACHE=2` の
  `type arena structural dups (seed)` 行）。いまの seed は 751k 型で dup_rate 16.5%、
  残りはほぼ `Slice`（68,565 本 / 異なり 12,743）。`Slice` を intern しないのは
  revive `var-declaration` が `TypeId` の `==` で比べるためで、これは B-5 に書いてあります。
- **5.1M slot の正体は重複ではなく、seed の丸ごとコピーでした（2026-11-29、完了）。**
  seed は 751k 型しかないのに `types=354 MiB`（≒ 5.1M slot × 72 B）。
  attribution に内訳の行（`type slots: bases=… base len=… overlays len=… patched=…`）を
  足すと **`bases=6 base len=4,506,306`**＝ seed と同じ長さの base が 6 本ありました。
  root パッケージの checker は seed の base を `Arc` で共有していますが、
  base の要素を 1 個でも書くと `Arc::make_mut` が **base 全体**（`Box<Named>` /
  `Box<Interface>` の中身ごと）を私有コピーにしていました。書いていたのは 5 パッケージで、
  中身は 2 種類の遅延キャッシュです:

  | 書かれた seed 型 | 書いた箇所 | 上流 |
  |---|---|---|
  | `Interface`（complete、`tset: None`） | `compute_interface_type_set` の型集合キャッシュ | 遅延計算（同じ） |
  | インスタンス `Named`（`methods: []`） | `expand_instance_methods` → `push_method` | `Named.expandMethod` の遅延展開 |

  **直し方**: `Layered<T, const PATCH: bool>`。型アリーナだけ `PATCH` にして、共有 base の
  要素への書き込みは**その 1 要素だけ**を `patch`（bitmap + HashMap）に複製し、
  以後それが base を覆います。`freeze` / `extend_base` は patch を base に畳み戻し、
  `into_overlay`（seed wave の worker）は従来どおり base ごと捨てます。

  prometheus `./...`、交互 4 ラウンド（順序を毎回入れ替え）、findings 174 行は全ラウンドでバイト一致:

  | | before | after | |
  |---|---:|---:|---|
  | attribution `types=` | 354.4 MiB | **96.6 MiB** | `bases=6` → `bases=1, patched=22` |
  | peak RSS cold | 1769 MiB | **1459 MiB** | **−310 MiB（−17.5%）**、全ペア同符号 |
  | peak RSS seed warm | 1712 MiB | **1413 MiB** | **−299 MiB**、全ペア同符号 |
  | wall cold / warm | 2.50s / 1.74s | 2.50s / 1.74s | 中立 |
  | instructions cold | 137.6G | 139.1G | **+1.1%**（全ペア同符号） |
  | instructions warm | 102.46G | 102.73G | +0.27% |

  > **instructions は増えています。** 原因は patch の仕事量ではありません
  > （`get_patched` は 1 run で約 1500 万回、patch を作るのは 5 回だけ）。
  > `get` は**ワークスペース中の全アリーナ読み出しにインライン展開される**ので、
  > そこに足した分岐の形ひとつで codegen が数 G instructions 動きます。試した形:
  >
  > | `get` の形（全アリーナに適用） | cold instructions |
  > |---|---:|
  > | `if idx < b { patch.and_then(get) … }`（HashMap 直引き） | +1.7% |
  > | 同上＋bitmap で先に弾く | +1.4% |
  > | 同上＋遅い経路を `#[cold] #[inline(never)]` に | +1.1% |
  > | 「素通しで読める長さ」`plain` をフィールドに持つ（patch があれば 0） | **+2.8%**（悪化） |
  > | **型アリーナだけ `PATCH`**（採用。他のアリーナの `get` は main と同一コード） | +1.1%（warm +0.27%） |
  >
  > 書き手の側を消す案（seed 時点で型集合を前倒し計算する）も試しました。
  > interface 由来の 4 件は消えましたが、隠れていたインスタンス `Named` の
  > method 展開 4 件が表に出て `bases=5` にしかならず、method 展開は Checker
  > （`obj_decl`）が要るので `merge_wave` では前倒しできません。不採用。
  >
  > **計測の罠**: 「patch を読まない」（不正確な）変種は findings 同一のまま
  > −6.3% instructions を示しましたが、これは型集合が読めずに経路が変わった結果で、
  > 速さの上限ではありません。また worktree の `corpus/cache/prometheus` は
  > 本体の checkout への symlink なので、そこから `../../../target/release/guff` と
  > 書くと**本体の古いバイナリ**が走ります（最初の 1 回をこれで無駄にしました）。

- **objects / scopes の base は丸ごと複製されていません**（測定済み）。`GUFF_DEBUG_RSS=1` に
  `object slots:` / `scope slots:` 行を足しました（`type slots:` と同じ形、`SlotLayout`）。
  prometheus cold、post analyze:

  ```
  type slots:   bases=1 base len=751051  cap=1299456  overlays len=82200  cap=107056  patched=22
  object slots: bases=1 base len=1109465 cap=2153088  overlays len=120470 cap=176664  patched=0
  scope slots:  bases=1 base len=219736  cap=253952   overlays len=77077  cap=104160  patched=0
  ```

  型アリーナ以外に共有 base を書く人はいないので、`PATCH` を広げる理由はありません
  （広げると `get` の codegen が動く。上の表）。

- **base の倍々成長の余りは RSS ではありません（`reserve_exact` は NO-GO）**。
  slot の余りは type 548k×72 B ≈ 38 MiB、object 1.04M×64 B ≈ 64 MiB で、attribution の
  `types=` / `objects=` は `capacity × size_of` で数えているので余りごと計上しています。
  `merge_wave` で wave ごとに増分の合計だけ `reserve_exact` する試作（cap が len に一致する
  ことを確認）を prometheus 交互 4 ラウンドで測りました。findings 174 行は全ラウンドでバイト一致:

  | | before（中央値） | `reserve_exact`（中央値） | |
  |---|---:|---:|---|
  | peak RSS cold | 1475 MiB | 1466 MiB | 1 ペアは逆符号 = 誤差 |
  | peak RSS seed warm | 1401 MiB | 1388 MiB | 1 ペアは逆符号 = 誤差 |
  | instructions cold / warm | 139.1G / 103.1G | 139.1G / 103.2G | ±0.1% |

  期待値（約 100 MiB）が出ないのは、余りの末尾が**一度も書かれていない**からです。
  OS から取った大きな確保は触ったページだけが resident になり、倍に伸ばす realloc がコピーするのは
  前の capacity までです（最後の伸長の前の cap は len より小さい）。**attribution の
  `types=` / `objects=` は RSS の上限であって、その分だけ RSS を減らせるという意味ではありません。**
  `shrink_to_fit` も同じ理由で効きません。
- 第8弾が想定した mmap + 遅延展開はその後の話です。

### V9-4 — `seed dep check` の `open()`（**測って据え置き / 難物**）

seed warm の `seed dep check` は 0.34s、その CPU の **59% が `__open`** です
（19,172 個の依存ソースを開いて内容ハッシュを取る）。

**スレッドを増やしても直りません。** 実測（`GUFF_RAYON_THREADS` を 4→10）:

| threads | seed | wall |
|---:|---:|---:|
| 4（既定） | 0.33s | 1.54s |
| 6 | 0.34s | 1.53s |
| 8 | 0.35s | 1.51s |
| 10 | 0.36s | 1.53s |

グローバル rayon プールが 4 本なのは**型アリーナの RSS を抑えるため**で
（`init_rayon_global_stack`）、速度の判断ではありません。それでも増やして
効かないので、**カーネル側で直列化している**（macOS の path 解決 + sandbox チェック）
と読むのが妥当です。

残る手は「**開く数を減らす**」だけです。有力な候補:

- `$GOMODCACHE` 配下は Go が read-only + checksum 検証で不変を保証しているので、
  **内容ハッシュではなくモジュールバージョンをキーにする**。依存の大半がこれに該当します。
- **これは意味論の変更です**（module cache を手で書き換えても検出しなくなる）。
  findings は変わりませんが、キャッシュ無効化の感度が変わるので
  **ユーザーの承認を取ってから**着手してください。Go の build cache 自体が
  同じ前提に立っている、という材料はあります。

### V9-5 — `--watch` に型 / SSA を保持させる（**未着手 / 特大。第8弾 V8-6 の測り直し**）

**第8弾が置いた「現状 1.51s → 0.05〜0.1s」は、分子も分母も違います。**
1.51s は issue キャッシュを丸ごと捨てた再実行の値で、**1 ファイル直したときの値ではありません**。
実測（`tsdb/head.go` に 1 行足して、issue キャッシュは温存）:

```
phase load_graph          0.04s
phase cache setup         0.01s  (101 hits, 17 misses)   ← tsdb に依存する root が 17 本
    seed dep check        0.26s  (seed hits 1453, misses 137)
phase typecheck_roots     0.40s  (17 pkgs)
phase analyze             0.30s  (17 pkgs)
────────────────────────────────
wall                      1.10s
```

無変更なら **0.13s**（118 hits / 0 misses）なので、`--watch` が縮められるのは
この 1.10s と 0.13s の差です。そして内訳を見ると:

- **0.26s の seed dep check は常駐なら丸ごと消せます**（依存は 1 つも変わっていないのに
  19,172 ファイルを開き直して検証している）。
- **0.40 + 0.30 = 0.70s は「17 パッケージの本物の再解析」**で、
  常駐化しても消えません。パッケージ内をさらに細かく無効化しない限り残ります。

**したがって現実的な上限は 1.10s → 0.35s 級（−68%）であって、0.05〜0.1s（−95%）ではありません。**
0.05s に届くには「変更ファイルに依存する解析だけ」＝パッケージより細かい粒度が要ります。

> **設計上の綱引き（第8弾は触れていません）**: いまの `run_one_pass` は
> **わざと** `LintResult` を毎回 drop しています（"so peak RSS during watch idle does not
> stack on type artifacts"）。型と SSA を保持するというのは、
> **エディタの裏で常駐するプロセスに ~1.9 GiB を持たせ続ける**という意味です。
> V9-3（型アリーナの内訳）を先にやるべき理由がここにあります。
> **アイドル RSS の目標値を決めてから着手してください。**

工数特大で、**間違えると古い findings を返す**という最悪の回帰になります。

### V9-7 — SSA IR のサイズ（**完了 / 2026-11-29。`Function` 1152 → 696 B、peak RSS −33 MiB**）

§1 は「attribution が名前を付けていない約 900 MiB（SSA IR / allocator / stack）」を次の大物と
書いていました。**SSA はその大半ではありません。** `GUFF_DEBUG_RSS=1` に buildir の SSA の
内訳（`guff_ssa::rss`、`capacity × size_of` ＋要素が持つ heap）と、**同時に生きている量**
（`BuildIrResult` が drop されるまで数える）を足して測りました（prometheus `./...`、cold）:

```
ssa biggest pkg=…/prometheus/tsdb 82.9MiB (overlays 6.3 + ssa 76.7: 4326 funcs, 15888 blocks, 435367 instrs)
ssa live peak≈124.7MiB across 112 buildir pkgs; summed ssa 362.0MiB =
    funcs 89.6 blocks 28.9 instrs 131.3 instr-heap 4.3 referrers 55.5
    reg_nums 7.2 instr_pos 40.3 objects 1.4 other 3.6
    (56192 funcs, 83224 blocks, 1704387 instrs)
```

- **同時に生きている SSA は peak で約 125 MiB**（peak RSS 1465 MiB の 8.5%）。
  run 全体の合計は 362 MiB ですが、パッケージごとに作って捨てるので重なりません。
  peak のほぼ全部は `tsdb` 1 パッケージ（83 MiB）です。
- 以前の見積もり（`functions.len() × 512`）は 1 関数 512 B としていました。実際の
  `Function` は **1152 B** でした。56k 関数のうち 83k ブロックを持つものは一部で、
  大半は本体の無い外部関数の stub です。それでも全員が 1152 B を払っていました。

| | before | after | 直し方 |
|---|---:|---:|---|
| `Function` | 1152 B | **696 B** | `syntax_range: Option<RangeStmt>`（320 B）と `subst: Option<Subster>`（144 B）を `Box` に入れた。yield 関数と generic instance しか使わない |
| `instr_pos` | `FxHashMap<InstrId, Pos>` | `Vec<Pos>` | ほぼ全命令に位置があるので、密な配列のほうが小さい（合計 40.3 → 18.7 MiB） |
| `Phi` | 56 B | 48 B | `comment: String` → `Box<str>` |
| `InstrData` | 56 B | 56 B | **縮まない**。`Call` も 48 B で（`CallCommon` が 40 B）、tag が乗って 56 B になる。`args` を `Box<[Value]>` にすれば 40 B になるが、builder が構築中に `push` するので見送り |

壊れた箇所は 7 個です（Box 化 2、`Phi.comment` 3、`instr_pos` を直接読んでいた 2）。
`sa1015` の fallback は `instr_pos` の走査順に依存しますが、使い道はファイル単位の判定
（stdlib version と test ファイル）なので、関数内のどの位置を拾っても結果は同じです。

実測（prometheus `./...` cold、交互 5 ラウンドで奇数回と偶数回の順序を入れ替え。出力 174 行は 10 回ともバイト一致）:

| | main（中央値） | after（中央値） | |
|---|---:|---:|---|
| peak RSS | 1465 MiB | **1432 MiB** | **−33 MiB（−2.3%）**。範囲は main 1443〜1475、after 1413〜1452 |
| instructions retired | 139.21G | 138.90G | −0.2% |
| wall / user | 2.49s / 12.10s | 2.51s / 12.17s | 中立 |

SSA の attribution では、合計が 362 → 305 MiB、同時に生きている量の peak が 124.7 → 110.6 MiB です。
peak RSS の減り幅（−33 MiB）はこれより大きくなっています。構築中に一時的に確保する分（`Function` の
move、`instr_pos` の rehash）も減ったためと読んでいますが、内訳は測っていません。
**attribution の減り幅と peak RSS の減り幅は別の量です**（§4.1）。

`Function` ≤ 696 B、`InstrData` ≤ 56 B、`Phi` ≤ 48 B に const assert を置いてあります。

**SSA で残っている大物**（同時に生きている量の比率で見る）は、`instrs`（36%）、`Function`（約 18%）、
`referrers`（`FxHashMap<Value, Vec<InstrId>>`、18%）です。どれも 1 個あたり 10 MiB 級で、
900 MiB の未帰属分の主因は **SSA の外**（allocator の断片化と、typecheck 中の一時確保）にあります。
次に RSS を追うなら、SSA ではなく `post typecheck_roots` までの一時確保を測ってください。

### V9-9 — 解析が終わったパッケージの AST をその場で捨てる（**完了 / 2026-11-29。peak RSS −103〜112 MiB**）

§4 の 7 は「Info maps 136 MiB と target AST 122 MiB は analyze が終わるまで生きている」でした。
action はそれぞれ `Arc<Package>` を持ち、graph を drop するまで手放しません。そのため、
最初の 50 ms で解析が終わったパッケージの木も phase の最後まで残っていました。

**AST を読むのは、そのパッケージ自身の action だけです。** analyze 中に `pkg.syntax` を読む本番コードは
`Action::execute`（`Pass::files` / `Pass::pkg`）の 1 箇所だけです。`InspectResult` の生ポインタと
`result_of` も、同じパッケージの依存 action からしか渡りません（`execute` が `Arc::ptr_eq` で絞っています）。
analyze の後で木を読む箇所もありません。issues は `fset` から、nolint はディスクから再パースして、
`--fix` は位置から作ります。watch は毎回新しく typecheck するので、同じ `Arc` を 2 回解析することはありません。

そこで次のように変えました。
- `Package.syntax` を `Syntax` 型にしました。`Vec<File>` に deref し、`unsafe fn release(&self)` を持ちます。
- `Sched` がパッケージごとに残りの action 数を数え、0 になった worker が `release` します。
- これは `RunnerOptions::release_syntax` で opt-in にしてあり、立てているのは `guff run`（`run_linters_on_graph`）だけです。
  同じパッケージを 2 回解析するテストやライブラリ利用者が、空の木を受け取らないようにするためです。

壊れた本番の箇所は 2 個でした（代入 2）。テストの struct リテラルは `.into()` を足しただけです。

実測（prometheus `./...`、main と交互、出力 174 行は全実行でバイト一致）:

| | main（中央値） | after（中央値） | |
|---|---:|---:|---|
| seed warm peak RSS（4 ラウンド） | 1400 MiB | **1298 MiB** | **−103 MiB（−7.4%）**、全ペアで同符号 |
| cold peak RSS（4 ラウンド） | 1442 MiB | **1330 MiB** | **−112 MiB（−7.8%）**、全ペアで同符号 |
| `-j 1` peak RSS（2 ラウンド） | 1193 MiB | 1096 MiB | −97 MiB |
| instructions retired | warm 101.69G / cold 138.92G | 102.64G / 139.77G | **+0.9% / +0.6%**（`-j 1` は +0.2%） |
| wall | warm 1.57s / cold 2.58s | 1.64s / 2.60s | +0.02〜0.04s（ノイズ幅） |

instructions の増分は、木を drop する仕事そのものです。main は木を解放せず、プロセス終了まで
リークさせていました（`Teardown::LeakOnProcessExit`）。`-j 1` では +0.2% にとどまるので、
並列時の大半は**スレッドをまたぐ free**の分です。木を確保したのは typecheck の global pool で、
free するのは analyze の pool だからです。

**測って分かったこと（次の人へ）**:
- **macOS では、mimalloc が解放しても `ps` の RSS は下がりません。** `GUFF_DEBUG_RSS=3` の破壊的な
  category probe は、全カテゴリを落としても `+0 MiB` と出ます。global pool の全スレッドに
  `mi_collect(true)` を broadcast しても同じです。mimalloc の stats は `purged 1.7 GiB` と言いますが、
  RSS は動きません。**それでもページは使い直されます。** 全部落とした後に 200 MiB を確保し直すと、
  RSS の増分は +2 MiB（同じスレッド）／+36 MiB（新しいスレッド）／+0 MiB（pool）でした。
  なので「何を落とせるか」は probe では測れず、**早く落として peak を測る**しかありません。
- **Info maps だけを落としても効きません**（−12〜−53 MiB、符号は揃うが小さい）。`types_info` は
  `TypecheckArtifacts::info` と同じ `Arc` なので、package 側の参照を外しても本体は解放されないからです。
  ~~やるなら artifacts（型アリーナ）ごと落とす必要があります。~~ **→ §V9-10: 両方の参照を外せば
  アリーナは残したまま取れました（−43〜49 MiB）。**
- **analyze の直前に全スレッドで collect するだけでは効きません**（4 ラウンドで −45〜+17 MiB、符号が揃わない）。
  V9-8（§3.6）と同じく、効くのは「解放したものを後の確保が使い直せる」ことだけです。

### V9-10 — 解析が終わったパッケージの Info maps をその場で捨てる（**完了 / 2026-11-30。peak RSS −43〜49 MiB**）

V9-9 の続きです。`Info`（`types`/`defs`/`uses`/`selections`… の map）は 1 つの `Arc` を
`Package::types_info` と `TypecheckArtifacts::info` の 2 か所が持っています。V9-9 の時点で
「package 側だけ外しても効かない」と分かっていたので、**両方を同じタイミングで外しました**。

**読み手の洗い出し**（ここが論点でした）:
- analyze 中に他パッケージの artifacts を読む本番コードは、fact の継承（`inherit_facts` →
  `remap_facts` → `encode_fact_store`）だけです。importer の action が**依存側の** artifacts を
  読みます。依存側の action が全部終わった後でも読まれるので、**アリーナ（`types`/`objects`/
  `scopes`/`packages`）は落とせません**。ただし objectpath が使うのはアリーナだけで、`info` は読みません。
  **2026-12-22（V9-116）: この経路はもう依存側の artifacts を読みません。** 依存の fact は action の完了時（または cache から）1 回だけ encode され、importer はその列を自分の arena に decode します。
- `Pass::types_info` とその派生（typeindex・buildir・`code.rs` の helper 群）は、すべて自分の
  パッケージの `pkg.types_info` / `pass.pkg().type_artifacts` から借ります。`pass.pkg().imports` を
  辿る analyzer（bodyclose・inline）が読むのはファイルパスと `dir` だけです。
- analyze の後で `Info` を読む箇所はありません（issues・nolint・`--fix` は V9-9 と同じ理由）。
  `GUFF_DEBUG_RSS=1` の `post analyze` の attribution は、解放後の値（Info maps が小さい）を出します。
- buildir などの SSA `Program` が `Arc` を clone して持っているぶんは、その action の結果が
  `release_finished_deps` で落ちるまで残ります。安全側です（効果が少し減るだけです）。

実装は V9-9 と同じ形です。`Releasable<T>`（`UnsafeCell` に `Deref` と `unsafe fn replace` を足しただけ）で
2 つのフィールドを包み、`Sched::release_finished_syntax` が木と一緒に `None` / 空の `Arc` を入れます。
opt-in のフラグも同じ `RunnerOptions::release_syntax` です。壊れた本番の箇所は代入と構築の 6 個と、
`load.rs` の move 2 個でした。残りはテストの struct リテラルに `.into()` を足しただけです。
`parallel_test` の `release_syntax_keeps_diagnostics_and_frees_trees` は、Info が空になり
アリーナが残ることも確かめます。

実測（prometheus `./...`、main と交互、出力 58 件は全実行で一致。`Pos.Offset` は除いて比較）:

| | main（中央値） | after（中央値） | |
|---|---:|---:|---|
| cold peak RSS（4 ラウンド） | 1350 MiB | **1301 MiB** | **−49 MiB（−3.6%）**、全ペアで同符号（−12〜−64） |
| seed warm peak RSS（4 ラウンド） | 1277 MiB | **1235 MiB** | **−43 MiB（−3.3%）**、全ペアで同符号（−20〜−61） |
| `-j 1` peak RSS（2 ラウンド） | 1147 MiB | 1117 MiB | −30 MiB |
| instructions retired | cold 138.6G / warm 103.07G | 138.55G / 103.10G | 中立（±0.1%） |
| wall | cold 2.42s / warm 1.73s | 2.43s / 1.75s | 中立 |

V9-9 と違って instructions が増えないのは、map の free が木の free（ノード単位で数百万回）より
ずっと少ない回数で済むからだと考えています（未検証）。

### V9-11 — printer の size probe を最初の改行で打ち切る（**完了 / 2026-11-30。formatter の instructions −22〜25%、prometheus `run` −5.6%**）

V9-10 の後に prometheus cold を `samply` で取り直すと（待機を除いた CPU の内訳）、formatter
（gofumpt＋gci の共有経路と goimports）が CPU の約 19% で、その**約半分が `Printer::node_size`**でした。

`node_size` は go/printer の `nodeSize` の移植です。`exprList` は、各要素の幅を測るために
`nodeSize(x, infinity)` を呼びます。上流はこのとき、要素を**丸ごと** RawFormat で `sizeCounter` に
印字して捨てます。答えが必要なのは「1 行に収まって `maxSize` 以下か」だけです。改行が 1 つ出た時点で
結果は `maxSize+1` に決まるのに、`t.Run("x", func(t *testing.T) { …100 行… })` のような
関数リテラル引数は本体ごと印字されていました。入れ子のリストでは、深さの回数だけ同じ部分木を印字し直します。

**直し方**: probe 用の sub-printer に `stop_at_newline` を立てます。`write_byte` / `write_string` が
改行（`\n` / `\x0c`）を出したら `stopped` にし、以後は `print` / `expr1` / `stmt` / 入れ子の
`node_size` を no-op にします。呼び出し元には改行 1 個を渡します。

**出力が変わらない理由**:
- 打ち切った probe の結果は、全部印字した場合と同じ `maxSize+1` です。trimmer は改行を落としません
  （`\f` は `\n` に変わるだけで、escape の中身はそのまま通ります）。
- 打ち切りで省かれるのは、後半にある入れ子の `nodeSize` 呼び出しだけです。memo（`node_sizes`）に
  入るはずだった値は、後で同じ節点を測るときに同じ値として計算されます。呼び出し元ごとに
  `maxSize` が固定だからです（要素と key は `INFINITY`、1 行の field 型は 30、`bodySize` は 100）。
  1 つの節点が 2 つの `maxSize` で測られることはありません。
- 停止中の `node_size` は memo を書きません。

実測:

| | main | after | |
|---|---:|---:|---|
| `guff fmt -E gofmt`（corpus 18.7k ファイル） | 104.8G | **78.4G** | **−25%**、出力は全ファイルでバイト一致 |
| 同上、インデントと整列を潰した版（13.7k ファイルが書き換わる） | 113.4G | **87.1G** | −23%、一致 |
| `guff fmt -E gofumpt -E gci`（整形済み／潰した版） | 234.7G / 237.9G | **181.9G / 185.1G** | −22%、一致 |
| prometheus `run` cold instructions（交互 4 ラウンド、main の 1 回目は除外） | 139.66G | **131.85G** | **−5.6%**、全ペアで同符号 |
| prometheus `run` cold user CPU | 12.46s | 11.7s | 約 −0.7s |
| wall / peak RSS | 2.50s / 1312 MiB | 2.49s / 1312 MiB | 中立（format は wall の律速ではない。§0.1） |

corpus は prometheus・kubernetes・grafana（vendor を除く）の .go と、GOROOT の go/printer testdata
です。goimports はこの比較から外しました。go.mod の無いディレクトリでは system goimports に落ちるためです。
native の goimports は gofmt と同じ `format::source_opt` を通ります。

単体テスト（`printer/size_probe_tests.rs`）は、打ち切りを test 専用の thread-local で無効にした
（上流と同じく全部印字する）結果とバイト比較します。対象は手書きの 5 ケースと、`crates/` 以下の
全 .go（そのままと、潰した版）です。手書きケースでは打ち切りが実際に発火したことも数えます。

**2 vCPU の CI runner では format が analyze と CPU を取り合う**ので、wall にも効く可能性があります（未測定）。

### V9-12 — seed が読んだ依存ファイルを analyzer が開き直さない（**完了 / 2026-11-30。instructions cold −2.4% / seed warm −3.3%**）

V9-11 の後に prometheus cold を `samply` で取り直し、**サンプルを `threadCPUDelta` で重み付けすると**
（待機を除く代わりに、実際に CPU を使った時間で数える）、self の 1 位は `__open` の **7.8%** でした。
`read` は 4.6% です。重み付けしないと `read` が 14.6% に見えますが、これはディスク待ちのサンプルを含んでいます。
`open` の呼び出し元のうち、analyze 中のものが 2 つありました。

| 呼び出し元 | `open` の CPU | 包含 CPU | 何を読んでいたか |
|---|---:|---:|---|
| `staticcheck::sa1019::dep_facts` → `scan_import_deprecated` | 2.3% | 4.0% | 依存パッケージの全ファイル（`Deprecated:` の doc を探す） |
| `govet::inline::dependency_inline_decls` | 1.1% | 2.0% | 依存パッケージの全ファイル（`//go:fix inline` を探す。296 pkg・6,911 ファイル） |

どちらもプロセス全体のキャッシュを持っていて、**重複スキャンはほぼありませんでした**（一時的な計測で
inline は 298 回中 296 種、sa1019 は 642 回すべて別のパッケージ）。コストは初回の読み込みそのものです。
しかも、どちらも読んだ直後に substring の probe をかけ、**ほぼ全ファイルを捨てていました**。
inline のうちルートモジュールのファイル（バイトがメモリに残っているもの）は 349 本だけで、
残りの 6,500 本はモジュールキャッシュと GOROOT です。

**一方で、source seed はこれらのファイルを毎回読んでいます**。warm でも、overlay キャッシュのキー
（`pkg_self_hash_from_sources`）を作るために読みます。そこで `guff_packages::source_hints` を足しました。
seed（と root の typecheck）がバイトを持っている間に、ファイルごとに「`go:fix` を含むか」
「`Deprecated:` を含むか」の 2 ビットを記録します。analyzer は、**「含まない」と記録されたファイルだけ**
開かずに飛ばします。記録が無いファイル（export data の依存・seed が読まない test ファイルなど）と、
含むと記録されたファイルは、従来どおり読みます。
`--watch` は同じプロセスで pass を重ねるので、変更されたファイルの印は `reclaim_and_invalidate` で
消します（次にそのファイルを source から読んだ pass が記録し直すまでは、analyzer が自分で読みます）。

**出力が変わらない理由**: 各ビットは消費側の probe の**必要条件**です。`go:fix` は inline の
`may_carry_fix_inline` と同じ文字列です。sa1019 の 3 つの形（`// Deprecated:`・`* Deprecated:`・
`\nDeprecated:`）はどれも `Deprecated:` を含みます。package doc の probe は、ファイルの先頭部分を探すだけです。

**キーはパスのコピーではなく、BLAKE3 の先頭 128 ビットにしました。** 最初の版は
`HashMap<PathBuf, _>` で、peak RSS が**全 8 ペアで約 +13 MiB** 増えました。表そのものは
13.4k エントリで 2〜3 MiB のはずです。増えた原因は、小さな長寿命の確保（パス 1 本約 122 B）を
seed のワーカースレッドで行ったことだと考えています。これが同じサイズクラスの一時確保（AST ノード）と
ページを共有し、ページが使い直せなくなります（§3.6 の「mimalloc の再利用はスレッド単位」と同じ現象）。
キーを固定長にすると、この増分は消えました。

実測（prometheus `./...`、`.golangci.yml`、main と交互 4 ラウンド、順序は毎ラウンド入れ替え。
出力 58 件は全 16 実行で一致（`Pos.Offset` を除いて比較）。prometheus の依存由来の SA1019 1 件も残っている）:

| | main（中央値） | after（中央値） | |
|---|---:|---:|---|
| cold instructions | 132.42G | **129.20G** | **−2.4%**、全ペアで同符号 |
| seed warm instructions | 95.93G | **92.74G** | **−3.3%**、全ペアで同符号 |
| cold wall | 2.49s | 2.45s | −0.02〜−0.05s、全ペアで同符号 |
| seed warm wall | 1.73s | 1.68s | −0.04〜−0.05s、全ペアで同符号 |
| cold max RSS | 1302 MiB | 1284 MiB | −11〜−27 MiB（全ペアで同符号。ただし揺れの幅に近い） |
| seed warm max RSS | 1237 MiB | 1241 MiB | 中立（−9〜+20） |

**測り方のメモ**: samply の mac 版は、待機中のスレッドもサンプルします。`samples.threadCPUDelta`（µs）で
重み付けすると、待機を手で除かなくても CPU 時間の内訳になります。`read` は重み付けの有無で 14.6% → 4.6% と
大きく変わりました。

### V9-13 — 「X の呼び出しか」を、名前の `String` を作らずに判定する（**完了 / 2026-11-30。instructions cold −1.3% / seed warm −1.7%**）

V9-12 の後に prometheus cold を `samply` で取り直しました（`scripts/perf-profile.py`、`threadCPUDelta` 重み）。
self の 1 位は `_platform_memmove` の 6.8% でした。呼び出し元を見ると、そのうち最大の 0.9% は
`format_inner` → `String::write_str` です。`format_inner` の呼び出し元を見ると、ほぼ全部が
`guff_analysis::code::func_name`（包含 2.5%）と `type_func_name`（包含 1.4%）でした。

呼んでいるのは `is_call_to` / `is_call_to_any` です。qf1005・sa1005・sa6006・qf1010・modernize などは、
**訪れた call すべて**に対して `"pkg/path.Name"` を `format!` で組み立てていました。比べた直後に捨てていて、
答えはほぼ全部「違う」です。SSA 側の `ssa_util::is_call_to` は `type_func_name` を使っています。
こちらはメソッドなら受け手の型を `type_string` で描画してから比べていました。

**直し方**: 描画せずに比べる関数を足しました。`func_name_is`・`type_func_name_is`・`call_name_is`・
`object_call_name_is`・`callee_full_name_is` です。
- `func_name_is` は `want` の末尾から名前と `.` を外し、残りがパッケージパスと等しいかを見ます。
- `type_func_name_is` は、まず `want` が `").{name}"` で終わり `(` で始まるかを見ます。
  受け手の型を描画するのは、これに合格したときだけです。名前が違えばここで落ちるので、ほぼ描画しません。
- `is_call_to_any` は object を 1 回だけ解決し、候補ごとに比べます。

差し替えた呼び出し元は次のとおりです。
- `code::is_call_to` / `is_call_to_any`。
- `ssa_util::is_call_to` / `is_call_to_any`。
- 直接比較していた 11 箇所（`call_name(..).as_deref() == Some("append")` の形）。
  場所は hostport・appends・s1035・sa1023・s1019・testifylint ×2・arangolint・reflectvaluecompare・
  deepequalerrors・s1012 です。

**出力が変わらない理由**: どの `_is` も「描画した文字列 == `want`」と同値です。
`tests/func_name_is.rs` で、この同値を直接確かめています。対象はパッケージパスあり・なしの両方で、
関数・値／ポインタ受け手のメソッド・generic 型のメソッド・interface のメソッド・alias 経由の呼び出しを含みます。
比べる `want` は、正解と、その前後を切ったもの・`(*`／`(interface)` に変えたものなどです。

実測（prometheus `./...`、`.golangci.yml`、profiling ビルド、main と交互 4 ラウンド、1 ラウンド目は warm-up として除外）。
出力 58 件は cold 全 8 実行で一致しました（`Pos.Offset` を除いて比較）:

| | main | after | |
|---|---:|---:|---|
| cold instructions | 128.61〜128.78G | **127.04〜127.27G** | **−1.3%**、全ペアで同符号 |
| seed warm instructions | 92.48〜92.54G | **90.90〜91.03G** | **−1.7%**、全 4 ペアで同符号 |
| cold / warm wall | 2.29〜2.40s / 1.58〜1.68s | 2.33〜2.41s / 1.60〜1.69s | 中立（揺れの内側） |
| cold max RSS | 1351〜1386 MiB | 1348〜1369 MiB | 中立 |

**残り**: `type_func_name` をそのまま文字列として使う呼び出し元がまだあります（testifylint の `new_call_meta`、
s1038、`printf_wrappers::names_of`、errcheck、sloglint など。合計で包含 1% 弱）。これらは名前を表のキーに使うので、
`_is` には置き換えられません。直すなら、呼び出しごとに描画せず object 単位でメモする形になります
（`callcheck::call_target_name_memo` が先例です）。


### V9-14 — `func_name` / `type_func_name` を `format!` なしで組み立てる（**完了 / 2026-11-30。instructions cold −1.2% / seed warm −1.7%**）

V9-13 の後に prometheus cold を `samply` で取り直すと、`code::func_name` と `code::type_func_name` は
まだそれぞれ包含 1.3% ありました。呼び出し元は 20 箇所以上に散っています（testifylint の `new_call_meta`、
sa1006、`printf_wrappers::names_of`、s1035、s1038、sloglint、errcheck、perfsprint、gocritic など）。
1 箇所あたりは 0.2% 以下なので、呼び出し元ごとに object 単位のメモを入れても割に合いません。

そこで中身を `--subtree` で見ました。`func_name` の self は、半分以上が `format_inner`・`Formatter::pad`・
`fmt::write`・`String::write_str` と、伸長の realloc（`finish_grow`・`_mi_theap_realloc_zero`）でした。
`type_func_name` も同じです。こちらは受け手の型を別の `String` に描画してから、`format!("({recv}).{name}")` で
もう 1 回コピーしていました。

**直し方**（呼び出し元は 0 箇所変更）:
- `func_name` は `path.len() + 1 + name.len()` の容量で確保し、`push_str` を 3 回します。
- `type_func_name` は 1 つのバッファに `(`、受け手の型、`).name` を順に書きます。
  受け手の型は、新設の `typestring::write_type_string` がこのバッファへ直接描画します。
  `type_string` と同じ `TypeWriter` で、`buf` を差し替えただけです。

**出力が変わらない理由**: `tests/func_name_is.rs` に 2 本足しました。旧実装（`format!` と `type_string`）を
テスト内に書き写し、関数・値／ポインタ受け手・generic 型・interface・alias・universe の `error.Error` について、
パッケージパスあり・なしの両方でバイト一致を確かめています。

実測（prometheus `./...`、`.golangci.yml`、profiling ビルド、main と交互 4 ラウンド、1 ラウンド目は warm-up として除外）。
出力 174 行は全 8 実行でバイト一致しました:

| | main | after | |
|---|---:|---:|---|
| cold instructions | 127.26〜127.39G | **125.78〜125.85G** | **−1.2%**、全ペアで同符号 |
| seed warm instructions | 89.47〜89.52G | **87.93〜87.96G** | **−1.7%**、全 4 ペアで同符号 |
| cold wall | 2.35〜2.44s | 2.39〜2.51s | 中立（揺れの内側） |
| cold max RSS | 1283〜1323 MiB | 1294〜1318 MiB | 中立 |

包含 2.6% の半分（≒1.3%）を見込んでいたので、cold はほぼ見積りどおりです。warm で cold より減ったのは、
warm では型検査が飛んで分母が小さくなるからです。

**残り**: `type_func_name` を表のキーに使う呼び出し元の、文字列そのもののコスト（1 回の確保と memmove）は
まだ残っています。ただ、最大の呼び出し元でも 0.2% なので、object 単位のメモは割に合いません。

---

## 3. 測って「やらない」と確定したもの（第8弾 §5 に追加）

### 3.1 V8-4（融合トラバーサル）を作らない

§0.3 のとおり上限 0.04s。ルール14。
`GUFF_DEBUG_PREORDER_NULL=1` で誰でも再確認できます。

### 3.2 `format_checks` を wall のために触らない

§0.1 のとおり `waited 0.00s`。CPU を目的に明示するなら価値はあります。

### 3.3 `GUFF_FMT_THREADS` を既定の 3 から上げない

4 でも 6 でも `waited` は 0.00s のままで、wall は動きません。
analyze から CPU を奪うだけです。

### 3.4 preorder のアーム選択をこれ以上いじらない

§0.2。1.6M ノードの wide scan は 0.05s しかかかりません。

### 3.5 V9-1（`Ident.name` のインライン文字列化）を入れない — 2026-11-28

自前の 24 バイト型（22 バイト以下をインライン、それ以上は `Box<str>`）を作り、
ワークスペース全体を通しました（壊れた箇所は 129 ファイル／約 250 行。
`HashMap<String, _>::get(&ident.name)` と `Vec<String>` への `collect` が大半で、
§📌 の「壊れるのは代入だけ」という見積りは外れました）。findings はバイト一致。

効果（prometheus `./...`、交互 6 ラウンドの中央値）:

| | 差 |
|---|---:|
| seed warm wall / CPU / RSS | ±0.0% / −0.4% / +0.2% |
| cold wall / CPU / RSS | ±0.0% / −0.7% / +0.8% |

**揺れの幅の中です。** 前提が違っていました: プロファイルの malloc 6.7% は `Ident` 由来ではなく、
呼び出し元が数百に散っていて、`Ident::clone` は 0.05% しかありません。
1.6M ノード中の `Ident` 数十万個 × 確保 1 回 ≈ 数十 ms で、合計 CPU 8〜16s の中では見えません。
129 ファイルの変更に見合わないので revert しました。

### 3.6 V9-8 — analyze を typecheck と同じスレッドで走らせる案を入れない — 2026-11-29

V9-7 の引き継ぎ（「`post typecheck_roots` までの一時確保を測れ」）を測りました。
prometheus `./...`、`GUFF_DEBUG_RSS=1`、findings 174 行は全実行でバイト一致。

**1. seed の一時確保は後の phase で再利用されています。** wave ごとに RSS を出すと
（一時的に、merge の前と後で）、cold では 1 つの wave が大半を積んでいます:

```
seed wave 44 n=163                    469 MiB
seed wave 45 resolved                 679 MiB (+211)  ← aws-sdk-go-v2/service/ec2 (59k types)、
                                                         osc-sdk-go、google api compute/v1、oci core
seed wave 45 n=71  (merge 後)          794 MiB (+115)
seed wave 46 n=103 (merge 後)          867 MiB (+73)   ← overlay は小さい。base Vec の倍伸長の realloc
post typecheck_roots                  1112 MiB
```

seed warm（overlay をキャッシュから読む。パースも型検査もしない）だと
`seed build done` は 686〜711 MiB で cold より約 170 MiB 低いのに、
`post typecheck_roots` は 1070〜1093 MiB で **差は約 40 MiB しか残りません**。
seed が解放したページは、同じスレッド（global pool の 4 本）の target typecheck が使い直しています。
**seed の一時確保（AST・`Checker`・realloc のコピー）を減らしても peak はほとんど動きません。**

**2. mimalloc の解放ページはスレッドをまたいで再利用されません。** analyze は
専用 pool（ncpu＝10 本の新しいスレッド）で走り、typecheck は global pool（4 本）で走ります。
`GUFF_DEBUG_RSS=2` の mimalloc stats では、post analyze の時点で `pages current 10.0K` のうち
`abandoned current 8.9K` です。同じ 10 本で両方を走らせた場合と比べるため、
`GUFF_RAYON_THREADS=0`（typecheck 幅 10）にそろえ、analyze を専用 pool で走らせた場合と
global pool で走らせた場合を交互に 3 ラウンド測りました:

| `GUFF_RAYON_THREADS=0` で | peak RSS |
|---|---:|
| analyze は専用 pool（今のコード） | 1550 / 1569 / 1555 MiB |
| analyze は global pool（同じスレッド） | **1476 / 1468 / 1451 MiB**（**−90〜100 MiB**、全ペアで同符号） |

typecheck 側のスレッドを analyze の前に終わらせる案も測りました。typecheck を使い捨ての
4 スレッド pool で走らせ、終了後に drop すると、ページは abandoned になり、ほかのスレッドが
reclaim できるはずです。結果は main と同じでした（1437/1438/1429 対 1427/1426/1463 MiB）。
`MIMALLOC_PURGE_DECOMMITS=1`（`MIMALLOC_PURGE_DELAY=0` との併用を含む）も効果がありません（±15 MiB）。
**効くのは「同じスレッドが使い直す」ことだけです。**

**3. しかし、既定の幅のままその効果を得る方法がありません。** 試した形は次の 2 つです
（prometheus cold。どちらも main と交互に測った中央値で、差は同じ組の main に対する値）:

| 形 | ラウンド | peak RSS | wall | user | sys |
|---|---:|---:|---:|---:|---:|
| A. global pool を 10 本にして analyze をそこで走らせ、typecheck の同時実行数は「4 レーン」に制限（各レーンが次の index を取りに行く） | 4 | **−21 MiB**（1440 → 1420） | ±0.00s | +0.2s | **+0.5s** |
| B. typecheck も 10 幅（`GUFF_RAYON_THREADS=0`）＋ analyze を global pool で | 3 | **+41 MiB**（1437 → 1478） | **−0.18s（−7%）** | **+1.5s** | **+0.8s** |
| B の seed warm | 3 | +22 MiB | −0.02s | +0.2s | +0.5s |

- A では、typecheck のページを持つのは 10 本中の 4 本だけです。取り戻せるのは −90 MiB の
  約 2 割にとどまり、sys が +0.5s 増えます。sys が増えた原因は切り分けていません（候補は、idle の 6 本が
  wave ごとに起こされること、load の par_iter が 10 幅になったこと）。
- B は「CPU を wall に替える」既定値の変更です。cold wall は −7% 縮みますが、CPU は +2.3s 増え、RSS も増えます。
  これは人間が決めることです。2 vCPU の CI runner では幅がもともと 3（`(ncpu/2).clamp(3,4)`）なので、
  何も変わりません。

試作の diff（`width.rs` の `bounded_filter_map`、`global_pool_fits`）は採用していません。
**次にこの方向を試すなら、analyze の `Sched` を「global pool の 4 本＋追加の 6 本」で
共有させる形が要ります**（rayon の scope は pool をまたげません）。期待値は最大でも −90 MiB（−6%）です。

### 3.7 型アリーナを「全 importer の fact action 後」に解放しない — 2026-11-30

§4 の 7 にあった「アリーナを落とすには『全 importer の fact action が終わったら』というカウンタが要る」案です。
作る前に上限を測りました（prometheus `./...` cold、`GUFF_DEBUG_RSS=1` の `post analyze` 行）。

```
type slots:   bases=1 base len=753076  cap=1376256  overlays len=82200  cap=107056
object slots: bases=1 base len=1112051 cap=2138624  overlays len=120470 cap=176664
scope slots:  bases=1 base len=220298  cap=252992   overlays len=77077  cap=104160
```

- **base は全パッケージで 1 本を共有しています**（seed の base。`bases=1`）。そのため、どのパッケージの
  artifacts を落としても base は解放されません。§4 の 3 の「objects / scopes の base が型と同じ目に
  遭っているか」も、この行で答えが出ました。**遭っていません**（どちらも `bases=1`）。
- 解放できるのはパッケージごとの overlay だけです。cap×要素サイズで見積もると、types 約 7 MiB、
  objects 約 11 MiB、scopes 約 10 MiB です（scopes は全体 35.4 MiB を cap の比で按分）。**合計の上限は約 28 MiB**です。
- しかも上限どおりには減りません。解放は「そのパッケージを import する root が全部終わった後」なので、
  peak の時点で解放済みなのはその一部です。さらに §4.1 のとおり、attribution の減り幅は peak RSS の減り幅の
  上限であって、予想値ではありません。

prometheus の peak RSS は 1 回ごとに ±20〜60 MiB 揺れます。期待値はその揺れより小さく、新しいカウンタと
use-after-release の危険に見合いません。

### V9-15 — scanner：literal ごとの UTF-8 再検証と keyword の HashMap 引きをやめる（**完了 / 2026-11-30。instructions cold −1.6% / seed warm −1.5%**）

V9-14 の後に prometheus cold を `samply` で取り直しました。`func_name` 系はもう上位にいません。
包含で最大の単一関数は `Scanner::scan`（**10.3%**。parser の `next0` から 8.6%、whitespace と revive の
コメント走査から 1.6%）でした。`--subtree` で中身を見ると、次の 3 つが scanner 固有の無駄でした。
- `Utf8Chunks::next` ＋ `from_utf8_lossy` が全体の 1.1%。
  識別子・数値・文字列のたびに、`String::from_utf8_lossy(&src[a..b]).into_owned()` で切り出した範囲を検証し直していました。
- `token::lookup` が 0.7%。2 文字以上の識別子ごとに、`FxHashMap<&str, Token>` を引いていました。
- keyword の lit も、毎回 `String` を確保していました。

**直し方**（`crates/guff-ast/src/scanner.rs` と `token.rs` だけ）:
- `init` でファイル全体を 1 回だけ `str::from_utf8` で検証し、`src_utf8` に記録します。
  - `src_str(a, b)` は、`src_utf8` で、かつ両端が char 境界（末尾か、continuation byte でない）のときだけ、検証せずに `&str` にします。
  - それ以外は従来どおり lossy にします。この 2 条件があれば、slice は必ず valid UTF-8 です。
    scanner の不変条件には頼っていません。
- 識別子は範囲だけを返し、`&str` のまま `lookup` します。keyword なら lit は `Cow::Borrowed(tok.as_str())` にします。
  内容は同じ文字列で、確保しません。
- `lookup` は 25 語の `match` にしました。先頭が `a..=z` でなければ即 IDENT を返します。
- raw string（CR あり）とコメントは `String::from_utf8(vec)` に渡し、失敗時だけ lossy にします。
  従来の「lossy → `into_owned` でもう 1 回コピー」をやめました。

**出力が変わらない理由**: 単体テストを 3 本足しました。
- `lookup_matches_keyword_table`：25 語すべてとその近傍（大文字化・前後に 1 文字・1 文字欠け）で、`match` が旧来の表と一致することを確かめます。
- `literal_text_is_the_source_text`：valid UTF-8 のファイルで、全 literal と 20 個以上の keyword が、その offset のソース文字列そのものであることを確かめます。
- `literal_text_in_an_invalid_utf8_file_is_lossy`：invalid byte を含むファイルで、valid な literal・invalid な literal・CR を含む raw string・コメントがすべて lossy 復号どおりであることを確かめます。

実測（prometheus `./...`、`.golangci.yml`、release ビルド、main と交互 5 ラウンド、順序はラウンドごとに入れ替え）。
出力 174 行は全 20 実行でバイト一致しました:

| | main | after | |
|---|---:|---:|---|
| cold instructions | 125.47〜125.62G | **123.44〜123.62G** | **−1.6%**、全 5 ペアで同符号 |
| seed warm instructions | 89.27〜89.39G | **87.91〜87.98G** | **−1.5%**、全 5 ペアで同符号 |
| cold wall | 2.28〜2.51s | 2.29〜2.45s | 中立（揺れの内側） |
| cold max RSS | 1288〜1304 MiB | 1291〜1315 MiB | 中立（new の最大 1 回を除けば重なる） |

**残り**（同じ profile から）:
- `Scanner::scan` の self は 5.1%、`Scanner::next` は 3.1% です。1 文字ずつ `next()` で rune を復号する Go 直訳の形です。
  識別子と空白の ASCII を byte 単位で読み飛ばすと、まだ削れます。
  ただし `next()` は改行で `File::add_line` を呼び、`offset`／`rd_offset`／`ch` の 3 つを同期しています。
  ここは別タスクとして、位置の単体テストを先に厚くしてからにしてください。
- `core::hash::sip::Hasher` が self 1.3%（`hash_one` と合わせて 2.8%）。
  std の既定 `HashMap`（SipHash）を、熱い経路で使っている箇所が残っています。
  最大の呼び出し元は gocritic の `run` の closure（0.4%）で、次に walk の `preorder*` 内の insert が続きます。


### V9-16 — 熱い経路の `HashMap` を SipHash から FxHash にする（**完了 / 2026-11-30。instructions cold −2.0% / seed warm −2.8%**）

V9-15 の「残り」にあった SipHash を測りました。prometheus cold を `samply` で記録し、`scripts/perf-profile.py --callers 'BuildHasher::hash_one$|sip::Hasher' --depth 30` で集計しました。
その際、hashbrown・walk・`visit_masked` の frame は飛ばし、最初の呼び出し元ごとにまとめています。
`hash_one` の包含は **3.0%** で、20 以上の呼び出し元に散っていました。上位は次のとおりです:

| 呼び出し元 | CPU | map |
|---|---:|---|
| `guff_unused::run` | 0.48% | object・identifier ごとの集合（ファイル全体で 20 個） |
| `gocritic::run` の closure | 0.46% | 有効チェック集合 `HashSet<String>`。walk の 1 ノードごとに、`enabled`／`scoped` で 5〜10 回、名前を引いている |
| `Scope::lookup`／`insert`（parser resolver） | 0.41% | `Mutex<HashMap<String, Arc<Object>>>` |
| `Printer::node_size` | 0.38% | `node_sizes` memo |

この 4 箇所だけを `rustc_hash` の `FxHashMap`／`FxHashSet` に替えました。
- gocritic は有効チェック集合だけです（`type CheckSet`）。それ以外の map は測っていないので触っていません。
- 残りの呼び出し元はどれも 0.15% 以下です（modernize の `limit_is_safe`、typeindex、ineffassign など）。

**出力が変わらない理由**:
- gocritic の有効チェック集合は `contains` でしか引いていません。イテレートしていないので、順序は関係ありません。
- Scope・printer の map も同様です。`Scope::objects()` の順序は再宣言エラーの順にしか効かず、それは元からランダムでした。
- **unused は報告順が集合のイテレーション順のままです**（`candidates`／`field_candidates` を回して `pending` に積み、ソートしていません）。
  std の `RandomState` では毎回ランダムだった順序が、固定の任意順に変わるだけです。
  ただし、同じ文言が 4 件以上ある場合は、`max-same-issues`（既定 3）でどれが残るかがこの順序で決まります。それは元から上流の選び方ではありませんでした。
  位置でソートするなら、別の測定付きの変更にしてください。

実測（prometheus `./...`、`.golangci.yml`、profiling ビルド、main と交互 5 ラウンド、順序はラウンドごとに入れ替え）。
出力 174 行は全 20 実行でバイト一致しました:

| | main | after | |
|---|---:|---:|---|
| cold instructions | 123.30〜123.59G | **120.91〜121.04G** | **−2.0%**、全 5 ペアで同符号 |
| seed warm instructions | 88.00〜88.11G | **85.54〜85.66G** | **−2.8%**、全 5 ペアで同符号 |
| cold wall | 2.22〜2.48s | 2.31〜2.43s | 中立（揺れの内側） |
| cold max RSS | 1284〜1324 MiB | 1298〜1312 MiB | 中立 |

**見出しの 3.0% より大きく減った理由**は確かめていません。
`hash_one` の外側でインライン化されたハッシュ計算があり、そこもまとめて減ったのだと思われます。

**残り**: SipHash の呼び出し元はまだ 20 箇所以上あります。ただし 1 箇所あたり 0.15% 以下です。
全部を一括で置き換えないでください。測った箇所だけを替えてください。
- 理由 1: イテレート結果を出力に使う map は、順序が「ランダム」から「固定の別順」に変わります。
- 理由 2: 確保側の `with_capacity` も書き換えが要ります。

### V9-17 — scanner：ASCII の連続を `next()` 1 文字ずつでなく byte 単位で読み飛ばす（**完了 / 2026-12-01。instructions cold −3.7% / seed warm −2.3%**）

V9-15 の「残り」の 1 つ目です。`Scanner::scan` の self 5.1% と `Scanner::next` の 3.1% は、Go 直訳の
「1 文字ごとに `next()` で rune を復号する」ループでした。

**直し方**（`crates/guff-ast/src/scanner.rs` だけ）:
- `skip_ascii_run(pred)` を足しました。現在の `ch` が `pred` を満たす ASCII のときだけ、`rd_offset` から先の
  `pred` を満たす byte を数え、**連続の最後の byte の上**に `offset`／`rd_offset`／`ch` を 1 回で置きます。
  終端の文字は呼び出し側のループがいつもどおり `next()` で読みます。
- `pred` は必ず `\n`・NUL・`>= 0x80` を拒否します。そうすると、飛ばした各 `next()` は
  「`offset = rd_offset; ch = src[rd_offset]; rd_offset += 1`」だけになります。
  改行の記録（`add_line`）、NUL・UTF-8・BOM のエラーはどれも起きないので、まとめて進めても同じです。
- 適用箇所は 6 つのループの先頭か本体です。識別子（`[A-Za-z0-9_]`）、空白（space・tab・CR。改行は `next()` のまま）、
  解釈文字列 2 つ（`"`・`\\`・改行以外）、`//` コメント 2 つ（改行・CR 以外。CR は `scan_comment` が数えるので）、
  `skip_to_closing_brace`（括弧・引用符・`/`・改行以外。`SKIP_FUNC_BODIES` の本体読み飛ばし）です。
- block コメント（`*` と `/` の 2 文字状態）と raw string、rune、数値は触っていません。

**出力が変わらない理由**: 単体テストを 2 本足しました。どちらも `#[cfg(test)]` のスイッチで早送りを切った
scanner と、全 token の位置・lit、各 token 後の内部カーソル（`offset`／`rd_offset`／`ch`／`line_offset`／`insert_semi`）、
全エラー、最終的な行表を突き合わせます。comments モードの有無、`skip_to_closing_brace` 経路の有無の 4 通りで比べています。
- `ascii_runs_are_invisible`：25 形です。非 ASCII の letter／non-letter が識別子に続くもの、先頭・途中の BOM、
  識別子・文字列・コメント中の NUL や壊れた UTF-8、UTF-16、EOF で終わる識別子・文字列・コメント・本体、
  CRLF と単独の CR、line directive、本体中の `}` を含む文字列・rune・raw・コメントなどを含みます。
- `ascii_runs_are_invisible_on_go_files`：`crates/` と `compat/golden/` の `.go` 全部（約 5000 本。symlink は辿らない）で同じ比較をします。
- pred から `\r`（コメント）や `}`（本体）を外す改変を入れると、2 本とも落ちることを確かめました。

実測（prometheus `./...`、`.golangci.yml`、release ビルド、main と交互 5 ラウンド、順序はラウンドごとに入れ替え）。
cold は毎回新しい `GUFF_CACHE`、seed warm は binary ごとに作り置いた `GUFF_CACHE` で、どちらも `--no-cache` を付けています。
出力 174 行はバイト一致しました:

| | main | after | |
|---|---:|---:|---|
| cold instructions | 120.42〜120.60G | **115.71〜116.22G** | **−3.7%**、全 5 ペアで同符号 |
| seed warm instructions | 85.21〜85.36G | **83.34〜83.48G** | **−2.3%**、全 5 ペアで同符号 |
| cold wall | 2.23〜2.46s | 2.25〜2.48s | 中立（揺れの内側） |
| cold max RSS | 1281〜1308 MiB | 1286〜1322 MiB | 中立（重なる） |

cold の方が大きく減るのは、cold が依存パッケージのソースも全部 scan するからです（seed warm はそれを cache から読む）。

**残り**: 数値リテラルと block コメントは 1 文字ずつのままです。block コメントは `*/` の 2 文字状態があるので、
`*` と改行を拒否する pred で同じことができます。ただし改行で止まるので、効果は行の長さに比例して小さくなります。
測ってから判断してください。→ block コメントは V9-18 で済み。

### V9-18 — scanner：block コメントも byte 単位で読み飛ばす（**完了 / 2026-12-01。instructions cold −0.35%、seed warm 中立**）

V9-17 の「残り」の 1 つ目です。`scan_comment` と `skip_comment`（`SKIP_FUNC_BODIES` の本体読み飛ばし経路）の
`/* */` ループの先頭で `skip_ascii_run(is_plain_block_comment_byte)` を呼びます。pred は `*`・CR・LF・NUL・`>= 0x80` を
拒否します。飛ばした byte はどれも `*`（終端の候補）・CR（`num_cr`）・LF（`nl_offset`）ではないので、ループ本体の
どの分岐も発火しなかったはずです。連続の最後の byte が `ch` に残り、いつもどおり `next()` で次に進みます。

**出力が変わらない理由**: V9-17 の比較テスト `ascii_runs_are_invisible` に 11 形を足しました（1 行・複数行、`**/`・`/***/`、
`*` の連続、`/*` の入れ子、CRLF と単独 CR、NUL・壊れた UTF-8・BOM・非 ASCII、`//* */`、`/*line*/`、本体中の `}` を含む
コメント、EOF で終わる `/* … *`・`/* … *x`・`/*`・`/**`）。`.go` 全部の比較もそのまま緑です。
pred から `*` を外す改変・LF を外す改変では 2 本とも、CR を外す改変では合成ケースの 1 本が落ちることを確かめました
（リポジトリの `.go` には CR を含む block コメントが無いため）。

実測（V9-17 と同じ手順。prometheus `./...`、main と交互 5 ラウンド、順序はラウンドごとに入れ替え）。出力 174 行はバイト一致:

| | main | after | |
|---|---:|---:|---|
| cold instructions | 115.56〜116.10G | **115.27〜115.46G** | **−0.35%**（−0.14〜−0.63%）、全 5 ペアで同符号 |
| seed warm instructions | 83.37〜83.43G | 83.31〜83.46G | 中立（3 ペアで減、2 ペアで増） |
| cold wall / max RSS | 2.14〜2.34s / 1284〜1305 MiB | 2.15〜2.34s / 1292〜1306 MiB | 中立 |

効果が cold にしか出ないのは、Go のコードで block コメントが多いのは依存パッケージ（生成コード・ライセンス表記）で、
prometheus 本体はほぼ `//` だからです。見込みどおり小さいですが、仕事量は確実に減り、挙動は変わりません。

**V9-18 の後の profile**（seed warm、CPU 合計 9.37s）: `Scanner::scan` の self はまだ **4.85%** あります（inline された
識別子・数値・文字列の処理込み）。`_platform_memmove` 7.0% と SipHash 0.9% は呼び出し元が散っていて（memmove の
最大は `RawVec::finish_grow` の realloc 0.78%）、単独で取れる塊はありません。数値リテラルの早送りは
数値が短いので見送りました（測っていません）。

### V9-19 — scanner：raw string も byte 単位で読み飛ばす（**完了 / 2026-12-01。instructions cold −0.3%、seed warm 中立**）

V9-17 が触らなかった残り（raw string・rune・数値）のうち、長くなりうるのは raw string だけです。
`scan_raw_string` と `skip_raw_string`（`SKIP_FUNC_BODIES` の本体読み飛ばし経路）のループの先頭で
`skip_ascii_run(is_plain_raw_string_byte)` を呼びます。pred は `` ` ``（終端）・CR（`scan_raw_string` が `has_cr` を立てて
literal から捨てる）・LF・NUL・`>= 0x80` を拒否します。連続の最後の byte が `ch` に残り、ループ本体はそれを
いつもどおり見てから `next()` します。rune は 1 文字、数値は短いので触っていません。

**出力が変わらない理由**: `ascii_runs_are_invisible` に 10 形を足しました（空・1 行・複数行、struct tag のように隣接するもの、
CRLF と単独 CR、**CR が run の途中に 1 つだけある `` `a\rb` ``**、NUL・壊れた UTF-8・BOM・非 ASCII、本体中の `}` `{` を含むもの、
EOF・CR・`` ` `` 直後で終わる未終端）。pred から LF を外す改変では 2 本とも、CR を外す改変では合成ケースの 1 本が落ちることを
確かめました。CR の形は最初「`lone\rcr\r`」しか無く、CR がいつも run の**最後の** byte になる（＝ループ本体が見る）ので
改変を検出できませんでした。run の途中にだけ CR がある形が要ります。

実測（prometheus `./...`、`.golangci.yml`、release ビルド、main と交互 5 ラウンド、順序はラウンドごとに入れ替え。
cold は毎回新しい `GUFF_CACHE`、seed warm は binary ごとに作り置いた `GUFF_CACHE`、どちらも `--no-cache`）。出力 174 行はバイト一致:

| | main | after | |
|---|---:|---:|---|
| cold instructions | 120.45〜120.55G | **120.13〜120.29G** | **−0.3%**（−0.13〜−0.36%）、全 5 ペアで同符号 |
| seed warm instructions | 87.97〜88.10G | 87.94〜88.01G | 中立（4 ペアで減か同値、差は 0.1% 未満） |
| cold wall / max RSS | 2.32〜2.50s / 1306〜1313 MiB | 2.31〜2.52s / 1294〜1331 MiB | 中立 |

（絶対値が V9-18 の表より約 5G 高いのは測定日の環境差です。比は同じ機械・同じ時間帯の交互測定でしか見ていません。）
効果が cold にしか出ない理由は V9-18 と同じで、長い raw string は依存パッケージ（生成コード、埋め込みテンプレート）に多いからです。
**scanner の早送りはこれで打ち止め**です。残る 1 文字ずつのループは rune と数値だけで、どちらも短い。

### V9-20 — fact の decode で持ち主パッケージを fact ごとに線形探索しない（**完了 / 2026-12-01。instructions cold −3.2% / seed warm −4.2%**）

V9-19 の後に prometheus cold の profile（`--profile profiling`、CPU 合計 12.0s）を取り直すと、
`guff_analysis::fact_codec::decode_facts_into` の self が **2.4%**（包含 2.7%、呼び出し元は全部 `Action::execute` の
fact 継承）で、V9-6〜19 が触っていない中で最大の「仕事量」型の塊でした。self の 89% が関数自身なのは、
inline された `PackageArena::find_by_path` が **arena の全パッケージを線形に走査して `path()` を比べる**からです。
これが encoded fact **1 件ごと**に呼ばれていました。依存の fact は数百件あっても持ち主のパスは数種類しかありません。

**直し方**: `decode_facts_into` の 1 回の呼び出しの中で、持ち主パス → `Option<PackageId>` を `HashMap` に
メモします（見つからなかった結果もメモする）。`remap_facts`（同じ run の依存）と cache 由来の encoded fact の両方がこの関数を通ります。

**出力が変わらない理由**: `find_by_path` は arena を読むだけで、ループ中に変わるのは `FactStore` だけです。
同じパスには同じ答えが返ります。fact を処理する順番も変わりません。

実測（prometheus `./...`、`.golangci.yml`、profiling ビルド 2 本、main と交互 5 ラウンド、順序はラウンドごとに入れ替え。
cold は毎回新しい `GUFF_CACHE`、seed warm は binary ごとに作り置いた `GUFF_CACHE`、どちらも `--no-cache`）。出力 174 行はバイト一致:

| | main | after | |
|---|---:|---:|---|
| cold instructions | 120.79〜120.95G | **116.97〜117.15G** | **−3.2%**、全 5 ペアで同符号 |
| seed warm instructions | 88.27〜88.37G | **84.50〜84.62G** | **−4.2%**、全 5 ペアで同符号 |
| cold wall | 2.28〜2.54s | 2.24〜2.42s | 全ペアで減だが揺れの内側 |
| cold max RSS | 1291〜1324 MiB | 1291〜1319 MiB | 中立（重なる） |

`decode_facts_into` の包含は 2.68% → 0.54% です。seed warm の方が大きく減るのは、cache から読んだ依存の
encoded fact もすべてここで decode するためです。

**V9-20 の profile で見えた次の候補**（cold、CPU 合計 12.0s）:
- `__open` 5.1% と `read` 4.2%。listing の `load_package_files` が header を 64 KiB まで読み（read 3.4%・open 0.9%）、
  seed の `build_source_seed_inner` が同じファイルを開き直して全部読みます（open 2.5%）。1 ファイル 2 回開いています。
  ただし listing の結果は別 crate・別段で、cache の経路もあります。V9-4 の open と合わせて設計が要ります。 → **V9-21 で完了**（cold のみ。V9-4 は未着手）。
- `Checker::check_files` の self 5.9%（inline の塊）と `_platform_memmove` 6.2%（呼び出し元が散っている）。
- `__rename` 1.0%（cache の書き込み）。

### V9-21 — listing が丸ごと読んだ `.go` を型検査に渡す（**完了 / 2026-12-01。instructions cold −3.2〜−4.9%、cache 有効の cold −4.7〜−6.6%**）

V9-20 の profile の「1 ファイル 2 回開いている」です。listing（`guff-build` の `load_package_files`）は build 制約と import を
読むために各 `.go` の先頭 64 KiB を読みます。**64 KiB 未満のファイルではこれがファイル全体**です（prometheus `./...` の依存と
root で 17,733 ファイル中 17,415、128 MB）。そのあと source seed（`read_dep_sources`）と root の型検査が同じパスを `fs::read` で
開き直していました。`open()` は macOS のカーネルで直列化される（§V9-4）ので、開く回数そのものが効きます。

**直し方**: `guff_build::source_stash`。listing が丸ごと読んだファイルのバイトを path をキーにした process 全体の表に置き、
型検査の読み手 2 箇所がそれを**取り出し**ます（2 回目以降の読み手、たとえば同じファイルを持つ test variant はディスクを読む）。
issue cache のファイルハッシュ（`guff-runner` の `file_hash`）は取り出さずに**覗き**ます。

- **表は `Scope` の中でだけ働きます。** スコープは `run_linters`（metadata load と analysis load は別の load なので、両方を
  覆う必要がある。`load_graph_with_driver` だけに置いた最初の版は効果ゼロでした）、`--watch` の 1 パスごと、`load_graph_with_driver`。
  最後のスコープが終わると残りを捨てるので、別の load や watch の次のパスに古いバイトが届くことはありません。
- **cache key と findings が同じスナップショットを見る**ためにハッシュ側も表を読みます。ディスクを読むと、listing 後・ハッシュ前に
  保存されたファイルについて「新しい内容のキーに listing 時点の findings」が載り、次の run が古い結果を返します（従来の
  競合は逆向き＝古いキーに新しい findings で、次の run が miss するだけ）。
- 持つのは 64 KiB 未満のファイルだけ・cgo 無効で捨てる cgo ファイルは持たない。`//go:embed` の解析は
  丸ごと読めていれば同じバイトを、そうでなければ従来どおり読み直します（`read_whole_go_file` と同じ挙動）。

**RSS**: 最大 128 MB を listing から型検査まで抱えます。誰も取らなかった entry（cache hit の root、export data の依存、
cgo の元ファイル）が analyze（peak のある段）まで残らないよう、`run_linters_on_graph` は型検査の直後に `release()` で表を空にします
（独立レビューの指摘）。それでも cold の peak RSS は **+10 MiB 前後（+0.8%）** 増えます（cache 有効 10 ペア中 8 で増、平均 1314→1322 MiB。
`--no-cache` 4 ペアで 1306→1316 MiB）。listing のスレッドで確保したバッファを型検査のスレッドが解放するので、mimalloc の
スレッド単位の再利用（memory: mimalloc-reuse-is-per-thread）に乗らない分と読んでいます（未検証）。instructions −3〜−6% と
wall −8%（cache 有効の cold）との交換として受け入れました。完全 warm（issue cache hit）は listing が cache から来るので中立です。

実測（prometheus `./...`、`.golangci.yml`、release ビルド 2 本、main と交互、順序はラウンドごとに入れ替え。cold は毎回新しい
`GUFF_CACHE`、seed warm は binary ごとに作り置いた `GUFF_CACHE`）。出力 174 行はすべてバイト一致、cache 有効の run の
`dep_hash_registry` もバイト一致:

| | main | after | |
|---|---:|---:|---|
| cold `--no-cache` instructions（5 ラウンド） | 116.68〜118.85G | **113.02〜114.44G** | **−3.2〜−4.9%**、全 5 ペアで同符号 |
| cold cache 有効 instructions（4 ラウンド） | 126.29〜128.48G | **119.91〜121.21G** | **−4.7〜−6.6%**、全 4 ペアで同符号 |
| cold cache 有効 wall | 2.82〜3.28s | 2.58〜2.85s | 全ペアで減 |
| seed warm `--no-cache` instructions | 84.21〜84.32G | 84.19〜84.29G | 中立（listing が cache から来るので読まない） |
| cold max RSS（cache 有効、10 ラウンド） | 平均 1314 MiB | 平均 1322 MiB | **+0.8%**（8/10 ペアで増） |
| 完全 warm（issue cache hit）instructions / RSS | 3.34〜3.71G / 102〜119 MiB | 3.35〜3.61G / 104〜106 MiB | 中立 |

cache 有効の cold で効果が大きいのは、`set_dep_hashes` が全パッケージのファイルを読んでハッシュしていた分も覗きに置き換わるからです。
**残り**: seed warm の `seed dep check`（§V9-4）は listing を cache から読むので表が空です。そこは手を付けていません。

### V9-22 — modernize の importcomment が全ファイルを読み直して再パースしない（**完了 / 2026-12-02。instructions cold −2.5〜−3.7% / seed warm −3.7〜−3.9%**）

V9-21 の後に prometheus cold の profile（`--profile profiling`、CPU 合計 11.7s）を取り直すと、self の上位は
`check_files` 6.5%・`memmove` 6.4%・`Scanner::scan` 5.1% でした。ところが `--inclusive` で見ると
**`guff_style::modernize::run` が包含 5.6%** あり、その中身（`--subtree`）は scanner・parser・resolver・`__open` でした。
analyzer の中で**ファイルをもう一度パースしている**ということです。

原因は `check_importcomment` です。`package p // import "path"` を見つけるために、production の load が捨てた
コメントを取り戻そうとして、**root の全ファイルを `fs::read` し、`PARSE_COMMENTS` 付きで丸ごとパースし直して**いました。
importcomment は既定で有効なので、modernize を有効にした設定ならどこでも毎ファイル払っています。

**直し方**: 報告されるのは「package 名の後ろ、同じ行で始まるコメント」だけです（上流 x/tools v0.52
`modernize/importcomment.go`）。そのコメントは package 行の名前の終わりから行末までのどこかに `/` を持ちます。
読み込み済みの AST の `file.name.end()` から行末までの元ソースに `/` が 1 つも無ければ、再パースしても結果は空なので飛ばします。
ソースは typecheck が保持した `source_bytes` を使い（無ければ従来どおり `fs::read`）、`File` のサイズとソース長が
合わないときは必ず再パースします（取りこぼしようがない向きに倒す）。

ついでに `package_uses_kubebuilder`（omitzero が有効なときだけ全ファイルを再パースする）にも同じ形の前置フィルタを入れました。
コメントの text はソースの切り出し（scanner がコメントから落とす `\r` を除く）なので、ソースのどこにも `+kubebuilder:` が無く
`\r` も無いファイルはパースしません。prometheus は omitzero を無効にしているので、この分は上の数字に入っていません。

**fixture**: 既存の golden は 1 形（`// import` を行末に持つ LF のファイル）だけでした。上流 2.15.0 で 8 形を測り、
main・新バイナリと 3 者一致を確かめてから golden の `modernize` case に足しました。
- 報告あり: block コメント、CRLF、末尾改行なし、package の前に block コメント、`package p;`。
- 報告なし: 次の行のコメント、同じ行の 2 コメント（1 グループで `len(c.List) != 1`）、package 行で始まり次の行で終わるグループ。

golden は +5 キー、fix の `modernize.diff` は +32 行（足した 5 形の削除 fix）です。

実測（prometheus `./...`、`.golangci.yml`、profiling ビルド 2 本、main と交互 5 ラウンド、順序はラウンドごとに入れ替え。
cold は毎回新しい `GUFF_CACHE`、seed warm は binary ごとに作り置いた `GUFF_CACHE`、どちらも `--no-cache`）。出力 174 行はすべてバイト一致:

| | main | after | |
|---|---:|---:|---|
| cold instructions | 115.12〜115.92G | **111.20〜112.71G** | **−2.5〜−3.7%**、全 5 ペアで同符号 |
| seed warm instructions | 84.67〜84.89G | **81.54〜81.66G** | **−3.7〜−3.9%**、全 5 ペアで同符号 |
| cold wall | 2.22〜2.57s | 2.26〜2.56s | 揺れの内側 |
| cold max RSS | 1302〜1314 MiB | 1290〜1326 MiB | 中立（重なる） |

`modernize::run` の包含は 5.64% → 1.71% です。

**V9-22 の profile で見えた次の候補**（cold、CPU 合計 11.1〜11.7s）:
- **analyzer がソースを読み直す箇所はまだあります**。`govet::inline::package_has_go_fix_inline` 0.3〜0.5%（依存のファイルを読む）、
  `sa4032::run` 0.25〜0.4%（`read_to_string`）、`facts::deprecated::run` 0.2%、`fmt::runner::check_file_multi` 0.2%。
  どれも小さいので、まとめて 1 PR にするなら「`source_bytes` があればそれを使う」形で。
- cache 書き込みスレッドの `__open`／`write`／`__rename` が合計約 3%。バックグラウンドなので wall には効きにくい。
- `File::position_internal` 1.5〜1.7%。printer の `set_pos` 経由は約 1.0%（scout の候補。上限が小さい）。
- `Checker::check_files` の self 6.3〜6.5% は inline の塊で、行単位の profile が無いと着手できません。

### V9-23 — printer の位置からファイル名の `String` を外す（**完了 / 2026-12-02。instructions cold −1.4〜−1.9% / seed warm −1.9〜−2.0%**）

scout の 1 位案（analyzer のソース読み直し 3 箇所を `source_bytes` に）は、取り直した profile（cold、CPU 合計 11.2s）で
包含の合計が `sa4032::run` 0.46%・`package_has_go_fix_inline` 0.28%・`deprecated::run` 0.19% で、しかも inline は
依存のディレクトリを読むので置き換えられません。上限 1% 未満なので **NO-GO**（作りません）。

代わりに 2 位案の `File::position_internal`（包含 1.67%、うち `Printer::set_pos` 経由 1.58%）の中身を `--subtree` で見ると、
二分探索だけでなく `memmove`・`mi_malloc`・`mi_free` が混ざっていました。`format_gci_gofumpt_shared` の subtree（包含 8.7%）でも
self 1 位が `memmove` 13%、`mi_free`・`mi_malloc` が計 8% です。

原因は **printer の位置型が `token.Position` を `String` のファイル名ごと持っていた**ことです。Go は `p.pos`・`p.last`・`next := p.pos` を
値でコピーしますが、ファイル名は string header なのでタダです。移植ではそのたびに `String` の確保・コピー・解放が起き、
1 トークンあたり 4 回前後（`print` の `next := p.pos` と `flush(next)`、`writeString` 末尾の `p.last = p.pos`、`set_pos` の `posFor`）払っていました。

**直し方**: printer 内だけの `PrinterPos`（ファイル名が `Rc<str>`、ほかは同じ）に置き換え、`pos_for` は新設の
`FileSet::with_position`（`position_for` と同じ計算で、名前を借用のまま closure に渡す）から作ります。名前は printer が
直前の 1 つを持っていて、同じなら `Rc` を配り直すだけです（printer はほぼ常に 1 ファイルしか見ない）。比較は `Rc<str>` の
`PartialEq`（中身の比較）なので、ファイル名の等値で分岐する 2 箇所（`write_comment_prefix` の formfeed、`//line` 出力）の挙動は同じです。
二分探索（`search_ints`）と `RwLock` はそのままです。

実測（prometheus `./...`、`.golangci.yml`、profiling ビルド 2 本、main と交互、順序はラウンドごとに入れ替え、`--no-cache`。
cold は毎回新しい `GUFF_CACHE`、seed warm は binary ごとに作り置いた `GUFF_CACHE`）。出力 174 行はすべてバイト一致:

| | main | after | |
|---|---:|---:|---|
| cold instructions（5 ラウンド） | 111.40〜112.15G | **109.75〜110.02G** | **−1.4〜−1.9%**、全 5 ペアで同符号 |
| seed warm instructions（4 ラウンド） | 81.47〜81.53G | **79.94〜80.00G** | **−1.9〜−2.0%**、全 4 ペアで同符号 |
| cold wall | 2.11〜2.31s | 2.11〜2.74s | 揺れの内側 |
| cold max RSS | 1309〜1325 MiB | 1300〜1326 MiB | 中立 |

**次の候補**: `set_pos` の残り（`position_internal` の self、つまり `RwLock` と二分探索）。printer はソース順に進むので、
直前の行番号を hint にすれば探索を省けます（hint は lines で検証するので正しさは探索に依存しない）。上限は包含 1% 前後です。

### V9-24 — printer の行探索を直前の行から始める（**完了 / 2026-12-02。instructions cold −1.0〜−1.2% / seed warm −1.5〜−1.7%**）

V9-23 後の profile（prometheus cold、CPU 合計 10.9s）で `Printer::pos_for` は包含 2.06%、self 1.44% でした。self は
inline された `File::unpack_with` の `RwLock` 読み取りと `search_ints`（行表の二分探索）です。`File::line_for`（printer の
`line_for` 経由）も self 0.77% ありました。Go の go/printer も毎回 `fset.PositionFor` を二分探索するので、上流に対応する差はありません。

**直し方**: `search_ints_hinted(a, x, hint)` を足しました。`hint` は前回の答え（行の添字）で、`x` がその行か次の行にあれば
`a[h] <= x < a[h+1]` を確かめて直接返し、外れたら従来の二分探索に落ちます。**どの hint でも答えは `search_ints` と同じ**
（行表で検証する）なので、別ファイルの hint が残っていても遅くなるだけです。`FileSet::with_position_hinted`／`line_for_hinted` が
これを使い、printer は `pos_for` 用と `line_for` 用に別々の `Cell<usize>` を持ちます（`line_for` はリストの末尾や閉じ括弧へ
先読みして戻るので、同じ hint を共有すると互いに外す）。`//line` の補正（`adjusted`）の探索はそのままです（printer は `adjusted=false`）。
`RwLock` の読み取りと `file_internal` の thread-local 引きは残っています。

単体テストは、7 種の行表（空・重複オフセットを含む）× 範囲外を含む全 hint × 全オフセットで `search_ints` と一致すること、
2 ファイルを前進・後退・交互に引いて `position_for`／`line_for` と一致すること（`//line` 付き、`adjusted` 両方）を総当たりします。

実測（V9-23 と同じ手順。profiling ビルド 2 本、main と交互、順序はラウンドごとに入れ替え）。出力 174 行はすべてバイト一致:

| | main | after | |
|---|---:|---:|---|
| cold instructions（5 ラウンド） | 109.77〜109.85G | **108.50〜108.66G** | **−1.0〜−1.2%**、全 5 ペアで同符号 |
| seed warm instructions（4 ラウンド） | 80.01〜80.08G | **78.69〜78.82G** | **−1.5〜−1.7%**、全 4 ペアで同符号 |
| cold wall | 2.09〜2.19s | 2.08〜2.23s | 揺れの内側 |
| cold max RSS | 1284〜1327 MiB | 1306〜1315 MiB | 中立 |

**次の候補**: `pos_for` に残るのは `RwLock` の読み取りと `file_internal`（thread-local の引きと `Arc` の clone）です。
printer が `Arc<File>` を持てば両方省けますが、`remove_file` の世代チェックを迂回するので、やるなら printer の生存中に
FileSet からファイルが消えないことを先に示してください。

### V9-25 — godot の再パースで関数本体を作らない（**完了 / 2026-12-03。instructions seed warm −0.9〜−1.1% / cold −0.7〜−1.7%**）

scout の案（analyzer のソース読み直し 4 箇所を `source_bytes` に）は V9-23 で既に NO-GO と判定済みでした（上限 1% 未満、inline は
依存を読むので置き換えられない）。取り直した profile（prometheus cold、CPU 合計 10.6s）で analyzer ごとの包含を並べると
**`guff_comment::godot::run` が 1.86%** あり、`--subtree` の中身は scanner 32%・parser 約 35%・`stamp_expr` 12% でした。
godot は全ファイルを `COMMENTS_ONLY` で再パースしています。

ところが既定の `declarations` scope が読むのは、トップレベル宣言の doc と、トップレベルの `var (`／`const (` などの括弧の中で
桁 2 にあるコメントだけです（`collect_comment_groups`）。**関数本体の文の木は作られ、ID を振られ、一度も読まれずに捨てられていました。**

**直し方**: `declarations` scope（`all` 以外）では `COMMENTS_ONLY | SKIP_FUNC_BODIES | SKIP_STAMP_NODE_IDS` で再パースします。
`SKIP_FUNC_BODIES` は seed が使っている byte 単位の body skipper です。本体を飛ばして変わるのは「本体の中のコメントが
`file.comments` に入らない」ことだけで、次の宣言の doc group は従来どおり `}` トークンの後で組まれます。
本体のコメントが scope に入りうる形は guard（`bodies_are_invisible`）で従来の再パースに戻します:
- 括弧付き GenDecl の中の関数リテラル（未整形なら本体のコメントが桁 2 に来うる）。
- ソースのどこかに `//line ` か `/*line ` がある（skipper は本体の中の directive を記録しないので、後ろの行番号が動く）。

本体の構文エラーも見えなくなりますが、そのファイルは本番の load で ill-typed になり、godot は `run_despite_errors: false` なので走りません。

**同一性の確認**: 単体テスト 2 本（8 形で両 mode の `collect_comment_groups` の位置と本文が一致すること、guard が 4 形を
従来の経路に回すこと）。corpus 39 リポジトリで godot だけを有効（`capital: true`、`max-same-issues: 0`）にして main と新バイナリを
走らせ、出力はすべてバイト一致（godot の指摘は合計約 3.7 万件）。

実測（prometheus `./...`、`.golangci.yml`、profiling ビルド 2 本、main と交互、順序はラウンドごとに入れ替え、`--no-cache`。
cold は毎回新しい `GUFF_CACHE`、seed warm は binary ごとに作り置いた `GUFF_CACHE`）。出力 174 行はすべてバイト一致:

| | main | after | |
|---|---:|---:|---|
| seed warm instructions（5 ラウンド） | 78.79〜78.92G | **78.01〜78.09G** | **−0.9〜−1.1%**、全 5 ペアで同符号 |
| cold instructions（11 ラウンド） | 107.71〜108.91G | **106.80〜108.20G** | **−0.7〜−1.7%**（11 ペア中 9）。残り 2 ペアは main が低い側（107.7〜107.8G）に出た回で +0.3〜0.4% |
| cold wall | 2.23〜2.43s | 2.32〜2.44s | 揺れの内側 |
| cold max RSS（追加の 8 ラウンド） | 1291〜1322 MiB（平均 1307） | 1295〜1316 MiB（平均 1307） | 中立（新が低いのは 8 ペア中 5）。最初の 5 ラウンドは 5 ペアとも新が +4〜15 MiB だったので測り直した |
| seed warm max RSS | 1217〜1259 MiB | 1235〜1275 MiB | 揺れの内側（差は −14〜+58 MiB の両向き） |

`godot::run` の包含は 1.86% → 0.42% です。

**次の候補**（同じ profile）:
- 同じ形の再パースはほかにもあります（godox・dupword・godoclint・gocritic のコメント検査・revive）。ただし本体のコメントを読むものが多く、
  `SKIP_FUNC_BODIES` は使えません。`SKIP_STAMP_NODE_IDS` だけなら `COMMENTS_ONLY` の全利用者に効きますが、
  stamp の包含は再パース全体で 0.6% 前後で、利用者 12 箇所が node id を読まないことを先に示す必要があります。
- `misspell::run` 1.67%（`Replacer::diffs_in_line` の self 1.0%。単語ごとの `case_style` と辞書引き）。
- `testifylint::run` 2.39%、`sa1019::run` 1.84%（scanner が 18% ＝依存のコメントの再パース）、`govet::inline::run` 1.77%。


### V9-26 — misspell の正規表現で capture を取らない（**完了 / 2026-12-03。instructions seed warm −0.6〜−0.9%**）

V9-25 の「次の候補」にあった `misspell::run`（prometheus cold で包含 1.69%）を、profile で分解しました。
その結果、`remove_not_words` の正規表現が misspell の CPU の約 4 割を占めていました。
内訳の 27% は `regex_automata::nfa::thompson::backtrack::BoundedBacktracker::search_imp` でした。

原因は、置換に closure を渡す `Regex::replace_all` が、マッチごとに capture group を解決することです。
`RE_HOST`（`([[:alnum:]-]+\.)+[[:alpha:]]{2,63}`）のように group を繰り返す正規表現では、そこで backtracker が走ります。
既定の mode はファイル全体をテキストとして読むので、`fmt.Println` のような行は毎回 `RE_HOST` に当たります。
ところが、4 つの置換はどれも `caps[0]`（マッチ全体）しか読んでいませんでした。

**直し方**: `find_iter` で回す置換ヘルパ `replace_matches` を作りました。
- `find_iter` は lazy DFA だけで同じ leftmost-first のマッチを返すので、出力は変わりません。
- `replace_host` は「大文字を含むので残す」ときに `None` を返します。マッチが全部残る行（コードの `pkg.Func` はほぼこれ）では、行のコピーも作りません。
- ついでに、`diffs_in_line` は辞書キーの長さ（最短 3 文字）の外にある単語を、case 判定と hash の前に飛ばします。効果はほぼありません（下の profile で `diffs_in_line` の self は 0.078s → 0.074s）。

scout は「`.` の前置フィルタで `RE_HOST` を飛ばす」案を出していました。これは効きません。コードの行のドットは、ほぼ必ずホスト形（英数字 `.` 英字）だからです。

**同一性の確認**:
- 単体テスト `find_iter_rewrite_matches_replace_all`。旧実装（`replace_all` と captures の連鎖）をテスト内に残し、URL・host・email・path・backslash・混在・非 ASCII を含む 22 形で一致することを確かめています。
- corpus 36 リポジトリで、misspell だけを有効（`max-same-issues: 0`）にして main と新バイナリを走らせました。既定（US）、`mode: restricted`、`locale: UK` の 3 設定、計 108 組の出力はすべてバイト一致でした（指摘は合計約 1.7 万件）。

実測（prometheus `./...`、`.golangci.yml`、`--no-cache`、profiling ビルド 2 本、main と交互に 6 ラウンド、順序はラウンドごとに入れ替え）。出力は一致しています:

| | main | after | |
|---|---:|---:|---|
| seed warm instructions | 77.93〜78.04G | **77.32〜77.48G** | **−0.6〜−0.9%**、全 6 ペアで同符号 |
| cold instructions | 106.9〜108.2G | 106.2〜107.7G | 判定不能。新が先のラウンドは 3 回とも −1.8〜−1.9%、main が先のラウンドは −0.4〜+0.6% で、順序効果のほうが大きい |
| wall / max RSS | | | 揺れの内側 |

`misspell::run` の包含は 0.18s → 0.12s（−33%）でした。残りは `diffs_in_line` の self（単語走査、0.074s）と、DFA の `find_fwd`／`find_rev` です。


### V9-27 — testifylint で testify 以外の呼び出しと同じ implements を早く捨てる（**完了 / 2026-12-03。instructions seed warm −1.7〜−2.2%**）

V9-25 の「次の候補」にあった `testifylint::run`（prometheus cold で包含 2.08%、0.222s）を、profile で分解しました。
上流（testifylint v1.6.4 の `analyzer.go`）は testify を import しないパッケージも skip しません（コメントで明言しています）。
そのため、パッケージ単位のゲートは入れていません。仕事は次の 3 か所に散っていました。

1. **`lookup_named_type_uncached` の `cut_vendor`（15%）**。memo の miss は、型 closure の全パッケージ（prometheus で約 1455）の path に `rfind("/vendor/")` を掛けます。
   そのたびに `StrSearcher::new` が作られていました。`cut_vendor` は引数の suffix を返すので、`ends_with(pkg_path)` は必要条件です。
   これを先に見て、ほぼ全部を `rfind` の前に落とします。
2. **`implements_iface`（0.069s）**。`t.Parallel()`・`s.T().Run(..)`・suite メソッドの受け手は、同じパッケージで同じ「`*testing.T` は `assert.TestingT` を満たすか」を何度も聞きます。
   そのたびに method set を引いていました（`lookup_field_or_method`・`missing_method`）。答えは 2 つの型だけで決まり、`TypeId` はパッケージの arena の中で安定しています。
   そこで、`(typ, iface)` をキーにパッケージ単位の memo を置きました（`TYPE_SCRATCH` の隣でリセット）。
3. **`new_call_meta`（0.051s）**。全 `CallExpr` で `type_func_name` を描画し、`parse_testify_callee` が `format!` で 2 つの prefix を作っていました。
   受け入れる形は `assert.Fn`／`require.Fn` と `(*assert.Assertions).Fn`／`(*require.Assertions).Fn` だけで、どちらも object を宣言したパッケージの path で始まります（メソッドの受け手型はメソッドと同じパッケージで宣言される）。
   そこで、object のパッケージが assert／require でなければ描画せずに捨てます。

**同一性の確認**:
- fixture（`bad.go`）に 2 形を足しました。同じ suite メソッドの中で、`*testing.T` ではない型の `.Parallel()` は出ず、`s.T().Parallel()` は出る形。もう 1 つは、同じ `SetupTestSuite` を満たす suite 型と満たさない suite 型です。
  上流 2.15.0 で golden を取り直し、Rust テストでは件数で assert しています。
- corpus のうち testify を require する 41 リポジトリで、testifylint だけを有効（`enable-all: true`、`max-same-issues: 0`）にして main と新バイナリを走らせました（指摘は合計約 1.4 万件）。
  38 リポジトリはバイト一致でした。残る 3 リポジトリ（argo-rollouts・authelia・cli）は集合として一致し、違うのは**同じ line:col の 2 件の並び順だけ**です。
  これは既存の非決定性です。main 同士でも実行ごとに入れ替わります（cli の `api/queries_repo_test.go:1043:2` の `formatter` と `require-error` で、main を 3 回走らせると 2 通りの順が出た）。

実測（prometheus `./...`、`.golangci.yml`、`--no-cache`、profiling ビルド 2 本、main と交互に 6 ラウンド、順序はラウンドごとに入れ替え）。出力 174 行は全ラウンドでバイト一致しました:

| | main | after | |
|---|---:|---:|---|
| seed warm instructions | 77.56〜77.66G | **75.95〜76.25G** | **−1.7〜−2.2%**、全 6 ペアで同符号 |
| cold instructions | 106.6〜108.5G | **105.08〜105.31G** | **−1.4〜−2.9%**、全 6 ペアで同符号 |
| cold / seed warm max RSS | 1352〜1381 / 1281〜1321 MiB | 1346〜1385 / 1280〜1314 MiB | 中立 |

`testifylint::run` の包含は 0.222s → 0.070s（−68%）です。残りは `check_call`（0.019s）と `new_call_meta`（testify の呼び出しの描画、0.014s）です。

**次の候補**（V9-25 の profile から）: `sa1019::run` 1.84%（scanner が 18% ＝依存のコメントの再パース）、`govet::inline::run` 1.77%。


### V9-28 — govet inline が依存の `//go:fix inline` 宣言を引くたびにグローバル Mutex を取らない（**完了 / 2026-12-03。instructions seed warm −0.2〜−0.3%、`inline::run` −37%**）

V9-27 の「次の候補」の 2 つを、prometheus cold の profile（threadCPUDelta 重み、全 CPU 10.15s）で分解しました。

- **`sa1019::run`（包含 0.260s、2.56%）は見送り**。内訳は `dep_facts` 0.157s で、その 6 割は `Deprecated:` doc を持つ依存ファイルの再パース（scanner・parser・`File` の drop・`CommentGroup::text`）です。これは答えを作る本体の仕事です。
  - 再スキャンは 663 回で、重複は 1 パッケージだけでした（`GUFF_DBG` 計測。process 全体の store が効いている）。
  - 依存側を呼ぶ selector は 93k 件で、うち 67k 件は事実が空のパッケージでした。早期 return で削れるのは名前の描画と `format!` くらいで、見積もりは 0.1% 前後です。
  - scout が挙げた `deprecated.rs` の前置フィルタは、すでに入っています（`docs_by_offset_from_source` の `Deprecated:` 判定）。
- **`govet::inline::run`（包含 0.219s、2.16%）のうち 0.133s は `dependency_inline_decls`** でした。中身は次の 3 つです。
  - `_platform_memmove` 0.047s・SipHash 0.027s：import グラフの DFS が、訪問済み集合に `imp.id.clone()` を入れていた分です。
  - `__psynch_mutexwait` 0.043s：プロセス全体のキャッシュの Mutex の待ちです。
  - 他パッケージの const・型名を使う `Ident`／`SelectorExpr` の**すべて**が、`path.to_string()` → グローバル Mutex → SipHash を通っていました。答えはほぼ常に「何も無い」です。

**直し方**:
1. pass 単位の memo `DepDecls`（`PackageId` → 宣言）を前に置き、共有キャッシュに行くのは依存パッケージごとに 1 回だけにしました。id から path への変換は、旧呼び出し元 2 か所と同じ `a.packages.get(obj_pkg).path()` です。
2. DFS は訪問順を変えずに、id を借用します（`HashSet<&str>`）。ファイル一覧も `Vec` を clone せずに借用します。

**同一性の確認**: prometheus の出力は全 12 回（cold／seed warm × 6 ラウンド × 2 バイナリ）でバイト一致しました（md5 同一）。golden の `govet-inline-*`／`inline-gofix-sibling` はゲートで確認しています。

実測（prometheus `./...`、`.golangci.yml`、`--no-cache`、profiling ビルド 2 本、main と交互に 6 ラウンド、順序はラウンドごとに入れ替え）:

| | main | after | |
|---|---:|---:|---|
| seed warm instructions | 75.73〜75.84G | **75.56〜75.64G** | **−0.2〜−0.3%**、全 6 ペアで同符号 |
| cold instructions | 104.53〜105.88G | 104.36〜104.48G | −0.1〜−0.3%（r1 だけ −1.3%）、全 6 ペアで同符号 |
| max RSS | | | 揺れの内側 |

`inline::run` の包含は 0.219s → 0.138s（−37%）です。命令数の差が CPU の差より小さいのは、消えた分の 1/3 が Mutex の待ちだからです（命令数には出ない）。
残りは、共有キャッシュが miss したときの DFS の SipHash（`hash_one` 0.035s）と、`go:fix` を含みうる依存ファイルの `open` です（0.024s）。前者を直すには、直接 import を先に引くか、速い hasher が要ります。ただ、前者は「同じ `pkg_path` の Package が 2 つあるとき、どちらを拾うか」を変えうるので、ここでは入れていません。


### V9-29 — callcheck の呼び出し箇所を 1 回だけ解決する／stdversion の memo キーで `String` を作らない（**完了 / 2026-12-03。instructions seed warm −0.8〜−1.0% / cold −0.5〜−1.8%**）

scout は「`COMMENTS_ONLY` の再パースで stamp を省く（上限 0.6%）」を挙げていました。先に V9-28 の後の profile（prometheus cold、threadCPUDelta 重み、CPU 合計 10.25s）を取り直し、analyzer ごとの包含を並べました。仕事の量に比べて重いものが 2 つありました。

- **`callcheck::run`（包含 0.156s、1.52%）**。staticcheck の 25 個の analyzer（SA1000〜SA9005 の call 規則）が、それぞれパッケージの全 SSA 命令を歩き直していました。各命令で callee を解決し、名前の memo を引きます。「このパッケージは規則の名前を 1 つも呼ばない」の判定は V1 系で共有されていました（`call_target_names`）。ところが `fmt.Sprintf` 系を呼ぶパッケージでは判定が真になり、結局 25 回歩いていました。self 0.063s に加えて、`OnceLock` の待ちが 0.066s ありました。
- **`stdversion::run`（包含 0.132s、1.29%）**。他パッケージの object を使う `Ident` ごとに、memo のキー `(PackageId, String)` を作っていました。そのたびにファイルの Go version を `to_string()` し、SipHash に掛けていました。中身は `hash_one`・SipHash・`memmove` で 0.059s でした。

**直し方**:
1. `BuildIrResult` に `CallSites` を lazy に持たせました。中身は、呼び出し箇所（`src_funcs_with_methods` 順 → live block → 命令の順）の `(FuncId, InstrId, target, 名前 index)` と、名前 → index の表です。最初の analyzer が作り、残りは規則表を名前 index の配列（`Vec<Option<CheckFn>>`）に写して、平らな列を index で絞るだけです。報告の順は従来の歩き方と同じです。旧 `call_target_names` は消しました（呼び出し元は callcheck だけでした）。
2. stdversion は、ファイルの version を `TooNew` の中で intern し、memo を `FxHashMap<(PackageId, usize), _>` にしました。引いた表が空なら（std 以外のパッケージ、または新しすぎるものが無いとき）、`origin()` と表引きを飛ばします。

**同一性の確認**: prometheus の出力は全 24 回（cold／seed warm × 6 ラウンド × 2 バイナリ）でバイト一致しました（md5 同一）。golden の `govet-stdversion*`（5 case）と staticcheck の SA call 規則の case はゲートで確認しています。

実測（prometheus `./...`、`.golangci.yml`、`--no-cache`、profiling ビルド 2 本、main と交互に 6 ラウンド、順序はラウンドごとに入れ替え）:

| | main | after | |
|---|---:|---:|---|
| seed warm instructions | 75.72〜75.77G | **75.04〜75.12G** | **−0.8〜−1.0%**、全 6 ペアで同符号 |
| cold instructions | 104.79〜105.94G | **104.04〜104.27G** | **−0.5〜−1.8%**、全 6 ペアで同符号 |
| cold wall / max RSS | 2.12〜2.33s / 1306〜1319 MiB | 2.08〜2.29s / 1296〜1335 MiB | 揺れの内側 |

包含は `callcheck::run` が 0.156s → 0.025s（−84%）、`stdversion::run` が 0.132s → 0.052s（−61%）です。

**次の候補**（同じ profile、包含）: `revive::run` 4.4%（scanner 20%＝再パース）、`gocritic::run` 3.1%、`modernize::run` 1.9%、`unused::run` 1.7%、`whitespace::run` 1.2%（44% が scanner。トークンを読み直している）。self の 1 位は依然 `Checker::check_files` 7.2%（inline された関数の合計で、行単位の profile が要る）。

### V9-30 — whitespace はコメントを要るファイルでだけ走査する（**完了 / 2026-12-03。instructions seed warm −0.05〜−0.18%、whitespace 単体 −0.56%**）

V9-29 の「次の候補」で、`whitespace::run` は包含 1.2%、そのうち 44% が scanner でした。load が `Mode::NONE` で本体のコメントを持たないので、コメントを含むファイルはすべて `Scanner` で全トークンを読み直していました。

**観察**: コメントは finding を**消す方向にしか働きません**。
- `first` を前に、`last` を後ろに動かすだけです。
- `{` の行のコメントは `opening` を同じ行の中で動かすか、`first` を `{` の行に置きます。
- multi-if／multi-func で改行を求めるブロックは、もともとコメントを見ません。

したがって、コメントを無視して finding が 0 件のファイルは、コメントを入れても 0 件です。

**直し方**:
- まずコメント無しで全関数を判定します。候補が出たファイルだけコメントを集め、判定をやり直します。prometheus は whitespace の指摘が 0 件の repo なので、走査はほぼ全部なくなります。
- `pos_line` を `FileSet::line_for` にしました。`position()` はブロックごとに 4 回以上ファイル名の `String` を複製していました。

**fixture**: golden の whitespace case にはコメントの形が 1 つもありませんでした（`bad.go` だけ）。`compat/isolate/fixtures/whitespace/comments.go` に 18 形を足し、上流 2.15.0 で取りました（+12 行）。足した形は次のとおりです。
- 空行の前後のコメント
- `{` の行の行コメント、1 行の block コメント、複数行の block コメント
- 末尾側のコメント
- コメントだけのブロック
- 文字列・raw string・rune の中の `//`
- if／func literal の中
- multi-if／multi-func とコメント

fix の baseline も撮り直しました。変更前のバイナリでも 15/15 一致します（挙動を変えていないことの確認）。

**実測**（prometheus `./...`、`.golangci.yml`、`--no-cache`、release 2 本、main と交互に 5 ラウンド。出力は全 20 回で md5 同一）:

| | main | after | |
|---|---:|---:|---|
| seed warm instructions | 74.88〜74.97G | 74.77〜74.87G | **−0.05〜−0.18%**、全 5 ペアで同符号 |
| cold instructions | 103.79〜105.03G | 103.70〜105.00G | 揺れの内側（cold は順序効果で ±1%） |
| whitespace だけの config（seed warm、3 ラウンド） | 19.88G | 19.77G | **−0.56%**（−112M）。コメント遅延化だけだと −60M |

効果は scout の見積り（上限約 0.5%）の 1/3 でした。scanner は V9-17〜19 で速くなっていて、包含 1.2% の残りは walk と行の二分探索でした。

---

### V9-31 — AST の node id をスレッドごとのブロックで採番する（**完了 / 2026-12-03。cycles seed warm −0.7〜−1.9% / cold −1.1〜−1.5%、instructions 中立**）

scout の案は gocritic `run` の `enabled(&set, …)` の事前計算でした。ところが `CheckSet` は V9-16 で既に FxHash になっていました。gocritic だけの config で prometheus の profile を取ると（seed warm）、`gocritic::run` の subtree 0.40s のうち 47% が `Parser::parse_ident`（24%）と `stamp::stamp_expr`（23%）の **self** でした。呼んでいるのはコメント検査の再パース（`run_comment_checks`）です。どちらの関数も、共有メモリへの書き込みは `next_node_id()` の `NODE_ID.fetch_add(1)` しかありません。全ワーカーが並列にパースするので、ノード 1 つごとに 1 本のキャッシュラインをコア間で取り合っていました。

**直し方**: `NodeIds` を導入しました。スレッドは `NODE_ID` から 1024 個ずつ予約します（thread local の `(next, end)`）。parser と `stamp_node_ids`／`stamp_expr_ids` は、開始時にスレッドのブロックを `NodeIds::take()` で取り出し、終了時の drop で余りを戻します。こうすると 1 ノードあたりは比較と加算だけで済みます。`parse_file`／`parse_expr_from` は、stamp の前に parser を drop します。これをしないと stamp が新しいブロックを取り、ファイルごとに余りが捨てられて u32 を食い潰します（単体テスト `parse_and_stamp_do_not_waste_the_thread_block` で、`package p` がちょうど 2 id であることを確かめています）。

id は従来どおり process 内で一意かつ非 0 です。順序は保証しません。スレッド間の順序は、ファイルが並列にパースされる以上もともと決まっていませんでした。id の大小や連続性を見ているコードは無いことを確認しています（id を比べるのは map のキーだけ）。

**instructions retired では測れません。** 取り合いは命令数ではなく cycles に出ます。thread local を毎回引く最初の版は、instructions が +0.3% で cycles が −1.3〜2.4% でした。ブロックを parser／stamp が持つ今の形は、instructions が中立です。

実測（prometheus `./...`、`.golangci.yml`、`--no-cache`、profiling ビルド 2 本、main と交互に 6 ラウンド、順序はラウンドごとに入れ替え。cold は毎回新しい `GUFF_CACHE`、seed warm は binary ごとに作り置き。`/usr/bin/time -l` の `cycles elapsed`＝全スレッドの合計）。出力は全 24 回で md5 が同一でした:

| | main | after | |
|---|---:|---:|---|
| seed warm cycles | 26.84〜27.30G | 26.58〜27.11G | **−0.7〜−1.9%**、全 6 ペアで同符号 |
| cold cycles | 35.57〜36.05G | 35.18〜35.50G | **−1.1〜−1.5%**、全 6 ペアで同符号 |
| instructions（warm／cold） | 74.89〜74.99G／103.60〜103.79G | 74.92〜75.04G／103.69〜103.83G | 中立（±0.1%） |
| user+sys CPU | 8.1〜9.2s／10.6〜11.7s | 8.2〜9.1s／10.8〜11.6s | load が 1.5→3.5 に上がっていく間の測定で、判定不能 |

self は `parse_ident` が 0.047s→0.027s、`stamp_expr` が 0.060s→0.044s でした（seed warm のフル config、CPU 合計 8.0s）。

**次の候補**: gocritic のコメント検査の再パースは、`SKIP_STAMP_NODE_IDS` を付けられます（読み手 8 個は位置と本文しか見ない）。ただし stamp の残りは walk だけなので、効果は小さいはずです。**cycles で測ること。** 2 位以下は変わらず `modernize::run` 1.9%、`unused::run` 1.7% です。

### V9-32 — revive の指令収集で、指令を持てないファイルを再パースしない（**完了 / 2026-12-05。instructions seed warm −1.15〜−1.33%、revive 単体 −4.0〜−4.2%**）

scout の案は `modernize::run` の `enabled()` の前計算でした。ところが `enabled` は `disable` リスト（既定は空）の線形探索なので、仕事はほぼありません。そこで linter 別の包含を測り直しました（prometheus `./...`、seed warm、フル config、CPU 合計 8.30s）。1 位は `revive::run` の 5.75% で、その 1.81% が `util::reparse_with_comments`（`PARSE_COMMENTS` の再パース）でした。呼び出し元は、`exported` 規則（0.89%）と `directives::collect`（0.91%）の 2 つです。キャッシュは package 単位で共有されていますが、`exported` は test ファイルを飛ばします。そのため、test ファイルと、`exported` を使わない config のすべてのファイルは、**指令を探すためだけに**再パースされていました。

**直し方**: `directives::may_hold_directive`。指令の正規表現（`^//[\s]*revive:…`）に当たるコメントは、本文に必ず `revive:` を含みます。コメントの本文は、scanner が `\r` を除く点を除けばソースのバイトそのものです（`rev\rive:` も `revive:` と読まれる）。そこで、`revive:` も `\r` も含まないファイルは再パースせずに飛ばします。これは「再パースして指令が 0 個だった」場合と同じ扱いです。判定には `memchr::memmem` を使います。source bytes が無いファイルは従来どおりディスクから読み、そのバイトを再パースに渡します。

実測（prometheus `./...`、`--no-cache`、profiling ビルド 2 本、main と交互に 5 ラウンド、順序はラウンドごとに入れ替え。seed warm の `GUFF_CACHE` は binary ごとに作り置き）。出力は全 20 回で md5 が同一でした（フル config 174 行、revive だけの config 2,429 行）:

| | main | after | |
|---|---:|---:|---|
| フル config instructions | 74.96〜75.11G | 74.04〜74.14G | **−1.15〜−1.33%**、全 5 ペアで同符号 |
| revive だけの config instructions | 23.18〜23.23G | 22.26〜22.27G | **−4.0〜−4.2%**、全 5 ペアで同符号 |
| フル config cycles | 27.16〜27.45G | 26.80〜27.04G | −0.7〜−1.8% |
| max RSS | 1234〜1247 MiB | 1222〜1258 MiB | 中立 |

prometheus には指令が 1 つもないので、指令があるときの経路は golden の `revive-v117-directives` などが見ています。

**次の候補**（同じ profile、包含）: `gocritic::run` 4.2%、`modernize::run` 2.4%、`sa1019::run` 2.3%、`unused::run` 2.1%、`govet::inline::run` 1.8%。revive の残りの再パースは `exported` の 0.9% です（doc コメントを持たない宣言の判定に、コメントの位置が要る）。self の上位は `_platform_memmove` 6.5%（呼び出し元は散っている）と `__open` 5.8%（うち 3.6% は listing の `load_package_files`。seed warm でも `--no-cache` だと listing は読み直す。§V9-4）。

### V9-33 — gocritic のコメント検査の再パースで node id の stamp を省く（**完了 / 2026-12-05。instructions seed warm −0.06〜−0.32%、gocritic 単体 −0.24〜−0.67%**）

scout の案は「コメントを 1 つも持たないファイルは `run_comment_checks` の再パースを飛ばす」でした。**数えると prometheus の 726 ファイル（vendor 除く）はすべて `//` か `/*` を含みます**（ライセンスヘッダ）。上限 0 なので NO-GO です。実コードのファイルはほぼ必ずコメントを持つので、「コメントの有無」で再パースを省く案は、どの linter でも効きません。

代わりに profile を取り直しました（prometheus `./...`、seed warm、フル config、CPU 合計 7.83s）。COMMENTS_ONLY の再パースの包含は gocritic 0.139s、revive 0.095s、sa1019 `dep_facts` 0.068s、guff-comment（godot）0.036s、nolint 0.012s でした。そのうち `stamp::stamp_decl`（パース後の node id 付与）は gocritic の下で **0.051s（0.65%）**、revive の下で 0.010s でした。

- **全 comment linter で再パースを共有する案は採っていません。** `guff-comment/src/util.rs` の注記どおり、V3 §V1-4 で +0.94 GiB RSS の NO-GO になっています。V9-9 以降はパッケージ終了時に解放できますが、パッケージの全 action が終わるまで第 2 の AST が生きるので、RSS の上積みは避けられません。測るなら交互 5 回で RSS を見ること。

**直し方**: gocritic の再パース（`reparse_with_comments`）を `COMMENTS_ONLY | SKIP_STAMP_NODE_IDS` にしました。commentedOutCode がコメント本文を文として読む小さなパースも `SKIP_STAMP_NODE_IDS` にしました。

- id は型検査の `Info` のキーです。再パースの木は型検査に渡らないので、付けた id はどの map にも無い新しい番号でしかありません。
- 8 つの comment check と `declaration_docs`／`function_for_local_comment` は、位置とコメント本文だけを読みます。id をキーにせず、stamp が作り直す `File.imports` も読みません。
- **revive には付けられません。** `cognitive_complexity` や `import_shadowing` などが id を集合のキーにしています。stamp を省くと、識別子以外の式がすべて id 0 になって衝突します。
- guff-comment は id を読みませんが、`godoclint` が `File.imports` を読みます。効果も 0.005s 程度なので、今回は触っていません。

実測（prometheus `./...`、`--no-cache`、profiling ビルド 2 本、main と交互に 5 ラウンド、順序はラウンドごとに入れ替え。seed warm の `GUFF_CACHE` は binary ごとに作り置き）。出力は全 20 回で md5 が同一でした（フル config 174 行、gocritic `enable-all` だけの config 2,228 行）:

| | main | after | |
|---|---:|---:|---|
| フル config instructions | 73.93〜74.08G | 73.84〜73.89G | **−0.06〜−0.32%**、全 5 ペアで同符号 |
| gocritic だけの config instructions | 23.71〜23.82G | 23.65〜23.67G | **−0.24〜−0.67%**、全 5 ペアで同符号 |
| フル config cycles | 26.77〜27.18G | 26.81〜26.97G | −0.9〜+0.8%、判定不能 |
| gocritic だけの config cycles | 7.44〜7.80G | 7.42〜7.46G | −0.1〜−4.3%、全 5 ペアで同符号 |
| max RSS（フル） | 1249〜1258 MiB | 1237〜1264 MiB | 中立 |

profile 上の 0.65% より instructions の減りが小さいのは、stamp が命令数より、作ったばかりの木を書き換えるメモリアクセスで時間を食っていたためと見ています（V9-31 と同じく cycles 側に出る）。

**次の候補**（同じ profile、包含）: `gocritic::run` の残り（再パースそのもの 0.09s）、`modernize::run`、`sa1019::run`（`dep_facts` の依存ファイル再パース 0.068s を含む）、`unused::run`。formatter の再パース（`format::source_opt` 0.117s、`format_gci_gofumpt_shared` 0.106s）も上位です。

### V9-34 — formatter のパースで node id の stamp を省く（**完了 / 2026-12-05。instructions formatter だけの run −0.57〜−0.62%、フル config −0.02〜−0.30%**）

V9-33 の「次の候補」にあった formatter の再パース（`format::source_opt` 0.117s、`format_gci_gofumpt_shared` 0.106s）に、V9-33 と同じ `SKIP_STAMP_NODE_IDS` を付けました。対象は次の 4 箇所です。

- `guff-ast/src/format.rs` の `PARSER_MODE`（`source`／`source_simplified`／`node` の import 並べ替え用の再パース）
- `guff-fmt` native gci の `PARSER_MODE`（gofumpt と共有するパースを含む）
- native gofumpt の `PARSER_MODE`
- gofumpt の `comment_group_looks_like_code`

**id を読む者がいないことの確認**: id は型検査の `Info` のキーです。formatter の AST は型検査に渡りません。

- printer・`simplify`・`sort_imports`・gofumpt・gci のどれも、id を読みません。
  - grep で出る `id` は、gofumpt の `walk_case` が `CaseClause` を作り直すときに値をそのまま写す 1 箇所だけです。
- `Expr` は `PartialEq` を持ちません。id が 0 にそろっても、ノード同士の比較に漏れる経路はありません。
- stamp が作り直す `File.imports` は、パース時の clone のままになります（id 以外は同じ）。`sort_imports` が並べ替えたあとに作り直します。
- goimports は前から `SKIP_STAMP_NODE_IDS` でした。

**出力の同一性**: prometheus と kubernetes の `.go`（vendor・testdata 除く）に GOROOT の `go/printer` testdata を足した 16,899 本と、インデントと連続空白を潰した版の 2 組を使いました。それぞれを main とこのブランチで整形し、`diff -rq` で比べました。

- 組み合わせは `-E gofmt`、`-E gofumpt -E gci`、`gofmt` の `simplify: true` ＋ `rewrite-rules` です。
- どれも差分は 0 件でした。
- 書き換わったファイルは 26〜8,586 本で、整形の経路を広く通っています。

実測（`/usr/bin/time -l`、prometheus `./...`、`--no-cache`、release ビルド 2 本を交互に、順序はラウンドごとに入れ替え。`GUFF_CACHE` は binary ごとに作り置き）。出力の md5 は全回で同一でした。

| | main | after | |
|---|---:|---:|---|
| formatter だけの config（gofmt/gofumpt/gci/goimports、354 件）instructions | 46.95〜46.98G | 46.68〜46.70G | **−0.57〜−0.62%**、全 5 ペアで同符号 |
| 同 cycles | 13.53〜13.65G | 13.31〜13.55G | −0.4〜−2.1%、全 5 ペアで同符号 |
| prometheus 自身の config（174 行）instructions | 73.57〜73.67G | 73.45〜73.55G | **−0.02〜−0.30%**、全 7 ペアで同符号 |
| 同 max RSS | 1218〜1273 MiB | 1239〜1278 MiB | 中立（範囲が重なる。7 ラウンド） |
| `guff fmt -E gofmt`（16,899 本、1 回） | 51.36G／55.23G | 50.30G／54.73G | −2.0%／−0.9%（原本／崩した版） |
| `guff fmt -E gofumpt -E gci`（同、1 回） | 114.83G／117.18G | 113.37G／115.65G | −1.3%／−1.3% |

**次の候補**（V9-33 の profile、包含）: `sa1019::run` の `dep_facts`（依存ファイルの再パース 0.068s）、`modernize::run`、`unused::run`、`gocritic::run` の再パースそのもの（0.09s）。


### V9-35 — sa1019 の依存ファイル再パースで node id の stamp を省く（**完了 / 2026-12-05。instructions SA1019 単体で平均 −0.1%、フル config は誤差内**）

V9-34 の「次の候補」にあった `sa1019::run` の `dep_facts`（依存ファイルの再パース 0.068s、包含）に、`SKIP_STAMP_NODE_IDS` を付けました。対象は `scan_import_deprecated` の parse mode です（`need_objects` の `COMMENTS_ONLY` 側と、package doc だけを読む `SKIP_OBJECT_RESOLUTION` 側の両方）。

**id を読む者がいないことの確認**: この木は型検査に渡りません。ループが読むのは `file.doc`、各 decl／spec／interface method／struct field の doc と、識別子の**名前**（`receiver_type_name` を含む）だけです。id も、stamp が作り直す `File.imports` も読みません。結果の `PkgDeprecatedFacts` は文字列だけを持ちます。

実測（prometheus `./...`、`--no-cache`、release ビルド 2 本を交互に、順序はラウンドごとに入れ替え。`GUFF_CACHE` は binary ごとに作り置き。Go は両側とも go1.26.5 で、比は有効）。出力の md5 は全回で同一でした（フル config 174 行、`staticcheck` の `SA1019` だけの config 416 行）。

| | main | after | |
|---|---:|---:|---|
| SA1019 だけの config instructions（15 ラウンド） | 21.20〜21.27G | 21.16〜21.27G | 平均 **約 −0.1%**、12/15 ペアで減少（最大 −0.39%、増加は +0.15% まで） |
| フル config instructions（5 ラウンド） | 73.75〜73.88G | 73.72〜73.80G | 平均 −0.06%、4/5 ペアで減少。誤差内 |
| max RSS | 1286〜1323 MiB | 1297〜1317 MiB | 中立 |

gocritic（V9-33）や formatter（V9-34）より小さいのは、`interesting`（`Deprecated:` を含むファイル）だけがパースまで進むためです。prometheus の依存で該当するファイルは少数です。

**次の候補**（V9-33 の profile、包含）: `modernize::run`、`unused::run`、`gocritic::run` の再パースそのもの（0.09s）。revive は id を集合のキーに使うので stamp を省けません。いずれも、stamp を読む箇所がないかを先に調べてください。

### V9-36 — native goimports が、import を書き換えない出口で同じバイトを再パースしない（**完了 / 2026-12-05。instructions フル config −1.8〜−1.9%、goimports だけの run −5.0%**）

**最初の候補は NO-GO でした。** scout は V9-35 の流れで、modernize の再パース 3 箇所（`package_uses_kubebuilder`、`check_importcomment`、共有ヘルパの `guff_analysis::comments::reparse_with_comments`）に `SKIP_STAMP_NODE_IDS` を付ける案を出しました。prometheus の modernize だけの config（6 ペア）と cluster-api（`+kubebuilder:` を含むファイル 171 本、4 ペア）で測ったところ、instructions の差は ±0.15% の揺れの内側でした。prometheus では、これらの経路はほとんど通りません。この変更は出していません。

**見つけ方**: prometheus フル config の profile（seed warm）で、`parse_file` の呼び出し元を並べました。すると `Goimports::format` の下に、パースが 3 本ありました。

- `format_inner_impl` 自身のパース: 1.14%
- `guff::format::source_opt` のパース: 1.19%
- `fix::get_fixes` の兄弟ファイルのパース: 0.47%

2 本目は、import を書き換えない 2 つの出口で起きていました。対象は「import が 1 つも無い」出口と、「fix も並べ替えも空行もマージも要らない」出口です。どちらも、本体の gofmt のために `go_format::source(src)` を呼んでいました（goimports は gofmt も兼ねるので、import が正しくても本体の整形は要ります）。この関数は、いま手元にある AST と同じバイトを、もう一度パースします。

**直し方**: この 2 出口では、手元の `file` を `go_format::source_parsed` に渡します。これは gci+gofumpt の共有経路（V8-2）と同じ関数です。

**AST が同じであることの確認**:
- goimports の `PARSER_MODE` と gofmt の `PARSER_MODE` の違いは `ALL_ERRORS` だけです。
  - `ALL_ERRORS` が変えるのはエラーの報告だけです。
  - `file` はエラーなしでパースできた場合にしか存在しません。
- `resolve_file_names_only` は `Ident.obj` を埋めます。しかし `sort_imports` も printer も `obj` を読みません（grep で 0 件）。
- `get_fixes` が同じ `FileSet` に兄弟ファイルを足すことがあります。兄弟ファイルは別の位置範囲に置かれ、printer は `FileSet` 全体を走査しません。
- 最後の出口（import を組み直したバイト `dist` を整形する）は、別のバイトなので、従来どおりパースします。

**出力の同一性**:
- prometheus・cluster-api・caddy・cobra のコピー（go.mod 付き、vendor 除く、`.go` 2,440 本）を使いました。原本と、インデントと連続空白を潰した版の 2 組です。
- それぞれを main とこのブランチで `guff fmt --no-config -E goimports` し、`diff -rq` で比べました。差分は 0 件です。書き換わったファイルは、原本で 4 本、崩した版で 2,249 本でした。
- 単体テスト `unchanged_import_exits_print_like_go_format_source` を足しました。CRLF、`//line`、import ブロック内のコメント、`import ()`、import 無し、の 7 形について、出力が `go_format::source(src)` とバイト一致することを確かめます。

実測（`/usr/bin/time -l`、prometheus `./...`、`--no-cache`、release ビルド 2 本を交互に、順序はラウンドごとに入れ替え。`GUFF_CACHE` は binary ごとに作り置き）。出力の md5 は全回で同一でした。

| | main | after | |
|---|---:|---:|---|
| フル config（174 行）instructions（5 ラウンド） | 73.60〜73.74G | 72.23〜72.33G | **−1.8〜−1.9%**、全 5 ペアで同符号 |
| goimports だけの config instructions（5 ラウンド、初回は seed 作成込み） | 27.56〜27.57G | 26.17〜26.20G | **−5.0%**、全 5 ペアで同符号 |
| max RSS（フル config） | 1242〜1274 MiB | 1241〜1260 MiB | 中立 |
| `guff fmt -E goimports`（4 repo、原本／崩した版） | 9.43G・12.66G・2.64G・0.43G／9.83G・13.36G・2.84G・0.45G | 8.06G・11.23G・2.34G・0.37G／8.50G・11.95G・2.54G・0.39G | **−11〜−15%** |

**次の候補**（同じ profile）:
- `get_fixes` の兄弟ファイルのパース（0.47%）。上流の goimports も、参照が解決できないときは同じディレクトリの兄弟をパースします。省けるかどうかは、上流の条件を読んでから判断してください。
- `format_only_inner` にも、同じ形の `go_format::source(src)` の出口（import が無いとき）があります。ただし `format_only_inner` 自体が、最初のパースが失敗または panic したときか、resolver が要るのに system goimports が無いときにしか呼ばれません。
- seed warm の `__open` 4.6%（`build_source_seed_inner`）は V9-4 です。ユーザーの承認が要ります。

### V9-37 — errorlint の識別子索引を使うときだけ作る／gofumpt は何も変えないコメント群を試しパースしない（**完了 / 2026-12-05。instructions フル config −0.80〜−1.02%、errorlint 単体 −1.0〜−1.5%、gofumpt 単体 −1.5〜−1.8%**）

scout の案（gocritic のコメント再パースをコメント走査だけにする）は、測る前に見送りました。V9-33 の時点で残りが再パースそのもの 0.09s で、`commentedOutCode` が関数本体のコメントを読むので本体を飛ばせません。代わりに profile を取り直しました（prometheus `./...`、seed warm、フル config、CPU 合計 7.78s）。AST 走査（`preorder`／`inspect`）を、walk の frame を除いた最初の呼び出し元で集計すると、`errorlint::run` が 0.114s（1.47%）で 2 位でした。中身はほぼ全部 `AllowIndex::build` です（包含 0.054s＋その走査と map の解放）。

**直し方 1（errorlint）**: `AllowIndex` は、パッケージの全ファイルを歩いて、全識別子を「object → 識別子 id の列」の map に入れ、全代入の「左辺 id → 右辺」も入れます。これを読むのは `is_allowed_error_comparison` の、片側が識別子のときだけです。しかもその答えは、もう片側が selector（`io.EOF` など）でなければ必ず `false` です。そこで次のようにしました。
- 索引は `OnceCell` で、最初に要るときに作ります。中身はファイル集合だけで決まるので、遅く作っても同じです（読むのは `get` だけで、反復順は使いません）。
- `is_allowed_error_comparison` は、先に sentinel の名前（最後の selector）を決め、空なら索引を引かずに `false` を返します。上流は 1 つのループで両方を埋めますが、どちらも副作用が無いので順序は答えを変えません。

**直し方 2（gofumpt）**: `//` の後に空白を足す規則は、各コメント群について `commentGroupLooksLikeCode`（群の本文を関数本体に包んでパースする）を呼びます。prose の doc コメントもほぼ全部ここまで来ます（先頭が空白なら弾かれない）。ところが書き換えは「本文が空白以外で始まる行」にしか作用しません。そういう行が無い群（普通の `// Foo does…`）は、パースの答えにかかわらず変わりません。そこで、その群ではパースを省きます。書き換えのループと同じ述語（`comment_needs_space`）を使っているので、ずれる余地はありません。

**出力の同一性**:
- errorlint: errorlint だけの config で prometheus（8 行）・atlas（77 行）・avalanchego（320 行）・beats（299 行）・argo-cd（0 件）を main とこのブランチで比べ、sort 後の差分は 0 でした。golden の errorlint case も通ります。
- gofumpt: prometheus と kubernetes の `.go`（vendor・testdata 除く、16,879 本）を使いました。原本と、行頭の `// ` を `//` に潰した版（書き換えとパースの経路を通す。15,123 本が該当）の 2 組です。それぞれを `guff fmt --no-config -E gofumpt -E gci` で整形し、`diff -rq` で main と比べました。差分は 0 件です（書き換わったファイルは原本 3,989 本、潰した版 8,100 本）。

実測（`/usr/bin/time -l`、prometheus `./...`、`--no-cache`、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え。`GUFF_CACHE` は binary ごとに作り置き。go1.27.1）。出力の md5 は全回で同一でした。

| | main | after | |
|---|---:|---:|---|
| フル config（174 行）instructions（5 ラウンド、両方の変更） | 72.51〜72.63G | 71.85〜71.97G | **−0.80〜−1.02%**、全 5 ペアで同符号 |
| 同 cycles | 26.30〜26.41G | 25.95〜26.12G | **−0.7〜−1.5%**、全 5 ペアで同符号 |
| 同 max RSS | 1221〜1262 MiB | 1206〜1234 MiB | 中立 |
| フル config instructions（5 ラウンド、errorlint の変更だけ） | 72.53〜72.59G | 72.30〜72.34G | −0.32〜−0.40%、全 5 ペアで同符号 |
| errorlint だけの config instructions（3 ラウンド） | 19.83〜19.85G | 19.56〜19.64G | **−1.0〜−1.5%**、全 3 ペアで同符号 |
| gofumpt だけの config（`extra-rules`、122 行）instructions（3 ラウンド） | 25.80〜25.86G | 25.40〜25.43G | **−1.5〜−1.8%**、全 3 ペアで同符号 |
| `guff fmt -E gofumpt -E gci`（16,879 本、1 回、原本／潰した版） | 113.51G／114.64G | 110.33G／114.55G | **−2.8%**／−0.08% |

潰した版で効かないのは想定どおりです（どの群にも書き換え対象の行があるので、パースは省けない）。

**次の候補**（同じ profile）: AST 走査の呼び出し元の上位は `modernize::run` 0.138s、`testifylint::run` 0.081s、`typeindex::run` 0.072s、`unused::run` 0.057s、`loggercheck::run` 0.053s。errorlint と同じく「結果を使う形が見つかったときだけ作れる前計算」が他にも無いかを、関数の実体を読んで探すこと（V9-32 の注意どおり、見出しの数字だけで決めない）。

### V9-38 — loggercheck は規則に無い名前の呼び出しで完全名を組み立てない（**完了 / 2026-12-06。instructions loggercheck 単体 −1.0〜−1.3%、フル config −0.11〜−0.34%**）

V9-37 の「次の候補」の `loggercheck::run`（0.053s）を、loggercheck だけの config で profile し直しました（prometheus `./...`、seed warm、CPU 合計 1.66s、うち loggercheck 0.037s）。`loggercheck::run` の下の self CPU は、`StrSearcher::new` 31%＋`TwoWaySearcher::next_back` 27%＝**`cut_vendor` の `rfind("/vendor/")` が 6 割**、残りは `Layered::get_patched`（型・object の参照）でした。`check_call` は**全** `CallExpr` について `code::type_func_name` で完全名（`(*pkg.T).M`／`pkg.F`）を組み立て、`cut_vendor` で `String` をもう 1 本作り、規則表を引いて、ほぼ全部を捨てていました。

**直し方**: 規則表のキーの最後の `.` 以降（＝関数・メソッド自身の名前）の集合を `run` の頭で作り、`callee_name` は object が `Func` と分かった直後に `obj.name()` がこの集合に無ければ `None` を返します。完全名は（fixture の空 path の補完と `cut_vendor` の後でも）必ず `"." + obj.name()` で終わるか `obj.name()` そのもので、object 名は `.` を含まないので、規則に当たる呼び出しは必ずこの集合を通ります。答えは変わりません（自前 `rules` 行・generic レシーバの `[...]` の中の `.` も、最後の `.` 以降だけを見るので同じ）。

**出力の同一性**: loggercheck だけの config で cluster-api・cert-manager・cri-o・mimir・celestia-node・flipt・ingress-nginx を main とこのブランチで比べ、sort 後の差分は 0 でした（cluster-api と cert-manager は finding あり）。golden の `loggercheck`／`loggercheck-upstream-nilness` と isolate も通ります。

実測（`/usr/bin/time -l`、prometheus `./...`、`--no-cache`、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え。`GUFF_CACHE` は binary ごとに作り置き。go1.27.1）。出力の md5 は全回で同一でした。

| | main | after | |
|---|---:|---:|---|
| loggercheck だけの config instructions（3 ラウンド） | 18.61〜18.64G | 18.40〜18.43G | **−1.0〜−1.3%**、全 3 ペアで同符号 |
| フル config（174 行）instructions（5 ラウンド） | 70.68〜70.94G | 70.63〜70.76G | −0.11〜−0.34%（5 ペア中 4 ペア減少、1 ペア +0.02%） |
| 同 max RSS | 1244〜1263 MiB | 1236〜1272 MiB | 中立 |

フル config で効きが薄いのは見積りどおりです（loggercheck の包含がもともと総 CPU の約 0.7%）。

**次の候補**（V9-37 の profile）: `modernize::run` 0.138s、`testifylint::run` 0.081s、`typeindex::run` 0.072s、`unused::run` 0.057s。同じ形（「全呼び出しで名前の `String` を作ってから表を引く」）は、`rfind`／`StrSearcher` が self 上位に出るかで見分けられます。

### V9-39 — typeindex は誰も読まない `uses`／`def` 索引を作らない（**完了 / 2026-12-06。instructions staticcheck＋modernize 単体 −0.55〜−0.61%、フル config −0.17〜−0.31%**）

V9-38 の「次の候補」の `typeindex::run`（0.072s）です。`Index::new` はパッケージごとに全ファイルを歩き、解決済みの**全識別子**を `def: HashMap<ObjectId, u32>` と `uses: HashMap<ObjectId, Vec<u32>>` に積んでいました（識別子ごとに map 挿入と、object ごとに `Vec` 1 本）。ところが `crates/` で `Index::uses`／`used`／`def` を呼ぶのは typeindex 自身のユニットテストだけでした（`git grep '\.uses(\|\.def(\|\.used('` で確認）。consumer（pattern の高速経路、QF1004・S1024・S1028・SA1001、modernize）が読むのは `calls`・`object`・`selection`（＝`packages`）だけです。しかも QF1004 と `clone_result` は `Index` を丸ごと clone するので、使わない 2 つの map も複製されていました。

**直し方**: 2 フィールドと 3 メソッドを削除しました。`Ident` の枝に残るのは、`info.uses` で引いた object のパッケージを `packages` に登録する処理だけで、これは `object()`／`selection()` が読むので従来どおりです。`packages` と `calls` の中身は変わりません。上流の `Uses`／`Def` は、最初の consumer を移植するときに一緒に戻してください（モジュール doc に記載）。

**出力の同一性**: staticcheck＋modernize だけの config（`max-same-issues: 0`）で cluster-api（13,632 行）・cert-manager・caddy・argo-cd を main とこのブランチで比べ、sort 後の差分は 0 でした。prometheus はフル config と単体 config の全ラウンドで出力の md5 が一致しています。

実測（`/usr/bin/time -l`、prometheus `./...`、`--no-cache`、release ビルド 2 本を交互に、順序はラウンドごとに入れ替え。`GUFF_CACHE` は binary ごとに作り置き。go1.27.1）。

| | main | after | |
|---|---:|---:|---|
| staticcheck＋modernize だけの config instructions（3 ラウンド） | 33.06〜33.10G | 32.88〜32.92G | **−0.55〜−0.61%**、全 3 ペアで同符号 |
| フル config instructions（5 ラウンド） | 71.35〜71.42G | 71.19〜71.27G | **−0.17〜−0.31%**、全 5 ペアで同符号 |
| 同 max RSS | 1231〜1262 MiB | 1243〜1260 MiB | 中立 |

**次の候補**（V9-37 の profile）: `modernize::run` 0.138s、`unused::run` 0.057s。typeindex の残り（全識別子の `info.uses` 参照と `is_package_level`）は `packages` の登録に要ります。上流も同じく、package-level でない object（フィールド・メソッド）のパッケージを「間接依存」として登録するので（honnef `typesinternal/typeindex.New`）、ここは削れません。

### V9-40 — modernize の stringscut／testingcontext／atomictypes は、対象 package を import していないファイルを走査しない（**完了 / 2026-12-06。instructions modernize 単体 −2.4〜−2.6%、フル config −0.62〜−0.78%**）

V9-39 の「次の候補」の `modernize::run`（0.138s）です。modernize だけの config で prometheus を profile すると、`modernize::run` の包含 0.190s のうち `check_stringscut` が 0.070s で、その半分が `preorder_stack` でした。中身は次のとおりです。

- `check_stringscut` は全パッケージの全ファイルを `preorder_stack` で歩き、全 `CallExpr` に `is_call_to` を 8 回（`strings.Index` など）呼び、**同じ走査で全識別子の位置表 `use_pos` を作っていました**。`use_pos` は候補があるときの `freshName` でしか読みません。
- `check_atomictypes` は全 `CallExpr` で `code::call_name`（`String` を組み立てる）を呼び、候補が 0 でも `atomictypes_unkeyed_fields` で全ファイルをもう 1 回歩いていました。
- `check_testingcontext` は全ファイルを `preorder_stack` で歩き、ブロックごとに祖先を遡っていました。

**直し方**: 上流の 3 つはどれも `index.Calls(index.Object("strings", "Index"))`（`context.WithCancel`、`sync/atomic` の関数）から始まります。package-level 関数を名指す呼び出しは、**同じファイル**にその package の import が要るので、import していないファイルには候補がありません。そこで構文だけで判定する `file_imports_any` を足し、候補を探す走査をそのファイルに絞りました（`check_stringsplit_cut` は `strings`、stringscut は `strings`／`bytes`、testingcontext は `context`、atomictypes は `sync/atomic`）。stringscut は `use_pos` を 2 本目の走査（候補があるときだけ走る）に移し、callee は 1 回だけ解決します（`code::call_name_object` を pub に）。atomictypes は候補 0 なら return します。

- `"\x73trings"` のようにエスケープを含む import パスは「import しているかもしれない」側に倒して走査します（Go は受け付けます。guff の resolver は現状エスケープを解かないので、main でもこのファイルは 0 件で、上流は 1 件です。別の穴として残っています）。
- `strings`／`bytes`／`context`／`sync/atomic` 自身を解析するときは、import 無しで `Index(...)` が自パッケージの関数に解決するので、以前は報告し得ました。上流の typeindex は自パッケージを索引しない（`pkg2 != pkg`）ので、この変更で上流に揃います。

**出力の同一性**: modernize だけの config（`max-same-issues: 0`）で cluster-api（11,411 行）・lnd・go-ethereum・syncthing・tailscale・helm・argo-cd・cert-manager・caddy・gitea・traefik の 11 リポジトリを main とこのブランチで比べ、sort 後の差分は 0 でした。prometheus はフル config と単体 config の全ラウンドで出力の md5 が一致しています。

実測（`/usr/bin/time -l`、prometheus `./...`、`--no-cache`、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え。`GUFF_CACHE` は binary ごとに作り置き。go1.27.1）。

| | main | after | |
|---|---:|---:|---|
| modernize だけの config instructions（3 ラウンド） | 21.10〜21.14G | 20.58〜20.59G | **−2.4〜−2.6%**、全 3 ペアで同符号 |
| フル config instructions（5 ラウンド） | 71.58〜71.66G | 71.06〜71.14G | **−0.62〜−0.78%**、全 5 ペアで同符号 |
| 同 max RSS | 1231〜1247 MiB | 1229〜1260 MiB | 中立 |

**次の候補**: 修正後の profile で AST 走査を呼び出し元で集計すると、`modernize::run`（インライン化された `check_stringsbuilder`・`check_embedlit`・本体の `inspect`）0.091s、`typeindex::run` 0.042s、`check_stringscut`（候補のあるパッケージの識別子走査）0.021s。`check_stringsbuilder` は `+=` の左辺が候補なので import では絞れません。`unused::run`（0.057s）は未着手です。

### V9-41 — unused の全 AST 走査を decl ごとの 1 本にまとめる（**完了 / 2026-12-07。instructions unused 単体 −1.0〜−1.1%、フル config −0.24〜−0.42%**）

V9-40 の「次の候補」の `unused::run` です。prometheus のフル config で取り直した profile で、AST 走査（`walk::*::rec`）を walk・closure・hash の frame を除いた最初の呼び出し元で集計すると、`guff_unused::run` が 0.116s で 1 位でした（2 位 testifylint 0.094s、3 位 modernize 0.069s）。`run` は既定設定でファイルごとに全 AST を 7 回歩いていました（この変更の後は 3 回）。

- interface のメソッド名（generic interface の部分木は剪定）
- 書き込み位置の識別子（`collect_ident_write_positions`）
- FuncDecl ごとの `type`／`const` の `DeclStmt`（局所の候補。generated ファイルは除く）
- struct の type spec
- 帰属（`attribute_uses`／`attribute_field_uses`。この 2 本は剪定の仕方が違うので残す）
- 帰属ループの中で、FuncDecl ごとに `DeclStmt` をもう一度

**直し方**: 最初の 4 本を decl ごとの `preorder_prune` 1 本にまとめ、各 collector はノードを集めるだけにしました。本体は、集めたノードに対して元の位置・元の順序で走らせます。`DeclStmt` は FuncDecl のアドレスをキーにして集め、最後の 1 本もそれを使い回します。generic interface の剪定は interface メソッド名の collector だけのものなので、剪定した部分木は残りの collector のために `preorder` で歩き直します（`[unsafe.Sizeof(func(){ type inIface struct{…} })]` の形。上流は `deadF` を報告します）。`collect_write_positions` は既定（`field-writes-are-uses: true`）では走らないので、そのままにしました。

**出力の同一性**: unused だけの config（`max-same-issues: 0`）で 14 リポジトリ（cluster-api・lnd 2,057 行・go-ethereum・syncthing・tailscale・helm・argo-cd・cert-manager・caddy・gitea 416 行・traefik・beats・cilium・kubernetes 257 行）を main とこのブランチで比べ、sort 後の差分は 0 でした。prometheus はフル config の全ラウンドで出力の md5 が一致しています。golden `unused` に `walkshapes` package を足しました（generic interface の部分木の struct、パッケージレベルの func リテラル内の局所型、FuncDecl 内の func リテラルの局所型、generated ファイル）。key 集合は 4 件の追加だけで、main と golangci-lint も同じ 4 件を出します。

実測（`/usr/bin/time -l`、prometheus `./...`、`--no-cache`、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え。`GUFF_CACHE` は binary ごとに作り置き。go1.27.1）。

| | main | after | |
|---|---:|---:|---|
| unused だけの config instructions（warm 2 ラウンド） | 20.79〜20.80G | 20.56〜20.58G | **−1.0〜−1.1%** |
| フル config instructions（5 ラウンド） | 71.11〜72.65G | 70.91〜71.37G | **−0.24〜−0.42%**（1 ペア目の −1.8% は main 側の外れ値） |
| 同 max RSS | 1235〜1271 MiB | 1215〜1246 MiB | 中立 |

**次の候補**: 同じ集計で testifylint 0.094s（走査は `preorder_stack` で全 `CallExpr` に `new_call_meta`。~~既にパッケージ単位で testify の直接 import に gate 済み~~ **誤り（2026-12-07 訂正）**: guff の `run` にも上流 `analyzer.go` にも import による gate はありません。上流は V9-27 のとおり testify を import しない package も skip しないとコメントで明言しています。gate を足すと findings が変わるので perf 案としても NO-GO）、modernize 0.069s、stdversion 0.062s。self の 1 位は `__open` 6.5% で、ほぼ全部が seed の依存ソース読み込み（`build_source_seed_inner`）です。


### V9-42 — stdversion の版比較でシンボルごとに文字列を作らない（**完了 / 2026-12-07。instructions stdversion 単体 −1.7%、フル config −0.46〜−0.54%**）

V9-41 の「次の候補」の stdversion（AST 走査の呼び出し元 0.062s）です。stdversion だけの config で prometheus（seed warm、CPU 合計 1.76s）を profile すると、`stdversion::run` の包含は 0.044s でした。そのうち約 1/3 は AST 走査ではなく、`CharSearcher::next_match`・`lang`・`parse_go_version`・`pad_integral` でした。出どころは `too_new_std_symbols`（上流 `typesinternal.TooNewStdSymbols`）です。これは analyze する package ごと、参照される package × ファイルの版ごとに 1 回走ります。中で std の全シンボル（例えば `os` なら数百）について `before(version, &sym.version())` を呼び、`format!("go1.N")` で文字列を作ってから `split('.')` でパースし直していました。

**直し方**: ファイルの版は `parse_go_version` で 1 回だけ数に直し、シンボル側は `1000 + minor` と比べます。`version_compare` が比べる値と同じなので、結果は変わりません。上流の pass 1・pass 2 の両方の判定をこれに置き換えました。あわせて、識別子ごとに引く `disallowed` 表と `depth` 表を SipHash の `HashMap` から `FxHashMap` にしました（反復はしないので順序の影響はありません）。AST 走査そのもの（全 `Ident` で `uses` を引く）は上流と同じ形なので残しています。import で絞ることはできません。std の型のフィールドやメソッドは、その package を import していないファイルからも参照できるからです。

**出力の同一性**: stdversion だけの config（`max-same-issues: 0`）で 14 リポジトリを main とこのブランチで比べ、差分は 0 でした（実リポジトリでは指摘がほぼ 0 件です）。そこで、caddy・helm・syncthing・tailscale・cert-manager のコピーで `//go:build` の無い全ファイルに `//go:build go1.21` を足し、新しい std API の使用を大量に指摘させました。この形でも 5 リポジトリ合計 1,438 件（`sync.(*WaitGroup).Go`・`testing.(*B).Loop` などのメソッドを含む）で sort 後の差分は 0 でした。prometheus はフル config の全ラウンドで出力の md5 が一致しています。

実測（`/usr/bin/time -l`、prometheus `./...`、`--no-cache`、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え。`GUFF_CACHE` は binary ごとに作り置き。go1.27.1）。

| | main | after | |
|---|---:|---:|---|
| stdversion だけの config instructions（6 ラウンド） | 19.80〜19.85G | 19.46〜19.48G | **−1.7%**（全 6 ペア同符号） |
| フル config instructions（5 ラウンド） | 70.86〜71.03G | 70.51〜70.65G | **−0.46〜−0.54%**（全 5 ペア同符号） |
| 同 max RSS | 1238〜1255 MiB | 1222〜1257 MiB | 中立 |

**次の候補**: modernize の `check_stringsbuilder`（0.069s）。`+=` の左辺が候補になるので import では絞れず、本体の走査と統合する必要があります。testifylint は上の訂正のとおり、gate 案は NO-GO です。

### V9-43 — modernize の stringsbuilder／stringscut の全体走査を減らす（**完了 / 2026-12-07。instructions modernize 単体 −0.10〜−0.28%、フル config −0.03〜−0.13%**）

V9-42 の「次の候補」の `check_stringsbuilder` です。modernize だけの config で prometheus を profile すると（seed warm、CPU 合計 1.69s）、`modernize::run` の包含は 0.111s、`check_stringscut` は 0.044s でした。AST 走査の呼び出し元は `modernize::run`（インライン化された per-file の走査）0.052s と `check_stringscut` 0.044s です。

- `check_stringsbuilder` は、ファイルごとに `walk::inspect` で全体を歩き、`+=` の左辺の識別子を探していました。その直後に、同じファイルを minmax の `else_if_stmts` がもう 1 回 `preorder` で歩きます。
- `check_stringscut` は、候補があるパッケージで全ファイルの全識別子を歩き、`use_pos: HashMap<ObjectId, Vec<u32>>` に**すべての使用**を積んでいました（識別子ごとに map 挿入）。読むのは `freshName` の「`preferred` が block 内で `i` 以降に使われているか」だけです。

**直し方**:
- 1 本目と 2 本目の走査を `scan_file` にまとめました。1 回の `preorder` で、else-if の集合と、単一左辺の `+=` の（括弧を外した）識別子の列を集めます。後者は stringsbuilder が有効なときだけ集めます。`check_stringsbuilder` はその列に `ident_obj`／`is_local_string_var` を掛けます。候補は従来どおり `HashSet` に入れてから位置で並べるので、集める順序は影響しません。
- `use_pos` は削除しました。`used_after` は、その block の部分木を `preorder` で歩いて、`i` 以降の位置にあり `info.uses` が同じ object になる識別子を探します（見つけたら止めます）。上流の判定は「`index.Uses(obj)` のうち `[block.Pos(), block.End())` かつ `i` 以降のもの」です。Pos は FileSet 全体の offset なので、その範囲に入る識別子はちょうど block の部分木の識別子になります。wanted な object の `uses`（祖先つき）を集める走査は残しています。

**出力の同一性**: modernize だけの config（`max-same-issues: 0`）で 12 リポジトリを main とこのブランチで比べました（prometheus・caddy・helm・syncthing・tailscale・go-ethereum 4,823 行・cluster-api 11,411 行・lnd・gitea・traefik・argo-cd・cert-manager）。sort 後の差分は 0 でした。実リポジトリでは stringsbuilder がほぼ 0 件です。そこで caddy・helm・syncthing のコピーで、test 以外の全ファイル（928 本）に `s += x` と `(t) += …` のループ関数を足しました。この形でも合計 5,940 行（stringsbuilder 1,600 件超を含む）で差分は 0 でした。prometheus はフル config の全ラウンドで出力の md5 が一致しています。`freshName` の衝突形（`ok0`／`before0`）は fix baseline `modernize-upstream-v052.diff` が押さえています。

実測（`/usr/bin/time -l`、prometheus `./...`、`--no-cache`、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え。`GUFF_CACHE` は binary ごとに作り置き。go1.27.1）。

| | main | after | |
|---|---:|---:|---|
| modernize だけの config instructions（4 ラウンド） | 20.46〜20.48G | 20.43〜20.44G | **−0.10〜−0.28%**（全 4 ペア同符号） |
| フル config instructions（5 ラウンド） | 70.46〜70.60G | 70.39〜70.53G | **−0.03〜−0.13%**（5 ペア中 4 ペア減少） |
| 同 max RSS | 1231〜1259 MiB | 1233〜1248 MiB | 中立 |

サンプリング（1 回ずつ）では、`modernize::run` の包含が 0.111s から 0.069s、`check_stringscut` が 0.044s から 0.024s でした。ただし instructions の差はこれより桁が小さいです。走査 1 本の命令数は少なく、サンプリングの差の大半はノイズかメモリ待ちだと考えています。

**次の候補**: `typeindex::run`（0.042s、V9-40）。`check_stringscut` に残っている「wanted な object の使用を祖先つきで集める」走査は、候補のあるパッケージの全ファイルを歩きます。これは上流の `index.Uses` と cursor に相当するもので、wanted が空ならこの走査は飛ばせます（候補は `i` の識別子を必ず持つので、空になることはほぼありません）。

### V9-44 — typeindex の索引作成で同じ package を何度も登録しない（**完了 / 2026-12-07。instructions modernize 単体 −0.17〜−0.46%、フル config 平均 −0.05%**）

V9-43 の「次の候補」の `typeindex::run`（0.042s）です。`Index::new` は全ファイルの全識別子について `info.uses` を引き、使われた object が package-level でなければ（別パッケージのフィールド・メソッドなど）その package を `packages: HashMap<String, PackageId>` に登録します。上流 `typeindex.New` の `addPackage` と同じです。2 つの無駄がありました。

- 識別子の大半は自パッケージの object を指します。`add_package` は自パッケージを捨てるのに、その前に毎回 `is_package_level`（親 scope と package scope の比較）を呼んでいました。
- 別パッケージの識別子は同じ数個の package を何千回も指します。そのたびに `packages.get(p).path().to_string()` で `String` を作り、同じキーで `insert` し直していました。

**直し方**: `obj.pkg` を先に取り、自パッケージなら `is_package_level` を呼ばずに飛ばします。登録済みの `PackageId` を小さな `Vec` で覚え、`String` は package ごとに 1 回だけ作ります。PackageId と path は 1 対 1 なので、できる map は同じです。

**出力の同一性**: staticcheck（`checks: all`）＋modernize の config（`max-same-issues: 0`）で、caddy・cobra・echo・cert-manager・alertmanager・argo-rollouts・client_golang・ebpf の 8 リポジトリ（合計約 6,500 行）を main とこのブランチで比べました。`Offset` を除いて sort した後の差分は 0 でした。prometheus は、フル config と modernize だけの config の全ラウンドで出力の md5 が一致しています。

実測（`/usr/bin/time -l`、prometheus `./...`、`--no-cache`、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え。`GUFF_CACHE` は binary ごとに作り置き。go1.27.1）。

| | main | after | |
|---|---:|---:|---|
| modernize だけの config instructions（6 ラウンド） | 20.44〜20.49G | 20.39〜20.40G | **−0.17〜−0.46%**（全 6 ペア同符号） |
| フル config instructions（6 ラウンド） | 70.21〜70.37G | 70.21〜70.32G | 平均 **−0.05%**（6 ペア中 5 ペア減少、1 ペア +0.08%） |
| 同 max RSS | 1219〜1259 MiB | 1232〜1259 MiB | 中立 |

`GUFF_DEBUG_CACHE=1` の analyzer 表では、typeindex は 0.04〜0.05s から 0.03s になりました。残りの大半は全識別子の `info.uses` 引き（std `HashMap`）で、これは `Info` の表の作り方の問題なので、typeindex だけでは縮められません。

**次の候補**: `unused::run` の残り 3 本の走査（0.057s、V9-41 の続き）。ただし意味論上まとめにくいものが残っています。`for_each_call`（呼び出し元は QF1004 の 1 箇所）と `selection` の `TypeArena` clone（`pattern_match` の 1 箇所）は、呼び出し回数を数えてから判断してください。

### V9-45 — testifylint の走査を 1 ファイル 1 本にまとめる（**完了 / 2026-12-07。instructions testifylint 単体 −1.9〜−2.1%、フル config −0.28〜−0.36%**）

testifylint だけの config（`enable-all: true`）で prometheus を profile すると（seed warm、CPU 合計 1.71s）、`testifylint::run` の包含は 0.144s でした。その self の 43%（0.062s）は `preorder_stack::rec`（インライン化された closure を含む）、16%（0.023s）は `new_call_meta` です。`run` はファイルごとに、AST を最大 4 本歩いていました。

- 通常の `CallExpr` checker の走査
- require-error の走査
- go-require の走査が 2 本（goroutine 用と、既定で有効な HTTP handler 用）

この 3 つの走査のどれもが、全呼び出しについて `new_call_meta` を作り直していました。

**直し方**: require-error と go-require を、ファイルごとの状態（`RequireError`／`GoRequire`）と `visit`／`finish` に分けました。`visit` は共有の走査から、同じ `CallMeta` を受け取って呼ばれます。

require-error の走査は、記録した testify 呼び出しの部分木を剪定していました（上流 `return testifyCall == nil`）。共有の走査は剪定できないので、剪定した呼び出しとその stack の深さを持ちます。stack の同じ深さに同じノード（ポインタで比較）がある間は記録しません。深さだけで判定すると、部分木を抜けた後のもっと深い呼び出し（`_ = []error{f()}`）を誤って落とします。

finding の順序（共有走査 → require-error → go-require の goroutine → HTTP handler）は変わっていません。

**fixture**: `require_error_prune.go` を golden case `testifylint-mock` に足しました（上流の regen で 4 キーの純増）。単体テスト `testifylint_require_error_prunes_assertion_arguments` は、各 checker を単独で有効にして件数を assert します。「剪定しない」変異では 6 件、「深さだけで判定」の変異では 2 件になり、どちらも 3 件の期待と一致せず検出できます。

**出力の同一性**: testifylint `enable-all` で、testify を使う 10 リポジトリ（cert-manager・argo-rollouts・alertmanager・caddy・client_golang・avalanchego・cometbft・buildkit・celestia-node・argo-workflows）を main とこのブランチで比べました。sort 後の差分は 0 で、合計 3,412 行、うち require-error 929 件・go-require 58 件です。prometheus は、フル config と testifylint だけの config の全ラウンドで出力の md5 が一致しています。

実測（`/usr/bin/time -l`、prometheus `./...`、`--no-cache`、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え。go1.27.1）。

| | main | after | |
|---|---:|---:|---|
| testifylint だけの config instructions（warm 2 ラウンド） | 20.73G | 20.29〜20.33G | **−1.9〜−2.1%**（cold の 1 ラウンド目も −2.1%） |
| フル config instructions（warm 4 ラウンド） | 70.47〜70.52G | 70.26〜70.31G | **−0.28〜−0.36%**（全 4 ペア同符号） |
| 同 max RSS | 1230〜1260 MiB | 1227〜1258 MiB | 中立 |

**次の候補**: testifylint の残りは `new_call_meta`（0.023s self）と `implements_iface`（0.024s 包含）です。前者は assert/require 以外の object を早く落とした後の `info.uses` 引きと `ObjectData` の照合で、後者は memo 済みです。

### V9-46 — unused の帰属走査 2 本を 1 本にまとめる（**完了 / 2026-12-07。instructions unused 単体 −0.34〜−0.43%、フル config 平均 −0.09%**）

V9-44 の「次の候補」の `unused::run` の残りです。prometheus のフル config で profile を取り直し、AST 走査を walk・closure・hash の frame を除いた最初の呼び出し元で集計しました（CPU 合計 7.55s）。`guff_unused::run` は 0.096s で、まだ 1 位でした（以下 testifylint 0.069s・errorlint 0.057s・stdversion 0.055s・modernize 0.050s・fatcontext 0.037s・typeindex 0.037s）。

scout が挙げた 2 本は、既定の run では効きません。
- 439 行の `collect_write_positions` は、`field-writes-are-uses: false` のときしか走りません。
- 2115 行の文の走査は、ignore directive を 1 つ解決するたびに走るだけです。

既定で残っていたのは 3 本です。decl ごとの収集走査（V9-41）と、帰属の 2 本（`attribute_uses`／`attribute_field_uses`）です。帰属の 2 本は、7 つの呼び出し箇所すべてで同じ node・同じ owner・同じ `skip` を受け取り、続けて呼ばれていました。剪定も `skip_spec` だけで、どちらも同じです（V9-41 の「剪定の仕方が違うので残す」は、収集走査との比較でした）。2 本とも `edges`（集合）に辺を足すだけなので、1 つのノードで両方を処理しても、グラフは同じになります。収集走査は、帰属が読む `writes`・`local`・`fields` を作る側なので、帰属とはまとめられません。

**直し方**: 2 つの closure 本体を、node 単位の関数 `note_uses`／`note_field_uses` にしました。共有の `attribute` が `preorder_prune` を 1 本歩き、`skip_spec` で剪定してから両方を呼びます。読むだけの引数は、`AttributeCx` にまとめました。

**出力の同一性**: unused だけの config（`max-same-issues: 0`）で、main とこのブランチを比べました。sort 後の差分は 0 です。
- 既定設定: 11 リポジトリ（prometheus・cluster-api・caddy・helm・gitea 414 行・syncthing・traefik・cert-manager・lnd 2,055 行・kubernetes 255 行）。
- 非既定設定（`field-writes-are-uses: false`、`post-statements-are-reads: true`、`exported-fields-are-used: false`、`local-variables-are-used: false`）: 5 リポジトリ（lnd 2,319 行・gitea 504 行・syncthing 129 行・kubernetes 1,110 行・caddy 33 行）。

剪定の述語は変えていないので、golden の追加はありません（V9-41 の `walkshapes` が剪定の形を持っています）。

実測（`/usr/bin/time -l`、prometheus `./...`、`--no-cache`、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え。go1.27.1）。

| | main | after | |
|---|---:|---:|---|
| unused だけの config instructions（warm 4 ラウンド） | 20.585〜20.594G | 20.503〜20.525G | **−0.34〜−0.43%**（全 4 ペア同符号。cold の 1 ペア目は main 側の外れ値 21.18G） |
| フル config instructions（7 ラウンド） | 70.339〜70.455G | 70.273〜70.379G | **平均 −0.09%**（7 ペア中 6 ペア減少、1 ペア +0.01%） |
| 同 max RSS | 1228〜1239 MiB | 1222〜1236 MiB | 中立 |

**次の候補**: 同じ集計の errorlint 0.057s と fatcontext 0.037s です。fatcontext は、ファイルごとに 3 本歩いています（`run_once_func_lits`・`testing_params`・本体）。前 2 本は、どちらも構文だけの前計算です。unused の残り 2 本（収集と帰属）は、依存があるのでまとめられません。

### V9-47 — fatcontext の前計算走査を遅延にする（**完了 / 2026-12-07。instructions fatcontext 単体 −0.07〜−0.3%、フル config −0.06〜−0.07%**）

V9-46 の「次の候補」です。fatcontext の `run` は、ファイルごとに AST を 3 本歩いていました。
- `run_once_func_lits`: `defer func(){…}()`／`t.Cleanup(func(){…})` の関数リテラル（祖先 stack つき。`Cleanup` の判定で型を引く）
- `testing_params`: `*testing.T`／`B`／`TB` で宣言された引数・結果・receiver の名前位置
- 本体（`preorder`）

前 2 本は、本体が「body の中にネストした context の代入」を見つけたときにしか読まれません。`testing_params` は、右辺が `x.Context()` で、`x` が `context` 以外の識別子のとき（`is_empty_context`）だけ読まれます。`run_once` は、候補が見つかった node が関数リテラルのときだけ読まれます。候補を含むファイルは少ない（prometheus の fatcontext 単体で 17 件）ので、まとめて 1 本にするより、どちらも `OnceCell` で初回だけ作る方が、走査そのものがほぼ消えます。

run-once の判定は、元は `body_of` の前で行い、run-once のリテラルは探索ごと飛ばしていました。今は探索（`find_nested_context`。副作用なし）の後で判定し、報告だけを落とします。報告は同じです。`return true` は剪定ではなく「次の node へ」の意味なので、走査の形も変わりません。

**fixture**: 追加はありません。golden case `fatcontext-v0101-common`（上流 v0.10.1 の testdata）が、defer／3 種の `Cleanup`／ループ内の同形／`tb.Context()`・`b.Context()`・`t.Context()` のリセットを、すべて候補つきで持っています。遅延の両経路は、この case で必ず初期化されます。

**出力の同一性**: fatcontext だけの config（`check-struct-pointers: true`、`max-same-issues: 0`）で、main とこのブランチを比べました。sort 後の差分は 0 です（prometheus 48 行・dapr 33 行（`t.Context()` のリセットを含む）・k6 63 行・buildkit・cri-o・argo-cd・docker-cli・otel-collector・go-client・pipeline）。dapr は 1 回目に main 側だけ load の揺れで typecheck エラー 3 件になったので、測り直しています。prometheus はフル config でも全ラウンド一致です（174 行）。

実測（`/usr/bin/time -l`、`./...`、`--no-cache`、毎回新しい `GUFF_CACHE`（cold）、release ビルド 2 本を交互に。go1.27.1）。

| | main | after | |
|---|---:|---:|---|
| prometheus fatcontext だけ（3 ラウンド） | 50.35〜51.38G | 50.30〜50.33G | −0.07〜−0.15%（1 ペア目は −2.0%） |
| buildkit fatcontext だけ（3 ラウンド） | 29.06〜29.49G | 28.97〜28.98G | −0.29〜−0.32%（1 ペア目は −1.8%） |
| dapr fatcontext だけ（2 ラウンド） | 81.84〜83.28G | 81.76〜82.12G | −0.11%（1 ペア目は −1.4%） |
| prometheus フル config（3 ラウンド） | 101.26〜102.37G | 101.16〜101.20G | −0.06〜−0.07%（1 ペア目は −1.2%） |

**次の候補**: 同じ集計の errorlint 0.057s です。`run` は既に `preorder_stack` 1 本ですが、`LazyAllowIndex::build`（`errorlint.rs`）が全識別子で `object_of` を引くので、実際にどの設定で build されるかを先に数えてください。

### V9-48 — debug 用の環境変数を呼び出しごとに読まない（**完了 / 2026-12-07。instructions フル config −0.22〜−0.69%**）

V9-47 の「次の候補」の errorlint（0.046s）に入る前に、prometheus のフル config で profile を取り直しました（seed cold、CPU 合計 7.53s）。self の上位に `__findenv_locked` が 0.79% ありました。`std::env::_var_os` の包含は **1.68%** です。呼び出し元は 2 つでした。
- `guff_runner::action::Action::execute`（0.84%）: `timing_enabled()`／`timing_detailed()` が action ごとに `GUFF_DEBUG_CACHE` を読み、ill-typed の skip では `GUFF_DEBUG_ILL_TYPED` も読んでいました。
- `guff_ssa::builder::Builder::set_call_func`（0.83%）: デバッグ用の `GUFF_DBG_CALLFUNC` を、selector の呼び出しごとに最大 2 回読んでいました。

`getenv` は、プロセス全体の env ロックを取って `environ` を線形に探します。`guff-lint`（`debug.rs`）と `guff-analysis`（`inspect.rs`）は、同じ変数を既に `LazyLock` で 1 回だけ読んでいました。

**直し方**: この 3 つを `LazyLock` にしました。level の解釈（未設定 0、数値でなければ 1、`max(1)`）は元のままです。値はプロセスの起動時に 1 回読むだけになります。プロセスの途中で変数を書き換えるテストはありません（`git grep set_var` で確認）。

**出力の同一性**: フル config（各リポジトリの `.golangci.yml`）で、main とこのブランチを比べました。sort 後の差分は 0 です（prometheus 174 行・buildkit 22 行・cluster-api 1,929 行）。修正後の profile では、`_var_os` の包含は 0 になりました（`getenv` 0.02% は起動時の分）。

実測（`/usr/bin/time -l`、`./...`、`--no-cache`、毎回新しい `GUFF_CACHE`（cold）、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え。go1.27.1）。

| | main | after | |
|---|---:|---:|---|
| prometheus フル config（5 ラウンド） | 101.76〜102.66G | 101.43〜101.54G | **−0.22〜−0.34%**（全 5 ペア同符号。1 ペア目は −1.1%） |
| buildkit フル config（3 ラウンド） | 79.63〜80.09G | 79.08〜79.17G | **−0.58〜−0.69%** |
| cluster-api フル config（3 ラウンド） | 124.75〜125.56G | 124.04〜124.13G | **−0.56〜−0.66%** |
| 同 cycles（cluster-api） | 42.33〜43.06G | 42.13〜42.49G | −0.5〜−1.0% |

**次の候補**（同じ profile）: `guff_staticcheck::sa4009::run::{{closure}}` が **self** で 0.61% あります（包含も 0.61%）。closure 1 つの self としては大きいので、中身を読んでください。linter 別の包含は revive 5.5%・gocritic 4.7%・unused 2.3%・sa1019 1.8%・misspell 1.8%・callcheck 1.6% です。

### V9-49 — SA4009 で param ごとに全関数の param を探さない（**完了 / 2026-12-07。instructions フル config prometheus −0.08〜−0.22%・buildkit −0.32〜−0.76%、cluster-api は誤差内**）

V9-48 の「次の候補」です。`guff_staticcheck::sa4009::run::{{closure}}` の self 0.61% の中身は、名前付き param ごとに回していた `ir.src_funcs_with_methods().iter().find_map(|f| f.params.iter().find(|p| p.object == Some(obj)))` でした。パッケージ内の名前付き param の数を P、関数の数を F とすると、およそ P × F × (平均 param 数) の線形探索です。`find_map` は inline されるので、profile では closure の self に見えていました。

上流（honnef `sa4009`）は `fn.Params` を直接走査するので、探索は 1 関数分です。guff は AST の `FuncDecl`／`FuncLit` から SSA の `Function` を直接引く経路を持っていません。

**直し方**: 最初に名前付き param が見つかったときに、`ObjectId → (FuncId, ParamId)` の `FxHashMap` を 1 回だけ作ります（`OnceCell`）。同じ object が複数の関数に現れた場合も、`entry().or_insert` で `src_funcs_with_methods` の順の先勝ちにします。これは置き換えた `find_map` と同じです。`has_non_debug_referrer`・`body_has_pre_overwrite_value_use` の bail 順は変えていません。

**出力の同一性**: フル config（各リポジトリの `.golangci.yml`）で main とこのブランチを比べました。sort 後の差分は 0 です（prometheus 174 行・buildkit 22 行・cluster-api 1,929 行）。

実測（`/usr/bin/time -l`、`./...`、`--no-cache`、毎回新しい `GUFF_CACHE`（cold）、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え。PATH の Go は go1.26.5。両側同じ Go なので比は有効）。

| | main | after | |
|---|---:|---:|---|
| prometheus フル config（4 ラウンド） | 100.96〜101.01G | 100.78〜100.89G | **−0.08〜−0.22%**（全 4 ペア同符号。予備の 1 回は −1.5%） |
| buildkit フル config（3 ラウンド） | 78.73〜79.07G | 78.42〜78.48G | **−0.32〜−0.76%**（全 3 ペア同符号） |
| cluster-api フル config（3 ラウンド） | 123.46〜124.19G | 123.39〜123.60G | −0.47%・+0.04%・−0.06%（3 ペア中 2 ペア。ほぼ誤差内） |

cluster-api では効果が誤差と見分けられませんでした（理由は測っていません。探索のコストはパッケージ内の関数数に比例するので、小さいパッケージが多いと効きません）。悪化はしていません。

**次の候補**: V9-48 の profile の linter 別包含（revive 5.5%・gocritic 4.7%・unused 2.3%・sa1019 1.8%・misspell 1.8%・callcheck 1.6%）。closure の self が大きい箇所は、今回のように inline された線形探索のことがあります。

### V9-50 — gocritic のコメント検査で、要らない部分をパースしない（**完了 / 2026-12-08。instructions gocritic 単体 −0.41〜−1.04%、フル config prometheus 平均 −0.31%**）

scout の案は「revive と gocritic の本体の走査」でした。prometheus のフル config（cold、CPU 合計 9.93s）で profile を取ると、包含は gocritic 4.18%・revive 3.79% でした。gocritic の約半分（2.06%）は `run_comment_checks` で、その中身はファイルごとのコメント付き再パース（`Scanner::scan` 28%、parser・`Expr` の drop・malloc）です。revive の上位は共有走査（`shared_walk::run_shared` 2.26%）で、self が 0.5% を超える rule 関数はありませんでした（`comment_spacings` 0.66%・`scan_comments` 0.66% は既にスキャナだけ）。

8 つの comment check のうち、関数本体の AST まで読むのは commentedOutCode と docStub だけです。残りの 6 つは、読むものが 2 種類に分かれます。
- commentFormatting・todoCommentWithoutDetail・whyNoLint: コメントのグループ（`File.comments`）だけを読む。
- codegenComment・deprecatedComment・commentedOutImport: file doc・トップレベル宣言の doc・import ブロックだけを読む（`declaration_docs` は本体に入らない）。

golangci の既定（codegen・commentFormatting・deprecatedComment）も prometheus の config も、commentedOutCode と docStub を無効にしています。

**直し方**:
- **フルパース**: commentedOutCode か docStub が有効なときだけ、今までどおりの再パースを使います。
- **宣言の doc と import**: 2 つとも無効なら、`SKIP_FUNC_BODIES` でパースします。godot の `DECL_SCOPE_MODE`（V9-25）と同じです。
- **コメントのグループ**: `scan_comment_groups` で作ります。これはパーサと同じスキャナでトークンを読み、`Parser::next`／`consume_comment_group` と同じ規則でグループを切るだけです。前のトークンの行で開いたグループは同じ行のコメントだけを取り、それ以外は 1 行差まで取ります。前のトークンの行は、二分探索を避けるため、グループを開くときだけ引きます。
- **位置**: 本体を省いたパースは本体をバイト単位で飛ばすので、本体の中の `//line` 指令を登録しません。`remap_reparsed_pos` は指令を通した行を読むので、位置は常にスキャンの FileSet で写します。どちらも新しい 1 ファイルの FileSet に `add_file(name, -1, len)` で作るので、base は同じです。self-review で見つかりました。`comment_scan_tests` に回帰テストがあります。

**同一性**:
- 一時テストで、corpus/cache と golden の .go 299,569 本（パースできたもの）を比べました。スキャンのグループはフル再パースの `File.comments` と、本体を省いたパースの `declaration_docs`・file doc・commentedOutImport の結果はフル再パースのものと、全件一致しました。
- 出力は、フル config（prometheus 174 行・buildkit 22 行・cluster-api 1,929 行）と gocritic だけの 2 config（2,231 行・2,189 行）で、sort 後に全 run 一致しました。

実測（`/usr/bin/time -l`、`./...`、`--no-cache`、毎回新しい `GUFF_CACHE`（cold）、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え。go1.27.1）。

| | main | after | |
|---|---:|---:|---|
| gocritic だけ（`enable-all` から commentedOutCode・docStub だけ無効。prometheus と同じ comment 経路、5 ラウンド） | 55.31〜56.27G | 55.03〜55.69G | **−0.41〜−1.04%**（全 5 ペア同符号） |
| prometheus フル config（5 ラウンド） | 101.52〜102.05G | 101.36〜101.63G | −0.60%・−0.12%・−0.46%・−0.37%・±0.00%（平均 −0.31%） |
| cluster-api フル config（3 ラウンド） | 124.81〜125.53G | 124.95〜125.19G | −0.27%・−0.27%・+0.20%（誤差内） |
| gocritic `enable-all`（commentedOutCode・docStub 有効＝フルパースの経路、3 ラウンド） | 55.66〜55.76G | 55.61〜55.83G | 中立（経路が変わらないので期待どおり） |

profile では `run_comment_checks` の包含が 0.20s から約 0.15s に減りました。残りの大半はトークンのスキャン（本体を省いたパースとスキャンの 2 回）です。

**次の候補**:
- godot の `DECL_SCOPE_MODE` も `SKIP_FUNC_BODIES` で、本体の中の `//line` 指令を登録しません。godot が位置をその FileSet で写しているなら、同じずれが潜在しています（未確認）。
- revive は rule 関数の self が分散していて、0.5% を超えるものはありません。共有走査（2.26%）の内訳を callee 別に見るのが次です。

### V9-51 — revive の exported・package-comments は関数本体を省いて再パースする（**完了 / 2026-12-09。instructions revive 単体 −0.29〜−0.62%、フル config prometheus 平均 −0.35%**）

V9-50 の「次の候補」2 つを測りました。

- **godot の `//line`**: 既に手当て済みでした。`bodies_are_invisible` が `//line `・`/*line ` を含むファイルをフル再パースに回しています（V9-25 の時点で）。NO-GO（仕事なし）。
- **revive の共有走査**: prometheus フル config（cold、CPU 合計 9.79s）で revive の包含は 3.50%。subtree の上位は `inspect::rec` 18.5%・`Scanner::scan` 15%。callee 別に見ると、0.5% を超えるのは `exported::Checker::on_file` の再パース（0.58%。中身はほぼ `parse_file` で、関数本体まで全部）、`unused_parameter::check_func` 0.54%（本体の識別子走査＝本来の仕事）、`comment_spacings::apply` 0.51%（既にスキャナだけ）でした。

exported が読むのはトップレベル宣言・spec・フィールドの doc だけ（`check_file` は本体に入らない）で、package-comments は `File.doc` と package 節より前のコメントだけです。どちらも godot の `DECL_SCOPE_MODE`・gocritic の `DECL_REPARSE_MODE` と同じく `SKIP_FUNC_BODIES` で足ります。

**直し方**:
- `util::reparse_decls_with_comments` を足しました。本体を省いたパースを、フル再パースとは別のキャッシュに置きます。フル再パースが既にキャッシュにあればそれを返します。
- `//line `・`/*line ` を含むファイルはフル再パースにします。本体を飛ばすと本体の中の指令が登録されず、後ろの行がずれるからです（V9-50 と同じ罠）。
- **2 重パースの回避**: 最初は revive 単体 config で +0.5〜1.3% と悪化しました。exported だけ軽くしても、package-comments がフル再パースを要求するので、パースが 2 回になっていました。package-comments も decl 版に寄せました。さらに、empty-lines か comments-density（全ファイルの本体コメントを読む）が有効な run では、最初からフルを使うようにしました（`set_full_reparse_wanted`）。
- blank-imports は `//go:embed` を全コメントから探すので、フル再パースのままです。ただし報告するのは blank import だけなので、それが無いファイルでは再パースしません。

**同一性**（sort 後のバイト比較）:
- フル config（prometheus・cluster-api・buildkit・cobra・caddy）。
- revive `enable-all-rules`（同じ 5 repo、計 369k 行）。
- 既定ルール＋exported・blank-imports・var-naming（prometheus・cluster-api・buildkit・caddy・cobra・argo-cd・cilium。exported 9,074 件・package-comments 1,154 件・blank-imports 9 件を含む）。
- すべて一致しました。`exported.rs` の `decl_reparse_matches_full_reparse` が、本体に `//line` があるファイルで行がずれないことを固定しています。

実測（`/usr/bin/time -l`、prometheus `./...`、`--no-cache`、毎回新しい `GUFF_CACHE`、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え、5 ラウンド。go1.27.1）:

| | main | after | |
|---|---:|---:|---|
| revive 単体（既定ルール＋exported・blank-imports・var-naming） | 53.69〜54.12G | 53.44〜53.88G | −0.34%・−0.62%・−0.29%・−0.45%・−0.47% |
| フル config | 100.93〜101.87G | 100.70〜101.11G | −1.08%・+0.06%・−0.23%・−0.27%・−0.19%（平均 −0.35%） |
| revive `enable-all-rules` | 71.27〜71.50G | 71.26〜71.70G | +0.17%・−0.17%・+0.31%・+0.61%・−0.08%（中立。フル再パースの経路のまま） |

**次の候補**: revive で 0.5% を超える callee は、もう本来の仕事（unused-parameter の本体走査）とスキャナだけ（comment-spacings）です。revive の perf はここで打ち止めとします。

### V9-52 — govet inline が、もう調べたファイルをディスクから読み直さない（**完了 / 2026-12-09。instructions フル config prometheus −0.18〜−0.25%**）

V9-48 の linter 別包含の続きです。prometheus のフル config（cold、CPU 合計 9.91s）で profile を取り直しました。上位は revive 3.25%・gocritic 3.06% で、どちらも V9-50/51 で打ち止めにしています。その次が **govet `inline` の 1.89%（0.187s）** でした。inline の subtree の self は、`__open` 25%・`read` 13% です。呼び出し元は `package_has_go_fix_inline` でした。

この関数は、パッケージのどこかに `go:fix` があるかを調べます。`compiled_go_files` を保持中のバイトで調べたあと、`.chain(go_files)` で `go_files` も調べていました。`go_files` の index は `compiled_go_files.len()` 以上なので、`source_bytes(i)` が当たらず、毎回 `fs::read` に落ちます。ところが `go_files` は、cgo を除けば `compiled_go_files` と同じパスの並びです。一時的な計測では、prometheus の読み込み 1,188 回が**すべて**、`compiled_go_files` に既にあるパスの読み直しでした（`aligned`＝true、source hint もあり）。

**直し方**: `go_files` のうち、`compiled_go_files` に同じパスがあるものは飛ばします。そのパスは前半で、保持中のバイトかディスクから既に調べています。もう一度調べても答え（`may_carry_fix_inline` の OR）は変わりません。cgo の元ファイルのように `compiled_go_files` に無いパスは、今までどおり読みます。

**測って捨てたもの**:
- `DepDecls::get` は修正後も self 0.048s が残っています。一時計測では、呼び出しは 42,513 回でした。import graph の DFS は 297 回で、訪問は合計 12.3 万回しかありません。self の正体は特定できていません。
- `by_pkg`・`seen` を Fx hash にしてみましたが、`get` の self は減りませんでした（0.042s → 0.048s）。出荷していません。

**出力の同一性**: フル config で、main とこのブランチを比べました。sort 後の差分は 0 です（prometheus 174 行・buildkit 22 行・cluster-api 1,929 行。全ラウンド一致）。

実測（`/usr/bin/time -l`、`./...`、`--no-cache`、毎回新しい `GUFF_CACHE`（cold）、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え。go1.27.1）。

| | main | after | |
|---|---:|---:|---|
| prometheus フル config（出荷形、4 ラウンド） | 101.18〜102.10G | 100.92〜101.03G | **−0.18〜−0.25%**（全 4 ペア同符号。1 ペア目は −1.1%） |
| prometheus フル config（Fx 案込み、5 ラウンド） | 101.16〜102.07G | 100.80〜100.94G | −0.33〜−0.37%（1 ペア目は −1.1%） |
| buildkit フル config（Fx 案込み、3 ラウンド） | 78.22〜79.06G | 78.15〜78.22G | −1.1%・−0.28%・−0.09% |
| cluster-api フル config（Fx 案込み、3 ラウンド） | 124.66〜125.32G | 124.16〜124.34G | −0.93%・−0.34%・−0.26% |
| max RSS（prometheus） | 1.36〜1.40G | 1.37〜1.39G | 中立 |

**次の候補**（同じ profile の linter 別包含）: misspell 1.36%（`Replacer::diffs_in_line` の self 1.04%。V9-26 で一度手が入っています）、sa1019 1.32%、unused 1.27%、ineffassign 1.07%、nilness 1.06% です。self の上位では `__rename` が 1.24% ありました。呼び出し元は `std::sys::fs::rename` からスレッドの起点までしか見えていません（キャッシュの書き出しと思われますが、未確認です）。


### V9-53 — ineffassign は defs／uses の写しをファイルごとに作らない（**完了 / 2026-12-09。instructions ineffassign 単体 −0.3〜−2.2%、フル config −0.05〜−0.42%**）

V9-52 の「次の候補」から ineffassign を取りました。prometheus のフル config（cold、CPU 合計 10.0s）で ineffassign の包含は 1.32%（0.133s）です。subtree の self は、`resolve_obj` 22%、`hash_one`＋SipHash 20%、`run` 自身 15% でした。CFG の構築と検査そのものは半分もありません。

原因は 2 段の写しです。
1. `run` は `Info.defs`／`Info.uses`（package の全識別子）を、「自 package のオブジェクトだけ」に絞った `std` の `HashMap`（SipHash）に写していました。
2. `CfgBuilder::build_file` は、その 2 つを**ファイルごとに `clone`** していました。仕事量は「ファイル数 × package の識別子数」です。

**直し方**: 写しをやめて、`Info` の map（Fx hash）を借用する `cfg::Objs` を渡します。絞り込みは引くたびに行います。答えは写しと同じです。
- 他 package のオブジェクトへの use は「無い」扱いで、def に進みます。
- 他 package のオブジェクトの def は `None` です。

引く回数は、走査した識別子の数だけです。package の全識別子よりずっと少なくなります。

**出力の同一性**: A/B の全 18 run で、main とこのブランチの出力を sort して比べました。差分は 0 です（フル config は prometheus 174 行・buildkit 22 行・cluster-api 1,929 行）。さらに corpus の全 125 repo で、ineffassign だけの config を `check-escaping-errors` の false／true の両方で走らせ、sort 後に比べました（250 組、main 側の合計 2,766 行）。248 組は一致しました。残る 2 組（grype・photoprism の false 側）は、4 並列で走らせたときに main 側だけが 0 行を返したものです。負荷による一過性の失敗で、単独で 2 回ずつ再実行すると両方一致しました（3 行・33 行）。

実測（`/usr/bin/time -l`、`./...`、`--no-cache`、毎回新しい `GUFF_CACHE`（cold）、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え、3 ラウンド。go1.27.1）。

| | main | after | |
|---|---:|---:|---|
| prometheus ineffassign のみ | 54.35〜54.76G | 54.04〜54.06G | −1.32%・−0.53%・−0.60% |
| buildkit ineffassign のみ | 31.82〜32.16G | 31.60〜31.70G | −1.74%・−0.58%・−0.48% |
| cluster-api ineffassign のみ | 45.97〜46.79G | 45.77〜45.83G | −2.18%・−0.45%・−0.30% |
| prometheus フル config | 100.93〜101.26G | 100.71〜100.92G | −0.12%・−0.33%・−0.22% |
| buildkit フル config | 78.49〜78.61G | 78.17〜78.47G | −0.42%・−0.35%・−0.13% |
| cluster-api フル config | 124.33〜124.58G | 124.27〜124.39G | −0.05%・−0.14%・−0.16% |

（どの表でも 1 ペア目が大きく出ています。V9-52 と同じ傾向です。）

**次の候補**（同じ profile の linter 別包含）: revive 2.92%・gocritic 2.18%（V9-50/51 で打ち止め）、sa1019 1.77%、govet inline 1.62%、unused 1.43%、misspell 1.20%、modernize 0.99%、sa4006 0.96%、nilness 0.96% です。sa1019・unused・misspell には、すでに手が入っています。「package 全体の map を写す」型は、`.defs.iter()`／`.uses.iter()` を grep した限り（tests を除く）、もう残っていません。次は「ファイルごと・関数ごとに package 全体の何かを作り直す」型を、subtree の self に `hash_one`・`clone`・`memmove` が多い linter から探してください。

### V9-54 — SA4006 の補助走査と式→値索引の sort を軽くする（**完了 / 2026-12-09。instructions SA4006 単体 −0.02〜−1.42%、フル config −0.02〜−0.43%**）

scout の当たりは `value_is_live` でした。これは、代入ごとに関数の全命令を線形に走査します。ただし、prometheus を SA4006 だけの config で profile すると、`sa4006::run` 0.073s（CPU 合計 4.68s）のうち、`value_is_live` が入る closure の self は 2.7% でした。**この案は NO-GO です。** 代わりに、subtree の self の上位 2 つを削りました。

1. **`ExprValueIndex::build` の sort**（包含 0.031s。うち `driftsort` が大半）。要素は 24 バイトの `(u32, ExprValue)` で、「同じ expr id は走査順で最初のものを残す」ために stable sort していました。これを `(expr id << 32) | 走査順` の u64 キーで unstable sort し、id ごとに最初の 1 件を集める形に替えました。走査順がキーに入っているので、残る 1 件は前と同じです。SA4031 も同じ索引（methods 抜き）を作るので、フル config では 2 回分効きます。
2. **`branch_redef_is_unconditional`**（`preorder_prune::rec` 0.018s）。この関数は問いのたびに package の**全ファイル**を歩いて、`redef_pos` を覆う `if` の連鎖を探していました。次の 3 つは、`redef_pos` を含まなければ子孫も含みません。そこで、それらに当たったら刈るようにしました。
   - ファイル（`file_start..file_end`）
   - 関数宣言（`ty.pos()..body.end()`）
   - `if` の連鎖（`if_..` 最後の腕の `}`）

   前は、覆わない `if` でも中へ降りていました。

修正後の profile（同じ条件）では、`ExprValueIndex::build` は 0.031s → 0.017s、`preorder_prune::rec` は 0.018s → 0.003s になりました。

**出力の同一性**: A/B の全 18 run で、main とこのブランチの出力を sort して比べました。差分は 0 です（フル config は prometheus 174 行・buildkit 22 行・cluster-api 1,929 行）。さらに corpus の全 repo を、SA4006＋SA4031 だけの config で比べました。127 repo すべてで sort 後に一致しました（main 側の合計 2,014 行、うち 29 repo が 1 件以上）。索引の「最初の保持者が勝つ」性質は、`source_test.rs` の単体テストで固定しました（同じ関数を `src_funcs` に 3 回並べると、`order` 0 が返る）。

実測（`/usr/bin/time -l`、`./...`、`--no-cache`、毎回新しい `GUFF_CACHE`（cold）、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え、3 ラウンド。go1.27.1）。

| | main | after | |
|---|---:|---:|---|
| prometheus SA4006 のみ | 55.33〜55.44G | 55.15〜55.18G | −0.42%・−0.47%・−0.33% |
| buildkit SA4006 のみ | 32.77〜33.10G | 32.71〜32.81G | −0.89%・−0.24%・−0.08% |
| cluster-api SA4006 のみ | 46.75〜47.47G | 46.74〜46.81G | −1.42%・−0.02%・−0.12% |
| prometheus フル config | 100.74〜100.84G | 100.42〜100.77G | −0.18%・−0.07%・−0.31% |
| buildkit フル config | 78.05〜78.34G | 77.92〜78.16G | −0.02%・−0.23%・−0.43% |
| cluster-api フル config | 124.34〜124.43G | 124.09〜124.21G | −0.14%・−0.20%・−0.23% |

**次の候補**: V9-53 の一覧の残り（govet inline 1.62%、modernize 0.99%、nilness 0.96%）。SA4006 の残りは、本体の `inspect` 走査と `IdentIndex::build`（package ごとに 1 回）です。どちらも仕事そのものなので、ここで打ち止めとします。

### V9-55 — sa4032 と deprecated fact は、型検査が保持したソースを読み直さない（**完了 / 2026-12-10。instructions フル config −0.21〜−0.66%**）

prometheus のフル config（cold、CPU 合計 9.84s）で profile を取り直しました。`__open` の self が 6.1% あり、その呼び出し元のうち analyzer は次の 2 つでした。どちらも、型検査が既に読んで `source_files`（`syntax` と同じ並び）に保持しているファイルを、ディスクから開き直していました。

- `sa4032::run`（包含 0.058s）。analysis AST はコメント無しでパースされるので、`file_build_tags_from_ast` は常に空になります。つまり**全ファイル**で `read_to_string` に落ちていました。
- `facts::deprecated::run`（包含 0.050s）。`Deprecated:` の前置フィルタのために、全ファイルを `fs::read` していました。

V9-23 では、この 2 つと `package_has_go_fix_inline` を合わせて「上限 1% 未満」として NO-GO にしていました。その後 V9-52〜54 で同じ規模（0.2〜0.4%）の変更を出荷しているので、基準をそろえて作りました（inline の側は V9-52 で済んでいます）。

**直し方**: `pass.files()` の添字 `i` で `pkg().source_bytes(i)` を使います。ただし `file` の `FileSet` 上の名前が、従来読んでいたパス（sa4032 は `compiled_go_files[i]`、deprecated は basename で見つけたパス）と完全に一致するときだけです。一致しないとき（前段の読み込み失敗で添字がずれた、bytes が保持されていない、basename が重なる）は、従来どおりディスクから読みます。sa4032 で UTF-8 として不正なファイルは、`read_to_string` の失敗と同じく「タグ無し」になります。

修正後の profile（同じ条件）では、`sa4032::run` は 0.058s → 0.022s、`deprecated::run` は 0.050s → 0.017s になりました。どちらも `__open` の呼び出し元から消えています。

**出力の同一性**: A/B の全 24 run で、main とこのブランチの出力を sort して比べました。差分は 0 です（prometheus 174 行・buildkit 22 行・cluster-api 1,929 行）。golden の `staticcheck-sa`（SA4032 を含む）と SA1019 系 case は bytes を保持する経路を通ります。`guff-staticcheck` の単体テスト（`testdata/sa4032`）はディスクに落ちる経路を通ります。

実測（`/usr/bin/time -l`、`./...`、`--no-cache`、毎回新しい `GUFF_CACHE`（cold）、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え、4 ラウンド。go1.27.1）。

| | main | after | |
|---|---:|---:|---|
| prometheus フル config | 100.63〜101.54G | 100.35〜100.48G | −1.10%・−0.28%・−0.21%・−0.32%（1 ペア目は大きく出る） |
| buildkit フル config | 78.32〜78.65G | 77.80〜78.23G | −0.53%・−0.40%・−0.37%・−0.66% |
| cluster-api フル config | 124.27〜125.20G | 123.80〜124.06G | −0.91%・−0.38%・−0.32%・−0.32% |

**次の候補**: `__open` の残りは `guff_build::load_package_files`（3.3%。go list 代替の lister がファイル頭を読む）と、キャッシュ書き出しスレッド（`__open` 1.0%・`__rename` 1.3%）です。lister は仕事そのものですが、`open` 1 回あたりの CPU が大きいので、`O_CLOEXEC` 以外のフラグや、同じファイルを 2 回開いていないかを数える価値があります。scout が挙げた govet inline の `DepDecls::get`（self 0.048s）は未着手です。

### V9-56 — govet inline の依存探索は、import グラフの DFS を依存ごとにやり直さない（**完了 / 2026-12-10。instructions フル config prometheus −0.08〜−0.28%（1 ペア目 −1.06%）**）

V9-55 の「次の候補」にあった `DepDecls::get` です。prometheus のフル config（cold、CPU 合計 9.57s）で profile を取り直すと、`DepDecls::get` の包含は 0.071s、そのうち self が 0.050s（70%）でした。self の正体はインライン化された `dependency_inline_decls` の DFS です。process 全体のキャッシュ（path → aliases/consts）に無い依存に当たるたびに、`pass.pkg()` から import グラフを新しい `seen` 集合で深さ優先にたどり直していました。依存が見つからない path では、グラフ全体を歩きます。

**直し方**: pass ごとに `ImportWalk`（queue・`seen`・path ごとに最初に訪れた package）を持ちます。各 lookup は、前回止まったところから同じ DFS を再開します。一致した package でも imports を push してから返すので、訪問順は「止まらずに全部歩いた DFS」と同じです。従来の「path P ごとにやり直す DFS」は、P に依らないこの全走査列の、最初に `pkg_path == P` となる位置までの前置部分です。そのため、どの lookup 列でも返る package は従来と同じになります（test variant のように同じ `pkg_path` を持つ package が複数あるときも、先に訪れた方を返します）。root を `seen` に入れない点も従来と同じにしてあります。process キャッシュの確認は従来どおり walk より先に行います。

修正後の profile（同じ条件）では `DepDecls::get` が消え、`inline::run` の包含は 0.142s → 0.110s になりました。

**出力の同一性**: A/B の全 24 run で、main とこのブランチの出力を sort して比べました。差分は 0 です（prometheus 174 行・buildkit 22 行・cluster-api 1,929 行）。golden の govet inline case が alias・const の依存経路を通ります。

実測（`/usr/bin/time -l`、`./...`、`--no-cache`、毎回新しい `GUFF_CACHE`（cold）、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え、4 ラウンド。go1.27.1）。

| | main | after | |
|---|---:|---:|---|
| prometheus フル config | 100.20〜101.32G | 100.12〜100.25G | −1.06%・−0.16%・−0.28%・−0.08% |
| buildkit フル config | 77.26〜77.86G | 77.21〜77.49G | −0.84%・+0.07%・+0.08%・−0.04%（中立） |
| cluster-api フル config | 123.72〜124.45G | 123.55〜123.61G | −0.70%・−0.15%・−0.08%・−0.13% |

（1 ペア目が大きく出るのは V9-52〜55 と同じ傾向です。2 ペア目以降で見ると −0.1〜−0.2% 程度です。）

**次の候補**: `__open` の残りの `guff_build::load_package_files`（包含 5.9%）で、同じファイルを 2 回開いていないかを数えること。キャッシュ書き出しスレッドの `__open`／`__rename` も残っています。

### V9-57 — lister の `__open`：同じファイルを 2 回開いているか（**NO-GO / 2026-12-10。開き直しは上限 約 0.1%**）

V9-56 の「次の候補」です。prometheus のフル config（cold、CPU 合計 9.61s、go1.27.1）で profile を取り直しました。`__open` の self は 3.76% でした。その呼び出し元は次のとおりです（threadCPUDelta 重み）。

| 呼び出し元 | CPU | |
|---|---:|---|
| `load_package_files`（lister がファイル頭を読む） | 0.145s（1.51%） | |
| キャッシュ書き出しスレッド | 0.107s（1.12%） | |
| `build_source_seed_inner` の `fs::read` | 0.044s（0.46%） | |
| `guff_fmt::runner::check_file_multi` | 0.014s | |
| `sa1019::dep_facts` | 0.013s | |
| `ModMetaSession::flush` | 0.012s | |

開いた回数を一時的な eprintln で数えました（数えた後で外しています）。

- **lister**: `read_go_header` は 13,927 回呼ばれていました。同じパスは 0 本で、各ファイルを 1 回ずつ開いています。1 回あたり約 10µs で、これは仕事そのものです。
- **型検査側**: `source_stash::read` で stash に当たらずディスクに落ちたファイルは 643 本ありました。
  - 247 本は 64 KiB 以上のファイルで、lister は頭しか読んでいません。
  - 396 本は 64 KiB 未満のファイルで、大半は `p` とテスト variant `p [p.test]`（または `q [p.test]`）が同じファイルを読む 2 回目でした。stash は最初の読み手が取り去るためです。

**試した直し方**: driver の応答で各ファイルを含む package 数を数え、stash がその回数だけ返すようにしました（最後の読み手以外にはコピーを渡します）。64 KiB 未満の取りこぼしは 396 → 81 本になり、出力は全 24 run で main と同一でした。

ただし、効果は測定の誤差に埋もれました。測定条件は `/usr/bin/time -l`、`./...`、`--no-cache`、毎回 cold、profiling ビルド 2 本を交互に、4 ラウンドです。

| | instructions（ラウンド 1〜4） | sys 平均 |
|---|---|---|
| prometheus | −0.07%・−0.10%・+0.50%・−0.01% | 1.67 → 1.63s |
| buildkit | −0.90%・+0.30%・+0.21%・−0.00% | 1.41 → 1.44s |
| cluster-api | −0.55%・+0.11%・−0.01%・−0.02% | 1.54 → 1.51s |

見積りの上限は、約 400 回の開き直し × 約 20µs ≒ 8ms で、CPU の約 0.08% です。V9-33 の基準（上限 0.2% 未満は NO-GO）に照らして出荷しません。64 KiB 以上の 247 本を lister で丸ごと読む案も、規模が同じなので作りません。

**次の候補**: `__open` の残りで最大なのはキャッシュ書き出しスレッドです（`__open` 1.1%、`__rename` は self 1.26%）。ただしこれは別スレッドで走ります。wall に効くかどうかは、書き出しを止めた run と比べて先に上限を測ってください。

### V9-58 — directive の前置フィルタを memmem に、nilness の走査で複製しない（**完了 / 2026-12-10。instructions フル config −0.78〜−2.33%（全 12 ペア同符号）**）

scout の案は govet `nilness` の `visit` でした。支配木を再帰するたびに事実スタックと dominee 列を複製していました。prometheus のフル config（cold、CPU 合計 9.53s、go1.27.1）で profile を取ると、`guff_govet::nilness::run` の包含は 0.091s（0.96%）、`Ctx::visit` は 0.027s でした。visit の複製だけなら上限 0.2% 未満で NO-GO の水準です。ただし run の subtree の内訳に、別の 2 つがありました。

- `comments::file_source_contains` 0.019s（＋その下の `_platform_memcmp` 0.010s）。`//go:cgo_unsafe_args` を探す前置フィルタが、`src.windows(n).any(|w| w == needle)` で**ファイルの 1 バイトごとに memcmp を呼んで**いました。この関数は共有で、gocyclo・gocognit・exhaustive・iface・gochecksumtype・unparam・ginkgolinter も使います（cluster-api は unparam と ginkgolinter で通ります）。
- `hash_one`／`reserve_rehash` 0.014s。関数ごとに全命令の `block_of`（InstrId → BlockId）と `extracts` を HashMap に積んでいました。使うのは `isRangeIndex`（slice の IndexAddr）と comma-ok の型 assertion の 2 か所だけです。

**直し方**:
1. `file_source_contains` は `memchr::memmem::find`。呼び出し元の needle は全部空でないリテラルなので、結果は同じです（空の needle では `windows(0)` が panic するので、旧実装で空は渡せません）。同じ形の前置フィルタが他に 6 か所あったので、同じ PR で替えました。
   - `guff-unused` の `//lint:`（**全ファイル**。prometheus は unused を有効にしている）
   - bodyclose の `bodyclose:handled`、revive の `//line `／`/*line `（godot の可視性判定）
   - gosec の `contains_bytes`（nosec タグと `gosec:disable`）。`nosec-tag: "#"` のように trim 後に空になるタグは、旧実装では `windows(0)` で panic していました。memmem は上流の `bytes.Contains` と同じく true を返します。
   - exhaustruct v5 の `exhaustruct:`（2 か所）、gochecksumtype の `//sumtype:decl`
2. `Ctx::func`／`block` が `&'a`（共有の `Program`）を返すようにして、命令列・dominee 列・succs を複製せずに回します。
3. 事実スタックは `&mut Vec<Fact>` で共有します。事実を足す枝（nil 比較の非退化枝、comma-ok）は、子の `visit` の前に長さを覚えて、戻ったら truncate します。`visit` 自身は push しないので、どの dominee も旧実装の複製と同じスタックを見ます。
4. `block_of`・`extracts` は `OnceCell` で初回の問い合わせ時に作ります。

**出力の同一性**: A/B の全 24 run で、main とこのブランチの出力を sort して比べました。差分は 0 です（prometheus 174 行・buildkit 18 行・cluster-api 1,929 行）。corpus の全 repo を govet nilness だけの config（cold、逐次）でも比べました。125 repo すべてで sort 後に一致しました（main 側の合計 326 件、うち 56 repo が 1 件以上）。golden は nilness の全文言（tautological／impossible、各種 nil dereference、range／index of nil slice、panic with nil value、slice→array 変換）を含みます。

実測（`/usr/bin/time -l`、`./...`、`--no-cache`、毎回新しい `GUFF_CACHE`（cold）、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え、4 ラウンド。go1.27.1）。

| | main | after | |
|---|---:|---:|---|
| prometheus フル config | 100.03〜101.64G | 99.16〜99.27G | −2.33%・−0.97%・−0.90%・−0.78% |
| buildkit フル config | 77.54〜78.05G | 76.44〜76.67G | −1.95%・−1.29%・−1.45%・−1.34% |
| cluster-api フル config | 123.61〜124.20G | 121.81〜121.93G | −1.83%・−1.51%・−1.45%・−1.43% |

nilness と `file_source_contains` だけを替えた段階でも測りました（同じ条件の 4 ラウンド）。prometheus は −0.17〜−1.73%、buildkit は −0.34〜−0.95%、cluster-api は −0.52〜−1.10% でした。残りの 6 か所（とくに unused の `//lint:`）で、さらに約 0.5〜0.9% 減っています。profile の CPU 秒からの見積りより instructions の減りが大きいのは、1 バイトごとの memcmp 呼び出しが安い命令を大量に実行していたためです。そのため CPU 時間より instructions に強く出ます。

**次の候補**: キャッシュ書き出しスレッド（V9-57）と `nilnesserr`（包含 0.70%、うち `is_err_type` 0.40%）が残っています。部分文字列を `windows(n).any(|w| w == needle)` で探すコードを新しく書かないでください（`rg 'windows\(.*\)\.any\(\|w\| w == '` で探せます）。

### V9-59 — bool しか要らない `Implements` で失敗理由の文字列を作らない（**完了 / 2026-12-10。instructions フル config −0.02〜−1.23%（全 12 ペア同符号）**）

V9-58 の「次の候補」は `nilnesserr` でした。scout の見立ては「`ErrTypeCache::new` が package ごとに `TypeArena` を丸ごと複製している」でした。prometheus のフル config（cold、CPU 合計 9.67s、go1.27.1）で profile を取ると、複製は見えませんでした（`TypeArena` は `Layered` で、clone は Arc の複製だけです）。本体は別のところにありました。

- `nilnesserr::run` の包含は 0.051s、そのうち `api_implements` が 0.029s です。`api_implements` 全体（errcheck の `is_error_type` 0.010s、testifylint 0.003s を含む）の subtree は、**`core::fmt::write` 38%＋`TypeWriter::type_name` 27%** でした。
- `api_implements` は `implements(..).is_ok()` でした。`implements`／`missing_method` は、失敗すると必ず `"T does not implement error (missing method Error)"` を `format!` していました。答えが false になるたびに型を文字列にして、すぐ捨てていたわけです。nilnesserr は SSA の比較 `x == nil` のたびに両辺の型を問います。`error` を実装しない型（int・string・struct）は false になるので、型ごとに 1 回ずつ文言が作られていました。
- 上流（`api_predicates.go`）の `Implements` は `(*Checker)(nil).implements(V, T, false, nil)` で、cause が nil なら文言を作りません（`missingMethod` も `if cause != nil` の中で整形します）。

**直し方**: `implements_qf` の本体を `implements_impl(.., want_cause)` に移しました。`Err` はすべて `fail!(..)` マクロを通します。`want_cause` が false なら空文字列を返し、`format!` の引数は評価しません。文言のためだけの計算も省きます。具体的には次の 3 つです。
- 型集合で `~` の付け忘れを探す `alt`
- `mentions`
- `missing_method` の大文字小文字を無視した再検索。WrongName／Unexported を選ぶだけで、どちらも `wrong_type == false` なので答えは変わりません。

`missing_method` も同じ形にして `missing_method_impl(.., want_cause)` を足しました。`method` と `wrong_type` は両方の経路で同じで、`cause` だけが空になります。bool しか読まない呼び出し元 9 か所を新しい `implements_ok` に替えました（`api_implements`・`api_satisfies`、API 版の assignable／convertible に渡す閉包、`api_predicates` の `has_all_methods` 相当、`Checker::implements_bool`、staticcheck の qf1010・qf1012・s1025・sa4020、gosec、unused の `lenient_implements`）。文言を出す型検査の経路（`check_assign.rs`・`typexpr.rs`・`Checker::implements`）は従来のままです。

**同一性**: `guff-types/tests/check_lookup.rs` の `implements_ok_matches_implements_is_ok` で確かめました。23 個の型と 12 個の interface／制約を総当たりし、constraint の有無で 552 組です。失敗の形は missing・wrong-name（大文字小文字を無視した再検索）・wrong sig・pointer receiver・field・interface 同士・`~` の付け忘れ・comparable・空の型集合・非 interface の target を含みます（unexported は別 package が要るので含みません。どちらにしても `wrong_type` は false です）。`implements_ok` を先に呼ぶので、文言の経路だけが埋める遅延状態に頼っていても見つかります。全組で `implements_ok` と `implements(..).is_ok()` が一致しました。A/B の全 24 run（フル config）と 16 run（nilnesserr＋nilerr＋errcheck だけの config）でも、main とこのブランチの出力を sort して比べ、差分は 0 でした。

実測（`/usr/bin/time -l`、`./...`、`--no-cache`、毎回新しい `GUFF_CACHE`（cold）、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え、4 ラウンド。go1.27.1）。

| | main | after | |
|---|---:|---:|---|
| prometheus フル config | 99.14〜99.23G | 98.96〜99.22G | −0.02%・−0.07%・−0.10%・−0.18% |
| buildkit フル config | 76.39〜77.30G | 76.20〜76.61G | −1.23%・−0.25%・−0.16%・−0.15% |
| cluster-api フル config | 121.81〜122.62G | 121.67〜121.92G | −0.57%・−0.11%・−0.25%・−0.07% |
| prometheus（nilnesserr＋nilerr＋errcheck） | 55.58〜55.77G | 55.57〜55.70G | −0.11%・−0.12%・−0.01%・−0.35% |
| cluster-api（同） | 46.92〜47.06G | 46.84〜47.08G | −0.23%・+0.34%・−0.20%・−0.32% |

効果は小さく、profile から出した上限（`api_implements` の 0.043s の約 7 割＝約 0.3%）より下です。それでもフル config の全 12 ペアが同符号なので GO としました。scout が挙げた `ErrTypeCache` の複製と `universe_error` の走査は、profile に出ないので触っていません。

**次の候補**: キャッシュ書き出しスレッド（V9-57）。結果を捨てる `format!` は、ほかにもあるかもしれません。`.is_ok()`／`.is_err()` で `Result<_, String>` を捨てている呼び出し元を `rg '\)\s*\.is_(ok|err)\(\)'` で洗い、呼び出し先が文言を作るかを読むと見つかります。

### V9-60 — seed キャッシュの書き出しで rename しない（**完了 / 2026-12-10。instructions cold フル config −1.5〜−2.9%（全 12 ペア同符号）**）

scout の第 1 案は `comparable_type` の失敗文言でした（V9-59 と同じ形）。prometheus のフル config（cold、CPU 合計 9.48s）で profile を取ると、`comparable_type`・`typeset_is_comparable` は包含で 1 サンプルも出ませんでした。上限は 0 なので NO-GO です。型の文字列化（`TypeWriter::typ` 包含 1.17%）の呼び出し元も sa9002・sloglint・st1011 などに散っていて、最大でも 0.22% でした。

第 2 案の V9-57「キャッシュ書き出しスレッド」を測りました。

- `GUFF_SEED_PERSIST=0`（seed キャッシュを書かない）との差は、cold の prometheus で **instructions −5.5%**（98.4G → 93.0G）、sys −0.36s、wall −0.1s でした。永続化の費用は、seed 書き出しスレッド・blake3 の self-hash・encode・load の miss の合計です。
- スレッド別に見ると `guff-seed-writer` だけで 0.341s（CPU の 3.6%）でした。内訳は `__rename` 0.125s・`__open` 0.099s・待ち 0.058s・`write` 0.035s・`close` 0.014s・`mkdir`＋`stat` 0.009s です。書いたファイルは 1,603 本・88MB で、APFS では rename 1 回が約 78µs かかっていました。
- 最後の `finish()`（書き出しの合流待ち）は 3 回とも 0.000s でした。書き出しはクリティカルパスに乗っていません。
- ファイルごとの `create_dir_all`（`mkdir` が EEXIST で失敗し、続けて `stat`）を 1 回にする案も試しました。instructions は −0.05% で、効きませんでした。
- rename をやめた実験ビルドでは instructions −2.0%（4 ペア同符号）でした。

**直し方**: overlay を一時ファイル（`….bin.tmp`）に書いて rename するのをやめました。最終名に `create_new`（`O_EXCL`）で直接書き、本体の後ろに 16 バイトのフッタ（本体の長さ u64 LE＋`guffseal`）を付けます。原子性は読み手側に移しました。`load_overlay` は、フッタが「自分の長さ」と一致するファイルだけを decode し、合わないもの・decode に失敗したものは miss として削除します。削除しないと、`O_EXCL` の書き手がその鍵に二度と書けなくなるからです。

| 状況 | 振る舞い |
|---|---|
| 別プロセスが書いている途中を読んだ（任意の長さの前半） | フッタが合わず miss。ファイルを消す（書き手の entry は失われ、次の run で書き直される） |
| クラッシュで途中まで残った | 次の run で 1 回 miss して消し、書き直す（prometheus で実測：hits 1602/misses 1 → 次は 1603/0） |
| 長さは揃っているが末尾が 0 のまま（書き込みが disk に届かなかった） | マジックが合わず miss |
| 2 プロセスが同じ鍵を同時に miss した | 後から create した方が `AlreadyExists` で書かずに終わる。旧実装は同じ `.bin.tmp` を 2 プロセスが `O_TRUNC` で開いて混ざりえた |
| 旧形式（`….v7.bin`）のファイル | ファイル名に `.sealed` が入ったので開かない（消しもしない。schema を上げたときと同じく、古いファイルは `guff cache clean` まで残る） |
| 読めないファイル（権限など） | 削除を試みて miss。残すと `O_EXCL` の書き手が毎回 skip する |
| 長さとフッタは disk に届いたが、途中のページが 0 のまま（電源断） | **検出しない**。旧実装も fsync しない rename だったので同じ穴がある。payload の hash をフッタに入れれば塞げるが、warm run のたびに 88MB を hash し直すことになるので入れていない |

`seed_cache.rs` の単体テストは、ファイルのすべての前半・末尾 0 埋め 4 形・2 倍長・フッタは正しいが decode できない本体が、いずれも miss になって消えることを確かめます。あわせて、既存ファイルを上書きしないこと、旧名のファイルを読まないこと、ディレクトリが無ければ作ることも確かめます。

実測（`/usr/bin/time -l`、`./...`、`--no-cache`、毎回新しい `GUFF_CACHE`（cold）、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え、4 ラウンド。go1.27.1）。

| | main | after | |
|---|---:|---:|---|
| prometheus フル config | 98.38〜98.68G | 96.52〜96.76G | −1.94%・−1.84%・−1.95%・−1.89% |
| buildkit フル config | 75.73〜76.48G | 74.17〜74.39G | −2.89%・−2.02%・−2.00%・−2.31% |
| cluster-api フル config | 121.09〜122.12G | 119.30〜119.39G | −2.23%・−1.59%・−1.49%・−1.56% |

sys は 3 repo とも約 −0.1s です。wall は 1 ラウンド目の main 側が遅い組（初回実行）を除くとほぼ同じでした。書き出しは別スレッドで、もともと待たれていないためです。効くのは CPU の合計で、CI のような 2 vCPU の runner ではこれが wall に出ます。warm（同じ `GUFF_CACHE` で 2 回目）は main・after とも 1,603/1,603 hit、instructions 67.53G で同じでした。出力は全 24 run と warm で一致しました。

**次の候補**: 永続化の残り（`GUFF_SEED_PERSIST=0` との差のうち、まだ残っている約 3.5%）。`__open` 0.099s（`O_EXCL` の create はまだ 1 ファイル 1 回）と、blake3 の self-hash（0.065s）、cold で必ず ENOENT になる `load_overlay` の open（0.039s）です。ファイル数そのものを減らすには、run ごとに 1 本の pack にまとめる形式変更が要ります。

### V9-61 — seed キャッシュの書き出しスレッドを wave ごとに起こす（**完了 / 2026-12-11。書き出しスレッドの CPU −0.05s（cold prometheus）、instructions は中立**）

V9-60 の「次の候補」（永続化の残り約 3.5%）を測りました。prometheus のフル config（cold、CPU 合計 9.47s、PATH の `go` は go1.26.5）の profile です。

- `guff-seed-writer` スレッドは 0.232s。内訳は `semaphore_wait_trap` 0.089s・`__open` 0.072s・`write` 0.056s・`close` 0.013s です。`semaphore_wait_trap` は `mpsc::Receiver::recv` の待ちです。書き手が worker より速いので、1,603 ファイルのほぼ毎回チャネルが空になり、そのたびに眠って起こされていました。
- blake3 の self-hash（`pkg_self_hash_from_sources`）は包含 0.063s（0.67%）で、ほぼ全部が `blake3_hash_many_neon`（ソースのバイト列そのものの hash）です。hex 化と `format!` は profile に出ません。減らすには、より速いハッシュ（xxh3 など。新しい依存が要る）に替えるか、hash する対象を減らすしかありません。今回は触っていません。
- cold で必ず ENOENT になる `load_overlay` の open は `build_source_seed_inner` 経由の `fs::read` で 0.020〜0.026s（ソースの read と合算）。V9-57 の基準（上限 0.2% 未満は NO-GO）で見送り。

**直し方**:
1. `OverlayWriter` のチャネルを `Vec<(PathBuf, Vec<u8>)>` にし、`resolve_one` は miss の書き出しを送らずに返します。wave の集計ループが 1 wave 分をまとめて 1 回 `submit` します。prometheus は 47 wave なので、起床は最大 47 回です。書き出しは wave の resolve が終わってから始まりますが、もともと次の wave の計算と並行して走っていたので、クリティカルパスには乗りません。最後の wave の書き出しは丸ごと `finish()` の待ちに入りますが、`GUFF_DEBUG_CACHE=1` の `seed dep check` は cold prometheus で main 0.70〜0.72s・after 0.69〜0.72s（交互に 3 回ずつ）で、差は出ていません。
2. フッタ（`seal_footer`）は worker 側で `seal(payload)` として本体の末尾に付け、書き手は `write_sealed` で 1 回の `write_all` にします。ディスク上のバイト列は従来の「本体、続けてフッタ」の 2 回書きと同じです（`writer_lands_every_file_of_every_batch` がバイト比較します）。main が書いたキャッシュを new が、new が書いたキャッシュを main が読んで、どちらも 1,603/1,603 hit でした。

実測（`./...`、`--no-cache`、毎回新しい `GUFF_CACHE`（cold）、profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え、4 ラウンド。PATH の `go` は go1.26.5 で、両側とも同じ）。

| | main | after | |
|---|---:|---:|---|
| `guff-seed-writer` の CPU（samply、prometheus、2 組） | 0.226・0.228s | 0.175・0.181s | `semaphore_wait_trap` 0.091・0.084s → 0.020・0.023s |
| sys（`/usr/bin/time -l`、prometheus） | 1.30・1.46・1.41・1.49s | 1.37・1.34・1.31・1.38s | 4 ペア中 3 ペアで減少 |
| sys（buildkit） | 1.19・1.24・1.32・1.33s | 1.13・1.26・1.28・1.32s | 4 ペア中 3 ペア |
| sys（cluster-api） | 1.27・1.31・1.35・1.37s | 1.24・1.23・1.30・1.32s | 4 ペア中 4 ペア |
| instructions（prometheus フル config） | 96.60〜97.75G | 96.49〜96.72G | −1.06%・+0.00%・−0.11%・−0.56% |
| instructions（buildkit） | 74.29〜74.87G | 74.03〜74.51G | −1.12%・+0.31%・−0.26%・+0.08% |
| instructions（cluster-api） | 119.37〜120.23G | 119.24〜119.43G | −0.74%・+0.05%・−0.22%・−0.19% |

instructions は 1 ラウンド目（main 側が初回実行）を除くと符号がそろいません。今回減らしたのはカーネルの待ちと起床なので、instructions にはほとんど出ないはずで、その予想どおりでした。効果はスレッド別 CPU と sys に出ています。書き出しの `write` は 2 回→1 回にしても 0.043〜0.052s で変わりませんでした（コストはバイト数側）。書き出しスレッドの `__open` は 0.073〜0.075s → 0.091〜0.095s と少し増えて見えますが、同じ profile の `load_package_files`（変更前に走る段）の `__open` も 0.45〜0.48s と揺れているので、区別できません。

**次の候補**: 永続化の残りは、書き出しの `__open`（1 ファイル 1 回の `O_EXCL` create、約 0.07〜0.09s）と self-hash の blake3（0.063s）です。前者は run ごとに 1 本の pack にまとめる形式変更、後者は hash の差し替え（依存の追加）が要ります。どちらも別スレッド／並列なので、wall には出ず CPU の合計にだけ効きます。

### V9-62 — dep-hash registry の鍵と self-hash を並列に作る（**完了 / 2026-12-11。キャッシュの効いた run の wall −0.03〜−0.05s、編集直後の run −0.1〜−0.25s**）

signals の `focus: perf` で、V9-61 の「次の候補」は別スレッドの処理しか残っていませんでした。そこで、これまで測っていなかった **キャッシュの効いた run**（`--no-cache` なし。ユーザーが繰り返し叩く形）を profile しました。prometheus のフル config、全 118 root が hit、wall 0.16s・CPU 合計 0.27s です。

- `IssueCache::set_dep_hashes` の包含が 0.060s（22%）でした。内訳は `stat` 0.023s・`sha2::sha256::compress256` 0.018s・`memmove` 0.011s です。registry は hit しているので、これは全部 `graph_key_for_packages` の費用です。グラフの全 1,639 package（標準ライブラリと依存 module を含む）の全 compiled file を `stat` し、1 本の SHA-256 に流していました。`prepare_linter_run` の中で、後続の段が始まる前に **1 スレッドで** 走ります。`GUFF_DEBUG_CACHE=1` の `dep-hash registry hit` は 0.05〜0.06s でした。
- 鍵は全ファイルの mtime を含むので、1 ファイルでも編集すると（`git checkout` で mtime だけ変わっても）registry は miss します。miss のときは全 package の `self_hash`（全ファイルを読んで blake3）を、これも 1 スレッドで回していました。prometheus では `dep-hash registry miss+store (0.30s hash, 0.36s total)` で、編集直後の run の wall 1.66s の 2 割強です。

**直し方**:
1. `graph_key_for_packages` は、package ごとの digest（id・path・sort 済みの deps・各ファイルの path／len／mtime。入力は従来と同じ）を rayon で並列に作り、外側の SHA-256 は sort 済みの package 順に digest を連ねます。鍵の式が変わるので `DEP_HASH_REGISTRY_SCHEMA` を 2→3 にしました（古い registry は読まれず、初回だけ miss します）。
2. registry miss のときの `self_hash` を `par_iter` にしました。`self_hash` は `&self` で、共有するのは Mutex 付きの `file_hashes` だけです。map への insert は従来どおり `packages` の順に逐次で行います。package とそのテスト variant は `pkg_path` が同じで、後の方が勝つ順序を変えないためです（`dep_hash_registry_keeps_the_last_package_for_a_shared_pkg_path` で固定）。

**同一性**: self-hash の計算そのものは変えていないので、action id も同じです。main とこのブランチが書いた registry の entries を比べ、1,731 件すべて一致しました。出力は 3 repo とも、新しい GUFF_CACHE での 1 回目（cold、cache 有り）と 2 回目（warm）の両方で、main と sort 後に一致しました（prometheus 168 行・buildkit 18 行・cluster-api 1,933 行）。鍵の性質（package の並び順に依らない・package の境界・deps・ファイルサイズで変わる・ファイルが無ければ error）は `graph_key_ignores_package_order_and_tracks_file_identity` で固定しました。

実測（profiling ビルド 2 本を交互に、順序はラウンドごとに入れ替え、4 ラウンド。go1.27.1。各バイナリが自分の GUFF_CACHE を持つ。「編集直後」は root の 1 ファイルの末尾にコメント行を足した直後の run で、計測後に `git checkout` で戻して warm に戻す）。

| | main | after |
|---|---:|---:|
| prometheus warm（wall／`dep-hash registry hit`） | 0.16s／0.06s | 0.11s／0.02s |
| prometheus 編集直後（wall／registry miss の total） | 1.64〜1.69s／0.34〜0.38s | 1.40〜1.43s／0.10s |
| prometheus mtime だけ変わった run（wall） | 0.43s | 0.20〜0.22s |
| buildkit warm | 0.14s／0.04s | 0.11s／0.01s |
| buildkit 編集直後 | 0.89〜0.93s／0.15〜0.17s | 0.79〜0.84s／0.05s |
| cluster-api warm | 0.19s／0.06s | 0.14s／0.02s |
| cluster-api 編集直後 | 1.06〜1.32s／0.23〜0.26s | 0.89〜1.13s／0.07s |

user CPU（編集直後で 5.8s 前後）と instructions（warm で 3.6〜3.9G）は中立です。仕事の量は変えず、直列だった区間を並列にしただけなので、予想どおりです。`--no-cache` の run は `set_dep_hashes` を通らないので影響しません。

**次の候補**（同じ warm profile、CPU 合計 0.27s）:
- `FormatCheckCache::get` が各ファイルを読んで hash しています（`__open` 0.032s）。formatter の check はその後 `check_file_multi` でまた同じファイルを開きます（`__open` 0.018s）。
- `IssueCache::action_id`（SHA-256 と `format!`。0.012s＋rayon 内 0.015s）。
- `load_graph_with_driver` の 0.048s（`Arc::make_mut` による `Package` の複製、native list cache の JSON 読み込み）。
- `IssueFilter::apply_with_fixer` の 0.032s（`NolintIndex::build` がファイルを読み直す）。
- sha2 0.10 は aarch64 で `asm` feature が無いとソフトウェア実装です（`sha256/aarch64.rs` は `feature = "asm"` の下）。ただし `asm` は `sha2-asm`（C のビルド）を引き込み、windows-msvc の release target もあるので、入れるなら target 限定にして CI 全 target で確かめてください。

### V9-63 — `//nolint` の索引を並列に作る（**完了 / 2026-12-11。キャッシュの効いた run の wall −0.01〜−0.02s（`issues+filter` 段 −0.01〜−0.02s）**）

V9-62 の「次の候補」を、同じ warm profile（prometheus のフル config、全 118 root が hit、wall 0.11s・CPU 合計 0.30s）で測り直しました。

- `FormatCheckCache::get` の包含は 0.043s（14%）で一番大きく見えます。ただし中身は、ソースの読み直しではなく **キャッシュエントリの open** です（formatter 3 つ × ファイル数）。scout は「同じファイルの二重 open」と見積もっていましたが、読んでいるのは別のファイルでした。しかも `GUFF_DEBUG_CACHE=1` の `phase format_checks 0.03s (overlapped with analysis; 0.00s waited)` のとおり、解析と重なって走るので wall には出ません。今回は触っていません。
- 直列で効いていたのは `phase issues+filter 0.03s` でした。その大半は `IssueFilter::apply_with_fixer` → `NolintIndex::build`（0.024s）です。nolintlint が有効な run（buildkit・cluster-api）、または finding のあるファイルについて、全 compiled file を 1 スレッドで読み、`nolint` を含むファイルを comment パースしていました。package と test variant は同じファイルを持つので、多くのファイルは 2 回読まれていました。

**直し方**: ファイルごとの仕事（読み込み・memmem の前置フィルタ・`COMMENTS_ONLY` パース・nolintlint の directive 抽出・範囲の抽出と展開）を `scan_file` に切り出し、重複を除いたパスに対して `par_iter` で回します。マージは元の（package 順・ファイル順・重複込みの）出現順に逐次で行います。`unknown_linters` は `//nolint:x,all` が**それまでに集めた名前を全部消す**という順序依存の集合なので、ファイルごとに `Insert`／`Clear` の操作列として持ち、出現のたびに再生します。`files`／`directives` は、重複パスでも同じ値を上書きしていただけなので、最初の 1 回で入れれば足ります。`ill_typed_files` は従来どおり走査中に入れます。順序依存と重複パスは `parallel_scan_keeps_file_order_for_unknown_linters` で固定しました。

**同一性**: 出力は 3 repo（prometheus 168 行・buildkit 18 行・cluster-api 1,933 行）の cold（cache 有り）・warm・`--no-cache` のいずれも main と sort 後に一致し、stderr も一致しました。

実測（profiling ビルド 2 本を交互に 5 ラウンド。go1.27.1。各バイナリが自分の GUFF_CACHE を持つ）。

| | main | after |
|---|---:|---:|
| prometheus warm（wall／`issues+filter`） | 0.11s／0.03s | 0.10s／0.02s |
| buildkit warm | 0.11s／0.03s | 0.09s／0.01s |
| cluster-api warm | 0.14s／0.04s | 0.12s／0.02s |

**次の候補**（同じ warm profile）:
- `load_graph_with_driver` 0.053s（`Arc::make_mut` による `Package` の複製、native list cache の JSON 読み込み）。直列区間なので wall に効きます。
- `IssueCache::action_id` 0.033s（`self_hash` の読み込み・SHA-256）。rayon の中です。
- `FormatCheckCache::get` は formatter ごとのエントリを 1 ファイル 1 レコードにまとめれば open が 1/3 になります。ただし wall には出ないので、CPU の合計にしか効きません。
- `read_source_line`（`apply_with_fixer` の中、0.004s）はまだ直列です。


### V9-64 — `load_graph` の複製と native list キャッシュの JSON を減らす（**完了 / 2026-12-11。キャッシュの効いた run の wall −0.01〜−0.03s、instructions −4〜−7%**）

V9-63 の「次の候補」の筆頭です。warm profile（prometheus のフル config、全 118 root が hit、CPU 合計 0.29s）で、`load_graph_with_driver` の包含は 0.045〜0.052s（8 回の profile）でした。中身は次の 3 つです。

- `native_cache::try_load` 0.03s。そのうちキー計算（`walk_go_names` の read_dir＋エントリごとの stat）が 0.01s、残りは 15.7 MB の JSON のパースです。`deps` が 10.4 MB を占めていました。各 package の推移的依存の id が並んでいるだけで、36.8 万件のうち異なる値は 1,718 件です。`compiled_go_files` は全 1,815 package で `go_files` と同じでした（1.7 MB）。
- `Arc::make_mut` → `Package::clone` 0.009s。1 つ目は `connect_imports` です。`by_id.get(&id).cloned()` で 2 本目の `Arc` を握ったまま `make_mut` していたので、全 package が 1 回ずつ深く複製されていました。2 つ目は `clear_unrequested_fields` です。`connect_imports` の後は imported な package が importer と共有されているので、metadata モードで消すものが何も無くても、ほぼ全 package が複製されていました。複製のほとんどは `deps` の `Vec<String>` です。
- 残りは `refine`（`connect_order`・`surviving_ids` など）です。

**直し方**:
- (a) `connect_imports` は、辺を全部先に解決してから `make_mut` します。書き換えるのは自分の entry だけで、Go に self-import は無いので、読む map の状態は同じです。
- (b) `has_unrequested_fields` が false で、かつ `type_artifacts` が無い package は `make_mut` を飛ばします。`Package::clone` は `type_artifacts` を落とすので、それを持つ package は従来どおり複製します。変わるのはポインタの同一性だけです。`Arc::ptr_eq`／`as_ptr` を読むのは action graph（typed な package しか載らない）と `GUFF_DEBUG_RSS` の probe だけです。
- (c) キャッシュ形式を v9 にしました。`dep_names` 表に添字で参照し、等しい `compiled_go_files` は `None` にします。`try_load` は添字の範囲を検査します。round trip は `graph_round_trips_through_interned_deps` で固定しました。
- (d) `walk_go_names` は `DirEntry::file_type` を使います。symlink（とエラー）のときだけ従来の `Path::is_dir` に落とすので、キーは変わりません。

**同一性**: 出力は 3 repo（prometheus 168 行・buildkit 18 行・cluster-api 1,933 行）の warm と `--no-cache` で main と sort 後に一致しました。

実測（profiling ビルド 2 本を交互に 5 ラウンド。go1.27.1。各バイナリが自分の GUFF_CACHE を持つ）。

| | main | after |
|---|---:|---:|
| prometheus warm（wall／`load_graph`／instructions） | 0.10s／0.04〜0.05s／3.53G | 0.08s／0.03s／3.31G |
| buildkit warm | 0.09〜0.10s／0.04s／3.34G | 0.08s／0.03s／3.17G |
| cluster-api warm | 0.12s／0.06s／4.75G | 0.09s／0.03s／4.44G |

**次の候補**（同じ warm profile）:
- `IssueCache::action_id` 0.033s（`self_hash` の読み込みと SHA-256）。rayon の中で走るので、効くのは CPU だけです。
- native list キャッシュの JSON は、まだ 5.4 MB あります（`go_files` 1.7 MB・`imports` 0.9 MB・`module` 0.5 MB）。`module` は package ごとに同じものを繰り返しているので、表にすれば縮みます。
- `Package.deps` の 36.8 万本の `String` 確保は、`Arc<str>` にしない限り残ります。ただし crate をまたぐ変更になります。

### V9-65 — SHA-256 をハードウェア命令で計算する（**完了 / 2026-12-11。キャッシュの効いた run の instructions −21〜−26%、user CPU −30%**）

V9-64 の「次の候補」（`IssueCache::action_id`）を測り直すために、同じ warm profile（prometheus のフル config、全 118 root が hit、CPU 合計 0.27s）を取りました。self の 2 位が `sha2::sha256::compress256` の 0.044s（16%）でした。呼び出し元は `graph_key_for_packages`（rayon 内、0.035s）と `action_id`（0.009s）です。V9-62 の注記どおり、sha2 0.10 の aarch64 backend は `feature = "asm"` の下にしかありません。この feature は C をビルドする `sha2-asm` を引き込み、windows-msvc の release target もあるので入れていませんでした。そのため、Apple Silicon では常にソフトウェア実装で動いていました。

**直し方**: sha2 0.11.3 は aarch64 の SHA2 命令を純 Rust の intrinsics で持っています。`cpufeatures` 0.3 で実行時に検出し、Apple と Linux 以外（Windows）や SHA 拡張の無い CPU ではソフトウェアに落ちるので、feature も C も要りません。x86_64 は 0.10 でも SHA-NI を実行時検出していたので変わりません。API は `Digest::new／update／finalize` のまま、出力は `AsRef<[u8]>` と `Deref<[u8]>` を満たすので、コードの変更は不要でした。dupl の sha1 も 0.11 に上げ、digest／generic-array 0.10 系の重複依存を消しました。将来の backend やクレートの更新で digest が変わると、既存のキャッシュが黙って全部 miss します。それを防ぐため、FIPS 180-2 の 3 ベクトル（100 万バイトの複数ブロック経路を含む）を `sha256_keys_are_standard_sha256` で固定しました。

**同一性**: 3 repo の warm／編集直後／`--no-cache` の出力を main と sort して比べ、すべて一致しました。GUFF_CACHE の中のファイル名（issues・fmt_check・native_list・dep-hash registry の鍵は SHA-256 の hex）も、main とこのブランチで同一でした。

実測（profiling ビルド 2 本を交互に回し、順序はラウンドごとに入れ替え。go1.27.1。各バイナリが自分の GUFF_CACHE を持つ）。

| | main | after |
|---|---:|---:|
| prometheus warm（wall／user／instructions、5 ラウンド） | 0.08s／0.14〜0.15s／3.30〜3.67G | 0.07s／0.10s／2.51〜2.53G |
| buildkit warm | 0.08s／0.13s／3.22〜3.55G | 0.07s／0.09s／2.54〜2.56G |
| cluster-api warm | 0.09〜0.10s／0.18〜0.20s／4.43〜4.93G | 0.08s／0.12s／3.27〜3.31G |
| 編集直後（root の 1 ファイルにコメント行、1 ラウンド。prometheus／buildkit／cluster-api の instructions） | 34.3G／44.1G／60.8G | 32.5G／43.0G／59.2G |
| mtime だけ変わった run（registry miss・issues hit。wall、3 ラウンド） | 0.17s／0.11s／0.15s | 0.16s／0.11s／0.13s |
| `--no-cache`（instructions、2 ラウンド） | 66.4G／65.8〜66.2G／99.6〜99.8G | 65.9G／65.7〜65.8G／99.0G |

**次の候補**（同じ warm profile、after）:
- `FormatCheckCache::get` 0.037s（各ファイルの `__open`＋読み込み。formatter の check は overlapped なので wall には効かない）。
- `native_cache::try_load` 0.023s（JSON 5.4 MB。`module` の表化で 0.5 MB）。
- `generated::is_generated` の `String::from_utf8_lossy`（`Utf8Chunks` が self 3.8%）。バイト列のまま探せば消える。

### V9-66 — 生成ファイル判定で全文を UTF-8 検証しない（**完了 / 2026-12-12。キャッシュの効いた run の instructions −1.8〜−2.5%**）

V9-65 の「次の候補」の 3 つ目です。warm profile では `Utf8Chunks`（`String::from_utf8_lossy` の検証）が self 3.8% でした。`generated::is_generated` は、formatter（ファイルごと）と `exclusions.generated` のフィルタ（issue の出たファイルごと。先頭 16 KiB）の両方から呼ばれます。中の `is_generated_strict` と `leading_comment_doc` は、ファイル全体を `String::from_utf8_lossy` にしてから `lines()` で回していました。どちらの走査も package 句の数行先で `break` するので、残りの検証は丸ごと無駄でした。上流（golangci の `exclusion_generated_file_filter.go`）も `parser.ParseFile(PackageClauseOnly|ParseComments)` で、package 句の 1 トークン先までしか読みません。

**直し方**: `lossy_lines` を追加し、バイト列を `\n` で分けてから 1 行ずつ `String::from_utf8_lossy` にします。有効な UTF-8 の行は借用で、コピーもしません。これが全文の lossy＋`lines()` と同じ行を返す理由は 2 つです。
- `\n` は ASCII なので、多バイト列の途中に来ることはありません。lossy の置換範囲は、先に分けても後に分けても変わりません。
- 違いは「末尾の `\n` の後の空要素」だけです。両方の走査は空行を `continue` します（ブロックコメントの途中なら、そこで入力が終わるだけです）。

`lines()` が `\r\n` の `\r` を落とす分は、両方の走査が既に `trim_end_matches('\r')` しています。等価性は `lossy_lines_matches_whole_file_lossy_lines` で固定しました。このテストは、`\n`・`\r`・途中で切れた／孤立した UTF-8 のバイト・BOM からなるバイト列 2 万本で、旧形式と行ごとに比べます。分岐ごとの答え（本体の遥か後ろの無効バイト、マーカー行の無効バイト、CRLF、ブロックコメント内の無効バイト、BOM＋CRLF、package 句直下の doc、末尾の改行なし）は `invalid_bytes_and_crlf_do_not_change_the_answer` で固定しました。

**同一性**: 3 repo（prometheus 168 行・buildkit 18 行・cluster-api 1,933 行）で、warm と cold（空の GUFF_CACHE）の出力を main と sort して比べ、一致しました。

実測（release ビルド 2 本を交互に 5 ラウンド、順序はラウンドごとに入れ替え。go1.27.1。各バイナリが自分の GUFF_CACHE を持つ。r1 の main は 2.86G／2.87G／3.73G の外れ値なので、範囲は r2〜r5）。

| | main | after |
|---|---:|---:|
| prometheus warm（wall／instructions） | 0.07s／2.50〜2.52G | 0.07s／2.43〜2.45G |
| buildkit warm | 0.07s／2.53〜2.55G | 0.07s／2.48〜2.50G |
| cluster-api warm | 0.08s／3.25〜3.29G | 0.08s／3.17〜3.21G |

**次の候補**: V9-65 の残り（`FormatCheckCache::get`、`native_cache::try_load` の `module` の表化）。

### V9-67 — 複数 formatter の check キャッシュを 1 ファイル 1 レコードにする（**完了 / 2026-12-12。キャッシュの効いた run の instructions −8〜−13%、cache 有りの cold −1.3%**）

V9-66 の「次の候補」を、warm profile（prometheus のフル config、全 118 root が hit、CPU 合計 0.19s。profiling ビルド、go1.27.1）で測り直しました。

- `FormatCheckCache::get` の包含が 0.032s（17%）で 1 位でした。うち `open` が 0.027s です。prometheus の config は formatter が 3 つ（gci・gofumpt・goimports）で、`check_file_multi` はソースファイルごとに formatter の数だけキャッシュエントリを開いていました（timing が有効なら all_hit 判定でさらに 1 巡）。entry の鍵の SHA-256 も 3 回作ります。
- `native_cache::try_load` は包含 0.018s で、うち serde は約 0.009s でした。`module` は JSON 5.4 MB のうち 0.5 MB なので、表にしても上限は約 0.001s（CPU の 1% 未満）です。**見送り**（scout の基準「上限 0.5% 未満なら NO-GO」の境目で、format 側の 1/10 以下）。
- そのほか: `graph_key_for_packages` の `stat` 0.023s（鍵の入力そのもの）と、同じ関数の `format!` による確保（`format_inner` 約 0.013s。rayon 内）。後者は鍵のバイト列を変えずに hasher へ直接書けば消えます。

**直し方**: formatter が 2 つ以上のとき、`check_file_multi` は (formatter 名・options fingerprint の並び、content hash) を鍵にした合成レコードを 1 本だけ読み書きします（`get_multi`／`put_multi`）。miss のときは全 formatter を format し、合成レコードを 1 本書きます。このとき、formatter ごとのレコードは読みも書きもしません。そのため cold でも、作るキャッシュファイルが formatter の数分の 1 になります。代わりに、1 つの formatter の設定を変えると、ほかの formatter もいったん check し直します（設定の変更は稀で、formatter の check は解析と重なって走ります）。formatter が 1 つのときと `Runner::check_with_cache`（`guff fmt` 側）は従来どおりです。
- 鍵の入力は先頭が NUL なので、formatter ごとの鍵（先頭は空でない formatter 名）とは重なりません。並び・options・数のどれが変わっても miss します。
- レコードは `MULTI <n>`・formatter ごとの 1 行・`END` です。`fs::write` は原子的でなく、並行に書いている途中のレコードを読むことがありえます。その場合も「行が少ない答え」にはならず、miss になるようにしました（全 prefix で検証）。
- テスト: `multi_roundtrip_and_key_isolation`・`multi_record_rejects_torn_and_foreign_bytes`（fmt_cache）、`multi_check_warm_run_serves_every_formatter_from_one_record`（runner。format の呼び出し回数を数えるフェイク formatter で、cold・warm・設定変更・1 ファイル編集を固定）。

**同一性**: 3 repo（prometheus 168 行・buildkit 18 行・cluster-api 1,958 行）で、新しい GUFF_CACHE での 1 回目（cold）と 2 回目（warm）の出力を main と sort して比べ、一致しました。

実測（profiling ビルド 2 本を交互に 5 ラウンド、順序はラウンドごとに入れ替え。go1.27.1。各バイナリが自分の GUFF_CACHE を持つ）。

| | main | after |
|---|---:|---:|
| prometheus warm（wall／instructions） | 0.07s／2.40〜2.77G | 0.07s／2.12〜2.13G |
| buildkit warm | 0.07s／2.42〜2.75G | 0.07s／2.22〜2.23G |
| cluster-api warm | 0.08s／3.13〜3.61G | 0.08s／2.73〜2.75G |
| prometheus cold（空の GUFF_CACHE、3 ラウンド。instructions／fmt_check のファイル数） | 102.9〜103.1G／1,992 | 101.6〜101.8G／664 |

open が減った割に instructions の減りが大きいのは、`/usr/bin/time -l` の instructions retired にカーネル側（APFS の lookup・create）が含まれるためと見られます。

**次の候補**: `graph_key_for_packages` の `format!`（鍵を変えずに hasher へ直接書く。CPU 約 7%、rayon 内）。`IssueCache::action_id` 0.026s（`self_hash` の open と読み込み）。

### V9-68 — issue キャッシュの鍵を `format!` 無しで hasher に流す（**完了 / 2026-12-12。キャッシュの効いた run の instructions −10〜−14%**）

V9-67 の「次の候補」の 1 つ目です。`graph_key_for_packages` は、キャッシュの効いた run でグラフの全 package（prometheus で 1,600 余り）について、`package_graph_digest` を呼びます。この関数は、依存 1 本ごと・ファイル 1 本ごとに `format!` で 1 行の `String` を作っていました。ファイルの行には `u128` の mtime（ns）も入ります。同じ形は `self_hash`・`action_id`・`compute_pkg_hashes` にもありました。後者は `pkg.deps` を丸ごと `clone` し、依存ごとに registry の hash を `String` で複製していました。

**直し方**: 行の断片（定数・`&str`・`to_string_lossy` の `Cow`・10 進数字）を順に `update` して、最後に `\n` を渡します（`sha_line`）。整数は stack のバッファに 10 進で書きます（`decimal`。u64 に収まる値は 128 bit の除算を避ける）。並べ替えは参照の Vec で行い、順序は値の Vec と同じです。**鍵のバイト列は変えていません**。変えると、全ユーザーのキャッシュが黙って cold になるからです。`DEP_HASH_REGISTRY_SCHEMA` も上げていません。
- テスト: `piecewise_keys_match_the_format_built_keys` は、変更前の `format!` 実装をテスト内に逐語で残し、4 つの関数の出力が一致することを確かめます。入力は、並びの崩れた複数ファイル・空ファイル・重複して並びの崩れた deps・`unsafe`・registry に有る依存と無い依存・非 UTF-8 のファイル名・空 package です。`decimal_matches_format` は、0・u64 の境界の前後・`u128::MAX` を `to_string` と照合します。

**同一性**: 3 repo（prometheus 168 行・buildkit 18 行・cluster-api 1,958 行）で、warm の出力を main と sort して比べ、一致しました。各バイナリの `GUFF_CACHE` に作られたファイルの名前集合（3,342／3,875／3,655 本。名前が鍵そのもの）も一致しました。

実測（release ビルド 2 本を交互に 6 ラウンド、順序はラウンドごとに入れ替え。go1.27.1。各バイナリが自分の GUFF_CACHE を持ち、事前に 2 回ずつ走らせて温めた。r1 は main 側が膨らむ既知の外れなので、範囲は r2〜r6）。

| | main | after |
|---|---:|---:|
| prometheus warm（wall／instructions） | 0.07s／2.12〜2.13G | 0.07s／1.89〜1.90G |
| buildkit warm | 0.07s／2.32〜2.33G | 0.07s／2.08〜2.09G |
| cluster-api warm | 0.08s／2.80G | 0.07〜0.08s／2.40〜2.41G |

profile の `format_inner` 約 0.013s（CPU 約 7%）から見積もった以上に減りました。`u128` の `Display` が 128 bit 除算を桁ごとに呼ぶ分が、profile では `format_inner` の外に出ていたと見られます。wall は 0.07s の解像度では動きません（digest は rayon 内）。

**次の候補**: `IssueCache::action_id` 0.026s（`self_hash` の open と読み込み）。`graph_key_for_packages` の `stat`（鍵の入力そのもの。減らすには鍵の設計を変える必要がある）。

### V9-69 — warm run の残り：鍵のファイルソートをバイト比較に（**完了 / 2026-12-14。instructions −0.2〜−0.55%**）。`stat` と `self_hash` は NO-GO

V9-68 の「次の候補」2 つを、prometheus warm の profile（CPU 合計 0.16s、threadCPUDelta 重み）で測り直しました。

| 包含 | CPU | 中身 |
|---|---:|---|
| `stat`（`graph_key_for_packages` の `fs::metadata`） | 0.021s（13%） | グラフの全ファイル 13,820 本の stat。rayon 内 |
| `IssueCache::action_id` → `self_hash` | 0.018s（11%） | root 118 package の全ファイルを開いて blake3。rayon 内（`cache setup+partition` 0.01s） |
| `guff_fmt::runner::check_file_multi` の read | 0.015s（9%） | formatter キャッシュの鍵がソースの中身なので必須 |
| `compare_components`＋`driftsort_main` | 0.004s（2.4%） | 上 2 つの鍵が package ごとにファイルを `Path` 順に並べる |

**`stat` は NO-GO（実測）。** 同じ 13,820 本（`go list -deps -test` の GoFiles）を 10 周する scratch のベンチで、`fs::metadata`（stat）は 2.10G instructions・0.12s、package ごとにディレクトリを開いて `rustix::fs::statat` は 4.39G・0.27s（2.1 倍）、`getattrlistbulk` でディレクトリ単位に一括取得すると 6.77G・0.47s（3.2 倍）でした。macOS ではパス解決よりディレクトリを開いて読む費用のほうが大きく、標準ライブラリディレクトリには .go 以外の entry も多いためです。stat の回数を減らすには鍵の設計（mtime を信じる範囲）を変える必要があります。

**`self_hash` の中身を registry から引く案（scout 案 (c)）は入れていません。** registry hit（＝全ファイルの len と mtime(ns) が一致）なら root の self-hash も registry に有りますが、それを使うと root の内容を読まずに鍵を作ることになります。同じ len のまま同じ mtime の tick の中で書き換えられた root ファイル（1 秒粒度のファイルシステム、mtime を保つ同期ツール）を、古い結果で返します。golangci は毎回内容を hash し、Go 自身も main module には mtime 前提の索引（modindex）を使いません。これは「速度のために無効化条件を緩める」意味論の変更なので、オーナーの判断なしには入れません。なお、registry の現在の map は `pkg_path` と `id` を同じ名前空間に入れていて、test variant が plain package の `pkg_path` 行を上書きします。`id` で引けば正しい値になるとは限らないので、やるなら id 専用の map が要ります（schema を上げる）。

**入れたもの**: `sort_paths`。全ファイルが同じディレクトリのバイト列を持ち、最後の名前が素の component（空・`.`・`..` でない）なら、component 列は最後の名前まで一致するので、`Path` 順は名前の（`OsStr` の）バイト順になります。このとき全体をバイトで比べます。ディレクトリが違う（cgo 出力が build cache にある）、または名前が素でないときは従来の `files.sort()` に落ちます。Windows は区切りが違うので常に従来どおりです。鍵のバイト列は変えていません（`piecewise_keys_match_the_format_built_keys` が逐語の旧実装と一致を確かめます）。`sort_paths_matches_path_order` は、バイト順と component 順が食い違う形（`a/b` と `a.b`、`.`／`..`／末尾 `/`、`//`、相対パス、cgo の別ディレクトリ）で `sort()` と一致することを確かめます。

実測（release 2 本、go1.27.1。各バイナリが自分の GUFF_CACHE を持ち 2 回ずつ温めた。ラウンドごとに順序を入れ替え、**各バイナリを 3 回続けて走らせて 1 回目を捨てる**）。

| | main | after |
|---|---:|---:|
| prometheus warm（instructions） | 1,917〜1,922M | 1,906〜1,910M |
| buildkit warm | 2,089〜2,095M | 2,081〜2,084M |
| cluster-api warm | 2,397〜2,399M | 2,391〜2,394M |

wall は 0.07s で動きません。**測り方の注意**: 2 本を 1 回ずつ交互に走らせると、各ペアの先に走った側が +1〜1.5%（約 25M）高く出て、−0.5% の差は順序で符号が入れ替わりました（V9-66 の r1 の外れと同じ現象が毎ペアで起きる）。同じバイナリを続けて走らせ、2 回目以降だけを比べるとばらつきは ±2M（±0.1%）に収まります。

**次の候補**: warm の CPU は、上の表の 3 つ（stat・root の内容 hash・formatter の read）が合わせて 1/3 です。どれも I/O そのものなので、減らすには「内容を読まずに済ませる条件」を決める必要があります（オーナー判断）。それ以外は `load_graph_with_driver` 15.8%（V9-64 の残り）、`filter_issues_fixing` 3%。

### V9-70 — `Package.deps` を `Arc<str>` で共有する（**完了 / 2026-12-14。キャッシュの効いた run の instructions −2.3〜−4.0%**）

V9-69 の「次の候補」の `load_graph_with_driver`（15.8%）を、prometheus warm の profile 4 本（CPU 合計 0.17〜0.19s、threadCPUDelta 重み）で測り直しました。包含は 0.024〜0.032s です。

| 包含 | CPU | 中身 |
|---|---:|---|
| `native_cache::try_load` | 0.018〜0.024s | JSON のパース（`parse_integer`＝`deps` の添字 36.8 万個）と、その下の `into_driver_response` |
| `CachedGraph::into_driver_response` | 0.007〜0.008s | `dep_names[i].clone()` で 36.8 万本の `String` を作り直す（subtree の self 1 位が `_platform_memmove` 16%、次いで mimalloc） |
| `cache_key`（`walk_go_names`） | 0.004〜0.007s | read_dir＋stat。V9-64 で詰めた残り |
| `connect_imports` | 0.004〜0.005s | 辺の解決 |

V9-64 で JSON 側は添字にしましたが、復元のたびに id 1,718 種を 36.8 万回複製していました。`Package.deps` を `Vec<Arc<str>>` にし、復元時は `dep_names` を 1 回だけ `Arc<str>` にして添字で `Arc` を複製します。native lister の変換（`to_driver_response`）も `DepInterner`（`FxHashSet<Arc<str>>`）で同じ id を共有するので、cold の確保回数は増えません（go list JSON の経路と offline loader は 1 本ずつ `Arc::from`）。読み手は `&str` に deref して読むので、キャッシュ鍵（`deps` を sort して `dep <id>` 行にする）のバイト列は変わりません（`piecewise_keys_match_the_format_built_keys` が逐語の旧実装と比べる）。共有は `graph_round_trips_through_interned_deps` と `dep_interner_shares_one_arc_per_id` で固定しました。

実測（profiling ビルド 2 本、go1.27.1。各バイナリが自分の GUFF_CACHE を持ち 2 回ずつ温めた。ラウンドごとに順序を入れ替え、各バイナリを 3 回続けて走らせて 1 回目を捨てる。4 ラウンド）。

| | main | after |
|---|---:|---:|
| prometheus warm（instructions） | 1,894〜1,899M | 1,842〜1,849M |
| buildkit warm | 2,064〜2,068M | 2,016〜2,021M |
| cluster-api warm | 2,377〜2,381M | 2,283〜2,287M |
| prometheus cold（空の GUFF_CACHE、instructions） | 101.71〜101.93G | 101.76〜101.87G |

cold の peak RSS は 1,366〜1,379MB → 1,347〜1,363MB で、下がる向きですが揺れの幅（memory: rss-needs-interleaved-repeats）を超えるとは言えません。

**次の候補**: `try_load` に残る JSON のパース（`deps` の添字 36.8 万個の `parse_integer`）。package ごとの `deps` は推移閉包なので、`imports` から再構成できれば保存しなくて済みますが、test variant の id や native lister との一致を確かめる必要があります。`cache_key` の read_dir＋stat は V9-69 の stat と同じく I/O そのものです。

### V9-71 — `run.go` の検出（`go env GOMOD GOVERSION`）を 1 プロセス 1 回にし、正規表現のコンパイルと重ねる（**完了 / 2026-12-14。キャッシュの効いた run の wall −6〜−7%**）

warm profile（prometheus のフル config、全 root が hit、CPU 合計 0.17〜0.20s）を 4 本取り、I/O（V9-69 でオーナー判断待ち）以外を探しました。`load_run_config` の包含が 3〜11% あり、中身は `detect_run_go` の `posix_spawn` と、exclusion rule の `Regex::new`（aho-corasick の DFA 構築）でした。どちらも main thread の直列区間です。`go` を PATH の先頭でログを取るラッパーに差し替えて数えると、warm run 1 回で `go` を 3 回起動していました。

| 起動 | 呼び出し元 | wall（1 回） |
|---|---|---:|
| `go env GOMOD GOVERSION` | `load_run_config`（`run.go` 未設定時の `detect_run_go`） | 約 4.5ms、直列 |
| `go env GOMOD GOVERSION` | `build_formatter_run_config`（gofumpt の `-lang`、同じ `detect_run_go`） | 約 4.5ms、直列 |
| `go env -json GOOS GOARCH CGO_ENABLED` | `GoEnvProbe`（cache salt） | 既に非同期 |

上流の `handleGoVersion` は `run.go` を 1 回だけ埋め、linters と gofumpt はその同じ値を読みます。guff は同じ検出を 2 回走らせていました。`detect_run_go` を `OnceLock` でメモ化し、`run.go` が未設定と分かった時点（config を読んだ直後）で helper thread から先行起動します（`prefetch_run_go`）。後から呼んだ側は `get_or_init` で先行分の完了を待つので、`go env` は 1 回だけです。値は同じ環境・同じ cwd・同じ go.mod から作るので、変わりません。`--watch` も config を読むのはプロセス内で 1 回です。

実測（profiling ビルド 2 本、go1.27.1。各バイナリが自分の GUFF_CACHE を持ち 2 回ずつ温めた。ラウンドごとに順序を入れ替え、各バイナリを 3 回続けて走らせて 1 回目を捨てる。6 ラウンド＝各 18 本）。

| warm | main | after |
|---|---:|---:|
| prometheus（wall 中央値） | 71.7ms（71.0〜72.7） | 67.2ms（67.0〜68.7） |
| buildkit | 67.9ms（67.3〜68.8） | 63.3ms（62.7〜64.3） |
| cluster-api（`run.go: "1.26"` を設定＝検出しない） | 73.1ms | 73.4ms |

範囲が重ならないので有意です。instructions は −0.2〜−0.3%（子プロセスの分は数えられないので、命令数には効きが出ません）。出力（prometheus の 170 行）とキャッシュのファイル集合は、3 repo とも main と一致しました。

**次の候補**: 残る直列区間は exclusion rule の `Regex::new`（prometheus の 7 本で 3〜5ms。初回コンパイルが 2 回目の約 4 倍かかる）と、`go env -json`（`GoEnvProbe`）の待ち合わせです。後者は loader の環境で走るので、`detect_run_go`（プロセスの環境）とは 1 本にまとめられません。

### V9-72 — `run.go` を go.mod から直接読み、`go env` を起動しない（**完了 / 2026-12-14。キャッシュの効いた run の wall −8%**）

V9-71 の「次の候補」は exclusion rule の `Regex::new` でしたが、`Instant` で測ると `IssueFilter::from_config` 全体で 0.30〜0.40ms（prometheus）でした。warm wall 67ms の 0.5% で、並列化しても取れるのはその一部です。**NO-GO** としました。

同じ計測で、V9-71 で先行起動した `go env GOMOD GOVERSION` がほとんど重なっていないことが分かりました。config の読み込みは prefetch から 0.4ms で終わり、メインスレッドは `detect_run_go` で 4.7〜5.8ms 待っていました。warm run のクリティカルパスに `go` の起動が丸ごと乗っていたことになります。

`GOVERSION` を読むのは、go.mod が無いときと、go.mod が `go` 行も `toolchain` 行も持たないときだけです。go.mod がどちらかの行を持てば、答えは `GOMOD` が決まった時点で決まります。`go env GOMOD` は、`os.Getwd()`（論理パスの `$PWD`）から上へ辿って最初に見つかる、ディレクトリでない `go.mod` です（go1.27.1 の `ExtraEnvVars` → `modload.Init` → `findModuleRoot`）。`run_go_from_files` はこれを自分で辿り、`go env` の経路と同じ `run_go_from_go_mod` に渡します。次の場合は自分で辿らず、従来どおり `go env` を起動します。

- `GO111MODULE` が unset・空・`on` 以外の場合。`auto` では、`$GOPATH` に go.mod があると module mode が切れます。
- `GOFLAGS` が空でない場合（`-modfile` で go.mod のパスが変わります）。`GOWORK` が `off`・`auto` 以外の場合（相対パスは fatal です）。`go env -w` のファイル（`$GOENV`、未設定なら `os.UserConfigDir()/go/env`）や `$GOROOT/go.env` にこれらのキーがある場合も含みます。`go env -w` のファイルが `GOROOT` を設定している場合と、GOROOT が見つからない場合も避けます。どの go.env を読むかが GOROOT で決まるからです。
- module root がシステムの temp dir そのものである場合。`go` はこの go.mod を無視します。
- go.mod が無い場合、版を書いていない場合、読めない場合。
- Windows。

`go.work` があっても `GOMOD` は変わりません。`ExtraEnvVars` は `InitWorkfile` より前に `modload.Init` を呼ぶので、workspace の中でも、`use` に載っていない module でも、最寄りの go.mod が返ります（実測済み）。prometheus はリポジトリ直下に go.work を持つので、ここを避ける条件にすると prometheus では効きません。

挙動の違いは 1 つだけです。`go` が何も出力せずに失敗する場合（PATH に無い、toolchain の切り替えに失敗する、go.work を読めない）、旧経路は `1.22` に落ち、新経路は go.mod の版を返します。どちらの場合も、その run はパッケージを読めずに失敗します。

確かめ方は 2 つです。単体テスト `run_go_from_files_agrees_with_go_env` は、同じディレクトリ・同じ環境で `go env` を実際に起動し、近道を使う 13 形で一致すること、使わない 10 形で `None` を返すことを確かめます（入れ子・`toolchain` 行・ディレクトリの `go.mod`・symlink 越しの論理パス・go.work の内外・`GOENV` ファイル・TMPDIR 直下）。`$GOROOT/go.env` は偽の GOROOT で 2 形を見ます。もう 1 つは corpus の 127 リポジトリでの比較で、125 で近道を使い、不一致は 0 でした。残りの 2 つ（docker-cli と pulumi は直下に go.mod が無い）は `go` に任せています。

実測（release ビルド 2 本、go1.27.1。各バイナリが自分の GUFF_CACHE を持ち 2 回ずつ温めた。ラウンドごとに順序を入れ替え、各バイナリを 3 回続けて走らせて 1 回目を捨てる。6 ラウンド＝各 12 本）。

| warm（wall 中央値） | main | after |
|---|---:|---:|
| prometheus | 68.2ms（67.1〜69.1） | 62.7ms（62.2〜63.5） |
| buildkit | 63.7ms（63.3〜64.2） | 58.5ms（58.0〜59.0） |
| cluster-api（`run.go: "1.26"` を設定＝検出しない） | 72.4ms | 72.2ms |

範囲は重なりません。出力（prometheus 170 行、buildkit 18 行、cluster-api 1,958 行）は main とバイト一致しました。空の GUFF_CACHE から 2 回走らせたキャッシュのファイル集合も一致しました（buildkit、3,860 件）。

**次の候補**: warm run はまだ `go` を 2 回起動しています。`go env -json GOOS GOARCH CGO_ENABLED`（`GoEnvProbe`。cache salt 用で、load_graph と重なっています）と、`go list -e -json=ImportPath,Dir,CompiledGoFiles -compiled=true -test -- github.com/prometheus/client_golang/prometheus runtime/cgo` です。後者が何のためにあり、待たれているかは未調査です。

### V9-73 — `GoEnvProbe` の spawn をメインスレッドから外す（**完了 / 2026-12-14。warm wall −0.5〜−1.3%**）

V9-72 の「次の候補」だった 2 本の `go` を、PATH の先頭に置いたログ付きラッパーで数え直しました。warm run（同じ GUFF_CACHE で 2 回目以降）が起動するのは `go env -json GOOS GOARCH CGO_ENABLED`（`GoEnvProbe`）の 1 本だけでした。`go list ... client_golang/prometheus runtime/cgo` は cold の 1 回目にしか出ません。

`Instant` で測ると、`GoEnvProbe::finish` の待ちは 10〜25µs でした。`go env`（単独で 4.4〜5.4ms）は load_graph（warm 約 20ms）の裏で終わっています。ただし `GoEnvProbe::start` は、メインスレッドで約 1ms（0.89〜1.94ms）かかっていました。中身はほぼ `posix_spawn` で、`resolved_env` は安価です。そこで spawn と wait をヘルパースレッドに移しました。salt の中身（`go env` の値、失敗時は空文字列）は変わりません。

GOOS/GOARCH/CGO_ENABLED を自分で解決して `go env` を省く案は採りませんでした。`go env` 自体が wall に乗っていないので、取れるのは同じ spawn の約 1ms だけです。一方で CGO_ENABLED の既定値は C コンパイラの probe に依存するので、外したときの危険が利得に見合いません。

実測（release ビルド 2 本、go1.27.1。各バイナリが自分の GUFF_CACHE を持ち 2 回ずつ温めた。ラウンドごとに順序を入れ替え、各バイナリを 3 回続けて走らせて 1 回目を捨てる。15 ラウンド＝各 30 本、2 セット）。

| warm（wall 中央値） | main | after |
|---|---:|---:|
| prometheus（1 セット目） | 62.43ms | 61.63ms |
| prometheus（2 セット目） | 62.45ms | 61.74ms |
| buildkit（1 セット目） | 57.68ms | 57.40ms |
| buildkit（2 セット目） | 57.64ms | 57.29ms |

出力は main とバイト一致しました（prometheus 7,271 B、buildkit 994 B）。キャッシュのファイル集合も一致しました。

**次の候補**: warm で起動する子プロセスは、もうクリティカルパスに乗っていません。warm の phase は load_graph 約 20ms、cache setup+partition 約 10ms、issues+filter 約 20ms で、残りはプロセス起動と終了です。

### V9-74 — native list キャッシュの `deps` を 1 本の文字列で持つ（**完了 / 2026-12-14。キャッシュの効いた run の wall −3〜−5%**）

V9-70 の「次の候補」は、`try_load` に残る `deps` の整数パースでした。prometheus `./...` のキャッシュ（5.2MB、1,802 package、`deps` 35.6 万個、`dep_names` 1,705 種）を、guff と同じ struct・同じ serde_json 1.0.150 で単独にパースして上限を測りました（30 回の最小値）。

| `deps` の形 | `from_slice`＋復号 |
|---|---:|
| 整数の配列（v9） | 6.52ms |
| 固定幅 base-64 の文字列（v10） | 4.40ms |
| 空（下限） | 3.80ms |

整数の配列が 2.7ms を占めていました。`load_graph` は直列区間で、warm wall 約 62ms の 3〜4% にあたるので、GO としました。採らなかった案は次のとおりです。

- 異なる `deps` 列の重複排除（scout 案 C）: 1,802 package に 1,266 種あり、ほとんど重複していないので効きません。
- `imports` から推移閉包を再構成する案（案 A）: test variant の id を native lister と一致させる検証が重く、利得はこの案と同じ上限 2.7ms です。
- `go_files` を `dir` からの名前だけにする案: `dir.join` の確保が増えて、かえって 0.45ms 遅くなりました。

`deps` は、各 package につき 1 本の文字列にしました。添字を `dep_width` 桁（表の大きさから決まる最小の桁数で、prometheus では 2 桁）の base-64（`0-9A-Za-z-_`、JSON のエスケープが要らない文字）で並べます。復号は 256 要素の表を引き、桁が揃わないもの・表にない文字・`dep_names` の範囲外の添字があれば load を失敗させます（従来の範囲検査と同じ扱いです）。キャッシュの版は `native-list-v10` に上げました。v9 のファイルは `deps` が配列なので、パースの段階で落ちます。ファイルは 5.4MB から 4.8MB（prometheus）、4.0MB から 3.5MB（buildkit）に縮みました。

実測（release ビルド 2 本、go1.27.1。各バイナリが自分の GUFF_CACHE を持ち 2 回ずつ温めた。ラウンドごとに順序を入れ替え、各バイナリを 3 回続けて走らせて 1 回目を捨てる。6 ラウンド＝各 12 本）。

| warm | main | after |
|---|---:|---:|
| prometheus（wall 中央値） | 63.41ms（63.0〜64.4） | 61.30ms（60.7〜61.6） |
| buildkit | 59.18ms（58.8〜59.4） | 57.17ms（57.0〜57.6） |
| cluster-api | 73.72ms（72.8〜74.5） | 70.00ms（69.5〜70.6） |
| prometheus（instructions） | 1,809〜1,811M | 1,762〜1,772M |
| buildkit（instructions） | 1,935〜1,939M | 1,898〜1,902M |
| cluster-api（instructions） | 2,232〜2,238M | 2,153〜2,160M |

cold（空の GUFF_CACHE、buildkit、3 ラウンド）は main 89.07〜89.48G、after 89.06〜89.49G で、中立でした。出力は 3 repo とも main とバイト一致しました（prometheus 7,271 B、buildkit 994 B、cluster-api 312,022 B）。キャッシュのファイル集合は、版を含む `native_list/` の鍵を除いて一致しました（3,353 件／3,875 件）。

**次の候補**: 残りのパース 3.8ms の内訳は `go_files`（1.6MB）、`imports`（0.9MB）、`module`（0.5MB）で、どれも文字列の確保そのものです。

### V9-75 — native list キャッシュの `imports` も名前表の添字にし、スタブを共有する（**完了 / 2026-12-14。キャッシュの効いた run の wall −5〜−8%**）

V9-74 の「次の候補」を、パースだけでなく `try_load` 全体（`from_slice`＋`into_driver_response`）で測り直しました。prometheus `./...` の v10 キャッシュ（4.6MB）から列を 1 つずつ空にして比べています（release、40 回の最小値）。

| 形 | parse | 合計 |
|---|---:|---:|
| v10 そのまま | 3.21ms | 6.35ms |
| `imports` を空 | 1.95ms | 2.94ms |
| `module` を空 | 2.84ms | 6.00ms |
| `go_files` を空 | 2.53ms | 5.51ms |
| 3 列とも空（下限） | 0.94ms | 1.75ms |

`imports` だけで 3.4ms ありました。内訳は、18,342 組の `[path, id]` 文字列のパースが 1.3ms、import ごとにスタブの `Arc<Package>`（id と pkg_path の 2 文字列）を作る変換が 2.1ms です。id の種類は 1,704 しかなく、source path と id が違う import は 50 件だけでした。`module`（244 種）と `go_files` は 0.35ms と 0.85ms で、どちらも `Package` 側の型が所有する文字列を要求するので、表にしても確保は減りません。今回は手を付けていません。

変えたのは次の 2 点です。

- `imports` を、`deps` と同じ base-64 の 1 本の文字列にしました。中身は解決後の id の添字で、source path の順に並びます。名前表（`dep_names`）には、`deps` に現れない import 先の id も足します。source path が id と違う import だけ、`import_paths` に `(位置, source path)` を持ちます。表への登録は source path でソートした後に行います（`imports` は `HashMap` なので、ソート前に登録すると表の順序が実行ごとに変わります）。
- 読み込みでは、スタブを id ごとに 1 つ作って全 importer で共有します。`connect_imports` はスタブの `id` を読んで本物の package に差し替えるだけで、スタブを書き換える箇所はありません。

位置が範囲外のもの、順序が崩れたもの、添字が範囲外のものは load を失敗させます。キャッシュの版は `native-list-v11` に上げました。v10 のファイルは `imports` が配列なので、パースの段階で落ちます。ファイルは 4.6MB から 3.7MB（prometheus）に縮み、単独測定の合計は 6.35ms から 3.88ms になりました。

実測（release ビルド 2 本、go1.27.1、load 3 前後。各バイナリが自分の GUFF_CACHE を持ち 2 回ずつ温めた。ラウンドごとに順序を入れ替え、各バイナリを 3 回続けて走らせて 1 回目を捨てる。6 ラウンド＝各 12 本。cluster-api の instructions は 10 ラウンド）。

| warm | main | after |
|---|---:|---:|
| prometheus（wall 中央値） | 66.82ms（65.3〜68.1） | 61.55ms（60.2〜63.5） |
| buildkit | 64.25ms（63.5〜65.4） | 61.27ms（60.4〜62.6） |
| cluster-api | 76.45ms（75.8〜77.3） | 71.54ms（71.1〜72.1） |
| prometheus（instructions） | 1,790〜1,795M | 1,750〜1,753M |
| buildkit（instructions） | 1,970〜1,975M | 1,934〜1,938M |
| cluster-api（instructions、平均） | 2,200.7M | 2,160.1M |

wall の差（−3〜−5ms）は、単独測定の差（−2.5ms）より大きく出ています。理由は詰めていません。cluster-api の instructions には、どちらのバイナリにも時々 +0.3G の外れ値が出ます（同じ回で main 2.38G）。これはバイナリと無関係で、10 ラウンドの測り直しでは両側とも 0/20 でした。cold（空の GUFF_CACHE、buildkit、3 ラウンド）は main 88.55〜88.90G、after 88.68〜88.75G で中立です。出力は 3 repo とも main とバイト一致しました（prometheus 7,271 B、buildkit 994 B、cluster-api 312,022 B）。

**次の候補**: 残りの合計 3.9ms のうち、import のマップ（source path の `String` を key にした 18k 件の `HashMap` の確保と挿入）が約 1ms です。これは `Package::imports` の型を変えないと縮みません。

### V9-76 — `connect_imports` の辺ごとの `String` 確保と再 insert をやめる（**完了 / 2026-12-14。キャッシュの効いた run の instructions −0.7〜−1.2%**）

V9-75 の「次の候補」（import マップの `String` key）に着手する前に、`refine` の中で同じ 18k 本の辺を何回なぞっているかを数えました。`connect_order` と `connect_imports` がどちらも辺ごとに `resolved_import_id` を呼び、これが解決後の id を `to_string()` で返していました（辺あたり 2 回の確保）。さらに `connect_imports` は解決結果を `(path.clone(), dep)` に積み、`imports.insert` で key を複製・再ハッシュしていました。つまり、キャッシュの復元が作った key と同じ文字列を、refine がもう一度作り直していたことになります。

変えたのは次の 2 点です。

- `resolved_import_id` を `resolved_import` に置き換え、map の key と値を借用で返すようにしました。
- `connect_imports` は、解決結果を map の反復順に `Vec<Option<Arc<Package>>>` として集めます。package の `Arc` を単独で持っているとき（`Arc::get_mut`）は、`values_mut()` と zip してスタブをその場で差し替えます。同じ map を変更せずに 2 回反復するので順序は一致します。他にも持ち手がいるとき（想定外）は、`make_mut` の複製の反復順が保証されないため、従来どおり key で insert します。

`package_for_import_path` の線形走査（id が無いときの `pkg_path` 照合）も疑いましたが、prometheus の warm では 0 回でした。手は付けていません。`Package::imports` の型（`HashMap<String, _>`）は変えていないので、読み手（約 170 箇所）には波及しません。

実測（release ビルド 2 本、go1.27.1、load 2 前後。各バイナリが自分の GUFF_CACHE を持ち、2 回ずつ温めた。ラウンドごとに順序を入れ替え、各バイナリを 3 回続けて走らせて 1 回目を捨てた。4 ラウンドで各 8 本）。

| warm instructions | main | after |
|---|---:|---:|
| prometheus | 1,769〜1,774M | 1,750〜1,754M（−1.1%） |
| buildkit | 1,967〜1,970M | 1,944〜1,948M（−1.2%） |
| cluster-api | 2,185〜2,188M | 2,169〜2,172M（−0.7%） |

全 16 ペアが同じ符号です。wall は 50〜60ms で、`time` の 10ms 刻みでは差が出ません。cold（空の GUFF_CACHE、buildkit、2 ラウンド）は main 89.04／89.32G、after 89.45／89.29G で中立です。出力は 3 repo の warm と buildkit の cold で、main とバイト一致しました。単体テスト `connect_imports_owned_and_shared_agree` は、単独所有と共有の両方の経路で、vendor 形（stub の id が path と違う import）と解決できない import の行き先を確かめています。

**次の候補**: キャッシュ復元側の key の `String`（`into_package` の `dep_names[i].to_string()`、18k 件）は、`Package::imports` の key 型を変えない限り残ります。

### V9-77 — `//nolint` の範囲展開で、ノードごとの `Position` 確保をやめる（**完了 / 2026-12-14。キャッシュの効いた run の instructions −4.7〜−8.6%**）

V9-73 の「次の候補」に残っていた warm の `issues+filter` 段（約 20ms）を、µs 単位の一時計測で区切りました（prometheus warm、release）。

| 区間 | 時間 |
|---|---:|
| `unfiltered_issues`＋formatter の join | 0.3ms |
| 並べ替え・パス除外・text 除外（3,454 → 1,763 件） | 1.0ms |
| `exclusions.rules`（→ 165 件） | 0.5ms |
| **`NolintIndex::build`（117 ファイル、うち `nolint` を含む 29 ファイルをパース）** | **10〜12ms** |
| `filter_issues`・generated 判定 | 0.7ms |
| パス整形・sort（`filter_issues_fixing` の残り） | 3.5ms |

`NolintIndex::build` の `scan_file` は rayon の worker で走るので、samply の `--inclusive apply_with_fixer` には現れません（呼び出し元のフレームが worker のスタックに無い。apply_with_fixer の包含は 1 run あたり 6ms に見えた）。逐次にして測った内訳は read 1.7ms、パース 10.6ms、`extract_range` 0.35ms、**`expand_ranges` 11.0ms** でした。`expand_ranges` は全ノードについて `fset.position` を start と end の 2 回呼んでおり、`Position` はファイル名の `String` を複製して返します。29 ファイルぶんのノード数 × 2 回の確保で、パースと同じだけかかっていました。

変更は `expand_ranges` だけです。start の行と列は `with_position_hinted`（ファイル名を借用で渡す。preorder はほぼソース順なので、行検索に前回の位置をヒントとして渡す。ヒントは答えを変えない）で取り、end の行は start がディレクティブと一致したノードでだけ `line_for` で取ります。どちらも `adjusted=true` で、`//line` の扱いは前と同じです。単体テスト `expand_ranges_matches_position_reference` は、旧実装をそのまま参照として持ち、入れ子のノード、どのノードにも一致しないディレクティブ、行頭以外の列、後続の行をずらす `//line` を含むファイルで、結果が一致することを確かめています。

実測（release ビルド 2 本、go1.27.1、load 3 前後。各バイナリが自分の GUFF_CACHE を持ち 2 回ずつ温めた。ラウンドごとに順序を入れ替え、各バイナリを 3 回続けて走らせて 1 回目を捨てた。instructions は 4 ラウンドで各 8 本、wall は python の perf_counter で 6 ラウンド・各 12 本）。

| warm | main | after |
|---|---:|---:|
| prometheus（instructions） | 1,743〜1,751M | 1,594〜1,597M（−8.6%） |
| buildkit（instructions） | 1,935〜1,940M | 1,833〜1,837M（−5.3%） |
| cluster-api（instructions） | 2,163〜2,166M | 2,058〜2,076M（−4.7%） |
| prometheus（wall 中央値） | 54.39ms | 50.26ms（−7.6%） |
| buildkit（wall 中央値） | 52.48ms | 51.23ms（−2.4%） |
| cluster-api（wall 中央値） | 63.16ms | 62.47ms（−1.1%） |

instructions は全 12 ペアが同じ符号です。`issues+filter` の phase 行は prometheus で 0.02s → 0.01s。cold（空の GUFF_CACHE、buildkit、2 ラウンド）は main 88.47／88.30G、after 88.31／88.19G で、中立からわずかに減です。出力は 3 repo の warm と buildkit の cold で、main とバイト一致しました（prometheus 7,271 B、buildkit 994 B、cluster-api 312,022 B）。

**次の候補**:
- `scan_file` のパース（29 ファイルで 10.6ms CPU、rayon で並列）。`expand_ranges` は AST を要るので、パースは省けません。ただし `COMMENTS_ONLY` が本体まで完全にパースしているかは未確認です。
- `filter_issues_fixing` のパス整形と sort（prometheus で 3.5ms、直列）。中身は未測定です。
- `exclusions.rules` の `source:` が `read_source_line` でファイル全体を行ごとの `String` に割っている（profile で 1 run あたり約 1.5ms CPU。prometheus は godot の `source: "^// ==="`）。

### V9-78 — 表示用の source line を、ファイルを丸ごと行の `String` に割らずに切り出す（**完了 / 2026-12-15。prometheus のキャッシュの効いた run の instructions −1.1%**）

V9-77 の表で「パス整形・sort（`filter_issues_fixing` の残り）3.5ms」とした区間を µs 単位で区切り直しました（prometheus warm、release、4 回）。

| 区間 | 時間 |
|---|---:|
| `PathShortener`（text からの wd 除去） | 45〜60µs |
| severity 付与 | 0µs |
| **`read_source_line`（表示する 56 件）** | **3.3〜3.4ms** |
| `filter_issues_fixing` のパス整形 | 50µs |
| sort | 2〜4µs |

3.5ms のほぼ全部は、パス整形でも sort でもなく、`apply_with_fixer` の最後にある source line の読み込みでした。旧実装は issue のあるファイル（prometheus では約 50 本、合計 2.4MB）を `str::lines` で全行の `Vec<String>` に割ってキャッシュしていました。必要な行は 56 行なのに、確保は約 7 万回です。

変更点は 2 つです。

- キャッシュには、ファイルの中身を `String` 1 本のまま持ちます。読めないファイルは `None` として持ちます。`nth_line` が、`memchr` で必要な行だけを切り出します。`text.lines().nth(idx)` と同じ分割規則に従います。つまり、`\n` の直前の `\r` 1 個だけを落とし、末尾の裸の `\r` は残し、最後の `\n` の後の空文字列は行に数えません。
- 表示用のループの前に、まだキャッシュに無いファイルを rayon で並列に読みます。

非 UTF-8 のファイルは、旧実装と同じく全行が `None` になります。`source:` の除外規則も同じ関数を通るので、同じ効果を受けます。

単体テストは 2 本です。`nth_line_matches_str_lines` は、空文字列、CRLF、末尾の裸の `\r`、多バイト文字を含む 14 形で、範囲外の行まで `str::lines` と一致することを確かめます。`read_source_line_reads_files_like_str_lines` は、CRLF のファイル、非 UTF-8 のファイル、存在しないファイル、`line <= 0` を確かめます。

区間の時間は 3.4ms から 0.75〜0.83ms に下がりました。実測は V9-77 と同じ手順です。release ビルド 2 本、go1.27.1、load 1.8 前後で測りました。各バイナリが自分の GUFF_CACHE を持ち、2 回ずつ温めました。ラウンドごとに順序を入れ替え、各バイナリを 3 回続けて走らせて 1 回目を捨てました。4 ラウンドで各 8 本です。

| warm | main | after |
|---|---:|---:|
| prometheus（instructions 中央値） | 1,554M | 1,537M（−1.1%） |
| buildkit（instructions 中央値） | 1,730M | 1,734M（+0.25%） |
| cluster-api（instructions 中央値） | 1,990M | 1,988M（−0.1%） |
| prometheus（wall 中央値） | 52.09ms | 50.11ms（−3.8%） |

buildkit の +0.25% は、この変更の仕事量では説明できません。buildkit の出力は 5 件で、ファイルは 4 本です。逐次で読む版でも +0.19% でした。memory の「Layered::get の分岐の形で instructions が動く」と同じ種類の、codegen の揺れと見ています。出力は 3 repo とも main とバイト一致しました（7,271 B／994 B／312,022 B）。

**次の候補**: `NolintIndex::build` の `scan_file` のパース（V9-77 参照）。`apply_with_fixer` 全体の 10ms のうち、大半を占めます。

### V9-79 — `//nolint` の索引は、`nolint` を含む関数本体だけをパースする（**完了 / 2026-12-15。キャッシュの効いた run の instructions −5.0〜−9.5%**）

V9-77 で `NolintIndex::build` の `scan_file` のパースが 29 ファイルで 10.6ms と分かっていました。`nolint` を含まないファイルを読み飛ばす前フィルタは既にあり、パースしているのは `nolint` を含むファイルだけです。それでも、そのファイルは丸ごとパースしていました。

一時的なベンチ（prometheus の `nolint` を含む 32 ファイル、1.4MB、release）の内訳は次のとおりです。

| 区間 | 時間 |
|---|---:|
| `COMMENTS_ONLY` のパース | 11.4〜12.6ms |
| うち node id の付番（`stamp_node_ids`） | 約 0.8ms |
| AST の drop | 2.9ms |
| `SKIP_FUNC_BODIES` でのパース＋drop | 4.2ms |

ただし、本体を丸ごと飛ばしてよいファイルは 32 本中 8 本だけでした。残りは本体の中に `nolint` があります。

そこで parser に `parse_file_keeping_bodies` を足しました。`SKIP_FUNC_BODIES` と同じく関数本体を文字単位で飛ばしますが、渡されたファイル内オフセットを含む本体だけは、scanner を `{` の直後に巻き戻して普通にパースします。巻き戻すのは scanner の状態とエラー列だけです。parser の状態は `{` 以降まだ動いていないので、巻き戻しの必要がありません。line table への行の追加は冪等です。本体の中の関数リテラルにも同じ規則が再帰的に効きます。飛ばした本体の `{` と `}` の位置も返します。`if` や `for` のブロック文は関数本体の中にしか現れないので、常に普通にパースします。

`scan_file` は、`nolint` が現れるすべてのオフセットを渡します。`extract_range` も nolintlint の `is_directive` も、コメントの本文にリテラル `nolint` を要求します。そのため、索引が読むコメントは全部パースされます。飛ばした本体のコメントには `nolint` が無いので、範囲にも unknown-linter の集合にも効きません。node id は誰も使わないので、`SKIP_STAMP_NODE_IDS` も付けます。

残る差は `expand_ranges` だけです。これは「ディレクティブの次の行で、同じ列から始まるノード」に範囲を広げます。飛ばした本体の中のノードは、`{` より後ろで、`}` 以前から始まります。範囲の終わりの行を `to` とすると、そのノードに届きうるのは次の 2 つの場合だけです。

- `to+1` が「`{` の行より後ろ」かつ「`}` の行以前」にある。
- `to+1` が `{` の行で、範囲の列が `{` の列より右にある。

どちらかに当たるときは、ファイルを丸ごとパースし直します。たとえば `g(nil) //nolint` の次の行に `g(func() {  y()` があり、`y` がコメントと同じ列にある形です。

ほかに、丸ごとパースへ戻すファイルが 3 種類あります。

- `//line ` か `/*line ` を含むファイル。飛ばした本体の `//line` は登録されず、後ろの位置が全部ずれます（memory の skip-func-bodies-drops-line-directives）。
- 単独の `\r`（後ろが `\n` でないもの）を含むファイル。scanner はコメント本文から `\r` を全部落とすので、`//no\rlint` はソースに `nolint` の並びが無いまま directive になります。
- パースできると分かっていないファイル。飛ばした本体の構文エラーは見えません。丸ごとパースなら失敗して、そのファイルは何も寄与しません。上流の `NolintFilter` も `parser.ParseFile` が失敗したファイルを読み飛ばします。その挙動を変えないためです。
  - 構文エラーがあればパッケージは ill-typed になるので、`ill_typed` が false と分かっているパッケージのファイルだけが速い経路に入ります。
  - issue cache から返した root は、この run で型検査していないので、listing の `ill_typed=false` のままです。そこで cache entry に `ill_typed` を記録し（`CachedEntry.ill_typed`、旧 entry では無し）、hit した root のうち entry が `false` と言っていないものの id を `IssueFilter` 経由で索引に渡します。そのファイルは丸ごとパースします。既存の cache は書き直されるまで丸ごとパースのままで、速くなりません。
  - `ill_typed_files`（ill-typed のファイルで unused 報告を控える規則）は、これまでどおり `Package::ill_typed` だけを見ます。warm run の挙動は変えていません。（**2026-12-15 に修正済み**: entry が `ill_typed: true` を記録している hit root のファイルも `ill_typed_files` に入れる。COMPAT-HARDENING の同日の項）

**同一性**: corpus/cache の全 repo で `nolint` を含む .go ファイル 10,540 本（vendor を含む）について、nolintlint の有効・無効の両方で、`scan_file` の結果（範囲・展開・directive・unknown 操作）を旧実装（丸ごとパース）と比べました。差は 0 件です。同じ比較で、時間は 2.23s から 1.08s になりました（読み込みを含む、逐次）。

**単体テスト**:

- `scan_file_matches_full_parse` は、5 つの形を nolintlint の有効・無効の両方で旧実装と比べます。
  - 本体・トップレベル・入れ子のリテラル・godoc グループのディレクティブ
  - ディレクティブでない形（`// nolint`、`//\tnolint`、`/*nolint*/`、文字列の中）
  - 飛ばしたリテラルのノードが次の行にある形
  - 冷たい本体の中の `//line`
  - 単独の `\r` で書いた directive
  - `package` の上のディレクティブ
- `scan_file_parses_ill_typed_files_in_full` は、ill-typed のファイルを丸ごとパースへ戻すことを確かめます。
- `packages_not_known_to_parse_are_scanned_in_full` は、cache hit で健全性が不明なパッケージのファイルを丸ごとパースすることを確かめます。
- `get_cached_returns_ill_typed`（guff-runner）は、entry に `ill_typed` が残ること、旧形式の entry では `None` になることを確かめます。
- 4 つの guard（再パースの判定、`//line`、単独の `\r`、ill-typed）は、それぞれ外すとテストが落ちることを確かめてあります。
- parser 側には 2 本あります。`keeping_bodies_parses_only_the_kept_ones` は、どの本体を残したか、飛ばした本体の位置、コメントの数、宣言の end 位置が丸ごとパースと一致することを確かめます。`keeping_bodies_does_not_repeat_errors_of_a_kept_body` は、巻き戻した本体の scanner エラーが二重に出ないことを確かめます。

実測は V9-77 と同じ手順です。release ビルド 2 本、go1.27.1、load 2 前後で測りました。各バイナリが自分の GUFF_CACHE を持ち、2 回ずつ温めました。ラウンドごとに順序を入れ替え、各バイナリを 3 回続けて走らせて 1 回目を捨てました。instructions は 4 ラウンドで各 8 本、wall は python の perf_counter で 6 ラウンド・各 12 本です。

| warm | main | after |
|---|---:|---:|
| prometheus（instructions） | 1,524〜1,529M | 1,379〜1,382M（−9.5%） |
| cluster-api（instructions） | 2,009〜2,012M | 1,904〜1,908M（−5.2%） |
| buildkit（instructions） | 1,752〜1,755M | 1,663〜1,667M（−5.0%） |
| prometheus（wall 中央値） | 47.94ms | 43.96ms（−8.3%） |
| cluster-api（wall 中央値） | 62.26ms | 60.63ms（−2.6%） |
| buildkit（wall 中央値） | 50.82ms | 49.88ms（−1.8%） |

両者の範囲は重なりません。after 側は新しい GUFF_CACHE で温めました（entry に `ill_typed` がある状態）。出力は 3 repo とも main とバイト一致しました（7,271 B／312,022 B／994 B）。

**次の候補**: `apply_with_fixer` の残りです。prometheus では `nolint` を含む 29〜32 ファイルの読み込み（約 1.7ms）と、並べ替え・除外（約 1.5ms）が残っています。どちらも、まだ µs 単位で区切り直していません。

### V9-80 — nolint の索引は、cache key の計算で `nolint` が無いと分かったファイルを読み直さない（**完了 / 2026-12-15。nolintlint が有効な repo のキャッシュの効いた run の instructions −8.2〜−8.6%**）

**最初の案は NO-GO でした。** scout の案は、キャッシュ復元の `into_package` で `Package::imports` の key の `String` 確保（prometheus の warm で 18k 件）をやめるものでした。型を変える前に上限を測りました。その箇所で `to_string()` をもう 1 回余分に走らせ（`black_box`）、増えた分を上限とみなしました。増えたのは prometheus +0.18%、cluster-api +0.3%（instructions）だけでした。確保と drop を全部消しても 0.5% に届かないので、`imports` の key 型（参照 246 箇所）は変えていません。

代わりに `apply_with_fixer` を µs 単位で区切りました（prometheus の warm、約 7ms）。

| 区間 | 時間 | 件数（後） |
|---|---:|---:|
| 名前順の sort | 0.25ms | 3,454 |
| cgo（GOCACHE 下の除外） | 0.29ms | 3,454 |
| paths ＋ exclude-text | 0.55ms | 1,763 |
| exclusions.rules | 1.2ms | 165 |
| nolint 索引の構築 | 2.8ms | 165 |
| generated の判定 | 0.59ms | 56 |
| source line | 0.79ms | 56 |

索引が読むファイルを数えると、次のとおりでした（release、warm）。

| repo | 読むファイル | うち `nolint` を含む | バイト数 | 読むだけの時間（並列） |
|---|---:|---:|---:|---:|
| prometheus（nolintlint 無効） | 117 | 29 | 4.0MB | 0.6ms |
| cluster-api（nolintlint 有効） | 929 | 61 | 12.0MB | 4.7ms |
| buildkit（nolintlint 有効） | 904 | 67 | 6.9MB | 4.5ms |

nolintlint が有効なら、root の全ファイルを読む必要があります。nolintlint は、finding の無いファイルの directive についても報告するからです。ただし `scan_file` は、`nolint` を含まないファイルを読んだ直後に捨てます。一方で issue cache の `file_hash` は、cache key を計算するために、同じ run の中で root の全ファイルを既に読んでいます（HUMAN-DECISION #282 のとおり、root の内容は毎回読みます）。

そこで `file_hash` は、hash と一緒に「そのバイト列に `nolint` があるか」を記録します（`file_hashes` の値を `([u8; 32], bool)` にしました）。memmem で探す needle は `scan_file` の前フィルタと同じリテラルです。`IssueCache::read_without_nolint` は、hash 済みで `nolint` を含まないファイルにだけ true を返します。lazy な partition では、`get_cached` の後に root の `compiled_go_files` をこれで分けます。そして `IssueFilter::set_files_without_nolint` で索引に渡します。索引は、渡されたファイルを `scan_file` に回しません。

**同一性**:

- 渡されたファイルについて、`scan_file` は元々 `finder.find(&src)?` で `None` を返していました。読むバイト列が同じなら結果は変わりません。
- `source_stash` が持つのはディスクのバイト列そのものです（listing が読んだ先頭）。
- `--watch` は、編集したファイルの `file_hashes` の項目を `invalidate_paths` で消します。その後は再び hash されるまで false です。
- cache が無効のときは集合が空なので、従来どおり全部読みます。
- `--watch` で formatter の fix が有効なとき、formatter は cache が hash した後のファイルを書き換えます。そのため、その pass では集合を捨てて全部読みます（`watch.rs`）。
- 1 回きりの run で、実行中に root ファイルへ `nolint` を書き足した場合だけ、従来と結果が変わりえます。従来は索引の時点でディスクを読み直していました。今は listing の時点のバイト列で判断します。finding 自体もその時点のスナップショットから出ているので、むしろ揃います。
- hash の後で `nolint` を書き足しても、そのファイルの cache key 自体が古くなっています。key と同じだけ古いので、新しい不整合はありません。

**単体テスト**:

- `read_without_nolint_reports_only_hashed_bytes_without_the_literal`（guff-runner）は 3 点を確かめます。
  - リテラルを含むファイル（directive でも文字列でも）では false。
  - hash していないファイルでは false。
  - `invalidate_paths` の後でも false。
- `files_without_nolint_are_not_read`（guff-lint）は、渡したファイルが読まれないことを確かめます。directive を含むファイルを渡すと、索引に現れません。渡さなければ現れます。nolintlint が有効でも無効でも同じです。skip を外すと、このテストは落ちます。

実測は V9-79 と同じ手順です。release ビルド 2 本、load 2〜2.5 で測りました。各バイナリが自分の GUFF_CACHE を持ち、2 回ずつ温めました。ラウンドごとに順序を入れ替え、各バイナリを 3 回続けて走らせて 1 回目を捨てました。instructions は 3 ラウンドで各 6 本、wall は python の perf_counter で 6 ラウンド・各 12 本です。

| warm | main | after |
|---|---:|---:|
| cluster-api（instructions） | 1,890〜1,894M | 1,735〜1,739M（−8.2%） |
| buildkit（instructions） | 1,686〜1,696M | 1,540〜1,542M（−8.6%） |
| prometheus（instructions） | 1,389〜1,393M | 1,385〜1,387M（−0.3%） |
| cluster-api（wall 中央値） | 59.45ms | 56.30ms（−5.3%） |
| buildkit（wall 中央値） | 49.22ms | 45.45ms（−7.7%） |
| prometheus（wall 中央値） | 43.82ms | 43.81ms（中立） |

prometheus は nolintlint が無効で、元々 117 本しか読んでいなかったので、ほとんど変わりません。出力は 3 repo の warm でバイト一致しました（7,271 B／312,022 B／994 B）。buildkit と cobra の cold でも一致しました（994 B／8,423 B）。

**次の候補**:

- `exclusions.rules`（prometheus 1.2ms）。godot の `source:` ルールは finding ごとに source line を読みます。
- generated の判定（0.59ms）。直列で、56 件のファイルの先頭 16KB を読みます。このファイルは直後の source line の読み込みでも読み直しています。
- nolintlint が無効のとき、索引は basename の一致でも読むファイルを選びます（prometheus では 41 本で足りるところを 117 本）。理由はまだ調べていません。

### V9-81 — exclusions.rules・generated 判定・表示用 source line を並列化し、行を O(1) で切り出す（**完了 / 2026-12-15。キャッシュの効いた run の wall は cluster-api −10.2%、prometheus −3.1%**）

V9-80 の「次の候補」を µs で区切り直しました（release、warm、各 3 回の値はほぼ同じ）。

| 区間 | prometheus | cluster-api | buildkit |
|---|---:|---:|---:|
| exclusions.rules（1 回目） | 1.2ms（1,763→165 件） | 2.6ms（1,848→821） | 0.57ms（4,545→123） |
| うち `source:` のための読み込み | 0.85ms（87 回） | 0.68ms（206 回） | — |
| generated の判定 | 0.65ms（56 件） | 1.2ms（731 件） | 0.06ms |
| source line（先読み込み） | 0.79ms（56 件） | 3.6ms（650 件） | 0.07ms |
| うち先読み後の切り出し | 0.47ms | 3.0ms | — |

cluster-api の source line は、ファイルを読み終えた後の切り出しだけで 3ms かかっていました（1 件 4.6µs）。`nth_line` は毎回ファイル先頭から目的の行まで改行を数えます。そのため、長い test ファイルに finding が集まると重くなります。

**変更**（すべて `crates/guff-lint/src/exclude.rs`）:

- `source_cache` の値を `SourceText`（本文＋行頭オフセット表）にしました。表は読み込み時に 1 回だけ作り、行は O(1) で切り出します。`str::lines` と同じ規則です。末尾に改行の無い最終行は `\r` を残します。
- `drop_excluded_by_rules`: issue ごとの判定は互いに独立なので、rayon で 2 段に分けました。
  - 1 段目では、issue ごとに「`source:` 以外が一致する最初の rule」の位置を求めます。それより前の rule は一致しえません。
  - その rule に `source:` があるなら、直列の `any` はそこでそのファイルを読みます。そこで、該当するファイルだけを並列に先読みします。
  - 2 段目では、その rule から先を評価します。
- generated の判定は、重複を除いたファイルの先頭 16KB を並列に読みます。どのファイルを unreadable として警告するかは、従来どおり issue の順で決めます。

**読むファイルの集合は変えていません。** 先読みしたファイルは `source_cache` に入ります。表示用の source line は `--fix` がファイルを書き換えた後にこの cache から読むので、余計なファイルを先読みすると修正前の行が出てしまいます。この理由で次の 2 つを守っています。

- `source:` 用の先読みは、直列のループが実際に読むファイルだけにしています。
- generated の判定（fixer より前）は `source_cache` を使いません。

単体テストは次の 2 つです。

- `exclusion_rules_read_only_the_files_a_source_condition_reaches`: 前の rule が path で除外した issue のファイルや、linter が一致しない issue のファイルは cache に入りません。先読みを全 issue に広げると、このテストは落ちます（確認済み）。
- `nth_line_matches_str_lines`: `SourceText::line` も `str::lines().nth` と突き合わせます。`"a\r"`・`"a\nb\r"` などの例を足しました。

**実測**（release 2 本。各バイナリが自分の GUFF_CACHE を持ち、2 回ずつ温めました。ラウンドごとに順序を入れ替え、各バイナリを 4 回続けて走らせて 1 回目を捨てました。load 2.4〜4）:

| warm | main | after |
|---|---:|---:|
| cluster-api（wall 中央値） | 57.10ms | 51.26ms（−10.2%） |
| prometheus（wall 中央値） | 44.49ms | 43.13ms（−3.1%） |
| buildkit（wall 中央値） | 46.75ms | 46.69ms（中立） |
| instructions | — | +0.27%／+0.41%／+0.66% |

並列化の変更なので、仕事量（instructions）は減りません。rayon の分配のぶん少し増えます。区間ごとの値は次のとおりです。

- cluster-api: 7.4ms → 2.4ms（rules 1.0ms、generated 0.55ms、source line 0.85ms）
- prometheus: 2.6ms → 1.25ms

**出力の同一性**: warm の 7 repo（prometheus、cluster-api、buildkit、controller-runtime、fiber、nats-server、cobra）で、stdout と stderr がバイト一致しました。prometheus の cold も一致しました。

syncthing だけは実行ごとに 2 通りの出力が出ました。main のバイナリも同じ 2 通りを返すので、既存の非決定性です。同じ文言の `directive //nolint:errcheck is unused` が多数あり、既定の `max-same-issues: 3` でどの 3 件が残るかが実行ごとに変わります。nolintlint の finding の順序が決まっていないのが原因と思われますが、まだ調べていません。

**次の候補**:

- syncthing の nolintlint の順序（互換の欠陥。P3）→ 2026-12-15 に修正（COMPAT-HARDENING 同日の項）。
- nolintlint が無効のとき、索引が basename の一致で余分に読む 76 本（V9-80 の残り）→ 2026-12-15 に測って NO-GO（V9-82）。

### V9-82 — nolint 索引の basename 一致による余分な選択を絞る（**NO-GO / 2026-12-15。余分に選ばれたファイルは既に読まれていない**）

nolintlint が無効なとき、索引は issue のパスのフルパスか basename に一致するファイルを選びます（`issue_path_keys`／`path_is_needed`）。prometheus では 41 本で足りるところを 117 本選んでいます。これを絞る前に、選ばれたファイルのうち実際に `scan_file` に回る本数を数えました。一時的な計測コードを入れた release で測りました。

| repo | 選択 | 読む（`without_nolint` 以外） | うち basename 一致だけで選ばれたもの |
|---|---:|---:|---:|
| prometheus（warm／cold） | 117 | 29 | 0 |
| cluster-api（warm） | 929 | 61 | 0 |
| buildkit（warm） | 904 | 67 | 0 |
| gin（warm／cold） | 92 | 7 | 0 |
| cobra（warm） | 35 | 2 | 0 |
| prometheus（`--no-cache`） | 117 | 117 | 42 |
| gin（`--no-cache`） | 92 | 92 | 0 |

余分な 76 本はどれも `nolint` を含まないファイルです。V9-80 以降、こうしたファイルは issue cache の hash（cold でも cache への書き込みのために計算されます）で分かるので、読まれません。残る仕事は、パスの hash 照合とスロットの登録だけです。実際に読まれるのは `--no-cache` のときだけで、prometheus で 42 本、約 1.4MB を並列に読みます（V9-80 の表から 0.2ms 程度）。秒単位の run に対して 0.01% 未満です。**作りません。** `resolve_key` の「一意なら basename」とずれる危険もなくなります。

この項で、V9-80 と V9-81 の「次の候補」は尽きました。キャッシュの効いた run をさらに縮めるなら、`apply_with_fixer` の外側をプロファイルし直してください（DEVELOPMENT §9.4）。

### V9-83 — format check が読んだバイト列を source stash に渡し、issue cache の鍵を再読み込みなしで作る（**完了 / 2026-12-15。formatter を有効にした repo のキャッシュの効いた run で wall −1.7〜−7.2%、instructions −2.6〜−9.4%**）

V9-82 の続きとして、`apply_with_fixer` の外側をプロファイルし直しました。warm の prometheus を 40 回まとめて samply で記録し、threadCPUDelta で重み付けしました。CPU の自己時間の上位は `__open` 24% と `stat` 19% です。呼び出し元を辿ると、次のとおりでした。

- `stat` の約 18% は graph key です。依存と標準ライブラリを含む 1,626 package の全ファイルを stat します。
- open/read は次の 3 か所です。
  - format check の読み込み（`check_file_multi`）：9%
  - issue cache の `self_hash`：7%
  - rayon worker 上の読み込み：7%

stderr の行に到着時刻を付けて区間を並べました（python で stderr を読み、`perf_counter` で印を付けます。phase 行の `{:.2}s` は warm では 0.00〜0.01 にしかならないので、この方法で測ります）。

| 時刻（ms） | 区間 |
|---:|---|
| 5.1 | startup |
| 10〜20.8 | format check（711 ファイル、11.2MiB。load_graph と並行） |
| 18.7 | load_graph 終了 |
| 18.8〜29.0 | dep-hash registry の鍵（graph key の stat）：10ms |
| 29.0〜36.2 | cache setup+partition：7ms。うち root の `self_hash` が 711 ファイルを読み直す |
| 36.2〜41.6 | issues+filter |
| 42.6 | 終了 |

format check は、`self_hash` が読むのと同じ root のファイルを、10ms 以上前に読み終えています。cache が効いた run では listing も cache から復元されるので、source stash は空のままでした。

**変更**:

- `guff_fmt::RunnerOptions::on_read`（`fn(PathBuf, Vec<u8>)`）を足しました。`check_file_multi` は読み終えた各ファイルのバイト列をここに渡します。generated や build constraint で外したファイルも渡します。名前だけで外したファイル（exclude、`run.tests: false` の test）は読まないので、渡しません。
- `guff run` は、これを `source_stash::offer` へ渡します。
  - パスは論理 cwd（`guff_build::getwd`）に join し、clean します。format check は `./x/y.go` の形で、listing の `compiled_go_files` は go list 形式の絶対パスだからです。最初の試作はこの変換を忘れて、711 件すべてを外していました。
  - `offer` は listing の `put` を上書きしません（listing が分類したバイト列が優先です）。
  - `release` の後に来た offer は捨てます（`RELEASED`）。こうしないと analyze（peak RSS の区間）まで残ります。
  - stash の scope は、format check のスレッドを起動する前に `run_and_write_inner` で入ります。
- `IssueCache::file_hash` は `source_stash::peek_for_key` を使うようにしました。stash のバイト列があればそれを hash し、無ければ従来どおりディスクを読みます。最初の `peek_for_key` で stash は offer を締め切ります（次の `Scope::enter` まで。listing の `put` は締め切りません）。そのため、鍵が見た stash の中身は、型検査が `source_stash::read` で受け取るものと同じです。
  - 締め切りが無いと、次の競合が起きます（セルフレビューの指摘）。①format check が V1 を読む。②ユーザーが V2 を保存する。③`file_hash` がディスクの V2 を hash する。④format check が V1 を offer する。⑤miss した root の型検査が V1 を受け取る。V1 の findings が V2 の鍵で保存され、以後 V2 の run のたびに古い findings が出ます。締め切った後は、鍵と型検査がそれぞれディスクを読みます。型検査は鍵と同じか新しいバイト列を見るので、ずれても次の run で miss して直ります（offer を入れる前と同じです）。
  - 2 版目では、ディスクから読んだバイト列を `file_hash` が stash に入れていました。formatter の無い repo（kratos）で warm の instructions が +0.55% 増えたので、締め切り方式に替えました（+/−0.05% で中立）。
- `..` を含むパスは offer しません。読み込みは `..` を物理的に、join は字句的に解くので、cwd が symlink の下だと別のファイルを指しうるためです。
- `put` も `release` の後は受け付けないようにしました。外側の scope が `ACTIVE` を run の最後まで保つので、release 後の put が analyze まで残りうるからです。
- **`peek` はクロージャをロックの外で呼ぶようにしました**（stash の中身は `Arc<Vec<u8>>`）。最初の版は wall が +6% 悪化しました。cache setup の並列 hash が、プロセス全体で 1 つの mutex の下で 11MB を blake3 にかけて直列化していたためです（7.3ms → 9.2ms）。`take` は `Arc::try_unwrap` で取り出し、同時に peek 中のときだけ複製します。

**実測**（release 2 本。各バイナリが自分の GUFF_CACHE を持ち、3 回温めました。ラウンドごとに順序を入れ替え、各バイナリを 4 回続けて走らせて 1 回目を捨てました。load 2〜2.7）:

| warm | main wall | after wall | Δwall | Δinstructions |
|---|---:|---:|---:|---:|
| prometheus | 44.75ms | 43.14ms | −3.6% | −7.4% |
| cluster-api | 53.26ms | 49.90ms | −6.3% | −8.3% |
| buildkit | 48.78ms | 45.27ms | −7.2% | −9.4% |
| controller-runtime | 30.34ms | 29.34ms | −3.3% | −5.6% |
| cobra | 16.43ms | 16.15ms | −1.7% | −2.6% |
| kratos（formatter 無し） | 45.62ms | 45.85ms | +0.5%（揺れ） | −0.05% |

- cold（prometheus `--no-cache`、交互に 3 回）は中立でした。wall は main 1.41〜1.42s／after 1.39〜1.42s、peak RSS は 1,214〜1,217MiB／1,202〜1,245MiB、instructions は 67.44〜67.57G／67.33〜67.48G です。
- formatter を有効にしていない repo（kratos）では offer が無いので、中立でした。

**出力の同一性**: 9 repo（prometheus、cluster-api、buildkit、controller-runtime、fiber、nats-server、cobra、syncthing、kratos）の cold・warm・warm2 で、stdout と stderr がバイト一致しました。syncthing は #312 以降、決定的になっています。prometheus で `tsdb/head.go` を 1 行編集した直後の run も一致しました。cache の鍵も変わっていません。同じ GUFF_CACHE を main→new→new→main の順で回すと、registry の鍵は同じで、どの run も 118 hits でした。

単体テストは次の 2 つです。

- `source_stash` のテスト: offer が listing の put を上書きしないこと、`peek_for_key` がそれ以前の put／offer を見て以後の offer だけを締め切ること、release 後の offer と put を捨てること、新しい scope でまた受け付けること、peek 中の take が詰まらないこと。
- `multi_check_hands_every_read_file_to_on_read`: cold でも cache hit でも、generated・build tag で外したファイルを含めて渡し、名前で外した test は渡さないこと。

事前レビューで、入れ子の `Scope::enter` が `RELEASED` と `OFFERS_CLOSED` を解除していたことが分かりました。同じプロセスで並列に走るテストや、鍵を作った後の別の load で scope に入ると、まだ走っている format スレッドが鍵より古いバイト列を offer できてしまいます。そこで、store を開け直すのは外側の scope（他に生きている scope が無いとき）だけにしました。入れ子の scope は disk を読みます。CLI の 1 回の run と watch の各 pass は外側の scope から始まるので、挙動は変わりません。

**次の候補**:

- dep-hash registry の鍵（graph key）の stat、10ms。依存の全ファイルの size+mtime を毎回 stat します。代替の syscall は V9-69 で NO-GO でした。module cache と GOROOT のファイルを不変とみなして stat を省く案は、キャッシュの意味論の変更です。#282（root の size+mtime）と同じく、オーナーの判断が要ります。
- startup 前の約 4ms（`guff version` 単体で 3.7ms）。→ 2026-12-16 に V9-84 で約 0.5〜1ms を回収。

### V9-84 — `--watch` にしか使わない CoreFoundation／CoreServices を delay-init にする（**完了 / 2026-12-16。`guff version` の wall −9.6%、キャッシュの効いた run の wall −1.5〜−4.3%**）

V9-83 の「次の候補」にあった startup の約 4ms を切り分けました。空の Rust バイナリ（`println!` だけ）と `guff version` を比べると、次のとおりでした。

| バイナリ | wall の中央値 | instructions |
|---|---:|---:|
| 空の Rust バイナリ | 1.83ms | 14.8M |
| 同じものに CoreFoundation＋CoreServices をリンク | 2.60ms | 26.4M |
| 同じものに 2 つを `-delay_framework` でリンク | 2.14ms | 23.3M |
| `guff version`（main） | 3.35ms | 37.9M |

- exec とリンクを除いた差のうち 0.75ms・11.5M 命令は、2 つの framework の読み込みと初期化です。
- `nm -um` で見ると、2 つから引いている 30 シンボルは、どれも fsevent-sys（notify の FSEvents backend）のものです。使うのは `--watch` だけです。
- 残りの約 11M 命令は 27MB のバイナリの bind・rebase と std の初期化です。今回は触りません。

**変更**: `crates/guff-lint/build.rs` は、macOS で `cc` による試しのリンクが `-Wl,-delay_framework,…` を受け付けたときだけ、bin に 2 つの `-delay_framework` を渡します。

- dyld は、framework に最初に呼び出しが入ったときに初期化子を走らせます。load command は残るので、`--watch` の動作は変わりません。
- 古い Apple の ld はこのフラグを知りません。そこで probe に失敗したら何も足さず、従来のリンクにします。
- probe は既定の `cc` で試します。`RUSTC_LINKER`（lld や zig のラッパーなど）が設定されているときは、実際に走る linker を試せないので付けません。`RUSTC_LINKER`・`CC`・`DEVELOPER_DIR`・`SDKROOT` が変わったら build script を走らせ直し、古い probe 結果が残らないようにしています。
- `LC_LOAD_DYLIB` の delay-init は、timestamp 欄の marker と flags で表されます。この flag を知らない古い dyld は、名前の offset を読んで、従来どおり即座に読み込むはずです（macOS 26 以前の実機では未確認です）。
- `otool -l target/release/guff` で、2 つに `options delay-init` が付いていることを確認しました。

**実測**（release 2 本。各バイナリが自分の GUFF_CACHE を持ち、3 回温めました。8 ラウンドで順序を入れ替え、各バイナリを 4 回続けて走らせて 1 回目を捨てました。load 1.9〜3.7）:

| | main wall | after wall | Δwall | Δinstructions |
|---|---:|---:|---:|---:|
| `guff version` | 5.41ms | 4.90ms | −9.6% | −7.6% |
| cobra（warm） | 16.16ms | 15.47ms | −4.3% | −1.8% |
| controller-runtime（warm） | 29.13ms | 28.29ms | −2.9% | −0.4% |
| prometheus（warm） | 42.70ms | 41.72ms | −2.3% | −0.03% |
| cluster-api（warm） | 49.48ms | 48.74ms | −1.5% | −0.3% |

- 削れる命令は 1 run あたり約 3M です。wall では 0.5〜1ms で、初期化子の命令数以上に効きます（framework の page fault と、objc・CF の runtime の起動が消えるためです）。
- 出力の同一性: cobra、prometheus、kratos の cold→warm の stdout と stderr（秒数を除く）がバイト一致しました。
- `--watch` は、ファイルを書き換えると pass #2 が走ることを確認しました（FSEvents の呼び出しで framework が初期化されます）。
- そのとき、表示される source 行が古い内容のまま（`a = 1` を `b = 2` に替えても `a = 1`）でした。main のバイナリでも同じなので、この変更とは別の既存の欠陥です（未修正）。

**次の候補**: 残る startup の約 1ms（空の Rust バイナリとの差の残り約 11M 命令）は、バイナリの大きさに比例する bind・rebase が主な候補です。測ってから判断してください。→ 2026-12-16 に V9-85 で切り分け、rebase 分を回収。

### V9-85 — arm64 の macOS バイナリを chained fixups でリンクする（**完了 / 2026-12-16。`guff version` の instructions −10%・wall −0.12ms、キャッシュの効いた run の instructions −0.4〜−1.7%**）

V9-84 の「次の候補」（startup に残る約 1ms）を、`main` の手前に早期 return を差した一時ビルドで段階ごとに測りました（instructions は 10 回の中央値。1 回目は捨てています）。

| 段階 | instructions | 空の Rust との差 |
|---|---:|---:|
| 空の Rust バイナリ（`println!` だけ） | 14.9M | — |
| guff：`main` に入った直後に return | 32.3M | +17.4M |
| ＋ rayon の global pool（4 スレッド）を作る | 33.3M | +18.4M |
| ＋ clap の parse | 34.1M | +19.2M |
| `guff version` | 33.9M | +19.0M |

`main` より前の 17.4M を、次のように分けました。

- **CoreFoundation／CoreServices の読み込み（約 8.3M、0.28ms）**: C の空プログラムに 2 つを delay-init でリンクすると 10.9M → 19.3M になります。`DYLD_PRINT_LIBRARIES` で数えると、読み込まれる image は空の Rust の 83 個に対して guff は 1014 個でした。delay-init で止まるのは初期化子だけで、依存の image（Foundation、libicucore など約 930 個）の読み込みと bind は残ります。
- **rebase（約 3.5M、0.12ms）**: rustc の aarch64-apple-darwin は最小 OS を 11.0 にします。Apple の ld が chained fixups を既定にするのは 12.0 からなので、guff は旧式の rebase/bind（`LC_DYLD_INFO_ONLY`）でリンクされていました。dyld は `main` の前に `__DATA_CONST`（670KB）のポインタを全部書き換え、触ったページをすべて dirty にします。
- 残りの約 5.6M は、27MB のバイナリの page fault、libiconv、Rust std の初期化です。初期化子は guff 自身の 2 個だけでした（`DYLD_PRINT_INITIALIZERS`）。

**変更**: `crates/guff-lint/build.rs` は、aarch64 の macOS で `cc` による試しのリンク（`-arch arm64 -mmacosx-version-min=11.0 -Wl,-fixup_chains`）が通ったときだけ、bin に `-Wl,-fixup_chains` を渡します。

- chained fixups を読む dyld は macOS 11 からです（[bitcoin/bitcoin#27676](https://github.com/bitcoin/bitcoin/pull/27676) は、このフラグのために最小 OS を 11.0 に上げています）。arm64 の Mac はすべて 11 以降なので、配布物が起動しなくなる OS はありません。
- x86_64 には付けません。最小 OS は 10.12 で、そこの dyld は chained fixups を読めません。しかも ld は `-mmacosx-version-min=10.12 -Wl,-fixup_chains` を警告なしで受け付けるので、黙って起動しないバイナリができます（手元で確認しました）。
- probe と `RUSTC_LINKER` の扱いは V9-84 と同じです（古い ld やカスタム linker のときは付けません）。2 つの probe は `probe_link` にまとめました。
- `otool -l target/release/guff` で `LC_DYLD_CHAINED_FIXUPS` が出ること、CoreFoundation／CoreServices の `options delay-init` が残っていることを確認しました。

**実測**（release 2 本。違いはこのフラグだけ。各バイナリが自分の GUFF_CACHE を持ち、3 回温めました。8 ラウンドで順序を入れ替え、各バイナリを 4 回続けて走らせて 1 回目を捨てました。load 2.5〜4.5）:

| | before | after | Δwall | Δinstructions |
|---|---:|---:|---:|---:|
| `guff version` | 2.89ms | 2.77ms | −4.1% | −8.5%（33.8M → 31.0M） |
| `main` 直後に return | 2.85ms | 2.71ms | −5.0% | −10.9%（32.3M → 28.8M） |
| cobra（warm） | 16.64ms | 16.38ms | −1.5% | −1.7%（−2.7M） |
| controller-runtime（warm） | 29.58ms | 29.59ms | ±0% | −0.4%（−3.4M） |
| cluster-api（warm） | 51.37ms | 51.20ms | −0.3% | −0.5%（−7.3M） |

- page reclaims は 407 → 323 です。
- warm の run で wall が動かないのは、run が後から `__DATA_CONST` の多くのページに触れるからです（そのときにページ単位で fixup されます）。instructions は一貫して減ります。
- 出力の同一性: cobra、controller-runtime、cluster-api の warm で、stdout、stderr（秒数を除く）、終了コードがバイト一致しました。

**次の候補**:

- startup で最も大きいのは CoreFoundation／CoreServices の image 読み込み（約 8.3M、0.28ms）です。load command から外すには、`--watch` の FSEvents を `dlopen` で引く自前の watcher（notify の `Watcher` trait を実装し、`notify-debouncer-mini` の `new_debouncer_opt` に渡す）が要ります。notify の kqueue backend は CoreServices を外せますが、ファイルごとに fd を取るので大きな repo では既定の ulimit（256）にかかります。なお `default-features = false` は効きません。notify-debouncer-mini が notify を既定 feature 付きで引くので、fsevent-sys が残ります。
- rayon の global pool を `run` の前に作る分（約 1M、0.09ms）は `guff version` にしか効かないので、手を付けていません。

### V9-86 — format check の結果を 1 ファイルの pack から引き、native list の鍵の walk を並列にする（**完了 / 2026-12-17。formatter を有効にした大きい repo のキャッシュの効いた run で wall −9%、instructions −10〜−13%**）

warm の cluster-api を 40 回まとめて samply で記録し、threadCPUDelta で重み付けしました。CPU の自己時間の上位は `__open` 23%、`stat` 14% です。`open` の呼び出し元は次の 2 つでした。

- format check のソースの読み込み（`check_file_multi`）。
- rayon worker 上のインライン化された `fs::read`。

後者は呼び出し元が見えません（V9-77）。そこで「仕事を倍にする」（V9-80）で測りました。`check_src_multi` の `get_multi` を `black_box` で 2 回呼ぶと、cluster-api で wall +9.2%、instructions +12.1% でした（prometheus は +6.6%／+10.2%）。V9-67 で formatter ごとの record を 1 ソースにつき 1 つにまとめましたが、warm run は今もソースファイル 1 本につきキャッシュファイルを 1 本 open しています（cluster-api で 904 本）。macOS の warm run は、ほぼ `open` の数で決まります。

stderr の到着時刻で区間を並べると、native list の鍵（`walk_go_names`）が main スレッドで逐次に 7.6ms かかっていました。listing はこの鍵を待ちます。ただし、これだけを並列にしても end-to-end は −1.2ms にしかなりません（buildkit は ±0、instructions +3.3%）。listing が早く終わると issue cache の鍵が format check の読み込みより先に走り、stash（V9-83）に無いファイルを自分で読み直すからです。I/O の総量を減らさない限り、区間を詰めても後ろで相殺されます。

**変更**:

- `FormatCheckPack`（`crates/guff-fmt/src/fmt_cache.rs`）を足しました。formatter の組（名前・options・順序）と cwd ごとに 1 ファイルで、`fmt_check/v2/pack/<sha256>` に置きます。中身は、各ソースの content hash と各 formatter の結果（per-file record と同じ `OK`／`LINES`）です。
  - `check_files_multi` は、run の最初に pack を 1 回読みます。pack に無いソースは、これまでどおり per-file record を引くか、format します。
  - pack に無いソースがあった run だけが、最後に pack を書き直します（tmp + rename）。
  - pack は per-file record の索引で、置き換えではありません。per-file record は今までどおり書きます。
  - 使わなかった entry は、pack の大半を占めるまでは残します。同じ cwd で別の部分集合を lint する run が、互いの entry を消し合わないためです。大半を占めたら、使った entry だけに切り詰めます。上限は「使った数の 2 倍 + 64」です。
  - 同じ cwd で小さな部分集合（`./pkg/a/...`）と `./...` を交互に走らせると、部分集合の run が pack を刈り込みます。直後の `./...` は per-file record に落ちて pack を書き直すので、速くならないのはその 1 回だけです。結果は変わりません。
  - 鍵に cwd を入れたのは、同じ `GUFF_CACHE` と同じ formatter 設定を持つ別の repo が、互いの entry を刈り合わないためです。結果は従来の record と同じく、パスに依らず content hash で引きます。
- `walk_go_names`（`crates/guff-packages/src/native_cache.rs`）は、サブディレクトリを rayon で並列に辿ります。呼び出し元が名前を sort・dedup するので、鍵は変わりません。main が書いた native list cache に新しいバイナリが hit することで確かめました。

**実測**（release 2 本。各バイナリが自分の GUFF_CACHE を持ち、3 回温めました。8 ラウンドで順序を入れ替え、各バイナリを 4 回続けて走らせて 1 回目を捨てました。中央値です。load 1.8〜3.2）:

| | main | after | Δwall | Δinstructions |
|---|---:|---:|---:|---:|
| cluster-api（gci+gofmt+goimports） | 49.43ms | 44.97ms | −9.0% | −11.6%（1594M → 1409M） |
| prometheus（gofumpt+goimports） | 42.27ms | 38.47ms | −9.0% | −10.3% |
| buildkit（gofmt+goimports） | 44.37ms | 40.32ms | −9.1% | −12.8% |
| controller-runtime | 28.69ms | 27.98ms | −2.5% | −7.5% |
| cobra | 14.95ms | 14.76ms | −1.3% | −4.0% |

2 つの変更を分けて測りました（pack だけ → pack + 並列 walk）。並列 walk の上乗せは、cluster-api で wall −3.2%、prometheus で −6.0%、buildkit で −1.3% でした。instructions は +0.2〜0.5% です。pack が format check の open を減らしたので、listing を早めても読み直しで相殺されなくなりました。kubernetes（formatter 無し、wall 633ms）は、並列 walk だけで ±0% でした。
cold（空の GUFF_CACHE、buildkit、1 回ずつ）は main 89.75G、after 89.36G で中立でした（pack の書き出しは 1 回だけです）。

**出力の同一性**: 上の 5 repo の warm で、stdout（312,022 B／7,271 B／994 B／60,490 B／8,423 B）、秒数を除いた stderr、終了コードが main とバイト一致しました。単体テスト `pack_roundtrip_rewrite_and_prune` は、組・順序・options ごとの分離、hit だけの run が書き直さないこと、刈り込み、壊れた pack を空として読むことを固定します。`multi_check_warm_run_serves_every_formatter_from_one_record` は、per-file record を全部消しても pack だけで warm run が答えることを固定します。

**次の候補**:

- warm の cluster-api の critical path は、まだ次のとおりです（stderr の到着時刻、main）。
  - load_graph 終了（約 19ms。pack 後はさらに前倒し）
  - dep-hash registry の鍵、1,701 package の全ファイルの stat（約 9ms）
  - cache setup+partition（約 6ms）
  - issues+filter（約 7ms）
- native list cache の JSON（3.7MB）の parse は 2.3ms で、main スレッドで逐次に走ります。
- issue cache の entry も root package ごとに 1 本 open します（cluster-api で 174 本）。pack と同じ手が使えますが、件数は format check の 1/5 です。

### V9-87 — issue cache の entry を root ごとの 1 ファイルではなく pack 1 本から引く（**完了 / 2026-12-17。キャッシュの効いた run で instructions −1.8〜−3.6%、wall −0.1〜−1.9%**）

V9-86 の「次の候補」の 3 つ目です。warm run は root package ごとに issue cache の entry（`issues/<xx>/<action id>.json`）を 1 本 open します（cluster-api で 174 本）。

**上限**（V9-80 の「仕事を倍にする」）: `get_cached` の read と JSON parse を `black_box` で 2 回にしたところ、instructions は cluster-api +3.1%、prometheus +3.5%。wall（python の perf_counter、交互 8 ラウンド、各 4 連続で 1 回目を捨てる）は +2.1%／+1.8%、buildkit +4.7% でした。1% を超えたので GO にしました。

**変更**（`crates/guff-runner/src/cache.rs`）:

- `IssuePack` を足しました。salt と cwd ごとに 1 ファイルで、`issues/pack/<sha256>` に置きます。中身は action id ごとの entry の JSON バイト列そのものです（`IPACK 1`、`<id> <len>` の行と本体、最後に `END`）。hit は per-file entry と同じバイト列を parse するので、`ill_typed` を含めて復元内容は変わりません。
- `get_cached` は、最初の呼び出しで pack を 1 回読みます。pack に無い entry だけ、従来どおり per-file entry を読みます。
- `put` は従来どおり per-file entry を書き、run が使った entry として記録します。
- `run_linters_on_graph` は analyze の後に `finish_pack` を呼びます。pack に無い entry を使った run だけが pack を書き直します（tmp + rename）。刈り込みは V9-86 と同じで、使わなかった entry が「使った数の 2 倍 + 64」を超えたら、使った entry だけに切り詰めます。
- pack は索引で、置き換えではありません。per-file entry が消えても pack だけで答えられます。逆に pack が壊れていれば空として読み、per-file entry に落ちます。
- `IssueCache::get`（fset で位置を引き直す runner 側の経路）は pack を見ません。そこを通るのは lazy partition で miss した root だけだからです。

**実測**（release 2 本、各バイナリが自分の GUFF_CACHE を持つ。V9-86 と同じ手順）:

| | Δwall（交互 8 ラウンド） | Δinstructions（交互 4 ラウンド） |
|---|---:|---:|
| cluster-api | −1.2%（42.78 → 42.28ms） | −2.3%（1440M → 1406M） |
| prometheus | −0.1% | −1.8% |
| buildkit | −1.9% | −3.6% |
| controller-runtime | −1.4% | −2.4% |
| cobra | −0.3% | — |

上限（+2〜5%）より効果が小さいのは、entry の JSON parse が残るからです。cluster-api の pack は 1.0MB で、174 本の per-file entry の合計（1,008,438 B）とほぼ同じです。cold（buildkit、空の GUFF_CACHE、交互 2 回ずつ）は 87.7G／88.3G 対 88.6G／88.4G で、ノイズ（±0.5%）の範囲でした。

**出力の同一性**: cluster-api／prometheus／buildkit／controller-runtime／cobra の warm で、stdout、秒数を除いた stderr、終了コードが main とバイト一致しました。hit だけの run は pack を書き直しません（mtime で確認）。単体テスト `issue_pack_answers_rewrites_and_prunes` は、次の 6 点を固定します。per-file entry を消しても pack だけで答えること（`ill_typed` を含む）、hit だけの run は書き直さないこと、欠けた entry は file から読んで pack に足すこと、刈り込み、pack の中の parse できない entry は file から読んで差し替えること、壊れた pack（途中で切れたもの・長さが合わないもの・`END` の後ろにバイトがあるもの）を空として読むこと。

**測るときの注意**: corpus/cache は symlink です。シェルで `cd` した run（`$PWD` が論理パス）と、python の `subprocess.run(cwd=…)` の run（`$PWD` を引き継がないので物理パス）では、package のファイルパスが違います。そのため action id も別になり、片方で温めたキャッシュにもう片方は全 root で miss します（listing も `go list` に落ちます）。A/B の warm は、同じ起動方法で温めてから測ります。pack の鍵は物理の cwd なので、両方の entry が 1 つの pack に入ります（刈り込みの上限の内側に収まります）。

**次の候補**: entry の JSON parse（cluster-api で 1MB）は残っています。診断の多い repo でしか効きません。critical path の残り（dep-hash の graph key の stat 約 9ms、native list の JSON parse 2.3ms）は V9-86 に書いたとおりです。

### V9-88 — native list cache の parse と復元を package ごとに並列にする（**NO-GO / 2026-12-17。try_load は −2.8ms だが wall は ±1%、instructions +1.0〜1.6%**）

V9-86 の「次の候補」にあった、native list cache（cluster-api で 3.7MB）の parse です。

**上限**（V9-80 の「仕事を倍にする」）: `try_load` の `from_slice` と `into_driver_response` を `black_box` で 2 回走らせました。結果は次のとおりで、GO と判断して着手しました。

| | Δwall | Δinstructions |
|---|---:|---:|
| cluster-api | +8.2%（44.05 → 47.65ms） | +6.0% |
| prometheus | +11%（38.25 → 42.44ms） | +6.6% |
| cobra | ±0 | ±0 |

**試したこと**:

外側の文書は `packages` を `&RawValue` のまま読み、各 package の parse と `into_package` を rayon に載せました。

1. **stub を `OnceLock` で共有し、package ごとに `par_iter` する。** 区間は 5.2ms → 3.8ms でしたが、タスクの CPU 合計は 12〜17ms（逐次の 3 倍）でした。deps の `Arc<str>` clone（約 37 万回）が、共有された約 1.7k 個の参照カウントを 4 スレッドで取り合っています（memory: contention-invisible-to-instructions-retired）。
2. **parse だけを並列にし、`into_package` は逐次にする。** parse は 0.65ms に縮みましたが、変換が逐次 3.0ms で残りました。warm の復元の大半は parse ではなく、この Arc clone と HashMap の構築です。
3. **連続したチャンク（スレッド数 × 1〜3）ごとに `dep_names` の Arc 表と stub を別に持たせる。** 競合が消え、`try_load` 全体は 6.3ms → 3.3〜3.6ms になりました（外側の RawValue の走査に 1.1ms が残ります）。

**end-to-end**（release 2 本。各バイナリが自分の GUFF_CACHE を持ちます。交互 5〜6 ラウンド、各 3 連続で 1 回目を捨てた中央値です）:

| | Δwall | Δinstructions |
|---|---:|---:|
| cluster-api | −0.7%（44.04 → 43.71ms） | +1.4% |
| prometheus | −0.3% | +1.6% |
| buildkit | −0.9% | +1.0% |

**なぜ効かないか**（stderr の到着時刻。cluster-api、5 回の中央値）:

- load_graph の終了は 19.2ms → 18.3ms で、約 1ms 早まりました。
- 次の dep-hash registry の鍵（graph key の stat）の終了は 27.5ms → 27.2ms で、ほとんど変わりません。stat の区間が 8.3ms → 8.9ms に延びています。
- format check の read+filter の CPU 合計は 20ms → 29ms に増えました。load_graph が早く終わった分だけ、graph key の stat と format check の読み込みが重なっています。

V9-86 の「I/O の総量を減らさない限り、区間を詰めても後ろで相殺される」と同じ形です。仕事を足すと全体が遅れますが、CPU の区間を詰めても、後ろの I/O 区間が format check の I/O と重なるだけで、終了時刻は変わりません。warm の critical path は CPU ではなく、`open`／`stat` の本数で決まっています。

**次の候補（上限を測りました。オーナーの判断待ちです）**: graph key の stat のうち、`$GOMODCACHE` と GOROOT のファイルを stat しない案です。試作では、パスがこの 2 つの prefix で始まるファイルを stat せず、パスだけを hash しました（パスには module の `@version` が入ります。GOROOT の版は、実装するなら toolchain の hash で鍵に入れます）。

| | Δwall | Δinstructions |
|---|---:|---:|
| cluster-api | −7.5%（44.07 → 40.76ms） | −7.4% |
| prometheus | −14.6%（38.11 → 32.56ms） | −16.2% |

cluster-api の graph に載るファイルは 13.7k 本で、内訳は module cache 11.3k、GOROOT 1.3k、repo 1.0k です。これはキャッシュの意味論の変更です。module cache を手で書き換えると、検出されなくなります。V9-4 と V9-86 の付記、#282 と同じ扱いにし、オーナーへの質問（needs-human）にしました。コードはこの PR に入れていません。→ option 2 に決まり、V9-91 で実装しました。

### V9-89 — ineffassign の CFG の表を SipHash から FxHash にする（**完了 / 2026-12-17。ineffassign だけの config の instructions −0.55〜−0.75%、フル config −0.2%**）

warm の残りは #323（graph key の stat の省略）の回答待ちなので、cold のフル config（prometheus、CPU 合計 9.44s）で profile を取り直しました。linter 別の包含は revive 3.0%・gocritic 2.7%・sa1019 1.8%・unused 1.5%・**ineffassign 1.3%** の順です。SipHash（`sip::Hasher::write`／`hash_one`）を、hash と walk の frame を除いた最初の呼び出し元で集計すると、1 位は `ineffassign::cfg::CfgBuilder::new_op_for`（0.025s）でした。ineffassign の subtree の 21% が `hash_one`、2.3% が `sip::Hasher::write` です。

`guff-ineffassign/src/cfg.rs` の表は、std の `HashMap`／`HashSet`（RandomState＝SipHash）でした。対象は、変数ごとの `vars`、block ごとの `ops`、`gotos`、検査時の `seen`、op ごとの `seen_blocks`、package 変数の集合です。これらを `rustc_hash::FxHashMap`／`FxHashSet` に替えました。鍵は `ObjectId`、`BlockId`、label 名です。

**反復順**: 出力に効く反復は `check_block` の `block.ops` だけです。これは既に (pos, name) でソートしています。ほかの反復（`vars.values_mut()` と `package_escape_objs`）は、値を書き換えるだけで順序に依存しません。

**測定**: release 相当の profiling ビルド 2 本で測りました。各バイナリは自分の GUFF_CACHE を持ちます。`--no-cache` で交互に 3 ラウンド回し、各 3 連続のうち 1 回目を捨てました。

| | main | この変更 | Δinstructions |
|---|---:|---:|---:|
| prometheus（ineffassign だけ） | 22.41〜22.44G | 22.25〜22.26G | **−0.75%** |
| cluster-api（ineffassign だけ） | 20.94〜20.95G | 20.83〜20.85G | **−0.55%** |
| prometheus（フル config） | 67.22〜67.29G | 67.10〜67.16G | **−0.2%** |

wall は ±ノイズの範囲です。出力は、フル config の 168 行が sort 後に一致しました。ineffassign 系の golden 4 case（`ineffassign`・`ineffassign-upstream`・`ineffassign-upstream-escaping-errors`・`exhaustive-v018-ineffectual`）も一致しています。corpus の実リポジトリ（prometheus・cluster-api・kubernetes・lnd ほか）は、ineffassign の finding が 0 件なので、同一性の根拠は golden です。

**次の候補**: 変更後の ineffassign の subtree（kubernetes）は、CFG の走査そのもの（`walk_expr`・`walk_func`・`walk_stmt`）が約 40%、`new_op_for` が 13% です。残る確保は、op ごとの `name: String` の clone と、op ごとの `seen_blocks` です。SipHash は、ほかに `govet::inline::run` の closure（0.027s）にもあります。ただし inline は `HashMap` の反復が多いので、順序の確認から始めてください。

### V9-90 — govet `inline` の表を SipHash から FxHash にする（**完了 / 2026-12-17。inline だけの config の instructions −0.67〜−0.9%、フル config −0.2%**）

V9-89 の「次の候補」です。prometheus で govet の `inline` だけを有効にした config を profile すると、`guff_govet::inline::run` の包含は CPU 0.09s でした。その内訳は、`sip::Hasher::write` 8.9%、`hash_one` 4.8%、`HashMap::insert` 6.1% です。さらに `DepDecls::get` の下に `reserve_rehash` が 0.008s ありました（`ImportWalk` の `&str` 鍵の `seen`／`first` が inline 化されて見えている）。

`crates/guff-govet/src/inline.rs` の std の `HashMap`／`HashSet` を、`rustc_hash::FxHashMap`／`FxHashSet` に替えました（`use` の別名だけを替え、`::new()` を `::default()` にした）。対象は `selector_sels`・`indexed`・`local`・`local_aliases`・`DepDecls::by_pkg`・`ImportWalk` の `seen`／`first`・`collect_*` の戻り値・`Decls` の中身・プロセス全体の cache（`dependency_inline_decls`）です。`dependency_dir` の静的 cache（鍵が `(PathBuf, String)`）は std のまま残しました。

**反復順**: このファイルの map／set はどれも `get`／`contains`／`insert`／`entry` だけで使われ、反復していません（`for … in` の対象は `pkg.imports.values()`・`decls`・`Vec` だけ）。`pending` は AST の preorder 順に積まれ、hash の順序は入りません。

**測定**: profiling ビルド 2 本（main と変更後）。各バイナリは自分の GUFF_CACHE を持ち、`--no-cache` で交互に 3 ラウンド回して、各 3 連続のうち 1 回目を捨てました。

| | main | この変更 | Δinstructions |
|---|---:|---:|---:|
| prometheus（inline だけ） | 20.26〜20.27G | 20.12〜20.13G | **−0.67%** |
| cluster-api（inline だけ） | 19.15〜19.16G | 18.96〜19.02G | **−0.9%** |
| prometheus（フル config） | 67.04〜67.09G | 66.84〜66.93G | **−0.2%** |

出力は sort 後に一致しました（prometheus の inline だけ 14 行、cluster-api 1 行、フル config 168 行）。govet inline の golden case はゲートの golden 段で一致を確かめています。

**次の候補**: inline の残りは closure の本体（`info.uses` の引き、`inline_target`・`inlinable_alias` の分岐）で、hash 以外の大きな塊はありません。`indexed` は IndexExpr ごとに `Expr` を clone していますが、`preorder_typed` の callback の `NodeRef<'_>` が `files` の lifetime に結ばれていないので、借用で持つには inspect の API を変える必要があります（効果は未測定）。ineffassign の op ごとの `name: String` の clone と `seen_blocks`（V9-89 の残り）は未着手です。

### V9-91 — graph key で module cache と GOROOT のファイルを stat しない（**完了 / 2026-12-19。warm の wall は prometheus −14%、cluster-api −7.5%**）

V9-88 の「次の候補」です。オーナーが issue #323 で option 2（module cache と GOROOT を不変として扱う）を選びました。

`graph_key_for_packages`（`crates/guff-runner/src/cache.rs`）では、次のファイルを stat せず、`immutable <path>` の行だけを hash します。

- **module cache**: main ではなく、`replace` も無い module の `Dir` が `<escape(path)>@<version>` で終わるとき、その下のファイルが対象です。パスに版が入っています。
- **module cache の版**: 版も path と同じく escape します（`v1.0.0-RC1` は `@v1.0.0-!r!c1`）。
- **GOROOT**: graph 自身の `runtime`（Module 無し）の `Dir` が `<GOROOT>/src/runtime` で、`<GOROOT>/VERSION` が読めるとき、`<GOROOT>/src` の下のファイルが対象です。鍵には `goroot <src> <VERSION の中身＋VERSION と bin/go の size・mtime>` を 1 行足します。
  - 同じパスで toolchain を上書きしても、鍵が変わります。
  - VERSION の文言を変えない distro の backport（Debian の `golang-1.NN`）も、bin/go の stat で検出します。事前レビューの指摘で足しました。
  - release-branch を自分でビルドした GOROOT にも VERSION があります。その `src/` をその場で編集しても検出しません（#323 で受け入れた範囲）。
  - VERSION が無い GOROOT（gotip などのソースビルド）は従来どおり stat します。
  - `std` が main module のとき（`$GOROOT/src` の中で lint するとき）は Module が付くので、GOROOT の扱いになりません。

次のものは従来どおり stat します。

- main module と go.work の module（`main` が真）
- local replace（`Dir` が `path@version` で終わらない）
- vendor
- `Dir` の外にあるファイル（cgo が build cache に生成するファイル）
- package の dir が書き込み可能な module cache の package（`-modcacherw` で依存をその場で編集してデバッグする場合）。Go は module を読み取り専用（dir 0555）で展開するので、通常は当たりません。判定は package ごとに stat 1 回です。事前レビューの指摘で足しました。

schema は 3 から 4 に上げました。

**測定**: release 2 本（main と変更後）。各バイナリは自分の GUFF_CACHE を持ちます。warm で交互に 6〜8 ラウンド回し、各 3 連続のうち 1 回目を捨てた中央値です。

| | main | この変更 | Δwall |
|---|---:|---:|---:|
| prometheus | 36.4ms | 31.2ms | **−14.3%** |
| cluster-api | 42.9ms | 39.7ms | **−7.5%** |
| buildkit（vendor/ あり） | 38.7ms | 38.0ms | −1.8% |

buildkit は依存を vendor/ に置いているので、stat が残ります（設計どおりです）。出力は、cold と warm のどちらでも 3 repo で一致しました（Filename, Line, Column, linter, Text, SuggestedFixes のタプル）。どの repo でも registry は hit しています。

### V9-92 — ineffassign の op ごとの `name` clone と `seen_blocks` をやめる（**完了 / 2026-12-19。ineffassign だけの config の instructions −0.1〜−0.2%**）

V9-89 の「次の候補」の残りです。`crates/guff-ineffassign/src/cfg.rs` で次の 3 点を変えました。

- `Operation.name: String`（`new_op_for` で op ごとに clone）を外しました。名前は `VarInfo.name` に変数ごと 1 回だけ持ちます。1 つの object に解決される識別子は、どれもその object の名前を持っています。報告文と、`check_block` の (pos, name) ソートは `vars` から名前を引きます。
- `used()` の op ごとの `seen_blocks`（op ごとに新しい `FxHashMap<BlockId, ()>`）を、block ごとの世代スタンプ `Vec<u32>` に替えました。op ごとに世代を 1 つ進めるので、確保もクリアも要りません。
- `check_block` の `seen` を `Vec<bool>` にしました。

**測定**: release 2 本（main と変更後）。各バイナリは自分の GUFF_CACHE を持ちます。`--no-cache` で交互に 3 ラウンド回し、各 3 連続のうち 1 回目を捨てました。

| | main | この変更 | Δinstructions |
|---|---:|---:|---:|
| prometheus（ineffassign だけ） | 22.32〜22.34G | 22.28〜22.29G | **−0.2%** |
| cluster-api（ineffassign だけ） | 20.92〜20.95G | 20.91〜20.94G | **−0.1%** |
| kubernetes（ineffassign だけ） | 74.99〜75.02G | 74.73〜74.90G | **−0.17%** |

3 repo とも、変更後の値はすべて main の最小値より下でした（範囲が重なっていません）。効果が小さいのは、ineffassign だけの config でも、run の大半が load とパースだからです。ineffassign の finding は 3 repo とも 0 件なので、出力の同一性の根拠は golden です。ineffassign 系の 4 case（`ineffassign`・`ineffassign-upstream`・`ineffassign-upstream-escaping-errors`・`exhaustive-v018-ineffectual`）が上流と一致します。上流 testdata には loop・goto・shadowing・escape の形が入っています。

**次の候補**: ineffassign の残りは CFG の走査そのもの（`walk_expr`・`walk_func`・`walk_stmt`）です。確保の塊はもう残っていません。govet `inline` の `indexed` の `Expr` clone（V9-90 の付記）は、inspect の API 変更が要るので未着手です。

### V9-93 — govet `inline` の `indexed` が IndexExpr ごとに `Expr` を clone するのをやめる（**NO-GO / 2026-12-19。消したい仕事を倍にしても instructions +0.1% 以下**）

V9-90 と V9-92 の「次の候補」です。`crates/guff-govet/src/inline.rs` の `run` は、`IndexExpr`／`IndexListExpr` ごとに `Expr::IndexExpr(ie.clone())` を作って `indexed` に入れます。`ie` は中身ごとの深い clone です。対象は generic の別名の使用（`A[int]`）だけではありません。`a[i]`・`m[k]` のような添字式もすべて含みます。読む側が `Expr` を要るのは、alias inline を報告するとき（まれ）だけです。

変える前に効果の上限を測りました（V9-80 と同じく「仕事を倍にして測る」手順）。2 本の腕の先頭に `std::hint::black_box(Expr::IndexExpr(ie.clone()))` を 1 行ずつ足し、clone の仕事を倍にした release を作りました。この release を main と比べています。config は inline だけを有効にしたもので、`default: none`、govet は `disable-all` ＋ `enable: [inline]` です。各バイナリについて `--no-cache` で 3 回続けて走らせ、1 回目は捨てました。これを交互に繰り返しています。

| repo | ラウンド | main | 倍化 | Δ |
|---|---:|---:|---:|---:|
| prometheus | 3 | 20.186〜20.196G | 20.207〜20.260G | 約 +20M（**+0.1%**） |
| kubernetes | 2 | 66.139〜66.228G | 66.191〜66.231G | 範囲が重なる（**+0.05% 以下**） |

clone を全部消しても、得られるのはこの差と同程度です。inline だけの config で約 0.1%、フル config ではその数分の 1 です。1% の閾値にはまったく届きません。V9-90 の付記にあった「`indexed` の寄与が 0.1% 未満なら NO-GO」に当たります。**作りません。** 案 B（inspect の `NodeRef` の lifetime を `files` に結ぶ）は API 変更なので、なおさら割に合いません。

同じ回に、prometheus のリポジトリ config で cold run（`--no-cache`）の profile も取りました（profiling build、threadCPUDelta 重み、CPU 合計 9.29s）。今後の候補探しの起点として残します。

- self の上位は `Checker::check_files` 8.0%、`memmove` 6.0%、`read` 5.2%、`Scanner::scan` 3.6%、`__open` 2.8% です。`memmove` の呼び出し元は Vec の再確保（`grow_one` 0.7%、`reserve` 0.3%）と、その他の数十箇所に散っています。
- 包含で大きいのは、型検査 18.5%、パース 12.4%（seed 5.5%、target 2.3%）、formatter（gci＋gofumpt 8.0%、goimports 5.6%）、buildir 5.6% です。
- linter 単体で 1% を超えるのは revive 3.0%、gocritic 2.7%、SA1019 2.1%、unused 1.6%、misspell 1.1%、godot 1.1%、modernize 1.0% です。
- 再パースは godot 0.78%（コメント付きの reparse。V1-4 で「共有すると RSS +0.94 GiB」と NO-GO 済み）と、SA1019 の `dep_facts` 0.77%（依存の doc を読み直すもの。global store で memo 済み）です。
- `call_name_object`／`call_target_object` の self は各 0.7% あります。中身は `info.uses`（すでに FxHash）の引きで、確保はありません。
- SipHash はほぼ残っていません（`sip::Hasher::write` 0.59%。呼び出し元は fact の decode などに散っています）。

**次の候補**: 単独で 1% を超える「確保の塊」は profile に見当たりません。cold をさらに縮めるなら、塊を消すのではなく、仕事の構造を変える必要があります。具体的には、パース（seed と target の二度読みの有無）か、formatter の 2 系統（gci＋gofumpt と goimports）の重複です。

### V9-94 — goimports を gci・gofumpt の共有パースに載せ、gci と goimports の gofmt 印字を 1 回にする（**完了 / 2026-12-19。formatter 3 つの prometheus で cold の instructions −8.6%、gci＋goimports の cluster-api で −6.5%**）

V9-93 の「次の候補」です。B-10 は gci と gofumpt の両方が有効なときだけ 1 回のパースを共有していました。goimports は `ALL_ERRORS` 付きの別 mode で自分でパースしていたので、formatter 3 つを有効にした repo では 1 ファイルを cold で 2 回パースしていました。さらに、import が正しいファイル（ほぼ全部）では、gci も goimports も答えが `gofmt(src)` です。そのため同じ AST を 2 回印字していました。

**上限の測定**（V9-80 の「仕事を倍にして測る」）: goimports の `format_inner_impl` に、同じパース＋`resolve_file_names_only` を `black_box` で 1 回余分に足した release を作りました。prometheus の repo config を `--no-cache` で測ると、instructions は 67.4G から 69.6G（**+3.3%**）に増えました。閾値の 1% を超えるので GO としました。

**変更**:
- goimports の `format_inner_impl` を「パース」と、AST を書き換えずに判定だけする `analyze_parsed` に分けました。判定結果は `NeedsResolver`／`Gofmt`／`Rewritten(dist)` の 3 つです。
- gci の共有側も同じ形にしました（`plan_shared`）。結果は `Unchanged`／`Gofmt`／`Rewritten`。
- `native::format_shared` の処理順:
  1. 1 回だけパースする。
  2. goimports と gci が判定する。どちらも AST の位置を `src` と突き合わせて import の配置を読むので、in-place の import sort より前に済ませる必要がある。
  3. どちらかが `Gofmt` なら、`source_parsed` で 1 回だけ印字する。
  4. 最後に gofumpt が AST を書き換えて印字する。
- 共有の対象は {gci, gofumpt, goimports} のうち **2 つ以上**が有効な構成に広げました（以前は gci＋gofumpt 限定）。cluster-api の gci＋goimports にも効きます。
- 以下の場合、goimports は `None` を返し、runner が従来どおり単独の `format` を呼びます。cgo、未解決の third-party import、エラー、parser の bailout です。単独経路にある system goimports への fallback と、format-only への降格は、そのまま残ります。
- 共有パースが失敗したファイルは、全員が単独経路に戻ります（従来どおり）。
- `ALL_ERRORS` の有無、ファイル名、`FileSet` の base（gofumpt のダミーファイル）は、正常にパースできたファイルの木と位置の引き方を変えません。根拠は V9-36 の `gofmt_parsed` のコメントと同じです。

**同一性**:
- 46 の corpus repo（formatter を 2 つ以上有効にしたもの全部）で、repo の `formatters:` だけを持つ config を作り、`--no-cache` の出力を main と全件バイト比較しました。全件一致です。
- 手製の module では、次の 16 形を 5 構成（3 つ全部、2 つずつ 3 通り、goimports 単独）で比べて全件一致しました。unsorted／missing stdlib／sibling／unused／third-party 未解決／no imports／body のみ／複数 decl／gci だけの並べ替え／グループ空行／重複／gofumpt だけ／cgo／CRLF／parse エラー。
- `GUFF_DEBUG_CACHE=2` の段内訳で見ると、goimports が単独パースに落ちたのは 16 本中 2 本（cgo と未解決 import）だけです。
- 単体テスト `shared_parse_matches_each_formatter_alone` は、13 形 × 4 構成で「共有の行＝各 formatter 単独の行」を確かめ、goimports が共有経路に乗っていることも assert します。

**A/B**（instructions retired。各バイナリ 3 回連続で 1 回目を捨て、2 ラウンド。load 13 前後）:

| repo | formatter | main | new | Δ |
|---|---|---:|---:|---:|
| prometheus | gci・gofumpt・goimports | 67.35〜67.46G | 61.61〜61.63G | **−8.6%** |
| cluster-api | gci・goimports（＋gofmt） | 102.93〜102.96G | 96.29〜96.37G | **−6.5%** |

減り幅はパースの上限（+3.3%）より大きくなりました。gci と goimports の `gofmt(src)` 印字が 1 回になった分が上乗せされています。warm は V9-86 の pack で引くので、パース自体が走らず、影響はありません。

### V9-95 — revive `unused-parameter` が関数本体の識別子を全部 `String` で set に入れるのをやめる（**完了 / 2026-12-19。revive だけの config の instructions −1.5%、フル config −0.5〜−0.7%**）

scout は V9-40 の「次の候補」（`modernize::run` の AST 走査）を推していました。しかし、#343 の後の main で prometheus のフル config の cold profile を取り直すと、`modernize::run` は包含でも 1.33% でした。走査だけを全部消しても 1% に届かないので、着手していません。同じ profile で linter 別の包含を並べると、revive 5.3%、gocritic 4.3%、sa1019 2.4%、unused 2.3% の順でした。revive の中では `unused_parameter::check_func` が 1.37% あり、その半分は SipHash と `HashMap::insert` でした。

**原因**: `check_func` は、名前付きの引数を持つ関数ごとに本体を `inspect` で歩き、全 `Ident` の名前を `String` に clone して `std::collections::HashSet` に入れていました。その後で、引数名が set にあるかを見ています。ネストした `FuncLit` は外側の走査でも内側の `check_func` でも歩かれるので、深い closure ほど同じ識別子を何度も clone します。

**直し方**: 本体の各 `Ident` を、数個しかない引数名と直接比べるようにしました。全部の引数名が見つかったら、`inspect` の callback が `false` を返して以降の子を剪定します。「本体のどこかに同じ名前の識別子がある」という判定は変わりません。重複した引数名（`func f(a, a int)`）は、どちらの枠も同じ識別子で埋まるので、set のときと同じ結果になります。

**同一性**: `unused-parameter` だけを有効にした config（`max-same-issues: 0`）で、corpus の 12 repo（cluster-api・lnd・go-ethereum・syncthing・tailscale・helm・argo-cd・cert-manager・caddy・gitea・traefik・prometheus）の出力を main と比べました。sort 後の md5 は全 repo で一致しています。finding があるのは 8 repo で、計 4,362 件です（lnd 824、go-ethereum 1026、tailscale 781、gitea 614、traefik 478、cert-manager 412、caddy 153、syncthing 74）。prometheus は、revive だけの config とフル config の全ラウンドで出力の md5 が一致しました。

実測（`/usr/bin/time -l`、prometheus `./...`、`--no-cache`、profiling ビルド 2 本。各バイナリを 3 回続けて走らせて 1 回目を捨て、順序を入れ替えて 2 ラウンド）。

| config | main | after | Δ |
|---|---:|---:|---:|
| revive だけ（repo の revive 設定） | 23.106〜23.125G | 22.767〜22.785G | **−1.5%** |
| フル config | 61.457〜61.504G | 61.062〜61.146G | **−0.5〜−0.7%** |

**付記（測り方の事故）**: 最初の profile では、`corpus/cache/prometheus` から `../../../target/profiling/guff` をコピーしました。`corpus/cache` は本体の checkout への symlink なので、このパスは本体側にある 9 月の古いバイナリを指します。その profile では sa1019 の `dep_facts` の `open` が 4% に見えましたが、現行コードでは source hint が効いています。読み出しは 1 run あたり約 414 本（どれも `Deprecated:` を含むファイル）だけでした。worktree でバイナリを指すときは、絶対パスを使ってください。

**次の候補**（同じ profile。CPU 合計 6.54s）:
- seed の `fs::read` の `open` 4.3%。依存のソースを読んで self-hash とパースに使っている仕事そのものです。seed overlay が hit する run でも鍵のために全ファイルを読みます。V9-91 と同じく module cache を不変とみなせば、hit 時は読まずに済むかもしれません。ただし、キャッシュの意味論の変更なので未測定です。→ V9-98 で対応しました。
- revive の `SharedFileRules::enter` 2.75%（self 0.53%）。
- `underlying_depth` の self 1.56%。呼び出し元は SSA の builder・ctrlflow・testifylint などに散っています。→ V9-97 で対応しました。
- `unparam` の `used.insert(id.name.clone())`（`crates/guff-style/src/unparam.rs:282`）も同じ形です。ただし prometheus の config では無効なので、測るなら unparam を有効にした repo で測ってください。→ V9-96 で対応しました。

### V9-96 — unparam の `check_params` が関数本体の識別子を全部 `String` で set に入れるのをやめる（**完了 / 2026-12-20。unparam だけの config の instructions −0.3〜−0.5%**）

V9-95 の「次の候補」の 4 つ目です。`check_params` は、関数ごとに `collect_used_idents` で本体を歩いていました。dead でない `Ident` の名前を全部 `String` に clone して `HashSet` に入れ、その後で引数名を引いています。呼び出し元は FuncDecl と FuncLit の 2 箇所です。ネストした FuncLit は、外側の走査と内側の `check_params` の両方で歩かれます。

**直し方**: 先に引数ごとの扱いを決めます。blank と zero-size は飛ばし、always-const は本体を見ずに報告します。残りだけを「使われているか」の候補にします。そのうえで、本体の各 `Ident` を候補名と直接比べます。`dead_pos` を引くのは、名前が一致したときだけです。全候補が見つかったら、走査を剪定します。候補が 1 つも無い関数は、本体を歩きません。報告の順序は引数順のままです（always-const と unused が混ざっても同じ）。`intentional_keep` は、従来どおり未使用の引数にだけ呼びます。

**fixture**: golden case `unparam` に `usedidents/usedidents.go` を足しました。中身は次のとおりです。
- 一部だけ使われる形（2 件の報告の順序を見ます）
- 全部使われる形（剪定を見ます）
- 全部 blank の形
- return の後ろにだけ書かれた引数（dead）
- dead と live の両方に書かれた引数（live が先の形と、dead が先の形）
- 最初の文で全引数が見つかる形（剪定の後ろは結果に影響しないこと）
- ネストした FuncLit だけが使う形
- 複合リテラルの中で使う形
- 1 つの引数だけを多数回使う形

期待値は 2.16.0 で撮っています。

**既存の互換の穴（今回は直していません）**: 判定は「本体に同じ名前の識別子がある」です。そのため、`func f(w int) { g := func(w int) {...} }` のように FuncLit の引数が外側と同じ名前だと、外側の `w` を「使われている」と見て報告しません。上流は SSA の referrer で見るので、`f - w is unused` を報告します（2.16.0 で確認済み）。直すにはオブジェクトで照合する必要があり、挙動の変更になるので別 PR にします。また、引数への代入だけ（`w = 1`）も、上流の SSA では referrer になりません。こちらは未測定です。

**同一性**: unparam だけを有効にした config（`max-same-issues: 0`）で、corpus の 12 repo（cluster-api・lnd・go-ethereum・syncthing・tailscale・helm・argo-cd・cert-manager・caddy・gitea・traefik・prometheus）の出力を main と比べました。sort 後の md5 は、12 repo すべてで一致しています。finding は計 436 件です。

実測（`/usr/bin/time -l` の instructions retired、`./...`、`--no-cache`、profiling ビルド 2 本。各バイナリを 3 回続けて走らせて 1 回目を捨て、順序を入れ替えて 2 ラウンド）。

| repo / config | main | after | Δ |
|---|---:|---:|---:|
| go-ethereum / unparam だけ | 25.679〜25.694G | 25.540〜25.557G | **−0.5%** |
| lnd / unparam だけ | 30.720〜30.747G | 30.554〜30.589G | **−0.5%** |
| tailscale / unparam だけ | 42.849〜42.954G | 42.687〜42.801G | **−0.3〜−0.4%** |
| cluster-api / repo のフル config（unparam 有効） | 95.335〜95.433G | 95.296〜95.341G | −0.05%（ノイズ幅） |

unparam の時間の大半は SSA の構築と call graph です。本体の走査は小さいので、効果は revive（V9-95）より小さくなりました。フル config では測定のノイズに埋もれます。unparam だけの config では 3 repo とも 0.3% を超えて縮み、範囲も重ならないので採用しました。

### V9-97 — `TypeId::underlying` に、リテラル型と「リテラル型を指す Named」の fast path を足す（**完了 / 2026-12-20。フル config の instructions −0.2〜−0.3%**）

V9-95 の「次の候補」の 3 つ目です。`underlying()` は、どの型でも out-of-line の再帰関数 `underlying_depth` を呼んでいました。この関数は深さを持ち回し、`match` で 4 方向に分かれます。ところが、呼び出しのほとんどは次の 2 形です。

- リテラル型（Basic・Struct・Pointer など）。答えはその型自身です。
- 完成した Named で、underlying がリテラル型のもの。答えは 1 hop 先です。

**上限**: 先に「仕事を倍にして測る」手順で上限を測りました（V9-80）。`underlying()` の中で `underlying_depth` を `black_box` 付きでもう 1 回呼ぶ profiling ビルドを作り、main と比べています。prometheus のフル config で +1.2%（60.76〜60.80G → 61.47〜61.52G）でした。`underlying` の仕事は全体の約 1.2% で、全部は消せません。

**直し方**: `underlying()` を `#[inline]` にし、上の 2 形だけはその場で答えを返すようにしました。Named の underlying が Named・Alias・TypeParam のとき、Alias、TypeParam は、従来どおり `underlying_depth` に回します。fast path が返す値は、`underlying_depth` がその 2 形に返す値そのものです（リテラル型は `_ => self`、Named は `u.underlying_depth(…)` が `_ => u`）。

**fixture**: 出力を変えない変更なので、golden case は足していません。`crates/guff-types/tests/recursive_types.rs` に `underlying_covers_every_branch` を足しました。分岐ごとに 1 つずつ、次の形を見ます。
- リテラル型
- 完成した Named（fast path）
- 未完成の Named
- 別名を指す Named（一般の walk）
- Named で終わる別名の chain
- 未完成の別名
- TypeParam：制約が interface の Named のとき、制約が interface でないとき、制約が無いとき

**同一性**: repo の config（`--no-cache`）で、corpus の 12 repo（cluster-api・lnd・go-ethereum・syncthing・tailscale・helm・argo-cd・cert-manager・caddy・gitea・traefik・prometheus）の出力を main と比べました。sort 後の md5 は全 repo で一致しています。出力のある 9 repo で計約 4 万行です（traefik 39,007、cluster-api 1,958、syncthing 1,124 など）。残りの 3 repo は比較になっていません。lnd は repo の config が custom plugin（`ll`）を使うので、両側とも linter が走りません。argo-cd は repo の config の timeout で両側とも打ち切られます。go-ethereum は両側とも 0 件です。

実測（`/usr/bin/time -l` の instructions retired、repo のフル config、`./...`、`--no-cache`、profiling ビルド 2 本。各バイナリを 3 回続けて走らせて 1 回目を捨て、順序を入れ替えて 2 ラウンド）。

| repo | main | after | Δ |
|---|---:|---:|---:|
| prometheus | 60.758〜60.823G | 60.629〜60.665G | **−0.2〜−0.3%** |
| cluster-api | 94.613〜94.656G | 94.412〜94.482G | **−0.2%** |

範囲は重ならず、全 8 ペアで同じ符号です。V9-52〜55 と同じ規模なので採用しました（基準は V9-55 の本文を参照）。

**次の候補**: 呼び出し元の多くは、`underlying()` の直後に `arena.get(u)` で同じ型をもう一度引いています。`&TypeData` を直接返す版を作れば、その 1 回も省けます。ただし、呼び出し元は guff-types と guff-ssa だけで数百箇所あります。上限は今回の倍化の差（+1.2%）より小さいので、先に該当する呼び出し元を数えてください。

### V9-98 — seed overlay が hit する run で、module cache と GOROOT の依存ソースを読まない（**完了 / 2026-12-20。seed hit の run の instructions は prometheus −8.0%、cluster-api −2.9%**）

V9-95 の「次の候補」の 1 つ目です。source seed は依存の package ごとに、全ソースを読んで blake3 にかけ、その content hash を overlay cache の鍵にしていました。overlay が hit して parse も型検査も要らない run でも、鍵のために全ファイルを `open` + `read` していました。V9-95 の profile では、その `open` だけで CPU の 4.3% でした。

**上限**: 先に「仕事を倍にして測る」手順（V9-80）で測りました。`resolve_one` で依存ソースをもう 1 回読み、hint の probe と self hash も 2 回目を `black_box` で計算する profiling ビルドです。prometheus（repo の config、`--no-cache`、seed は hit）で main 60.65〜60.68G に対して 64.23〜64.27G、**+5.9%** でした。

**直し方**: V9-91 の述語（`immutable_dir` / `released_goroot`）を `crates/guff-packages/src/immutable.rs` に移しました。graph key（guff-runner）と seed の鍵が同じ述語を使います。移しただけで、graph key のバイト列は変わりません。seed の各 package は次のように鍵を作ります。

- **パスで鍵を作る package**: 次の 2 つで、seed に入るファイルが全部 `immutable_dir` の下にあるもの。
  - read-only の module cache（`<escape(path)>@<escape(version)>`）
  - VERSION のある GOROOT の標準ライブラリ

  鍵は `pkg_immutable_self_hash` で、`pkg_path` とソート済みのファイルパス、標準ライブラリなら GOROOT の identity から作ります。hit ならファイルを読みません。miss のときだけ読んで parse します。
- **従来どおり content hash の package**: main module、local replace、vendor、`-modcacherw`、cgo の生成ファイルを含む package、VERSION の無い GOROOT です。

**hint の永続化**: 読まない hit でも、govet `inline` と SA1019 は seed が記録する source hint（`go:fix` / `Deprecated:` の有無）を使って依存ファイルの読み出しを省いていました。そこで overlay ファイルの末尾に hint を 1 ファイル 1 バイト（ソート済みパスの順）で持たせました。読まない hit では、それを `source_hints::record_bits` で記録します。

- ファイル名は `….v{N}.h{BITS_VERSION}.sealed.bin` です。古い形式のファイルは開きません。hint の bit を足すときは `source_hints::BITS_VERSION` を上げてください。上げないと、古いファイルが新しい bit を「無い」と読みます。
- miss で読めなかったファイルがあるとき、パスの鍵ではそれを区別できません。そこで、パスの鍵の package では overlay を保存しません（事前レビューの指摘）。hit で hint の数がファイル数と合わないときは、miss として扱ってファイルを消します。

**意味論**: V9-91 と同じく、#323 でオーナーが選んだ option 2（module cache と released GOROOT はその場で編集されない）の範囲です。module cache の依存を手で書き換えて調べるときは、chmod で dir を書き込み可能にしてください。書き込み可能な dir は content hash に戻ります。`--no-cache` は seed cache を止めないので、`GUFF_SEED_PERSIST=0` を使ってください。

**fixture**: 出力を変えない変更なので、golden は足していません。`seed_cache` に単体テストを 2 つ足しました。

- `immutable_seed_hash_covers_each_shape`:
  - パスで鍵を作る側: module cache（版の escape `v1.0.0-!r!c1`）、ファイル順に依存しないこと、`_test.go` の有無と版違いで鍵が変わること、released GOROOT（VERSION を変えると鍵が変わる）
  - content hash に戻る側: cgo の生成ファイル、`-modcacherw`、escape されていない dir、main、local replace、vendor、VERSION の無い GOROOT、`std` が main module
- `hints_round_trip_through_the_overlay_file`: hint の往復、順序、数の不一致

**同一性**: repo の config で、corpus の 12 repo（cluster-api・lnd・go-ethereum・syncthing・tailscale・helm・argo-cd・cert-manager・caddy・gitea・traefik・prometheus）の出力を main と比べました。新しい GUFF_CACHE で、次の 3 通りを測っています。

- cold（seed miss）
- warm（`--no-cache`、seed 全 hit。例: prometheus hits=1603 misses=0）
- issue cache も warm

sort 後の md5 は全 repo・全形で main と一致しました。例外は argo-cd の issue cache warm の 1 形だけです。repo の config の timeout で、main の cold は 0 行になります。warm だけが時間内に終わるので、比較になっていません。

実測（`/usr/bin/time -l`、repo のフル config、`./...`、`--no-cache`、profiling ビルド 2 本。各バイナリを 3 回続けて走らせて 1 回目を捨て、順序を入れ替えて 2 ラウンド）。

| | main | after | Δ |
|---|---:|---:|---:|
| prometheus（seed hit） | 60.66〜60.70G / 1.23〜1.30s | 55.77〜55.85G / 1.12〜1.18s | **instructions −8.0%、wall −9%** |
| cluster-api（seed hit） | 95.11〜95.15G / 1.70〜1.77s | 92.39〜92.43G / 1.66〜1.70s | **instructions −2.9%** |
| prometheus cold（新しい GUFF_CACHE） | 89.17〜89.19G | 88.54〜88.55G | −0.7% |

効果は上限（+5.9%）より大きく出ました。構造変更では、連鎖して消える仕事（`source_stash` の take、`PathBuf` の複製、miss の判定）が倍化では測れないためです（memory の perf-upper-bound の付記と同じです）。peak RSS は両側とも 1.18〜1.23 GiB（warm）の揺れの範囲で、差は出ていません。読まない hit では、listing が stash したバイト列が seed で取られずに残ります。ただし、`release()` で型検査の終わりに捨てられるので、analyze の peak には載りません。

**次の候補**: 残る候補は V9-95 の付記の revive `SharedFileRules::enter`（2.75%）と、V9-97 の付記の `underlying()` + `arena.get` の統合です。この変更の後で、seed hit の run の profile を取り直してから選んでください。

### V9-99 — whitespace は候補のブロックの「隙間」だけをスキャンし、ファイル全体を再スキャンしない（**完了 / 2026-12-20。whitespace だけの config の instructions −4.4%、フル config は prometheus −1.2%、cluster-api −0.5%**）

V9-98 の「次の候補」に従って、seed hit の run（prometheus、repo の config、`--no-cache`）の profile を取り直しました（CPU 合計 6.12s）。linter 別の包含では、revive 4.4%・gocritic 4.1%・sa1019 2.9%・unused 2.4%・govet inline 1.8%・whitespace 1.6% の順です。`Scanner::scan` は self で 3.2% あり、そのうち parser 以外の呼び出し元は次の 3 つでした。どれも、ファイルを丸ごとトークン化してコメントを集めています。

| 呼び出し元 | CPU |
|---|---:|
| gocritic `scan_comment_groups` | 0.83% |
| whitespace `collect_comments` | 0.78% |
| revive `scan_comments`（comment-spacings） | 0.43% |

whitespace は「コメントを無視して finding があるファイルだけをスキャンする」ようにしていました（コメントは finding を消すだけなので）。しかし `if x {\n\t// c\n\tg()` のように、ブロックの先頭がコメントの形はコメントを無視すると候補になります。このため、ほぼ全ファイルがスキャンされていました。さらに、候補のあるファイルではコメント付きで関数全体をもう一度 walk していました（`walk::walk` が whitespace の 27%）。

**直し方**: 候補の単位をファイルからブロックに変えました。1 回目の walk で、コメント無しで finding が出たブロックを記録します。2 回目の walk はしません。記録したブロックだけを、そのブロックのコメントで判定し直します。コメントは、次の 2 つの隙間だけをスキャンします。

- `{` から最初の文まで
- 最後の文から `}` まで

`first_and_last` が使うのは、`first.0`、`last.1`、`opening` だけです。これを動かせるのは、次のどちらかのグループだけです。

- 最初の文より前、または最後の文より後ろにあるグループ
- 最初の文が `{` の行にあるとき、その行で最初の文の後ろにあるグループ。このときは leading-newline の finding が出ないので、`opening` が同じ行の中で動いても結果は変わりません。

どちらの隙間も、グループを閉じるトークンで挟まれています。`{`、`}`、文の最初と最後のトークンです。したがって、隙間で作ったグループは、ファイル全体で作ったグループとコメント単位で一致します。例外はセミコロンです。セミコロンはグループを閉じないので、最初か最後の文が明示的な `;` で終わるときは、ブロック全体を `{` からスキャンします。該当するのは、`EmptyStmt`（ラベル付きの `L: ;` を含む）と、本体がそれで終わる `case`／`select` の節です（節の end は最後の文の end です。事前レビューの指摘）。行番号はパスの `File` から引きます。同じバイト列のパースで作られ、`//line` も登録済みなので、全体スキャンと同じ行になります。隙間に `/` が無ければ、Scanner も作りません。ブロックの位置がバイト列に合わないときは、従来どおりファイル全体をスキャンします（1 ファイル 1 回まで）。

**fixture**: 出力を変えない変更なので、golden は足していません。単体テスト `block_comments_match_the_whole_file_scan` を足しました。18 ブロックすべてについて、ファイル全体のコメントで判定した結果と、隙間のコメントで判定した結果を比べます（`first.0`／`last.1`／`opening`／finding）。ブロックの形は次のとおりです。

- 先頭と末尾のグループ
- 文の間のコメント
- 最後の文と同じ行のコメント
- `{` 行のコメント（1 行のもの、複数行の `/* */`）
- 最初の文が `{` 行にある形
- 明示的な `;`、`L: /* a */ ;`、本体が `;` で終わる `case`／`select` の節（`case 1: /* a\n*/ ;` のようにグループが `;` をまたぐ形）
- ネストした if・func lit・for
- `//line`
- `//` を含む文字列とraw 文字列

**同一性**: whitespace だけの config で、corpus の 19 repo の出力を main と比べました。config は 2 通りで、既定と、`multi-if: true`／`multi-func: true` です。19 repo は prometheus・cluster-api・caddy・cobra・bubbletea・coredns・fiber・gorm・act・authelia・connect-go・controller-runtime・cert-manager・helm・traefik・syncthing・tailscale・gitea・lnd です。sort 後の内容は全 38 組で一致しました。行数は既定で計 17,625、multi で計 4,816 です（lnd の既定は 16,324）。

実測（`/usr/bin/time -l` の instructions retired、`./...`、`--no-cache`、seed hit、profiling ビルド 2 本。各バイナリを 3 回続けて走らせて 1 回目を捨て、順序を入れ替えて 2 ラウンド）。

| repo / config | main | after | Δ |
|---|---:|---:|---:|
| prometheus / whitespace だけ（multi-if・multi-func） | 15.655〜15.694G | 14.980〜14.989G | **−4.4%** |
| prometheus / repo のフル config | 55.766〜55.788G | 55.091〜55.136G | **−1.2%** |
| cluster-api / repo のフル config | 89.736〜89.762G | 89.275〜89.303G | **−0.5%** |

**次の候補**（同じ profile）:
- gocritic `scan_comment_groups`（0.83%）と revive `scan_comments`（0.43%）も、ファイル全体をトークン化しています。両者のグループの作り方は whitespace と違います（gocritic は go/parser と同じく前のトークンの行を見て、revive はグループを作りません）。そのため、共有するならトークン列（コメントの位置・本文・直前の非コメントトークンの位置）を package ごとに 1 回だけ作る形になります。上限は、2 本を 1 本にした分で約 0.4〜0.8% です。
- 再パース: godot `reparse_with_mode` 0.98%、gocritic `reparse_with_comments` 0.61%、revive exported 0.54%・blank_imports 0.33%。parse mode が linter ごとに違うので、共有するには設計が要ります。
- `guff_analysis::code::func_name` は包含 1.03% です。呼び出し元の大半（s1039・gocritic・s1038・hostport）は、作った `String` を定数と比べるだけです。確保しない比較版を作る余地があります。

### V9-100 — 呼び出し先の名前を call ごとに 1 回だけ、必要なら作らずに比べる（**完了 / 2026-12-20。repo のフル config で prometheus −1.1%、cluster-api −0.8%**）

V9-99 の「次の候補」の 3 つ目です。prometheus（repo の config、`--no-cache`）の profile を取り直すと、`code::func_name` の包含は CPU の 0.82% でした。呼び出し元は次のとおりで、どれも作った `"pkg/path.Name"` を定数と比べて捨てるだけです。

| 呼び出し元 | CPU |
|---|---:|
| gocritic の CallExpr checker（dupArg・preferStringWriter・httpNoBody・zeroByteRepeat・badCall ほか） | 約 0.3% |
| s1038（`fmt_print_message` の `call_name`、`pkg_log_message` の `type_func_name`） | 0.27%（run 全体） |
| st1013 | 0.13%（run 全体） |
| perfsprint・sloglint・errcheck・hostport・s1035・sa1006 | 各 0.01〜0.07% |

gocritic は、有効な checker ごとに同じ call の `call_name(..).or_else(call_qualified_name)` を作り直していました。prometheus は `enable-all` なので、1 call あたり 20 回前後になります。

**直し方**:
- gocritic: CallExpr 分岐で `CallName`（`OnceCell`）を作り、21 個の checker に渡します。名前は最初に読んだ checker が 1 回だけ作ります。
- `code::call_name_in_package(pass, fun, path)` を足しました。`call_name` が `path.name` になるときに `name` を借用で返します。func_name と同じく、メソッドとパッケージ関数を区別しません。st1013（`net/http`）、s1039・s1038 `fmt_print_message`・perfsprint（`fmt`）で使います。
- s1038 `pkg_log_message`: `PKG_MAPPING` の各キーを `type_func_name_is` で比べます。callee の取り方は従来どおりで、instantiation を剥がしません。
- hostport: `is_call_to_any`。

**fixture**: 出力を変えない変更なので、golden は足していません。`tests/func_name_is.rs` で、`func_name_in_package(.., p) == Some(n)` と `func_name(..) == p + "." + n` の同値性を確かめます。パス 6 通り、パス無しのパッケージ、メソッド、generic、universe のメソッドを含みます。

**同一性**: corpus の 18 repo（prometheus・cluster-api・caddy・cobra・bubbletea・coredns・fiber・gorm・act・authelia・connect-go・controller-runtime・cert-manager・helm・traefik・syncthing・tailscale・gitea）で、gocritic `enable-all`・staticcheck `all`・perfsprint・govet hostport の config を使い、main と比べました。sort 後の内容は全 repo で一致しました（計 63,997 行）。

実測（instructions retired、repo の config、`./...`、`--no-cache`、seed hit、profiling ビルド 2 本。各 3 連続で 1 回目を捨て、2 ラウンド）:

| repo | main | after | Δ |
|---|---:|---:|---:|
| prometheus | 55.018〜55.106G | 54.384〜54.446G | **−1.1%** |
| cluster-api | 88.580〜88.759G | 87.934〜87.984G | **−0.8%** |

包含 0.82% から見込んだ値より大きく出ました。`String` の確保と解放は呼び出し元の self と allocator に散るので、`func_name` の包含には全部は出ません。

**次の候補**: V9-99 の残り 2 つ（gocritic・revive のコメントスキャン共有、再パース群）。

### V9-101 — コメントだけが要るスキャンは、Scanner を回さずバイト列を 1 回なめる（**完了 / 2026-12-20。repo のフル config で prometheus −1.6%、cluster-api ±0**）

V9-99 の「次の候補」の 1 つ目です。scout は gocritic と revive のスキャンを package ごとに 1 回へ共有する案を出していました。しかし、corpus の repo の config で両方（gocritic とrevive `comment-spacings`）を有効にしているのは約 120 本中 6 本だけでした（prometheus・cometbft・fiber・jaeger・nerdctl・telegraf）。共有しても、ほとんどの repo で節約は 0 です。

main の prometheus（repo の config、`--no-cache`、seed hit）の profile では、2 本の包含は gocritic `scan_comment_groups` 1.06%、revive `scan_comments` 0.75% でした。どちらも中身の 55〜74% は `Scanner::scan` の self です（確保は 1 割程度）。つまり、全 rune を decode し、識別子を keyword 表で引き、literal を作る仕事そのものが重いということです。そこで、共有ではなく、スキャン自体を安くしました。

**直し方**: `guff::scanner::comment_tokens(file, src)`（`crates/guff-ast/src/scanner/comments.rs`）を足しました。バイト列を 1 回なめて、各コメントについて次の 3 つを返します。

- offset
- `Scanner::scan` と同じ literal（CR の除去を含む）
- 直前の非コメントトークンの offset（自動挿入されるセミコロンを含む）

`file` を渡すと、その line table も Scanner と同じに埋めます。トークンを区別するのは、コメントの開始位置か「直前のトークン」を変えうるものだけです。

- string、rune、raw string（中の `//`）
- 識別子と keyword（行末のセミコロン挿入を決める）
- 数値と演算子（トークンの開始位置を決める）

次のものはモデル化せず、従来の Scanner に落とします。

- literal とコメントの外にある非 ASCII（Unicode 識別子、BOM、不正な文字）
- `line ` で始まるコメント（`//line` directive の候補）

gocritic の `scan_comment_groups`、revive の `scan_comments` と `scan_comment_groups` は、この関数の上に書き直しました。「前のコメント以降にトークンがあったか」は、`prev_tok < 前のコメントの offset` で判定します。

**fixture**: 出力を変えない変更なので、golden は足していません。単体テストで、Scanner を回す版（`scanned_comment_tokens`）との一致を確かめます。比べるのは、コメント、直前トークン、line table です。

- `shapes_match_the_scanner`: 次の形と、fallback する 7 形です。
  - 末尾コメント、複数行の `/* */`、raw string の後のコメント
  - 文字列中の `//` とエスケープ、閉じていない string／rune／raw string／コメント
  - `++`／`--`／`<-`／`&^=`、`0x1e+2`／`1e+2`／`.5i`
  - `break`／`return` などの keyword、不正な ASCII 文字、CRLF、NUL、不正な UTF-8
- `random_soups_match_the_scanner`: 断片 70 種をつないだ乱択の 20,000 入力です。

開発中に、corpus の全 .go ファイル 300,609 本でも一致を確かめました（一時テスト。fast 側で処理したのは 300,473 本）。

**同一性**: corpus の repo で、出力を main と比べました。sort 後の内容は全組で一致しました。

- gocritic `enable-all` と revive `comment-spacings`・`redundant-build-tag`・`if-return` の config で 18 repo（35,000 行強）
- gocritic のグループ経路を通る 2 config で各 12 repo。`enable-all` は全体を再パースするので、グループの経路を通りません。
  - `commentFormatting`・`todoCommentWithoutDetail`・`whyNoLint`（グループだけ）
  - 上の 3 つに `deprecatedComment`・`codegenComment`・`commentedOutImport` を足したもの（decl の再パースとグループ）

実測（instructions retired、repo の config、`./...`、`--no-cache`、seed hit、profiling ビルド 2 本。各 3 連続で 1 回目を捨て、2 ラウンド）:

| repo | main | after | Δ |
|---|---:|---:|---:|
| prometheus | 52.193〜52.235G | 51.367〜51.418G | **−1.6%** |
| cluster-api | 84.628〜84.671G | 84.583〜84.657G | ±0（gocritic のコメント check も comment-spacings も無効） |

**次の候補**: whitespace の `collect_comments`（V9-99 の隙間スキャン）も Scanner を回しています。ただし、対象は候補ブロックの隙間だけなので、効果は小さいはずです。再パース群（godot `reparse_with_mode` 0.93%、gocritic `reparse_with_comments`、revive exported・blank_imports）は残っています。

### V9-102 — godox は再パースせず、`comment_tokens` でコメントだけを取る（**完了 / 2026-12-21。godox だけの config の instructions −5.6%、cluster-api の repo config −1.1%**）

V9-101 の「次の候補」の再パース群の 1 つです。godox はファイルごとに `reparse_with_comments`（`COMMENTS_ONLY` のフルパース）で AST を作っていました。ところが、読むのは `file.comments` の各コメントの text と開始位置（line・column）だけです。AST は一切使いません。`PARSE_COMMENTS` のパースが集めるコメントは、`SCAN_COMMENTS` のスキャンが返すコメントトークンと同じものです。なので、V9-101 の `guff::scanner::comment_tokens` で足ります。

**直し方**: `crates/guff-comment/src/godox.rs` の `file_comments` が、package が保持しているソースバイト（`source_bytes(i)`）に対して `comment_tokens(Some(&sfile), src)` を呼びます。位置は scratch の `FileSet` で `position` を取ります。`comment_tokens` は `line ` で始まるコメントがあると Scanner に落ちて、`//line` の行情報も Scanner と同じに積みます。なので、再パースと同じ（directive 適用後の）line・column になります。

再パースが失敗するとそのファイルは skip されていました。保持バイトがあるときは、それは起きません。load（`typecheck.rs`）は、同じバイトのパースに成功したファイルだけを `syntax` と `source_files` に入れるからです。保持バイトが無いとき（`-j 1` の trim など）は、従来どおり読んで再パースします（失敗時の skip も含む）。

**fixture**: golden case `godox-shapes`（25 keys、上流 2.16.0 で生成）を足しました。形は分岐ごとです。

- 行コメントの連続、3 行目にキーワードがある `/* */`（報告は `/*` の位置）、opener に密着した `/*TODO`
- raw string・string・rune の中の `//`・`/*`、末尾コメント、式の中のブロックコメント、関数本体の中
- `//line` と `/*line*/`（範囲内に写すもの）
- 非 ASCII の識別子（Scanner への fallback）、BOM ＋末尾改行なし、CRLF（`.gitattributes` で `-text`）

main と新版の両方が 25/25 で一致します。

なお、上流は `//line` が実ファイルの行数を超える行番号に写すと `invalid line number 100 (should be < 10)` で run ごと落ちます。guff は `line_pos` が `None` を返して黙ってその finding を落とします（この PR では変えていません）。

**同一性**: corpus 125 repo で、godox だけの config（`max-same-issues: 0`、`--no-cache`）の出力を main と比べました。sort 後に全組一致しました（113 repo が非 0、計 15,751 行）。

実測（instructions retired、cluster-api、`./...`、`--no-cache`、release ビルド 2 本。各 3 連続で 1 回目を捨て、2 ラウンド）:

| config | main | after | Δ |
|---|---:|---:|---:|
| godox だけ | 17.829〜17.850G | 16.831〜16.847G | **−5.6%** |
| repo の config | 89.703〜89.749G | 88.685〜88.759G | **−1.1%** |

scout の見込み（−0.3%）より大きく出ました。godox は全ファイルを再パースしていて、文と式の木を作る仕事がまるごと消えるからです。godox を有効にしている corpus の config は 127 本中 15 本です。

**次の候補**: 同じ形の再パースが残っています。dupword（`CommentGroup` 単位。`cg.list[0]` と `is_example_output` を読む）と godoclint・godot（decl の doc を読むので AST が要る）は、グループ境界か decl との対応が要ります。revive の `blank_imports`・`empty_lines`・`comments_density`・`directives.rs` も同様です。グループだけで足りるものは、revive の `scan_comment_groups` に載せられます。

### V9-103 — dupword は再パースせず、`comment_groups` で go/parser と同じグループを作る（**完了 / 2026-12-21。dupword だけの config の instructions −5.5%、cluster-api の repo config −1.1%**）

V9-102 の「次の候補」の 1 つです。dupword はファイルごとに `reparse_with_comments`（`COMMENTS_ONLY` のフルパース）で AST を作り、`file.comments` を読んでいました。読むのは各グループの境界（前行跨ぎ検査と `// Output:` の除外はグループ単位）と、各コメントの text と `Slash` だけです。

**直し方**: `guff::scanner::comment_groups(file, src)` を足しました。`comment_tokens` のトークンを go/parser の `next`／`consumeCommentGroup` と同じ規則でグループにまとめます（gocritic の `scan_comment_groups` と同じ規則。前のトークンと同じ行で始まるグループはその行のコメントしか取らない、それ以外は 1 行以内、トークンが挟まれば切れる、行は `//line` 適用前）。単体テスト `groups_match_the_parser` が parser の `File.comments` と（オフセット・text・行表まで）一致することを確かめます。dupword は `guff-comment::util::comment_groups_of` 経由でそれを使います。位置は**バイトオフセット**で pass の File に写します。

**ついでに直った互換の欠陥**: 旧コードは `reparsed_pos`（`//line` 適用後の line・column で pass の File の行を引く）で位置を写していました。そのため `//line` を含むファイルでは、directive 以降のコメントが別の行に出るか（行数を超えれば黙って）消えていました。**cgo のファイルがこれに当たります**。pass が読む cooked ファイルは `//line` だらけだからです。corpus では client_golang（`process_collector_mem_cgo_darwin.go` 15 行目→18 行目）と datadog-agent（`callbacks.go` 7 行目→10 行目）が main では間違った行に出ていました。上流 2.16.0 は 18 行目で、新版と一致します。

**fixture**: golden case `dupword-groups`（27 keys、上流 2.16.0 で生成）を足しました。

- 末尾コメントと次の行のコメント（別グループ＝跨ぎ検査が効かない）、独立した行の連続（同じグループ）、空行で切れるもの、同じ行の `/* */` 2 つ、複数行の `/* */` の後の `//`、関数リテラル・`const (` の中、ファイル末尾の改行なし
- `_test.go` の Example（`// Output:` がグループ先頭のときだけ除外、末尾コメントの `// Output:` は単独グループ）
- `//line` と `/*line*/`、非 ASCII の識別子（Scanner への fallback）、BOM、CRLF（`.gitattributes` で `-text`）、cgo ファイル

新版は 27/27 で一致します。main は 19/27 でした（`lined.go` の 3 件と `cgo.go` の 5 件が欠けるか行がずれる）。fix tier の `dupword-groups.diff`（上流 `--fix`、133 行）も新版が一致します。CRLF の複数行 `/* */` は入れていません。text は CR を除くので `c.End()` が実際の終わりより短く、上流自身の `--fix` が `/* x *//` を書いてビルドできない木になるからです（guff も同じバイトを書く）。

**同一性**: corpus 127 repo で、dupword だけの config（`max-same-issues: 0`、`--no-cache`）の出力を main と比べました。sort 後に 125 repo が一致しました（101 repo が非 0、計 6,710 行）。違ったのは上の cgo 2 件だけで、どちらも新版が上流と同じ行です。

実測（instructions retired、cluster-api、`./...`、`--no-cache`、release ビルド 2 本。各 3 連続で 1 回目を捨て、2 ラウンド）:

| config | main | after | Δ |
|---|---:|---:|---:|
| dupword だけ | 18.071〜18.119G | 17.084〜17.105G | **−5.5%** |
| repo の config | 88.740〜88.802G | 87.707〜87.768G | **−1.1%** |

dupword を有効にしている corpus の config は 126 本中 15 本です（cluster-api を含む）。

**次の候補**: gocritic と revive は、それぞれ同じ規則のグループ化（`scan_comment_groups`）を自前で持っています。`comment_groups` に寄せられます（挙動は同じはず。寄せるなら単体テストを残す）。再パースが残るのは godot・godoclint（decl の doc が要る）と revive の `blank_imports`・`empty_lines`・`comments_density`・`directives.rs` です。

### V9-104 — revive の comments-density と empty-lines は再パースせず、コメントのスキャンで読む（**完了 / 2026-12-21。対象 2 rule だけの config の instructions −5.7%、gitea の repo config −1.0%**）

V9-103 の「次の候補」の 1 つです。revive の `comments-density` と `empty-lines` は、どちらもファイルごとに `reparse_with_comments`（`COMMENTS_ONLY` のフルパース）を作り、`file.comments` を読んでいました。読むのはコメントだけで、AST は使いません。

- `comments-density` は各グループの `Text()` の行数を数えます（上流 `len(strings.Split(group.Text(), "\n")) - 1`）。`guff::scanner::comment_groups` のグループから `CommentGroup` を組み、既存の `text()` で数えます。単体テスト `scanned_groups_match_the_parse` で、parser の `File.comments` とグループごとの text と行数が一致することを確かめます。
- `empty-lines` はコメントの開始から終了（`Slash + len(Text)`、CR 除去後）までの行の集合です（上流は `file.CommentMap()` 全体を `file.ToPosition` で引く）。`comment_tokens` のバイトオフセットを pass の File に写して、ブロックの位置と同じ `line_of`（`//line` 適用後）で引きます。
- 2 rule が全パースを要求するために付いていた `FULL_REPARSE_WANTED`（`exported`・`package-comments` の decl-only 再パースをフルに切り替える仕組み）は不要になったので外しました。

**fixture**: golden case `revive-comment-scan`（20 keys、上流 2.16.0）。グループの切れ目（末尾コメント、空行）、`Text()` から落ちる directive（`//go:`・`//export`・`//extern`・`//line`）、複数行の `/* */`、コメントに見える文字列・raw string・rune、CRLF（`.gitattributes` で `-text`）、`//line` と `/*line*/`（`.go` 名へ）、`reparsed-lined` の `//line` ファイル。新版と main の両方が 20/20 です（挙動を変えない変更なので）。

**golden に入れなかった既存の差**（main も同じ。別タスク）:
- cgo ファイル: comments-density の行数が上流 14 に対して guff 17。golangci の revive はファイル名（`//line` 適用後＝元の `cgo.go`）からソースを読み直すので、上流は cooked ファイルではなく元のソースを見ているとみられます。revive の全 rule に効くはずです。
- `//line` の先が `.go` 以外（`generated.y` など）: 上流では revive の finding が消えます（golangci の invalid_issue が `.go` 以外を捨てる）。guff は物理位置で出します。empty-lines だけでなく empty-block でも同じです。

**同一性**: 該当 rule を有効にしている corpus の repo config 9 本（avalanchego・cometbft・docker-cli・fiber・gitea・jaeger・k3s・nerdctl・telegraf）と、2 rule だけの config（`max-same-issues: 0`、comments-density 50）で 15 repo を `--no-cache` で比べ、24 本すべてバイト一致しました（後者は計約 300 万行）。

実測（instructions retired、`./...`、`--no-cache`、release ビルド 2 本。各 3 連続で 1 回目を捨て、2 ラウンド）:

| target / config | main | after | Δ |
|---|---:|---:|---:|
| prometheus、2 rule だけ | 17.941〜17.977G | 16.919〜16.936G | **−5.7%** |
| gitea、repo の config（empty-lines を有効） | 141.463〜141.846G | 140.180〜140.411G | **−1.0%** |
| cometbft、repo の config（enable-all-rules） | 36.732〜36.842G | 36.738〜36.790G | ±0 |

該当 rule を有効にしている corpus の config は 126 本中 9 本です。

**次の候補**: 再パースが残るのは revive の `blank_imports`（blank import のあるファイルだけ）・`directives.rs`（`revive:` を含むファイルだけ）、godot・godoclint（decl の doc が要る）です。gocritic と revive の `scan_comment_groups` を `comment_groups` に寄せる整理も残っています。

### V9-105 — dupl の平らな列と suffix tree に、部分木の複製を持たせない（**完了 / 2026-12-21。gitea の repo config で instructions −5.8%・peak RSS −40%、controller-runtime で −6.7%・−51%**）

scout の案（revive `directives.rs` の再パース）は、先に対象を数えて見送りました。corpus で `revive:` を含むファイルは最多の datadog-agent でも 40 本で、効果の上限がほぼ 0 です。代わりに、gitea の repo config を samply で測りました。`guff_dupl::engine::run` 配下の `to_vec`（Vec の複製）と `drop_in_place<Vec<SyntaxNode>>` が CPU の約 5% を占めていました。

**原因**: `engine::append_tree` は木を preorder の平らな列 `data` にするとき、各ノードの `children` に「子の部分木を丸ごと複製したもの」を入れていました。複製の中の子もまた部分木の複製を持つので、仕事とメモリは ノード数 × 深さ に比例します。さらに `ingest_file` は、stream の各ノードを `data[global].clone()`（部分木ごとの深い複製）にして suffix tree に渡していました。ところが、`serialize` が `owns` を数えた後に `children` を読む箇所はありません。suffix tree も `Token::val`（node type）しか読みません。加えて、ノードごとに filename の `String` を確保していました。

**直し方**:
- `append_tree` は木を値で受け取り、`children` を取り出してから push する。順序は同じ preorder（`MAX_CHILDREN_SERIAL` を超える子も含めて従来どおり全部）なので、`base + local_idx` の対応は変わらない。
- suffix tree は `STree<i32>` にして、node type だけを渡す（`impl Token for i32`）。
- filename は `Rc<str>` にして、ファイルごとに 1 回だけ確保する。比較・hash は中身で行うので結果は同じ。`CloneLoc` は `String` のまま。

**同一性**: dupl を有効にしている corpus の repo 14 本（act・caddy・celestia-node・cometbft・controller-runtime・grype・helm・ingress-nginx・k9s・velero・viper・gitea・dagger・k6）で比べました。config は 3 種類で、dupl だけ（threshold 50・150、`max-same-issues: 0`）と repo の config です。`--no-cache` で 42 組中 41 組がバイト一致しました（dupl だけの組は計約 23 万行）。残る 1 組（k9s の repo config）の差は gosec G602 の 1 件だけです。`max-same-issues` で残る位置（`cust_cols.go` の 242 か 259 か）が、main 同士でも run ごとに入れ替わります（main を 5 回走らせて確認）。今回の変更とは無関係です。golden の `dupl-exclude-text`・`dupl-occurrence-order` と単体テストも通ります。

実測（instructions retired・peak RSS、`./...`、`--no-cache`、profiling ビルド 2 本。各 3 連続で 1 回目を捨て、2 ラウンド）:

| target / config | main | after | Δ instructions | peak RSS main → after |
|---|---:|---:|---:|---:|
| gitea、dupl だけ（150） | 84.27〜84.74G | 73.86〜74.18G | **−12.3%** | 2605〜2695 → 1167〜1195 MiB |
| gitea、repo の config | 175.80〜176.89G | 165.96〜166.32G | **−5.8%** | 2723〜2830 → 1660〜1695 MiB |
| controller-runtime、repo の config | 43.63〜43.76G | 40.74〜40.81G | **−6.7%** | 985〜1176 → 543〜553 MiB |

dupl を有効にしている corpus の config は 127 本中 21 本です。

**既存の差（この PR では変えていない）**: `syntax::serial` は stream に `0..n` の連番を積みますが、`append_tree` は全ノードを `data` に積みます。そのため、子が 10,001 を超えるノード（巨大な composite literal）があると、最初に skip された子より後で `base + local_idx` が別のノードを指します。上流の `Serialize` はノードのポインタそのものを返すので、このずれはありません。

**次の候補**: dupl はまだ各ファイルを読み直して `parse_file`（`Mode::NONE`）しています（package の AST とは別）。上流もファイル名から読み直しているので、cgo の cooked ファイルとの違いを測ってからにします。gitea では `fact_codec::decode_facts_into` の mutex 待ち（`__psynch_mutexwait` が CPU 重みで 5%）が上位です。これは instructions には出ないので、cycles か wall で測ります。

### V9-106 — fact decoder の registry を fact ごとにロックしない（**完了 / 2026-12-21。gitea の repo config で cycles −9%・wall 約 −9%、instructions −2.7%**）

V9-105 の「次の候補」と scout の案です。gitea の repo config（`--no-cache`）を samply で測ると、`fact_codec::decode_facts_into` の包含が CPU 重みで **15.7%** ありました。その内訳の 61% が registry の `Mutex` の待ちと起こし（`__psynch_mutexwait` 1.35s・`__psynch_mutexdrop` 0.40s／全 18.4s）です。

**原因**: dependency の fact を importer の arena に移すたびに、`decode_facts_into` が fact 1 件ごとに `decode_fact` を呼んでいました。`decode_fact` は、プロセス全体で 1 個の `Mutex<HashMap>` を取って decoder を引きます。package 並列の全 worker が、読み取りだけのために同じロックへ並んでいました。登録（`register_fact_decoder`）は analyzer の初期化時だけです。

**直し方**:
- `decode_facts_into` の中で、fact type ごとに decoder を 1 回だけ引いてローカルに持つ（owner の解決 V9-20 と同じ形）。ロックの回数は、fact の数から型の数（数個）に減る。
- registry を `RwLock` にする。読み手どうしは待たない。poison は中身をそのまま使う（中身は `fn` ポインタの map だけ）。
- `decode_fact`（公開 API）は同じ挙動のまま残す。
- 単体テストを足した。同じ型の fact が複数あるケース、decoder の無い型を skip するケース、package fact を見る。

**同一性**: gitea の repo config と prometheus の repo config（`--no-cache`）は、main と出力がバイト一致しました。gitea は cold と warm（同じ `GUFF_CACHE` で 2 回）でも一致しました。fact の cache 経路は変えていません。

実測（`/usr/bin/time -l`、profiling ビルド 2 本、main/new/new/main を 3 ラウンド、1 本目は捨てた）:

| target / config | 指標 | main | after | Δ |
|---|---|---:|---:|---:|
| gitea、repo の config | cycles elapsed | 52.7〜54.2G | 48.3〜48.8G | **−9%** |
| | instructions retired | 128.6〜129.2G | 125.3〜125.7G | −2.7% |
| | wall | 2.90〜3.05s | 2.55〜2.77s | 約 −9% |
| prometheus、repo の config | instructions | 53.68〜53.84G | 53.64〜53.76G | 中立 |

prometheus の config は fact を持つ analyzer が少ないので、効果はありません。gitea のように staticcheck・govet の fact 系を全部有効にしている config で効きます。ロックの取り合いは instructions に出ないので、cycles と wall で判定しました（memory: contention-invisible-to-instructions-retired）。

**次の候補**: `decode_facts_into` の self（0.52s）は、主に payload の `serde_json::Value` の clone と、`objectpath_object` の解決です。decoder を `fn(&Value)` にすれば clone は消えますが、9 crate の decoder の署名が変わります。

### V9-107 — gocheckcompilerdirectives は再パースせず、`comment_tokens` で読む（位置のずれも直した）（**完了 / 2026-12-21。gitea の repo config で instructions −3.4%・cycles −3.6%、k9s −1.7%**）

scout の案は dupl の再パースでした。gitea の repo config で samply を取ると、`parse_file_with` の呼び出し元のうち dupl は CPU の 2.1% で、ST1020〜1022 の 3 つが計 3.7%、gocheckcompilerdirectives が 2.1% でした。gocheckcompilerdirectives は godox（V9-102）と同じ形で、読むのはコメントの text と開始位置だけです。

**直し方**: `file_comments` が、package が保持しているソースバイト（無ければディスクから読む）に `comment_tokens` をかけます。位置はバイト offset を pass 自身のファイル（`pass.fset().file(files[i].pos())`）に写します（dupword の `comment_groups_of` と同じ）。

**同時に直した欠陥**: 旧実装は、scratch の `FileSet`（base 1）で再パースした `Slash` を、そのまま `reportf` に渡していました。その pos が正しいのは、共有 FileSet の先頭ファイルと base が一致するときだけです。複数ファイルの package では、2 ファイル目以降の finding が別のファイルに出ていました。実際には、依存の module cache や GOROOT のファイルに出ることが多いです。さらに同じ位置に畳まれて件数も減っていました。corpus で finding のある 5 repo（beats・milvus・minio・tailscale・vault）は、5 件とも `golang.org/x/text`・`crypto/fips140` などのファイルに出ていました。新版では、5 件とも repo の該当行（`// go:build` など）に出ます。既存の golden は 1 ファイルの fixture だけだったので、どのゲートもこれを測っていませんでした。

**fixture**: golden case `gocheckcompilerdirectives-shapes`（11 keys、上流 2.16.0 で生成）を足しました。6 ファイルの package で、次の形を入れています。
- 先頭でないファイル
- string・raw string・ブロックコメント・末尾コメントの中の `//go:`
- 2 個の空白
- 非 ASCII コード（Scanner への fallback）
- `//line` と `/*line*/`（上流は桁なしの `d.go:42`）
- 内部テストと外部テストの package

新版は 11/11 で一致し、旧版は FAIL です。

**同一性**: corpus 125 repo で、gocheckcompilerdirectives だけの config（`max-same-issues: 0`、`--no-cache`）を旧版と比べました。件数は全 repo で同じです。中身が変わったのは上の 5 件だけで、どれも位置の修正です。gitea の repo config の出力は main とバイト一致しました。k9s は gosec G602 の既知の揺れ（V9-105）を除いて一致しました。

実測（instructions retired、`./...`、`--no-cache`、profiling ビルド 2 本。交互に走らせ、1 本目は捨てた）:

| target / config | main | after | Δ |
|---|---:|---:|---:|
| gitea、repo の config | 123.91〜123.93G | 119.60〜119.71G | **−3.4%**（cycles 47.5〜47.8G → 45.7〜46.0G） |
| k9s、repo の config | 37.14〜37.20G | 36.53〜36.55G | **−1.7%** |

**次の候補**: ST1020・ST1021・ST1022（gitea で計 3.7%）は、`PARSE_COMMENTS` で再パースして宣言の doc を読みます。3 つとも同じファイルを別々にパースしているので、1 回の再パースを共有するか、`comment_groups` と decl の位置で doc を対応づけられないかを見ます。unparam の `parse_file`（2.9%）も、何を読んでいるかから確かめます。

### V9-108 — ST1020・ST1021・ST1022 は 1 回の再パースを共有し、関数本体を読み飛ばす（**完了 / 2026-12-21。gitea の repo config で instructions −6.0%・cycles −4.5%**）

3 つとも、load が `Mode::NONE` で宣言の doc を捨てるため、package の非テストファイルを `PARSE_COMMENTS`（本体・object resolution・node id 込み）で別々に再パースしていました。同じファイルを 3 回パースしていたことになります。読むのはトップレベルの `FuncDecl`／`GenDecl`（とその spec）の doc だけで、上流も 3 つとも関数本体に降りません（ST1020 は `FuncDecl` だけを見ます。ST1021・ST1022 は `FuncDecl`／`FuncLit` で `false` を返します）。

**直し方**: helper analyzer `stylecheck_doc_reparse`（`crates/guff-staticcheck/src/doc_reparse.rs`）が package ごとに 1 回だけ再パースし、3 check が `requires` で結果を読みます。mode は `COMMENTS_ONLY | SKIP_FUNC_BODIES | SKIP_STAMP_NODE_IDS` で、revive の `reparse_decls_with_comments`・godot・gocritic と同じです。本体を読み飛ばすときに本体の中の `//line` は登録されません。ただし、位置はバイト offset で写す（`remap_reparsed_pos`）ので影響しません。helper は `run_despite_errors: false` です（依存する 3 check も同じ）。

**fixture**: golden case `st1020-22-shared-parse`（9 keys、上流 2.16.0 で生成）を足しました。入れた形は次のとおりです。
- 本体の直後の doc。本体には文字列・rune・raw string・コメントの中の `}` があり、本体はコメントで終わる
- 関数リテラルの中と関数の中の型宣言（上流は降りない）
- 本体の中の `//line`（以降の位置が `other.go:5xx` に移る）
- generic の関数とメソッド、括弧付きの type spec、package の 2 ファイル目、テストファイル（除外）

既存の `reparsed-line-directive`（cgo・`//line`）と `staticcheck-st` も一致したままです。

**同一性**: corpus 125 repo で ST1020〜1022 だけの config（`max-same-issues: 0`、`--no-cache`、exclusion preset なし）を main と比べました。125 repo すべてでバイト一致し、finding は計 20,008 件です。gitea の repo config の出力も main とバイト一致しました。

実測（instructions retired、`./...`、`--no-cache`、release ビルド 2 本。交互に 3 回ずつ走らせ、1 回目は捨てた）:

| target / config | main | after | Δ |
|---|---:|---:|---:|
| gitea、repo の config（staticcheck `all`） | 122.27〜122.30G | 114.84〜114.91G | **−6.0%**（cycles 48.2G → 45.5〜46.1G） |
| k9s、repo の config（ST1020〜22 は無効） | 36.73〜36.75G | 36.72〜36.74G | 中立 |

scout の見積り（再パースの重複分で最大約 −3%）より大きく効きました。重複を消しただけでなく、残る 1 回のパースからも本体・object resolution・node id の付与が消えたためです。

**次の候補**: unparam の `parse_file`（gitea で 2.9%）。何を読んでいるかから確かめます。

### V9-109 — unparam の `declCounts` は load 済みの構文木を使い、要るときだけ作る（上流の ParseDir エラーも移植）（**完了 / 2026-12-21。gitea の repo config で instructions −4.8%・cycles −4.3%**）

V9-108 の「次の候補」です。`decl_counts` は package ごとに、ディレクトリの全 `.go` を `Mode::NONE` で再パースしていました。上流の `parser.ParseDir(fset, pkgDir, nil, 0)` と同じで、使うのはトップレベルの `FuncDecl` の受け手と名前だけです。ただし pass 自身のファイルは load が同じ mode で既にパースしています。テスト variant と非テスト variant もそれぞれ同じディレクトリを読み直していました。

**直し方**（`crates/guff-style/src/unparam.rs` の `decl_counts_of`）:
- pass のファイルはパースし直さず、`pass.files()` から数える。条件は 3 つ。cgo でない（cooked ファイルではない）、`pkg.errors` が空（構文エラーで落ちたファイルが無い）、`files` と `compiled_go_files` の数が一致する。この条件を満たさなければ、従来どおり全部パースする。パースするのはビルドから外れたファイル（build tag・別 package 句・非テスト variant から見た `_test.go`）だけになる。
- `OnceCell` で、関数が `multipleImpls` の判定まで来たときに初めて作る。そこまで来る関数が無い package ではディレクトリを読まない。

**挙動の修正（上流の移植）**: `ParseDir` はディレクトリのどれか 1 本でもパース（または読み込み）に失敗するとエラーを返し、`declCounts` は nil を返します。つまり、build tag で外れたファイルに構文エラーが 1 つあると、その package の二重宣言による抑制がすべて外れます。guff はそのファイルだけを飛ばしていたので、抑制が残って finding が 2 件欠けていました。本体だけの構文エラーも同じ扱いなので、外れたファイルを `SKIP_FUNC_BODIES` で読む最適化は採っていません。ほかに、`.go` で終わるディレクトリは飛ばし、名前は `HasSuffix` で判定するようにしました（`.go` という名前のファイルも数える）。

**fixture**: golden case `unparam-declcounts`（6 keys、上流 2.16.0 で生成）。入れた形は次のとおりです。
- build tag で外れた twin（関数、値受け手、括弧付きポインタ受け手、generic 受け手）で抑制される
- 同名メソッドでも受け手の型が違えば数えない（`Foo.m` と `*Bar.m`）
- 外部テスト package（`_test`）の同名関数は数えない。外部テスト package 自身の twin は数える
- 関数リテラルと関数内の型宣言は数えない
- 外れたファイルの宣言の構文エラー（`brokendecl`）と本体だけの構文エラー（`brokenbody`）で、抑制が全部外れる。main は missing 2、新版は 6/6 一致

**実測**（instructions retired、gitea の `./...`、`--no-cache`、release ビルド 2 本。交互に 3 回ずつ）:

| target / config | main | after | Δ |
|---|---:|---:|---:|
| gitea、repo の config | 114.66〜116.24G | 109.13〜109.16G | **−4.8%**（cycles 44.4〜45.0G → 42.5〜42.6G、wall 2.35s → 2.27s） |

出力は 6 回ともバイト一致しました。

**同一性**: corpus 17 repo（prometheus・gitea・thanos・minio・cometbft ほか）で unparam だけの config（`max-same-issues: 0`、`--no-cache`、`tests: true`）を main と比べ、全 repo でバイト一致しました（unparam の finding は計 313 件）。

### V9-110 — fact decoder は payload を借用する（**完了 / 2026-12-21。gitea の repo config で instructions −0.85%・cycles −0.8%**）

V9-106 の残りです。`decode_facts_into` は依存の fact を 1 件ずつ decode するたびに `ef.payload.clone()` で `serde_json::Value` を丸ごと複製し、decoder に渡していました。decoder 11 本はどれも payload を読むだけでした（`get`・`as_str`・`as_array` と、contextcheck の `from_value`）。中身を move で取り出すものはありません。

**直し方**: `FactDecoder` を `fn(&Value) -> Option<Box<dyn Fact>>` にしました。contextcheck は `serde_json::from_value` をやめて `<CtxFact as Deserialize>::deserialize(&Value)` にしています（`&Value` は `Deserializer` を実装している）。公開 API の `decode_fact(type_name, Value)` の署名は変えず、中で借用して渡します。cache の `EncodedFact` の形式は変えていません。

**見送ったもの**: `objectpath_object` を owner ごとにキャッシュする案です。中身は package scope の `lookup` 1 回と、必要なら method／field の添字 1 回だけでした。キャッシュしても省ける仕事がありません。

**実測**（release ビルド 2 本、`--no-cache`、交互に 3 回ずつ 2 巡。各巡の 1 回目は捨てた）:

| target / config | main | after | Δ |
|---|---:|---:|---:|
| gitea、repo の config | 109.08〜109.12G | 108.16〜108.20G | **−0.85%**（cycles 42.3〜42.7G → 41.9〜42.2G） |
| prometheus、repo の config | 53.94〜53.98G | 53.88〜53.92G | −0.1% |

出力は両 repo とも 12 回すべてバイト一致しました。テストは足していません。`decode_facts_into` は `&[EncodedFact]` しか受け取らず、payload を書き換えられないことは型が保証しているためです。既存の単体テスト（V9-106 で足した 3 形）と golden で挙動の同一性を見ています。


### V9-111 — dupl は load 済みの構文木を使う（cgo では上流と同じく元ソースを読む）（**完了 / 2026-12-21。gitea の repo config で instructions −4.2%・cycles −4.9%、dupl だけの config で −12%**）

V9-105 の「次の候補」と scout の案です。dupl は pass ごとに `compiled_go_files` を全部ディスクから読み直し、`parse_file(Mode::NONE)` していました。上流（`syntax/golang.Parse` が `parser.ParseFile(fset, filename, nil, 0)`）と同じ手順です。ただ、pass 自身のファイルは load が同じバイト列を同じ mode（または object 解決なし。dupl の変換は obj もコメントも読まない）でパース済みです。テスト variant と非テスト variant でも、同じファイルを 2 回読み直していました。

**直し方**（`crates/guff-dupl/src/dupl.rs` の `plan_inputs`、`engine::run_sources`）:
- dupl に渡すファイルを上流の `internal.GetGoFileNames(pass)` と同じ方法で決める。package 句の位置を `//line` で写した名前が `.go` で終わればそれを使い、終わらなければ物理名を使う。どちらも `.go` でなければ外す。
- 名前が物理名と同じファイル（通常のファイルはすべてこれ）は、pass の木をそのまま engine に渡す。変換はノードの種類と、ファイル内のバイトオフセット（`fset.file(pos).offset`）だけを読む。そのため、共有 FileSet の中の木でも結果は同じ。
- 名前が違うファイル（cgo の cooked ファイル。`//line` が元の `x.go` を指す）は、元のファイルを pass の FileSet にパースし直して渡す。報告位置もその木から取る。読めない・パースできないファイルは、上流の `job.Parse` と同じく飛ばす。
- load がファイルを落とした場合（`pkg.errors` が空でない、または木の数が `compiled_go_files` と違う）は、従来どおり全部ディスクから読む。

**挙動の修正（上流の移植）**: guff は cgo package で cooked ファイル（build cache の `…-d`）を読んでいました。そのため、行番号は cooked ファイルの行になり、相手のパスは build cache の絶対パスになっていました。node_exporter（`collector/thermal_darwin*.go`）では、上流に無い finding が 2 件出ていました。

**fixture**: golden case `dupl-loaded-ast`（10 keys、2.16.0）。形は 2 つの package に分けました。`p` には、同じ pass の 2 ファイル目（共有 FileSet の 0 でない base）、テスト variant、外部テスト package、build tag で外れたファイルを入れています。`cg` には、cgo ファイルと同じ package の通常ファイルを入れています。main は missing 3・extra 3（cg の 3 件すべて）、新版は 10/10 です。単体テスト `parsed_sources_in_a_shared_fileset_match_reading_from_disk` では、先に別ファイルを入れた共有 FileSet に木を置き、`run` とディスクから読んだ結果が一致することを確かめています（`order` の 4 形と `loaded-ast/p`）。

**実測**（instructions retired、`./...`、`--no-cache`、release ビルド 2 本、交互に）:

| target / config | main | after | Δ |
|---|---:|---:|---:|
| gitea、repo の config（4 回） | 107.72〜108.18G | 103.16〜103.22G | **−4.2%**（cycles 41.8〜42.3G → 39.7〜40.1G、wall 2.26s → 2.22s） |
| gitea、dupl だけ（threshold 50） | 38.68〜38.79G | 33.99〜34.00G | **−12.1%**（peak RSS 1049〜1057 → 1018〜1021 MiB） |
| gitea、repo の config、`-j 1` | 106.27〜106.35G | 101.62〜101.63G | −4.4%（peak RSS 1248〜1252 → 1230〜1234 MiB） |
| controller-runtime、repo の config | 19.71〜19.82G | 19.05〜19.09G | −3.4%（peak RSS 中立） |

出力はすべてバイト一致しました。gitea の repo config では、既定の並列度で peak RSS が 1451〜1491 → 1527〜1565 MiB（+5%）と一貫して増えました。`-j 1` では −1.3% で、dupl だけの config でも −3% です。dupl が速く終わる分、同時に生きる package が増えるスケジューリングの効果と見ています（この PR で確保量は増えていない）。

**同一性**: corpus 22 repo で、dupl だけの config（threshold 50、`max-same-issues: 0`、`--no-cache`）を main と比べました。21 repo がバイト一致です（計約 37 万行）。cgo を持つ ollama・podman・tetragon・tailscale も一致しました。違ったのは node_exporter だけで、上の 2 件が消えました。node_exporter は上流 2.16.0 の出力（9 件）とも一致しています。

**既存の差（この PR では変えていない）**: load がファイルを落とした package（構文エラー）では、guff は従来どおり全部をディスクから読みます。パースできないファイルがあると、dupl 全体がエラーになります。上流の `job.Parse` は、そのファイルを log して飛ばします。golangci が構文エラーの package で dupl を走らせるかどうかは測っていません。

### V9-112 — embeddedstructfieldcheck は埋め込み field を持つファイルだけを再パースする（cgo の位置ずれも直した）（**完了 / 2026-12-21。embeddedstructfieldcheck だけの config で gitea −13.3%・cri-o −5.6%、cri-o の repo config −0.7%**）

scout の案です。embeddedstructfieldcheck は、空行の判定で最初の通常 field の `Doc` を読むため、pass の全ファイルを `PARSE_COMMENTS` で読み直していました。ところが `analyze_struct` は、埋め込み field が 1 つも無い struct では何も報告しません。load は同じバイト列をパース済みです（無いのはコメントだけ）。

**直し方**（`crates/guff-style/src/embeddedstructfieldcheck.rs`）: 再パースの前に、inspect の `preorder_typed(node_mask!(StructType))` で、そのファイル（`&pass.files()[i..=i]`）に埋め込み field を持つ struct があるかを調べます。無ければ飛ばします。入れ子の struct（関数内の型、composite literal の型、package 変数）も StructType として見つかります。scout の案 B（doc が要るのは empty-line の枝だけ）は、AST を 2 本持つ分岐が増えるので入れていません。

**挙動の修正**: 再パースした木の位置を pass の FileSet に写すとき、`position()` の行・桁を使っていました。この行は `//line` 適用後なので、cgo の cooked ファイルでは、元の `x.go` の行番号を cooked ファイルの物理行として置いていました。その結果、finding が数行上にずれていました（`cgo.go:9` が `:6`）。写像をバイトオフセットに変えました（`guff-comment::reparsed_pos` と同じ方法）。

**fixture**: golden case `embeddedstructfieldcheck-reparse-gate`（8 keys、2.16.0、`forbid-mutex: true`）。埋め込みの無いファイル、入れ子の struct だけに埋め込みがあるファイル、mutex／doc 付き、テストファイル、cgo ファイルを 1 package に入れています。main は missing 1・extra 1（cgo の 1 件）、新版は 8/8。fix tier の baseline も撮りました（上流は cgo ファイルを直さず、guff も直さない）。

**実測**（instructions retired、`./...`、`--no-cache`、release ビルド 2 本を交互に 3 回）:

| target / config | main | after | Δ |
|---|---:|---:|---:|
| gitea、embeddedstructfieldcheck だけ | 33.78〜34.01G | 29.33〜29.34G | **−13.3%**（cycles 10.14〜10.26G → 8.70〜8.74G） |
| cri-o、embeddedstructfieldcheck だけ | 9.75〜9.77G | 9.20〜9.21G | −5.6% |
| cri-o、repo の config（この linter を有効にしている） | 42.45〜42.46G | 42.12〜42.22G | −0.7%（peak RSS 中立） |

**同一性**: embeddedstructfieldcheck だけの config（`max-same-issues: 0`）で、corpus 14 repo（gitea・cluster-api・controller-runtime・prometheus・k9s・tailscale・podman・ollama・tetragon・node_exporter・caddy・cilium・cri-o・kubernetes、計約 3700 行）が main とバイト一致しました。cgo を持つ repo でも差は出ていません（cgo ファイルで埋め込みの空行違反を持つ struct が無かった）。

### V9-113 — goheader は再パースせず、package 句より前のコメントだけをスキャンする（**完了 / 2026-12-21。goheader だけの config で cert-manager −9.4%・cri-o −6.1%、atlas の repo config −7.6%**）

scout の「再パース箇所の絞り込み」から、`parse_file(` の非テスト呼び出しを 1 つずつ読みました。sa1019（`Deprecated:` の前置フィルタ＋package 句までの切り詰め）、modernize（`+kubebuilder:` の memmem、package 行のゲート、`func name` の memmem）、exhaustruct（`DIRECTIVE_PREFIX` の memmem）、gocritic（対象 checker だけ）は既にゲートされていました。ゲートが無かったのは goheader です。template が設定されていると、**全ファイルを `fs::read` で読み直し、`PARSE_COMMENTS` でフルパース**していました。読むのは `file.comments[0]`（package 句より前にあるとき）だけです。

**直し方**（`crates/guff-style/src/goheader.rs`）: `scanned_header_group` を足しました。pass の File の `package` キーワードのオフセットまでのバイト列（`source_bytes`。無ければディスク）を `guff::scanner::comment_groups`（V9-103）でグループ化し、最初のグループを pass の位置空間で `CommentGroup` にします。package キーワードはトークンなので、どのグループもそこで切れます。つまり、prefix の最初のグループと、フルパースの `comments[0]` は同じものです。`commentLine` は `//line` 適用後の行（上流は `GetFilePositionFor`）ですが、最初のグループより前にはコメントが無いので、directive が効くことはありません。物理行と同じ値になります。

**同一性**:
- 単体テスト `scanned_header_group_matches_the_parse` で、18 形について parser の `header_group` と比べました。オフセット・text・`Text()`・行がすべて一致します。対象の形は、`//line` と `/*line*/` が先頭・途中にあるもの、BOM、CRLF、非 ASCII、block＋末尾コメント、`/* */package`、空行、`//go:build` が先にあるもの、cgo の cooked の頭です。
- golden case `goheader-header-scan`（12 keys、2.16.0）と fix baseline（110 行）を足しました。main も新版もどちらも一致します。挙動の変更は無いためです。上流は `buildtag_first.go` と cgo ファイルについて何も出しません。
- goheader だけの config（`max-same-issues: 0`、`--no-cache`）で、corpus 15 repo が main と一致しました（sort 後）。対象は atlas・fx・karpenter・ingress-nginx・cert-manager・cri-o・pipeline・client_golang・podman・ebpf・buildah・node_exporter・syncthing・datadog-agent・pulumi で、計約 2.7 万行です。atlas は repo の config でも一致しました。

**実測**（instructions retired、`./...`、`--no-cache`、release ビルド 2 本。各 3 連続で 1 回目を捨て、2 ラウンド）:

| target / config | main | after | Δ |
|---|---:|---:|---:|
| cert-manager、goheader だけ | 15.93〜15.97G | 14.45〜14.47G | **−9.4%** |
| cri-o、goheader だけ | 9.93〜9.94G | 9.31〜9.34G | −6.1% |
| atlas、repo の config（template あり） | 7.07〜7.18G | 6.53〜6.62G | **−7.6%** |

goheader を有効にしている corpus の config は 10 本です。そのうち template を持つのは atlas・cilium・fx・karpenter・pulumi の 5 本です。template が無いと goheader は何もしないため、cert-manager の repo config では差が出ません（±0.2%）。karpenter と pulumi は plugin が無いので、guff ではそもそも走りません。

**残りの `parse_file(`**: `exhaustruct_v5::load_file`（pass 外のファイル。directive の memmem でゲート済み）と `doc_reparse`（V9-108 の共有分）です。どれも前置フィルタを持っています。次に効きそうなのは、godot・godoclint・revive の残り（V9-103 の「次の候補」）です。

### V9-114 — godoclint の再パースで関数本体を作らない（**完了 / 2026-12-21。godoclint だけの config（`default: all`）で cert-manager instructions −2.8%**）

V9-113 の「次の候補」から、godoclint を読みました。godoclint は全ファイルを `COMMENTS_ONLY` でフル再パースしていました。読むのは、トップレベル宣言とその spec の doc・親グループの doc・spec の行末コメント・package doc・package 名だけです（`collect_symbol_decls`・`doc_set`）。`File.comments`・関数本体・node id はどこからも読みません。位置は `reparsed_pos` でバイトオフセット経由で写すので、再パース側の行表にも依存しません。

**直し方**（`crates/guff-comment/src/util.rs` の `reparse_decl_docs`）: godot の `DECL_SCOPE_MODE`（V9-25）・revive の `DECL_REPARSE_MODE`（V9-51）と同じ `COMMENTS_ONLY | SKIP_FUNC_BODIES | SKIP_STAMP_NODE_IDS` で再パースします。`//line ` か `/*line ` を含むファイルは、godot・revive と同じくフル再パースに回します。ただし今は念のためです。本体スキッパは本体内の directive を登録しませんが、guff の parser はコメントを物理行でグループ化し（`line_for(pos, false)`）、godoclint はオフセットで位置を写すので、どちらも調整後の行を読みません（go/parser は調整後の行でグループ化するので、parser をそちらに寄せたら効いてきます）。godot と違って、`var (` 群の中の関数リテラルは除外しません。godoclint はグループ内の自由なコメントを読まないからです。

**同一性**:
- 単体テスト `decl_docs_reparse_matches_full_reparse` を足しました。5 形について、フル再パースと本体スキップ版から、godoclint が読むものをバイトオフセット付きで比べます。対象は symbol・doc・parent doc・trailing doc・doc set（exported だけ／全部）・package doc です。形は、本体内のコメント、`}` 直後の doc、メソッド、ジェネリクス、`var (` 内の複数行リテラルと行末コメント、本体内の raw string・rune・block コメント中の `}` です。本体スキップ版が実際に使われていること（コメント数が減ること）と、`//line` でフルに落ちることも assert しています。
- golden case `godoclint-body-skip`（11 keys、2.16.0）を足しました。main も新版も一致します（挙動の変更は無いため）。上流の `--fix` は何も変えません。
- godoclint `default: all`（`max-same-issues: 0`、`--no-cache`）で、corpus 9 repo が main とバイト一致しました。対象は cert-manager・prometheus・gitea・syncthing・caddy・cobra・atlas・bubbletea・coredns で、計約 6.2 万行です。

**実測**（instructions retired、cert-manager `./...`、`--no-cache`、release ビルド 2 本を交互に 4 ペア）: main 15.59〜15.62G → 15.18〜15.21G（**−2.8%**、4 ペアとも同符号）。wall は 0.57s 前後で中立です。godoclint は既定で無効なので、効くのは有効にしている config だけです。

**残り**: 前置フィルタも本体スキップも無い再パースは、revive の `empty_lines`・`comments_density`（本体のコメントを読む）と godot の `declarations` 以外の scope（同）だけです。どちらも本体が要ります。gocritic・revive の `scan_comment_groups` を `comment_groups` に寄せる整理（性能は中立）が残っています。

### V9-115 — wsl_v5 は全ファイルを再パースせず、コメント群はスキャンで取る（**完了 / 2026-12-22。wsl だけの config で cert-manager instructions −7.0%、cri-o の repo config −1.1%**）

wsl_v5 は、関数本体を持つファイルをすべて `PARSE_COMMENTS` でフル再パースしていました。読むのは 2 つだけです。1 つは `File.Comments`（グループの位置）、もう 1 つは「`Doc`（括弧の中）か行末 `Comment` を持つ `ValueSpec`」の集合です。後者は `asGenDeclWithValueSpecs` だけが読み、呼ばれるのは宣言文が宣言文の直後に来たときだけです。

**直し方**:
- コメント群は `comments::scanned_file_comments`（新設。`guff::scanner::comment_groups`（V9-103）でグループ化し、位置はバイトオフセットで pass の FileSet に写す）から取ります。
- spec の集合は `OnceCell` で遅延させました。さらに、宣言文の行範囲（開始行〜終了行）に重なるコメント群が 1 つも無ければ、どの spec も Doc／Comment を持ちえないので、再パースせずに「コメント無し」と答えます。括弧内の Doc も行末 Comment も宣言の行の中にあるからです。再パースが起きるのは、連続する宣言の近くにコメントがあるファイルだけになりました。

**同一性**:
- golden case `wsl-v5-comment-scan`（42 keys、2.16.0）と fix の expected（202 行）を足しました。対象は、括弧内の doc・行末コメント・`)` の後のコメント・括弧内の自由なコメント・複数行の値の中と後・行をまたぐ block コメント・宣言の直前の行のコメント・3 連続の宣言・const 混在・リテラル内の `//`・`//line` です。main と新版のどちらも上流と一致します。
- 単体テスト `commented_specs_always_have_a_comment_on_their_lines` で、fixture のすべての宣言文について次を assert しています。「Doc／Comment を持つ spec があるなら、行範囲に重なるスキャン済みグループがある」ことと、スキャンのグループ開始行がパースと同じであることです。
- `wsl_v5 default: all` で、corpus 10 repo（cert-manager・prometheus・gitea・syncthing・caddy・cobra・atlas・bubbletea・coredns・cilium。計約 39 万行）が main とバイト一致しました。cri-o の repo config（wsl_v5 有効）も一致しました。

**実測**（instructions retired、`--no-cache`、release 2 本を交互に 4 ペア）:
- wsl_v5 だけ（`default: all`）、cert-manager: main 16.59〜16.83G → 15.43〜15.47G（**−7.0%**、4 ペアとも同符号）。
- cri-o の repo config: 1 ペア目を捨てて main 41.99〜42.00G → 41.51〜41.52G（**−1.1%**）。wall は 0.83s → 0.81s 前後です。

**残り**: 前置フィルタの無いフル再パースは、revive の `empty_lines`・`comments_density` と godot の `declarations` 以外の scope です（V9-114 の「残り」と同じ）。`iface` の `build_docs` は診断が出るときだけ呼ばれますが、`DECL_DOCS_MODE` に替えられます（scout 案の 3 位）。

### V9-116 — 依存の fact を importer ごとに encode し直さない（**完了 / 2026-12-22。repo config・`--no-cache` で weaviate instructions −6.6%・cycles −7.6%、gitea −4.0%、loki −3.2%**）

`inherit_facts` は、依存の action が同じ run で走った場合に `remap_facts`（`encode_fact_store` → `decode_facts_into`）を呼んでいました。ところが依存の action は完了時に `encode_action_facts` で同じ store を同じ artifacts・同じ pkg_path で encode し、`encoded_facts` に保存しています。つまり **importer の数だけ同じ encode を繰り返していました**（`all_object_facts` の走査・`objectpath_for`・`String` 確保・payload の `Value` 構築）。scout の profile では weaviate で `encode_fact_store` が CPU の 10.0%（必要な 1 回分を含む上限）でした。

**直し方**: `inherit_facts` は `decode_facts_into(&dep_state.encoded_facts, …)` だけにしました。cache から読んだ依存は元からこの経路です。`ActionState.facts`（読み手は `inherit_facts` だけ）を消し、action の `FactStore` は encode 後に捨てます。呼び出し元の無くなった `remap_facts` も消しました。

**出力が変わらない理由**: 完了時の encode と `remap_facts` の encode は、引数（store・artifacts・pkg_path）が同じで、間に store は変わりません。同じ HashMap インスタンスを変更なしに 2 回走査するので順序も同じです。依存に artifacts が無ければ完了時の encode も空で、旧コードもその場合は（空の）`encoded_facts` に落ちていました。

**同一性**: corpus 8 repo（gitea・loki・cri-o・cert-manager・prometheus・traefik（39007 行）・caddy・restic）の repo config で、`--no-cache` の出力が main とバイト一致しました。新版の cold／warm も、それぞれ main の cold／warm と一致します。loki だけは main でも warm が cold と違います（revive が生成ファイルと `.y` の `//line` 先に 7 件多く出す。既存の欠陥で、この変更とは無関係）。

**実測**（release 2 本を交互、各 3 連続で 1 回目を捨てる、`--no-cache`、repo config）:
- weaviate（2 ペア）: main 173.77〜173.86G → 162.27〜162.63G（**−6.6%**）、cycles 73.1〜77.1G → 68.4〜69.9G（−7.6%）、peak RSS 4.65〜4.69G → 4.52〜4.56G（−2.6%）。
- gitea: 103.92〜103.94G → 99.74〜99.95G（**−4.0%**）。
- loki: 130.25〜130.29G → 126.03〜126.20G（**−3.2%**）。

**残り**: `decode_facts_into` は importer ごとに objectpath を解決します（weaviate で 6.8%）。依存の型 arena は fact の継承から読まれなくなったので、もっと早く捨てられる可能性があります（V9-10 の「アリーナは落とせない」の前提が変わった。別 PR）。

### V9-117 — importer から見えない fact を encode しない・field の objectpath を索引で引く（**完了 / 2026-12-22。repo config・`--no-cache` で weaviate instructions −3.5%、gitea −3.4%、loki −1.3%、fact を使う linter だけの config で gitea −5.4%**）

V9-116 で encode は action ごとに 1 回になりましたが、その 1 回が、継承した fact も含めて store の中身を全部書いていました。そのため fact は import グラフに沿って積み重なり、間接依存の非公開関数の fact まで、importer ごとに decode されていました。

**直し方**:
1. **上流の `exportedFrom` を移植**（golangci-lint 2.16.0 `goanalysis/runner_checker.go`。`runner_facts.go` の `objectFactVisible` が、import を越えて読む fact すべてに適用する）。パッケージ直下の関数は「自パッケージの公開関数」だけ、直下の変数は自パッケージのものだけを渡します。メソッド・field・型・定数はその先へも渡ります。`encoded_facts` を読むのは importer だけなので、encode 時に落とせます。自分の pass が見る store は変わりません。
2. `objectpath.Encoder` の移植（`ObjectPathEncoder`）。field の fact 1 件ごとに `Scope::names()`（全キーの複製と sort）と全 struct の線形探索をしていたのを、パッケージごとに 1 回だけ作る索引に替えました。field を共有する宣言（`type B A`）では、従来どおり名前順で先の型が勝ちます。
3. encode は fact を複製せずに借用して走査し、`FactStore` は FxHash を使います（std の HashMap は元から反復順が不定なので、順序に依存する読み手はいません）。
4. **欠けていた import の辺を足した**（`typed_import`）。a に in-package テストがあり、b が a を import すると、`a_test` は `b [a.test]` を import します。このコピーは型検査しないので（`TypedImports::Only` の producer）、辺ごと捨てていました。main では、ほかの依存が b の fact を運んでくれば偶然届きましたが、1 の絞り込みでそれも止まります。`Q [P.test]` を `Q`（または `Q [Q.test]`）に解決するようにしました。回り道の無い形は **main も報告漏れでした**（printf・SA4017）。golden `facts-recompiled-dep` は 6 件で、2.16.0 と一致します（main は 4/6）。

**同一性**: 12 repo（weaviate・gitea・loki・cri-o・cert-manager・prometheus・traefik・caddy・restic・jaeger・helm・kitex）の repo config で、cold・warm とも main とバイト一致。staticcheck（all）・govet（enable-all）・contextcheck・exhaustive・gochecksumtype・modernize だけの config でも、6 repo（計約 4.8 万行）が一致しました。依存の fact だけを cache から読む形（先に一部のパッケージを実行し、同じ cache で `./...`）でも同じです。

**実測**（release 2 本、各 3 連続で 1 回目を捨てる、毎回空の `GUFF_CACHE`、`--no-cache`）:

| config | main | 新 | 差 |
|---|---|---|---|
| weaviate（repo） | 204.78〜204.82G | 197.02〜198.08G | −3.5% |
| gitea（repo） | 137.20〜137.46G | 132.56〜132.81G | −3.4% |
| loki（repo） | 193.76〜193.89G | 191.13〜191.32G | −1.3% |
| gitea（fact を使う linter だけ） | 220.81〜221.12G | 208.90〜209.17G | −5.4%（RSS −1.2%） |

peak RSS は repo config では差が出ませんでした。V9-116 と絶対値が違うのは、毎回空の cache から始めて seed の作成を含むためです。seed がある状態で測ると、weaviate は 161.07〜161.46G → 153.73〜154.11G（**−4.5%**）でした（4 を入れる前の測定）。

**残り**: 上流 2.16.0 は fact を複製せず、producer の action を直接参照します。guff はパッケージごとに arena が別なので decode が要りますが、メソッド・field・型・定数の fact は今も複数の依存から重複して届きます。

### V9-118 — 複数の依存から届く同じ fact を 1 回だけ decode する・使い終わった fact を捨てる（**完了 / 2026-12-22。fact を使う linter だけの config で gitea instructions −28%・wall −29%・peak RSS −41%、loki −13%・RSS −38%。repo config では gitea −4.2%、weaviate −3.3%、loki −2.6%**）

V9-117 の「残り」です。メソッド・field・型・定数の fact は import グラフのどの道からも届くので、importer は同じ fact を依存の数だけ decode していました（payload の decode・objectpath の解決・Box の確保・insert）。一時カウンタで数えた、action が受け取った fact の数と、そのうち一意な数（repo config）:

| repo | 受け取った数 | 一意 | 重複 |
|---|---|---|---|
| weaviate | 3,430,928 | 951,551 | 72% |
| gitea | 1,071,235 | 195,029 | 82% |
| loki | 1,165,674 | 293,696 | 75% |
| prometheus | 71,560 | 24,289 | 66% |

大半は `fact_nilness` です（weaviate で 96%、gitea で 70%）。`decode_facts_into` は `Action::execute` にインライン化されるので、profile では `execute` の self（4.4〜4.6%）として見えます。関数名で探しても出ません。

**直し方**:
1. `decode_facts_into` は依存全部の列をまとめて受け取り、`(package, object path, fact type)` ごとに 1 回だけ処理します。従来は「後の依存が上書きする」だったので、**後ろから読んで先に入ったものを残します**。decode できない payload はキーを占有しません（前の依存の fact が生きる）。同じ object を指す別の path（`type B A` の field）は、store 側の insert-if-absent で同じ結果になります。
2. `encoded_facts` は `Arc` に入れました。importer は依存の lock を持たずに decode します（以前は decode の間ずっと持っていたので、同じ依存を持つ importer どうしが待ち合っていました）。
3. 最後の importer が終わったら `encoded_facts` を捨てます（`release_finished_deps`）。これまでは run の終わりまで全 action の分が残っていました。
4. `fact_type` は `Cow<'static, str>`（encode のたびに型名の `String` を作らない）。`put_facts` は複製せず借用して書きます。JSON の形は同じです。
5. fact の読み手（nilness・purity・deprecated・SA1019）は、全 fact を複製した `Vec` ではなく、store を借用して走査します。nilness・purity の結果の表は FxHash にしました（読み手は点引きだけ）。

**同一性**: 12 repo（weaviate・gitea・loki・cri-o・cert-manager・prometheus・traefik・caddy・restic・jaeger・helm・kitex）の repo config と、6 repo（gitea・loki・prometheus・restic・cri-o・helm）の fact 系だけの config（staticcheck all・govet enable-all・contextcheck・exhaustive・gochecksumtype・modernize。計約 4.8 万行）で、cold・warm の出力を main と比べました。kitex の cold を除いて全部バイト一致です。kitex の cold は、1 回目に **main 側**だけが QF1008 の 3 件（`Config`）を落としました。続けて両バイナリを空の cache で 32 回ずつ、`--no-cache` で 8 回ずつ走らせると、全部同じ出力でした（main 側の揺れ。原因は未調査）。

**実測**（release 2 本、各 3 連続で 1 回目を捨てる、seed あり、`--no-cache`）:

| config | instructions | cycles | wall | peak RSS |
|---|---|---|---|---|
| gitea（fact 系だけ） | 168.6G → 120.9G（**−28%**） | 84.7G → 54.7G | 4.57s → 3.25s | 8.2 → 4.8 GB |
| loki（fact 系だけ） | 142.6G → 124.1G（**−13%**） | 63.2G → 53.9G | 4.52s → 3.80s | 6.6 → 4.1 GB |
| gitea（repo） | 93.4G → 89.5G（−4.2%） | −3.4% | 差は誤差内 | 差は誤差内 |
| weaviate（repo） | 154.0G → 148.9G（−3.3%） | −1.5% | 差は誤差内 | 差は誤差内 |
| loki（repo） | 122.1G → 118.9G（−2.6%） | −2.0% | 差は誤差内 | 差は誤差内 |
| prometheus（repo） | 53.4G → 53.1G（−0.4%） | −0.8% | 差は誤差内 | 差は誤差内 |

loki（repo）と prometheus は、5 を入れる前の測定です。

**残り**: 継承した fact は、importer ごとに一意な分だけ decode と encode をやり直します（weaviate で約 95 万件）。owner package ごとに列を共有できれば、これも消せる可能性があります。importer のいない root の action も、`--no-cache` では読まれない encode をしています。

### V9-119 — fact を importer 間でそのまま共有し、fact のキャッシュを run ごとの 1 ファイルにする（**完了 / 2026-12-23。キャッシュ有りの cold run で cert-manager の cycles −8%・wall −6%、facts は 91 MB → 2.9 MB。fact を使う linter だけの config で gitea instructions −27%・wall −31%・peak RSS −57%**）

V9 の測定は `--no-cache` が中心でしたが、利用者の初回と CI はキャッシュ有りで走ります。cert-manager の repo config では、キャッシュ有りの cold が `--no-cache` より instructions で 9% 多く、その大半が `put_facts` でした（open 0.23s・rename 0.24s・write 0.20s・JSON 化 約 0.25s／CPU 12.9s）。1 run で 1,998 ファイル・91 MB を書き、うち 1,044 ファイルは fact 0 件、バイト数の 87% は contextcheck の package fact（全 importer が依存の分を丸ごと持ち直す）でした。

**直し方**:
1. fact は arena に依存しない値なので、importer ごとの decode・再 encode をやめました。`WireFact`（持ち主の path・objectpath・fact 本体）を export した package が 1 回だけ作り、届く先はすべて同じ `Arc` を持ちます。引き継いだ fact は objectpath の再計算もしません。JSON にするのはキャッシュへ書くときの 1 回だけで、`--no-cache` では一度もしません。`exported_from` の判定は従来どおり import を 1 段越えるたびに行います。
2. キャッシュは `facts/segments/<salt と cwd の hash>/` に、run ごとに 1 ファイル（segment）を書きます。一意な fact を 1 回ずつと、(package, analyzer) ごとの fact 番号の列です。先頭に BLAKE3 があり、壊れたファイルは無いものとして扱います。decode できない fact を含む entry は miss です（その package を解析し直す）。
3. segment が 8 個たまったら、次に書く run が 1 つにまとめます。(package id, analyzer) ごとに最新の entry だけを残すので、大きさは lint の回数ではなく module の大きさで決まります。以前の `facts/` は減ることがありませんでした（開発機で 2 万ファイル・1.1 GB）。**以前の形式のファイルは読みも消しもしません**。

**同一性**: main の `--no-cache` と、cold・warm を比べました。repo config 14 repo と fact 系だけの config 8 repo で、kitex を除き全部バイト一致です。kitex は main 側の 1 回が QF1008 の 3 件を落としたもので（V9-118 に書いた揺れ）、その後は両バイナリ各 24 回とも同じ出力でした。1 ファイルを編集した後の run（依存の fact をキャッシュから読む経路）は 6 組で確かめ、5 組が編集後の main `--no-cache` と一致しました。残る helm は、main を同じ順（cold → 編集）で走らせた出力と一致します（`max-same-issues` で残る 3 件が、キャッシュの効いた package の有無で変わる。以前からの差）。fact を読めているかは action 数で見ました（prometheus の `fact_nilness` は 38、facts を隠すと 120。main と同じ数）。

**実測**（release 2 本、各 3 連続で 1 回目を捨てる、seed あり）:

| 条件 | instructions | cycles | wall | peak RSS |
|---|---|---|---|---|
| cert-manager（repo、キャッシュ有り cold） | 113.1G → 106.4G（−6%） | 45.8G → 42.0G（−8%） | 2.37s → 2.25s | 差は誤差内 |
| gitea（fact 系だけ、`--no-cache`） | 120.2G → 87.7G（**−27%**） | 55.4G → 34.4G | 3.08s → 2.12s | 5.1 → 2.1 GB |
| gitea（repo、`--no-cache`） | 88.5G → 87.8G（−0.8%） | −2% | 差は誤差内 | 差は誤差内 |
| weaviate（repo、`--no-cache`） | 147.2G → 143.9G（−2.3%） | −3.6% | 差は誤差内 | 差は誤差内 |
| prometheus（fact 系だけ、1 ファイル編集後） | 53.4G → 49.7G（−7%） | — | 1.50s → 1.29s | 差は誤差内 |
| restic（fact 系だけ、1 ファイル編集後） | 13.8G → 12.2G（−12%） | — | 0.37s → 0.33s | 481 → 444 MB |

**測り方の注意**: A/B の最中に別プロセスの全ディスク検索が走り、weaviate の wall が +22% に見えました。負荷が抜けた後の測定が上の値です。instructions はその間もほぼ動きませんでした。

**残り**: importer ごとの objectpath の解決は残っています。objectpath を arena の id に直すのは importer ごとに必要な仕事です。

### V9-120 — modernize の `newexpr` が依存のファイルを名前ごとに読み直すのをやめる（**完了 / 2026-12-23。gitea の repo config で instructions −0.7%・cycles −0.9%、modernize だけの config で cycles −1.7〜−5.3%。wall は repo config では誤差内**）

`dep_is_new_like` は、run の対象外の package にある `F` が `func F(x T) *T { return &x }` かどうかを、依存のソースから答えます。memo の鍵が (package, 名前) だったので、名前が変わるたびに依存の全ファイルを読み直していました。前置フィルタも部分文字列 `func New` だったので、`func NewClient` しか無いファイルまで parse していました。

一時カウンタで数えた問い合わせ（modernize だけの config）:

| repo | 呼び出し | 一意な問い合わせ | package | うちメソッドの呼び出し | 答えが true |
|---|---|---|---|---|---|
| gitea | 3,137 | 231 | 109 | 1,642 | 0 |
| weaviate | 12,697 | 562 | 270 | 7,321 | 164 |
| loki | 2,868 | 290 | 163 | 606 | 99 |
| beats | 3,578 | 235 | 153 | 922 | 250 |
| cert-manager | 516 | 92 | 53 | 222 | 11 |

**直し方**:
1. package ごとに 1 回だけ非 test ファイルを読み、`func` の直後の識別子 → ファイルの索引（`DepFuncs`）を作ります。parse はせず、バイト列も持ちません。名前を聞かれたら、その名前を宣言していそうなファイルだけを読んで parse します（object resolution と node id は省く）。
2. メソッドは聞きません。索引が知っているのは関数だけです。
3. import に無い package への問い合わせは記憶しません。以前は `false` を process 全体の memo に入れていて、後から直接 import する package の答えまで決めうる形でした。

**挙動の差**: 最小の 2 module を golangci-lint 2.16.0 で測り、次の点が上流と一致しました。依存に new-like な `func Ptr` があるときの `dep.Box{}.Ptr(v)`（同名のメソッド）と interface 経由の呼び出しは、誤検知でした（2 件）。`func\tTab(…)` と `func /* c */ Odd(…)` は取りこぼしでした（2 件）。**残る差**: 依存の*メソッド*が new-like なとき（`func (Box) Meth(v int) *int { return &v }`）、上流は呼び出しを報告しますが guff は報告しません（以前から）。索引をレシーバの型名まで広げれば答えられます。

**同一性**: modernize だけの config で 7 repo（gitea・weaviate・loki・beats・cert-manager・argo-workflows・rclone）、repo config で gitea（modernize 有効）と weaviate・loki（無効）が main とバイト一致。

**実測**（release 2 本を main・new・new・main の順に各 3 連続、1 回目を捨てる。`--no-cache`、seed あり）:

| 条件 | instructions | cycles | CPU | wall |
|---|---|---|---|---|
| gitea（repo） | 90.3G → 89.7G（−0.7%） | −0.9% | −1.7% | 誤差内 |
| weaviate・loki（repo。modernize は無効なので対照） | 誤差内 | 誤差内 | 誤差内 | 誤差内 |
| gitea（modernize だけ） | 31.8G → 31.0G（−2.4%） | −4.0% | −3.5% | 誤差内 |
| weaviate（modernize だけ） | 62.0G → 60.1G（−3.0%） | −5.3% | −5.6% | 1.83s → 1.79s |
| beats（modernize だけ） | 75.2G → 74.6G（−0.9%） | −1.7% | −1.7% | 誤差内 |

**残り**: ~~`wastedassign` が `buildir` とは別に NAIVE_FORM の SSA を組み直していて、gitea で CPU の約 4.6%（0.48s、うち `build_syntactic_body` 0.35s）です。~~ V9-121 で解消。

### V9-121 — `wastedassign` は、無駄な代入がありうる関数だけ SSA を組む（**完了 / 2026-12-23。gitea の repo config で instructions −3.0%・cycles −5.4%・CPU −5%、`wastedassign` だけの config で instructions −6〜−9%・cycles −10〜−15%**）

`wastedassign` は NAIVE_FORM の SSA を要るので `buildir` を共有できず、package 全体を組み直していました（上流も同じ）。費用のほとんどは SSA の構築で、報告は 127 repo で 1,879 件しかありません。ほとんどの代入は、次に読まれることが構文だけで分かります。

**直し方**（`wastedassign_candidates.rs`）: 関数ごとに代入を並べ、次のどちらかが言えるものを除きます。1 つでも残った関数だけ SSA を組みます。
1. `check_func` が必ず捨てる。次の言及が、囲むブロックの `return`・`break`・`continue` に遮られない読みである（`ast_value_is_read_before_redef` が成り立つ）か、変数がリテラルに捕捉されている。
2. 代入から、別の代入を通らずに読みへ着く経路がある（SSA の答えが「無駄ではない」になる）。文の並びを外側へたどって調べ、迷ったら「無い」と答えます。

合成 `init`、instance と wrapper、import 先の空 package も組みません（この linter は見ないため）。

**2 で踏んだ誤り**（どれも乱数の Go プログラムかレビューで見つかり、corpus では 1 件も出なかった）:
- 到達不能コードの中の読み（`for {}` の後ろの `z++`）。
- `for x = range …` のヘッダの代入の後は必ず本体を通る。本体が `return` すればループの後ろへは行かない。
- **`for` の post 文は、ソースでは本体より前、実行は後。**「ソース順で最初の言及＝時間順で最初」が崩れるのはこの文だけです。
- `x, x = 1, 2` の 1 つ目。
- リテラルの*型*の中の言及（`func(a [len(x)]int) {}`）は捕捉ではない。
- ループの中の type switch の変数（`switch y := v.(type)`）は、節に入るたびに新しい値になる。宣言の言及が無いので「次の周回で読まれる」と誤判定していた。宣言の無い変数は 2 の対象から外す。乱数生成器がこの変数に代入していなかったため 36 万関数でも出ず、レビューで見つかった。

**同一性**: 乱数で作った関数 36 万個（報告 137,949 件）で新旧一致。corpus 127 repo は 1,879 件で同一。type switch の変数への代入を生成器に足した後の約 14 万関数（報告 68,817 件）でも新旧一致（直す前の版は、このうち 528 件を落とす）。golden `wastedassign` に `shapes.go`（40 件）を足し、上流 2.16.0 と全件一致。main はこのうち 3 件が余分でした（`func _` の中の代入と、型引数越しの `range`・`make` の読み。guff-ssa がその部分を組まないため）。

**実測**（release 2 本を main・new・new・main の順に各 3 連続、1 回目を捨てる。`--no-cache`）:

| 条件 | instructions | cycles | CPU | peak RSS |
|---|---|---|---|---|
| gitea（repo） | 90.8G → 88.1G（−3.0%） | −5.4% | 16.4s → 15.5s | 誤差内 |
| gitea（`wastedassign` だけ） | 32.9G → 30.1G（−8.5%） | −11.8% | −2.7% | 975 → 913 MiB |
| weaviate（同） | 61.2G → 55.6G（−9.2%） | −14.6% | −14% | 3,126 → 3,063 MiB |
| loki（同） | 53.3G → 50.0G（−6.2%） | −9.8% | −2.6% | 1,509 → 1,427 MiB |

wall は誤差内です（1.3〜3.6 秒の run で ±6%、向きもそろわない）。SSA を使わない `unconvert` だけの gitea が 29.9G なので、この linter 自身の費用は約 3.1G → 0.2G です。

**残り（2026-12-25 に解消。補助走査と、それを根拠にした上の条件 1 の前半は消しました。COMPAT-HARDENING の同日の項）**: AST の補助走査（`ast_value_is_read_before_redef`）が本物の報告を隠しています。`panic` の直前の代入、全節が `return` する switch の前、`len(配列)` だけの読み、本体が `return` する `for x = range` の 4 形で、上流は報告しますが guff は報告しません（以前から。`shapes.go` では同名の変数で補助走査を外して測っています）。補助走査の理由は「NAIVE_FORM が Load を出さないことがある」で、今も要るかは未確認です。

### V9-122 — gosec の call graph は、要るパッケージでだけ作る（**完了 / 2026-12-25。cert-manager の repo config で instructions −39%・CPU −44%・wall −29%・peak RSS −44%、gosec だけの config で gitea −19%・loki −16%**）

gosec の taint ルール（G120・G702〜G706・G710）は CHA の call graph を共有します。guff はこれを毎パッケージで作っていました。高いのは `ssautil.AllFunctions` で、全 runtime type のメソッド集合と wrapper を組みます。gitea の gosec の CPU の約 36% でした。

**直し方**（`gosec_taint.rs`）:
1. sink の呼び出しが 1 つも無いルールは走らせない。上流 v2.30.0 の `hasSinkCalls` の移植です。sink 探しは、全ルールぶんを 1 回の走査にまとめました。
2. graph を読む箇所は `is_parameter_tainted` だけです。各ルールをまず graph 無しで走らせ、そこに着かなければ答えは graph に依存しないので確定します。着いたら、そのルールの結果を捨てて graph 付きでやり直します。上流には無い絞り込みです。
3. G101 は、名前が一致しない文字列で zxcvbn のエントロピーを先に計算していました。どちらも純粋関数なので、正規表現を先にしました。

一時カウンタで数えたパッケージ数（gosec だけの config）:

| repo | 全体 | sink あり | graph が要る |
|---|---|---|---|
| gitea | 407 | 105 | 58 |
| cert-manager | 221 | 32 | 17 |
| loki | 409 | 139 | 79 |
| minio | 86 | 32 | 23 |

**実測**（release 2 本を main・new・new・main の順に各 3 連続、1 回目を捨てる。`--no-cache`・`GUFF_SEED_PERSIST=0`）:

| 条件 | instructions | cycles | CPU | wall | peak RSS |
|---|---|---|---|---|---|
| cert-manager（repo） | 111.5G → 68.1G（−39.0%） | −43.6% | 14.1s → 7.9s | 2.28s → 1.61s | 1,620 → 915 MiB |
| cert-manager（gosec だけ） | 90.1G → 44.0G（−51.2%） | −58.7% | 10.7s → 4.3s | 1.95s → 1.28s | 1,560 → 779 MiB |
| gitea（同） | 101.5G → 82.1G（−19.1%） | −23.9% | 9.6s → 7.1s | 2.72s → 2.45s | 1,311 → 1,245 MiB |
| loki（同） | 151.7G → 127.1G（−16.2%） | −18.4% | 19.1s → 15.4s | 4.18s → 3.81s | 1,819 → 1,730 MiB |
| k9s（repo） | 76.7G → 73.2G（−4.6%） | −6.0% | −5.7% | −3.5% | −4.0% |

**同一性**: corpus 127 repo、gosec だけ・`uniq-by-line: false` で 73,112 件が一致（位置と文言を並べ替えて比較）。既定の uniq では loki と k9s が run ごとに変わりますが、main 同士でも変わる G602 の 2 件のどちらが残るかだけです。golden `gosec-taint-precheck`（12 件、上流 2.16.0）を足しました。

**残り**: ~~graph が要るパッケージの費用（`all_functions` と `CallGraph::build`）はそのままです。~~ V9-123 で縮めました。

### V9-123 — gosec の call graph に、よそのパッケージの型のメソッドを入れない（**完了 / 2026-12-25。gosec だけの config で instructions −5%・CPU −6〜−7%・peak RSS −7〜−20%、k9s の repo config で CPU −16%・RSS −37%**）

V9-122 のあとも、graph が要るパッケージでは `all_functions`（gosec だけの config の CPU の 6.8〜8.1%）と `CallGraph::build`（1.8〜2.6%）が残っていました。`all_functions` の 85% は、runtime type 1 つずつのメソッド集合と wrapper です。その大半は `*http.Request` や `time.Time` のような、よそのパッケージの型でした。

**直し方**: `ssautil::all_functions_reaching_source` を足し、gosec だけがこれを使います。次を全部満たす型 `T` と `*T` は、メソッド集合を作る前に飛ばします。
- 型引数の無い Named で、ソースから組んでいないパッケージの型。
- 埋め込みフィールドが、どの深さでも同じ条件を満たす。interface の埋め込みがあれば残す（昇格した wrapper が interface を invoke し、CHA がローカルのメソッドへ辺を張る）。

飛ばすメソッドには本体が無く、その wrapper が呼ぶのも本体の無いメソッドだけです。engine が呼び出し元を聞くのは本体のある関数だけなので、答えは変わりません。`all_functions` は上流の `AllFunctions` の移植なので、意味を変えていません。

関数の並べ替えは、同名のときに `FuncId` の `Debug` 文字列で比べていました（"10" が "9" より前になる）。関数が減ると残りの順序まで動くので、番号で比べるようにしました。

**実測**（release 2 本を main・new・new・main の順に各 3 連続、1 回目を捨てる。`--no-cache`・`GUFF_SEED_PERSIST=0`）:

| 条件 | instructions | cycles | CPU | wall | peak RSS |
|---|---|---|---|---|---|
| cert-manager（gosec だけ） | 44.0G → 41.7G（−5.2%） | −6.4% | 4.06s → 3.81s | 1.21s → 1.14s | 776 → 625 MiB |
| gitea（同） | 82.2G → 78.3G（−4.8%） | −7.1% | 7.17s → 6.64s | 2.45s → 2.40s | 1,231 → 1,098 MiB |
| loki（同） | 127.1G → 120.5G（−5.2%） | −7.1% | 14.8s → 13.7s | 3.59s → 3.50s | 1,736 → 1,611 MiB |
| cert-manager（repo） | 68.2G → 65.9G（−3.3%） | −4.5% | −4.5% | −2.8% | 928 → 796 MiB |
| k9s（repo） | 73.2G → 63.3G（−13.6%） | −18.7% | 9.05s → 7.59s | 2.01s → 1.82s | 1,240 → 777 MiB |

**同一性**: corpus 127 repo、gosec だけ・`uniq-by-line: false` で 73,112 件が main と一致。一時ビルドで graph も突き合わせました（graph 5,276 個、ノードは 2,750 万 → 684 万）。125 repo は、本体のある関数の呼び出し元が順序まで一致。残る dagger と external-dns は、1 プロセスで walk を 2 回呼ぶと外部 generic のメソッドが作り直されて比べられないので、別プロセスで名前と命令番号を比べ、残した関数は全部一致しました。golden `gosec-taint-precheck` に 6 件を足し（上流 2.16.0）、単体テスト `test_all_functions_reaching_source_skips_external_methods` を足しました。既定の uniq では gitea・loki・k9s が DIFF になりますが、V9-122 と同じ G602 の揺れです。

**見つけた既存の差（未着手、main も同じ）**: 上流 2.16.0 が出す G702 を、guff が次の 2 つの形で落とします。(1) ローカル型の値を `append(s, x)`（`s` は `[]any`）だけで箱詰めする。`any(x)` なら出るので、append の引数が interface への変換にならないためと見ていますが、コードは未確認です。(2) よその `struct{ *Mid }` で、`Mid` が interface を埋め込む。値の埋め込み `struct{ Mid }` なら出ます。原因は未調査です。

### V9-124 — unparam の到達集合は、答えが要るパッケージでだけ計算する（**完了 / 2026-12-26。cert-manager で instructions −6%（unparam だけ）・−4%（repo config）、CPU −9%・−6%。gitea・cluster-api・k9s・loki は unparam だけで instructions −1.2〜−1.5%**）

unparam は上流の `ssautil.AllFunctions` に当たる集合を `all_functions_reach` で計算します。使い道は 2 つだけです。

- `$thunk`・`$bound`・instantiation wrapper のうち、どれを数えるか。
- このパッケージの generic 型のメソッドのうち、instance のメソッド集合から届くのはどれか（`Reach::instance_methods`）。

これを全パッケージで計算していました。費用の大半は、箱詰めされた型から型の閉包を歩く部分です。依存の型が大きいほど重くなります。

**直し方**:

1. 先に IR から、本体がこのパッケージの関数を指す wrapper を集めます（`names_package_func`。`find_function` と同じく `$thunk`／`$bound` は中を見る）。それ以外の wrapper（`wg.Done`、`slices.Sort[[]int]`、interface の method value）は、unparam が調べる関数について何も言いません。1 つも無く、メソッドを持つ generic 型の宣言も無ければ、歩かずに終わります。
2. 歩くときも、型引数の無いよそのパッケージの Named には降りません。import は循環しないので、その先にこのパッケージの型はありません。型引数があるとき（`atomic.Pointer[u]`）は降ります。

**実測**（release 2 本を main・new・new・main の順に各 3 連続、1 回目を捨てる。`--no-cache`・`GUFF_SEED_PERSIST=0`）:

| 条件 | instructions | cycles | CPU | wall |
|---|---|---|---|---|
| cert-manager（unparam だけ） | 41.09G → 38.71G（−5.8%） | −8.5% | 3.89s → 3.54s | 1.13s → 1.10s |
| cert-manager（repo） | 65.97G → 63.59G（−3.6%） | −5.9% | 7.13s → 6.68s | 1.49s → 1.43s |
| gitea（unparam だけ） | 72.94G → 71.97G（−1.3%） | −1.9% | −2.3% | +0.4% |
| gitea（repo） | 121.79G → 120.47G（−1.1%） | −1.3% | −1.0% | −0.7% |
| cluster-api（unparam だけ） | 47.83G → 47.24G（−1.2%） | −3.1% | −3.4% | −2.3% |
| cluster-api（repo） | 94.72G → 94.10G（−0.7%） | −1.1% | −1.4% | −1.0% |
| k9s（unparam だけ） | 52.47G → 51.70G（−1.5%） | −4.0% | −2.2% | +0.3% |
| loki（unparam だけ） | 110.74G → 109.18G（−1.4%） | −2.2% | −2.2% | +0.7% |

peak RSS は ±3% で、差とは言えません。wall も cert-manager 以外は揺れの範囲です。

**同一性**: corpus 127 repo、unparam だけ・`uniq-by-line: false` で 6,366 行が main と一致。乱数の Go パッケージ 1,600 個（wrapper・generic・よその型・箱詰め・到達しない場所の組み合わせ）でも 16,100 件が main と一致しました。golden `unparam-reachgate`（10 件、上流 2.16.0）と単体テスト `unparam_skips_the_reach_walk_only_when_nothing_depends_on_it` を足しました。飛ばす側と歩く側を、パッケージ単位で 1 つずつ置いています。

**見つけた既存の差（main も同じ）**: 乱数では上流の 16,172 件のうち 72 件を落とします（余分は 0）。見た 1 件は、`atomic.Pointer[dep.Phantom[u]]` のように使われない型引数の中にある `u` を到達とみなすためでした。`all_functions_reach` のコメントにある、黙る側への近似です。残りの形は分類していません。

### V9-125 — パッケージや式ごとに繰り返していた準備をやめる（設定の正規表現・再パース・型探し）（**完了 / 2026-12-26。repo config・`--no-cache` で cri-o instructions −31%・CPU −30%、cert-manager −4.3%・−5%、cluster-api −3.3%・−4%**）

答えが変わらない準備を、`run` のたびに（＝パッケージごとに）やり直している箇所が 4 種類ありました。

| 箇所 | 無駄 | 直し方 |
|---|---|---|
| 設定の正規表現（`unqueryvet`・`importas`・`gosec` ほか 20 ファイル） | 上流は `New` で 1 回だけコンパイルする。guff は `run` のたび。`unqueryvet` は**文字列リテラルごと**に 4 本以上で、cri-o では CPU の 31% | `guff_analysis::regex_cache::cached_regex`。パターン → 結果をプロセス内で覚える |
| `protogetter` の生成ファイル判定 | 先頭のコメントを見るためだけに、全ファイルをディスクから読み直してフルパース | `Code generated by` を含むファイルだけ `scanned_file_comments`。パースはしない |
| `testableexamples` | 全 `_test.go` を読み直してフルパース | load 済みの構文木で example を探し、あるファイルだけコメントをスキャン |
| `contextcheck` の `find_named_type` | `context.Context` などを探すのに object arena 全体を最大 3 回走査 | パッケージを引いて scope で名前を引く |

**注意点**:

- `cached_regex` が返すのは clone です。コンパイル済みの本体は共有し、作業領域の pool は呼び出し側ごとに別なので、並列のパッケージ同士で取り合いません。設定由来のパターン専用です。解析対象のソースから作ったパターンを渡すと、表が際限なく増えます。
- `protogetter` の前置チェックは、`\r` を含むファイルではスキャンに進みます。scanner がコメントから `\r` を除くので、`Code\r generated by` も一致するためです。

**実測**（profiling ビルド 2 本を main・new・new・main の順に各 3 連続、1 回目を捨てる。`--no-cache`・`GUFF_SEED_PERSIST=0`）:

| 条件 | instructions | cycles | CPU | wall |
|---|---|---|---|---|
| cri-o（repo） | 58.64G → 40.22G（−31.4%） | −32.1% | 5.54s → 3.87s | 1.35s → 1.02s |
| cert-manager（repo） | 82.53G → 78.97G（−4.3%） | −7.6% | 8.70s → 8.27s | 1.96s → 1.95s |
| cluster-api（repo） | 90.01G → 87.06G（−3.3%） | −3.6% | 10.51s → 10.09s | 2.02s → 1.98s |
| gitea（repo） | 112.71G → 112.50G（−0.2%） | −0.2% | −0.4% | +0.1% |
| gitea（unqueryvet だけ） | 261.04G → 62.67G（−76.0%） | −76.3% | 22.61s → 5.20s | 6.08s → 1.95s |
| cert-manager（protogetter だけ） | 33.62G → 32.18G（−4.3%） | −4.5% | −7.0% | −4.1% |
| cert-manager（testableexamples だけ） | 32.58G → 31.97G（−1.9%） | −2.7% | −2.9% | −2.3% |
| cert-manager（contextcheck だけ） | 58.92G → 58.18G（−1.3%） | −2.4% | −2.7% | −1.0% |

gitea の repo config は、対象の linter をほとんど有効にしていません。peak RSS は −2.3〜+4.2% で、差とは言えません。

**同一性**: 触った 20 linter だけの config（`uniq-by-line: false`）で、corpus 127 repo・435 万行が main と一致しました。`contextcheck` は一時的な照合コードで新旧の型探しを 8 万回以上比べ、不一致は 0 でした。seed が hit する run（cert-manager・cri-o・traefik）でも同じです。golden `protogetter-header-shapes`（4 件）と `testableexamples-comment-shapes`（5 件）を足しました。どちらも main でも一致します。

**見つけ方**: `scripts/perf-profile.py --callers 'Regex::new$|parse_file$|fs::read::inner$'` で呼び出し元を並べると、analyzer の `run` が直接出てきます。linter 別の包含だけでは、1 つずつが小さくて目に留まりません。repo を変えて見ることも必要で、cri-o の 31% は cert-manager などの profile には出ませんでした。

### V9-126 — misspell の訂正辞書を、設定があるときもプロセスで 1 回だけ作る（**完了 / 2026-12-26。`ignore-rules` のある loki の repo config で instructions −3.7%・CPU −5%、k9s −1.2%・−3%**）

`misspell` は、既定の辞書（`DEFAULT_US` など）を共有していました。しかし `ignore-rules` か `extra-words` があると、`Replacer::from_options` が `run` のたびに（＝パッケージごとに）約 3 万件の map を作り直していました。上流は `New` で `createMisspellReplacer` を 1 回だけ呼びます。

**直し方**: 正規化した `(locale, extra-words, ignore-rules)` をキーにして、作った `Replacer` をプロセス内で覚えます（`CONFIGURED`）。中身は `Arc` なので clone は安価です。`--watch` で設定が変わりうるので、キーなしの `OnceLock` にはしていません。`mode` は辞書に関係しないので、キーに入れていません。

**実測**（profiling ビルド 2 本を main・new・new・main の順に各 3 連続（loki の repo config だけ各 2 連続）、1 回目を捨てる。`--no-cache`・`GUFF_SEED_PERSIST=0`）:

| 条件 | instructions | cycles | CPU | wall | peak RSS |
|---|---|---|---|---|---|
| loki（misspell だけ） | 104.76G → 98.59G（−5.9%） | −5.5% | 11.36s → 10.70s | −1.8% | −4.0% |
| loki（repo） | 168.75G → 162.54G（−3.7%） | −4.7% | 19.34s → 18.43s | −1.4% | −2.8% |
| k9s（repo） | 63.64G → 62.87G（−1.2%） | −1.9% | 8.53s → 8.26s | −2.8% | −4.3% |

wall と RSS の差は揺れの範囲です。`ignore-rules` も `extra-words` も無い設定では、通る経路は変わりません。直した後の misspell は、loki（misspell だけ）の CPU の 3.2% です。

**同一性**: corpus で `ignore-rules` を持つ 9 repo を、misspell だけ・`uniq-by-line: false` で main と比べて一致。repo の設定のままだと grafana の 316 件以外は 0 件なので、`locale: UK` と `extra-words` を足した設定でも比べ、8 repo・82,807 件が一致しました（photoprism はこの設定を作れず対象外）。 golden `misspell-rules`（21 件）と `misspell-rules-uk-restricted`（16 件）を足しました（上流 2.16.0。main でも一致）。`misspell` の設定を測る golden はこれが最初です。

**見つけた既存の差（同日に修正済み。COMPAT-HARDENING 2026-12-26 の misspell の項）**: `mode: restricted` で、コメントに訂正がある行は、上流の `ReplaceGo` が**行全体**を調べ直します。そのため `fobar := 1 // LANGAUGE` では、コードの `fobar` も報告されます。guff はコメントの中だけを見るので落とします。

### V9-127 — native で決められないファイルを、goimports 1 プロセスにまとめて渡す（**完了 / 2026-12-26。argo-cd の repo config で wall 61.8s → 約 11s、sys 289s → 約 26s**）

native の goimports は、module cache を探さないと決められないファイル（`NeedsResolver`）と cgo のファイルを、system の `goimports` に渡します。これまでは 1 ファイルにつき 1 プロセスで、**プロセスごとに module cache 全体を走査していました**。argo-cd では `test/e2e/*_test.go` の 11 本だけが該当し、その走査が 8 並列で走って、`run` の時間の大半を占めていました（goimports を外した run は 3.4s）。

**直し方**: check では、該当ファイルを後回しにします（`Formatter::format_or_defer` が `None` を返す）。全ファイルを見終えてから、まとめて 1 プロセスに渡します（`format_deferred`）。

- `-l` は使いません。`-l` だと、整形だけが違うファイルももう 1 本ずつ聞き直すことになり、走査が繰り返されます。複数のパスを渡した goimports は整形結果を続けて stdout に書くので、間に 1 行だけの区切りファイル（`package guffsep_…`）を挟んで切り分けます。
- **共有プロセスの答えは、import の追加・削除・改名が無いときだけ使います**（出力が元のまま、または native の format-only と同じ）。それ以外は従来どおり 1 本ずつ聞き直します。同じプロセスのファイルは resolver を共有し、1 回走査した後は、build tag で全ファイルが外れる package の名前も分かるようになります。すると 2 本目以降の答えが、単独で聞いたときと変わります（`run.build-tags: [e2e]` と、名前が推測と違う package の import 3 本の再現で、指摘が 5 行目から 6 行目にずれました）。golangci はファイルごとに新しい resolver を使うので（x/tools `imports.Process` が毎回 `ProcessEnv` を作る）、合わせる先は単独の答えです。2.16.0 の `fmt --diff` でも 3 本とも import が消えました。
- 残る差: import を変えない共有の答えが、単独なら import を足していた場合。sibling が import する名前が推測と違う package で、その推測名を未解決の参照と sibling の両方が使っている形に限られます。実例は見つかっていません。
- プロセスが失敗したとき（1 本でも構文エラーがあると非 0）と、区切りの数が合わないときは、従来どおり 1 本ずつに戻します。goimports が無い環境の挙動（format のみ）も同じです。
- goimports は自分でファイルを読み直すので、読んだ後に内容が変わっていたら、その 1 本は結果を捨てて個別に整形します。古い内容の hash に新しい内容の結果を cache しないためです。
- 結果がそろうまで cache（pack・複合レコード・単独レコード）には書きません。
- コマンド行は 24,000 byte で分割します（Windows の上限が 32,767 文字）。
- `guff fmt` と `--fix` は 1 本ずつのままです。

**実測**（argo-cd の repo config、`--no-cache --timeout 10m`、go1.27.5、system goimports は x/tools v0.48.0）:

| | wall | user | sys | instructions | peak RSS |
|---|---|---|---|---|---|
| main（1 回） | 61.79s | 104.7s | 289.0s | 115.2G | 1547 MB |
| 変更後（2 回） | 10.70s・10.64s | 30.9s・28.9s | 26.6s・25.9s | 138.9G・114.1G | 1593・1566 MB |

**効果は module cache の大きさで決まります。** この開発機の cache は数十 GB あり、CI のように小さい環境では差も小さくなります。該当ファイルが 0〜1 本の repo では、実行内容は変わりません。残りの約 7s は 1 回分の走査で、上流も同じ走査をします。instructions は guff 本体だけの値で、子プロセスの分は入っていません（同じバイナリでも 114〜139G と揺れたので、差は読み取れません）。

**効かない repo**: 該当ファイルの import がどれも直される repo では、聞き直しになるので起動回数は減らず、最大で 1 バッチ分増えます（goimports だけの config で kubernetes 61 → 62、buildah 3 → 4、dagger 162 → 154）。goimports を CI で守っている repo は指摘がほぼ 0 件なので、この形にはなりません。

**同一性**: argo-cd の repo config で出力（160 行）が main と一致しました。cache を使う 1 回目と 2 回目も同じです。goimports だけの config では、corpus 127 repo すべてが main と一致しました（`GOMODCACHE` を空にして測定。38 repo が system goimports を使い、うち 25 repo は 2 本以上）。goimports の起動回数は milvus で 86 → 1、ollama で 21 → 1、velero で 15 → 1、argo-cd で 11 → 1 です。module cache が空でも、milvus の wall は 6.4s → 3.5〜3.8s に縮みました。起動回数・cache・失敗時の戻り・import が変わるときの聞き直しは、記録用スクリプトを使う単体テスト（`goimports.rs` の `deferred`）で固定しました。

**見つけた既存の差（未対応）**: 上の再現で import 宣言が丸ごと消えるとき、`golangci-lint run` 2.16.0 は 6 行目を、guff は main も含めて 5 行目を報告します。直し方の内容は同じで、報告行だけの差です。

**同一性を速く測るには**: `GOMODCACHE` を空のディレクトリに、`GOPROXY=off` にして goimports だけを有効にすると、走査がなくなり 127 repo × 2 バイナリが 2 分半で終わります。import を追加する形はこの方法では測れないので、実際の cache で scratch module を別に測りました（追加・追加＋削除・CRLF・末尾改行なし・cgo・generated、main と一致）。

### V9-128 — 未解決の instance を探すのに、依存の型を全部走査しない（**完了 / 2026-12-27。nomad の repo config で cold の wall −19%・hit −11%、prometheus の cold −14%**）

`Checker::resolve_deferred_instances` は、underlying がまだ無い generic の instance を探すために、`1..=types.len()` を毎回全部見ていました。この範囲には、全パッケージで共有する seed の base も入ります（datadog-agent で最大 188 万型、argo-cd で 62 万型）。seed を作る側も含めてパッケージの型検査のたびに通るので、「型の総数 × パッケージ数」の費用でした（argo-cd で 3,664 回）。V9 が何度か「`check_files` の self 6〜7% は inline の塊」としていた箇所の、少なくとも nomad での中身がこれです。

該当する要素は、overlay も含めた arena 全体で**最大 13 個**です（corpus 125 repo。全 127 のうち docker-cli と pulumi は load に失敗して型検査まで進まない）。

**直し方**: `TypeArena` が、該当する base の id を昇順の列（`base_open_instances`）で持ちます。base が増えるのは `freeze` と `extend_base` だけなので、その時に追加分だけを調べて足します。`extend_base` は intern のために追加分をもともと 1 回走査しています。`shared_clone` では `Arc` を共有します。

- 列は「base に入った時点で該当したもの」で、読むときに現在の値（private patch 込み）で判定し直します。underlying が `Some` から `None` に戻る経路は無いので、余分に持つことはあっても漏れません。
- 「overlay だけを見る」にはしていません。展開を打ち切られて base に残った instance は、今は別パッケージの checker が展開し直しています。飛ばすと挙動が変わりえます。
- overlay（そのパッケージ自身の型）は、これまでどおり全部見ます。`Layered::get` には触れていません。

**実測**（profiling ビルド 2 本を main・new・new・main の順に各 3 連続、1 回目を捨てる。repo config・`--no-cache`。cold は `GUFF_SEED_PERSIST=0`、hit は保存済みの seed を使う run）:

| 条件 | instructions | cycles | CPU | wall | peak RSS |
|---|---|---|---|---|---|
| nomad（cold） | 64.94G → 54.46G（−16.1%） | −21.7% | 5.96s → 4.82s | 1.45s → 1.17s（−19%） | −0.1% |
| nomad（hit） | 39.97G → 36.95G（−7.5%） | −10.7% | 4.34s → 3.96s | 0.79s → 0.70s（−11%） | −0.3% |
| prometheus（cold） | 82.05G → 72.84G（−11.2%） | −11.4% | 9.95s → 8.73s | 2.13s → 1.84s（−14%） | 0.0% |
| prometheus（hit） | 53.61G → 51.79G（−3.4%） | −3.0% | 7.59s → 7.28s | 1.37s → 1.30s（−5%） | −0.5% |
| weaviate（cold） | 181.52G → 160.94G（−11.3%） | −12.1% | 22.55s → 19.51s | 4.99s → 4.30s（−14%） | +0.1% |
| gitea（cold） | 118.44G → 108.92G（−8.0%） | −8.3% | 12.66s → 11.72s | 3.08s → 2.86s（−7%） | +0.1% |
| podman（cold） | 30.60G → 27.72G（−9.4%） | −7.2% | 4.53s → 4.36s | 1.03s → 0.98s（−4%） | +1.9% |
| podman（hit） | 18.29G → 17.67G（−3.4%） | −3.0% | 3.88s → 3.83s | 0.75s → 0.73s（−2%） | +0.8% |

**同一性**: 旧走査と新しい列挙を両方呼んで id の列を比べる一時ビルドを corpus 125 repo に流し、228,717 回の呼び出しで不一致は 0 でした。同じ実行で、standard の 5 linter（`uniq-by-line: false`）の出力 33.5 万行も main と一致しています。debug ビルドでは同じ比較を `debug_assert!` で毎回行います。単体テストは、`freeze`・`merge_wave`（2 wave）・patch の 3 経路です。

**次の候補**（V9-129 で完了）: nomad の `is_generated_bytes`（seed hit で CPU の約 5.6%、下調べの profile）。`code::is_generated` 系が呼ばれるたびに、ファイル全体を行ごとに調べ直している可能性があります。

### V9-129 — 生成ファイルの判定で、メソッドごとにファイル全体を走査しない（**完了 / 2026-12-27。nomad の repo config・seed hit で instructions −6.3%、CPU −4.6%**）

ST1016 は、レシーバのあるメソッドごとに「このファイルは生成されたものか」を聞きます。`generated` fact を `requires` していなかったので、そのたびにファイル全体を行ごとに走査していました。nomad の `structs.go`（301 KB、メソッド 366 個）だけで約 110 MB を読む計算です。profile では、nomad の CPU の 6.2% が `is_generated_bytes` で、うち 6.0% が ST1016 経由でした。

**直し方**

- ST1016 が、上流の `code.IsGenerated` と同じく `generated` の fact を引きます。走査は package ごとに 1 回です。
- 走査そのものは、行に分けず、`// Code generated ` と `// Created by cgo - DO NOT EDIT` を `memmem` で探します。行頭にある一致だけを判定します。指摘のたびに走査する他の check にも効きます。
- 行の判定を、メモリ上の版とディスクから読む版で共有しました（`classify_line`）。

**実測**（profiling ビルド 2 本を main・new・new・main の順に各 3 連続、1 回目を捨てる。repo config・`--no-cache`・保存済みの seed を使う run）:

| repo | instructions | cycles | CPU | wall | peak RSS |
|---|---|---|---|---|---|
| nomad | 37.40G → 35.05G（−6.3%） | −4.8% | 3.84s → 3.67s | 0.70s → 0.69s（−2%） | −0.2% |
| podman | 18.00G → 17.82G（−1.0%） | −0.8% | −0.6% | 0.0% | −0.5% |
| gitea | 82.28G → 81.79G（−0.6%） | −0.6% | −0.6% | −0.8% | +0.2% |
| prometheus | 51.84G → 51.73G（−0.2%） | −0.6% | −3.1% | −5.8% | +0.1% |

prometheus の CPU と wall は、instructions の差から見て揺れの範囲です。効くのは ST1016 が有効で、メソッドの多い大きなファイルがある repo です。

**同一性**: 旧実装と新実装を corpus と GOROOT の `.go` 308,364 本（うち生成 57,574 本）に直接かけて、差は 0 でした。staticcheck の全 check・unused・ineffassign を `generated: disable`・`uniq-by-line: false` で有効にした出力も、25 repo で main と一致しています。単体テストは、手で選んだ 25 形と、断片を乱数でつないだ 20 万件を、1 行ずつ見る参照実装と比べます。

**ついでに上流に揃えた形**: ヘッダが改行の無い最終行にあって `\r` で終わるファイルを、保持バイトの版だけが「生成」と判定していました。golangci-lint 2.16.0 は「生成ではない」とします（ST1016 で確認）。prefix と suffix の間が UTF-8 でないヘッダは、上流のソースと同じく「生成」にしました。こちらは上流でも guff でも型エラーになるので、出力では確かめられません。

### V9-130 — native lister が、import path の解決と go.mod の読み取りを繰り返さない（**完了 / 2026-12-27。datadog-agent の repo config・cold で wall −16%・instructions −16%、loki は instructions −7%**）

パッケージ一覧（native list）は、一覧キャッシュに当たらない run の最初に必ず走ります。datadog-agent（`go.work` に 190 モジュール）では 3.2s かかり、うち約 2.0s は 1 スレッドで進む fan-out でした。profile で見つかった無駄は 2 つです。

- **`resolve_import`（CPU 1.97s）**: import 1 本ごとに、全モジュールの `require` と `replace` を先頭から走査していました。同じ path を importer の数だけ解決し直します。答えは path と「import 元が GOROOT か」だけで決まるので、一覧 1 回の間だけ覚える `Resolver` を挟みました。失敗は覚えません。
- **`fill_roots`（CPU 1.05s、うち go.mod のパース 0.79s）**: package ごとに、GOROOT・GOPATH・自分のディレクトリの symlink を解決し、モジュールの go.mod を読み直していました。lister は、そこで決まる `root`・`goroot`・`import_path` を 1 つも読みません。省いた入口 `Context::scan_dir` を足して、lister だけがそちらを使います。

`starts_directive` が呼ばれるたびに文字列を 2 本作っていたのも、`strip_prefix` にしました。

**実測**（release 2 本を交互に、キャッシュは毎回空。misspell だけの行は datadog-agent 3 回・他 2 回、repo config の行は各 3 回のうち後の 2 回。括弧の無い値は範囲の中ほど）:

| repo・設定 | native list | instructions | wall |
|---|---|---|---|
| datadog-agent・misspell だけ | 3.15s → 1.18s | 164.0G → 119.9G（−27%） | 7.05s → 5.1s |
| datadog-agent・repo config | 3.28s → 1.35s | 273.2G → 229.4G（−16%） | 10.2s → 8.6s |
| loki・repo config | 0.97〜1.27s → 0.77s | 162.8G → 151.0G（−7%） | 4.1〜4.5s → 3.9s |
| prometheus・misspell だけ | 0.25s → 0.20s（2 回目） | 43.5G → 41.6G（−4%） | 1.19s → 1.15s |

peak RSS の差は ±3% 以内で、向きも揃いません（揺れの範囲）。一覧キャッシュに当たる run には効きません。

**同一性**: `list_packages` の応答を `Debug` で全部書き出し、corpus 127 repo × テスト有無（延べ 32.5 万 package、bail の文言も含む）で main と一致しました。datadog-agent と loki の repo config の指摘も一致しています。テストは、同じ path を GOROOT とモジュールの両方が import する形（`from_standard` を鍵から外すと落ちる）、`go.work` で版の違う `require`・入れ子の module path・module の `replace`、`scan_dir` と `import_dir_with` の一致を足しました。

**次の候補**（V9-131 で完了）: datadog-agent の CPU の約 5%（0.6s）が `guff_constant::ops::binary_op` の `memmove` です（`const_decl` 経由）。長い文字列定数を `+` でつなぐ宣言で、足すたびに左辺を丸ごと写しているように見えます（未確認）。

### V9-131 — 文字列定数の `+` を、読まれるまで連結しない（**完了 / 2026-12-27。datadog-agent の repo config で peak RSS 13.0 GB → 2.9 GB・instructions −6%、beats の metricbeat で 10.8 GB → 1.7 GB・−8%**）

型検査は、途中の式の値もすべて保持します。`"a" + "b" + …` が n 項なら値も n 個あり、guff は 1 個ずつ平らなバイト列で作っていたので、メモリがソースの長さの二乗で増えていました。実在する例は `cloud.google.com/go/compute/apiv1/computepb`（約 2 万 4 千項のファイル記述子）で、依存に入っているだけで約 10 GB を使います。メモリ 7 GB の CI runner には載らない量です。

go/constant の `stringVal` と同じく、和は両辺への参照だけを持ち、中身を聞かれたときに 1 回だけ連結します（`guff_constant::StringVal`）。上流と変えた点は 2 つです。

- 64 バイト以下の和はその場で連結します。遅延させるための node の方が大きいからです。普通のコードの短い連結は、今までと同じ形のままです。
- 連結と解放は、再帰ではなく明示的なスタックで行います。Go の実装は右に深い鎖で再帰しますが、guff の worker のスタックは 8 MiB 固定です。

長さは node が持つので、`len`・添字の範囲検査・2e9 バイトの上限検査は連結しません。連結の前に長さだけ調べていた `Checker::string_too_long` は不要になり、上流どおり `overflow` の中の検査だけにしました。

**実測**（release 2 本を交互に各 2 回、キャッシュは毎回空。値は範囲の中ほど）:

| 対象・設定 | peak RSS | instructions | wall |
|---|---|---|---|
| datadog-agent・repo config | 13.0 GB → 2.9 GB | 231G → 217G（−6%） | 7.6〜9.7s → 6.6s |
| beats `./x-pack/metricbeat/...`・repo config | 10.8 GB → 1.7 GB | 103G → 95G（−8%） | 3.6〜4.4s → 2.9s |
| beats の `gcp/metrics/compute` だけ・errcheck だけ | 10.5 GB → 0.5 GB | 22.7G → 12.4G | 1.7s → 0.5s |
| 400 バイト × 4,000 項の合成例・errcheck だけ（1 回） | 3.6 GB → 38 MB | 3.8G → 0.4G | 0.36s → 0.02s |

長い連結の無い repo では変わりません（cert-manager と gitea の repo config を各 3 回で、instructions の差は ±0.2% 以内、RSS は揺れの範囲）。

**同一性**: 定数を読む linter（goconst の `match-constant`・gosec・staticcheck の全 check・govet の全 analyzer・modernize・revive など 16 個）を `uniq-by-line: false` で有効にした出力は、corpus 127 repo のうち 126 で main とバイト単位で一致しました。残る opa は G304 などの並び順が main 同士でも毎回変わる repo で、行を並べ替えると一致します。

**次の候補**: この設定の opa は、変更の前後とも peak RSS が約 12 GB です。どの linter が使っているかは調べていません。→ gosec G602 でした（V9-132 で完了）。

### V9-132 — gosec G602 が、同じ slice の指摘を訪問のたびに複製しない（**完了 / 2026-12-27。G602 だけを有効にした opa で peak RSS 12.7 GB → 0.68 GB・instructions 59G → 14G**）

`track_slice_bounds` は上流の `trackCache` と同じく、(slice, 容量) ごとに見つけた指摘の列を持ち、同じ組に当たるたびに列を足し直していました。1 つの再スライスは 2 回たどられる（`check_all_slices_bounds` と呼び出し元）ので、`path[1:]` を 8 か所で自分に渡す関数では、列が段ごとに何倍にもなります。opa の `internal/edittree` がこの形です。

**直し方**: 列を持つのをやめ、訪問済みの組の集合だけにしました。見つけた指摘は、走査の入口が渡した列へ直接書きます。キャッシュは入口ごとに空から始まるので、当たったときに足される指摘は、必ず同じ列に入ります。列の行き先は命令を鍵にした map なので、重複は結果に効きません。集合を入口の間で共有すると結果が変わりえます。深さ 20 の近くで初めて入った組は途中で打ち切られ、後から浅い深さで来た走査がその先へ進めなくなるためです。

| 対象（`--no-cache`・G602 だけ、各 1 回） | peak RSS | instructions |
|---|---|---|
| opa `./internal/edittree/...` | 11.8 GB → 0.16 GB | 64.8G → 1.6G |
| opa `./...` | 12.7 GB → 0.68 GB | 59.4G → 14.1G |
| 単体テストの fixture（8 か所の再帰・長さ 4） | 2.2 GB → 17 MB | 未測定 |

opa 自身の config は gosec が無効なので、その設定での実行は変わりません。上流 2.16.0 は `internal/edittree` でも単体テストの fixture でも終わりませんでした（それぞれ 8 分・約 3 分で停止）。

**同一性**: G602 だけを `uniq-by-line: false` で有効にした出力は、corpus 127 repo（うち docker-cli と pulumi は両側とも読み込みに失敗し、比較になっていません）と、再スライス・再帰・`append`・`len` の guard を乱数で組んだ 60 パッケージ（約 790 件）で、main とバイト単位で一致しました。上流とは、終わる大きさの形を集めた golden `gosec-g602-recursive`（16 件）で一致しています。

### V9-133 — cgo のファイルと、依存モジュールの package 名を、外部の `goimports` に聞かない（**完了 / 2026-12-28。repo config で tailscale の wall 6.4s → 1.7s、teleport 12.0s → 5.9s**）

V9-127 でまとめて渡すようにした後も、外部の `goimports` は起動 1 回ごとに module cache 全体を走査します。該当ファイルが 1 本でもあれば、その 1 回が run の大半を占めていました。渡す理由の多くは、走査しなくても答えの出るものでした。

- **`C.CString`**: goimports は `C` を「import していないパッケージ」とみなして探します。`C` という名のパッケージは無いので必ず見つからず、上流は手元の修正だけで終えます（`lastTry`）。
- **依存モジュールの package 名**: go.mod の `require`・`replace` か `vendor/` から、ディレクトリが決まります。上流はここで `go list -m` を使います。

**直し方**（`crates/guff-fmt/src/native/goimports/names.rs`）: go.mod から依存のディレクトリを引き、package 句を読みます。cgo のファイルは、足りないものが `C` だけなら自前で答えます。**go.mod だけでは `go list -m` の答えが決まらない構成は、これまでどおり外部に任せます**: go.work、`GOWORK`・`-mod`・`-modfile` の指定、作業ディレクトリが別のモジュール、go.sum に無い版、ツリー内の `replace` 先がより新しい版を要求している、`modules.txt` と go.mod の不一致、`vendor/` がある `go 1.27rc1`、引用符やタブを使った go.mod の行。

**実測**（release 2 本を交互に 2 回ずつ、`--no-cache`。開発機の module cache は 53 GB、`goimports` は x/tools v0.48.0）:

| repo・設定 | wall | user | sys |
|---|---|---|---|
| tailscale（repo config） | 6.4s → 1.7s | 13.4s → 5.8s | 25.8s → 1.4s |
| teleport（repo config） | 12.0s → 5.9s | 45.1s → 26.4s | 29.4s → 2.5s |
| tailscale（goimports だけ） | 5.7s → 1.3s | 9.1s → 2.3s | 24.0s → 1.0s |
| teleport（goimports だけ） | 10.2s → 3.1s | 20.8s → 7.7s | 29.6s → 1.7s |
| ollama（goimports だけ） | 8.1s → 0.63s | 10.3s → 1.1s | 23.0s → 0.54s |
| node_exporter（goimports だけ、1 回） | 5.8s → 0.42s | 7.4s → 0.33s | 22.1s → 0.59s |
| prometheus（goimports だけ、該当ファイル無し） | 0.58s → 0.58s | 同じ | 同じ |

効果は module cache の大きさで決まるので、小さい環境ではこれより小さくなります（未測定）。peak RSS は変わりません。整形キャッシュに当たる run と、`goimports` を入れていない環境の時間も変わりません。

**corpus 127 repo**（goimports だけの config）: 外部に渡すファイルは 571 → 443 本。13 repo（buildah・cosmos-sdk・dubbo-go・harness・lima・node_exporter・ollama・rclone・skopeo・tailscale・telegraf・teleport・trivy）で 0 本になりました。

**上流との一致**: 自前で答えるようになった 128 本を 1 本ずつ 2.16.0 の `fmt --diff` と比べ、全部一致しました。依存の置き方 8 通り × import の形 225 通りでは、`goimports` のある環境で main から悪くなったものは 0、無い環境で上流と一致する数は 814 → 1,098 です。**`goimports` が無い環境では指摘が増えます**: buildah 3・telegraf 6・skopeo 1・trivy 1 件（どれも上流が出す、名前の書き足し）。

**残り**: argo-cd（11 本）は、dot import した変数（`X.Group`）が未解決の参照に見えるため、まだ外部に渡ります。kubernetes・dagger・datadog-agent も大半が残っています。「見つからない」と言うには module cache のディレクトリ名を走査する必要があり、その費用を測ってから決めます。

### V9-134 — 見つからない package を、ツリーの中で答えが決まるときは外部の `goimports` に探させない（**完了 / 2026-12-28。dagger の goimports だけの run で wall 約 18 分 → 22s**）

V9-133 の残りのうち dagger（162 本）を片付けた。docs のスニペット（`dagger/my-module/internal/dagger` を import し、`dag.Container()` を呼ぶ `main.go`）は、生成コードが無いので `dag` が未解決の参照になる。上流はそれを module cache 全体から探し、`replace dagger.io/dagger => ./sdk/go` が指すツリー内の `dagger.io/dagger/dag` を足す。外部の `goimports` はファイル 1 本ごとに module cache 全体を走査するので、dagger では 1 本 5 秒前後かかり、run 全体が 10 分を超えていた。

**直し方**（`crates/guff-fmt/src/native/goimports/search.rs`・`names.rs`・`fix.rs`）:

- **どのモジュールにも無い import パス**（`names.rs` の `no_module_provides`）: 上流の `findPackage` は build list のモジュールを**文字列の前方一致**で探す。最初の要素にドットの無いパスに前方一致しうるのは、ドットの無いモジュール（主モジュールか go.mod の `replace` でしか build list に入らない）だけなので、go.mod と go.sum から「無い」と言える。上流はそのとき、パスから推した名前を使う。vendor と go.work のときは使わない。
- **ツリーの中での探索**（`search.rs`）: 上流の `ResolveReferences` は候補を `distance`（ファイルのディレクトリからの相対パスの要素数）、import パスの長さ、パスの順に並べ、記号のそろう最初の候補を採る。module cache と GOROOT の下の候補は、そのルートまでの距離＋1 より近くならない。ツリー内（主モジュールとローカルの `replace` 先）の候補がそれより**厳密に近い**ときだけ自前で答える。
- **外部に任せる形**: ツリーに symlink がある、ファイルのディレクトリやルートが実体パスでない、入れ子のモジュール（build list に無い）か最上位の `vendor/` に候補がある、package 名の違う近い候補が記号を持つ（module cache の版が `canonicalize` で名前を変えうる）、module cache に、ローカルのモジュールパスに文字が続くだけのモジュール（`example.com/m` に対する `example.com/mx`）か、親モジュールの中のそういうディレクトリ（`example.com/repo/sdk` に対する `example.com/repo@v1/sdkgo`）がある、ツリー内のモジュール同士で同じことが起きる、2 つの `replace` が同じディレクトリを指す、参照名が予約語か `C`。

**実測**（開発機、module cache 53 GB、外部の `goimports` は x/tools v0.48.0）:

| repo・設定 | 外部に渡す本数 | wall |
|---|---|---|
| dagger（goimports だけ、`--no-cache`） | 162 → 10 | 1,072s（1 回。途中でビルドと競合）→ 22s（2 回） |

本物の `goimports` を使った dagger の run は、main と issue の集合が同じ（161 件）。

**corpus 127 repo**（goimports だけの config）: 外部に渡す本数は 443 → 291。変わったのは dagger だけ。外部を必ず失敗させた比較で、dagger 以外の 126 repo は issue の集合が main と同じ（計 1,282 件）。

**上流との一致**: 自前で答えるようになった dagger の 152 本を、x/tools v0.53.0 の `imports.Process(filename, src, nil)`（golangci-lint 2.16.0 の goimports と同じ呼び方）と 1 本ずつ比べ、全部バイト一致。単体テストの 11 形は同じ道具で測った（入れ子のモジュール・名前の違う近い候補の 2 形は、上流は答えを出すが guff は外部に任せる）。

**残り**: kubernetes（104 本）・datadog-agent（79 本）は go.work があるので、依存の名前を引かない（V9-133）。argo-cd（11 本）は dot import した変数が未解決の参照に見え、ツリー内に同名の package が無いので module cache 次第。build 制約の release タグは PATH の `go` から取る（上流は golangci-lint を建てた Go。`names.rs` と同じ近似）。

### V9-135 — depguard の設定を、パッケージごとにコンパイルし直さない（**完了 / 2026-12-28。teleport の repo config で instructions −2.5%・CPU −2.7%、depguard だけの設定で −5.9%・−6.3%**）

`depguard` は `run` のたびに（＝パッケージごとに）設定を複製し、全ルールをコンパイルしていました。上流は、golangci の context setter が `UncompiledAnalyzer.Compile` を 1 回呼ぶだけです。teleport（13 ルール）では depguard が CPU の 3.1%（0.96s / 30.6s）で、内訳は次の 2 つでした。

- **コンパイルそのもの**が 0.29s。glob の構文解析と、`cached_regex` の mutex の待ち（0.08s）を含みます。
- **glob の照合**の多くは、正規表現の DFA を空から作り直す時間でした（`Lazy::init_cache` だけで 0.13s）。`cached_regex` が覚えるのはコンパイル済みのプログラムだけです。**clone ごとに DFA の作業領域は空から始まる**ので、パッケージごとに clone すると毎回作り直しになります。

**直し方**（`crates/guff-import/src/depguard.rs` の `configured`）: 設定の値（`DepguardOptions`）で引き、コンパイル結果をプロセス内で 1 つ共有します。照合に使う `Regex` も共有なので、DFA の状態も引き継がれます。鍵の文字列は組み立てず、`==` で比べます。コンパイルに失敗した設定は、これまでどおり全パッケージに同じエラーを返します。

**実測**（profiling ビルド 2 本を main・new・new・main の順に走らせ、各組の 1 回目を捨てた平均。teleport は各 2 連続、woodpecker は各 3 連続。`--no-cache`・`GUFF_SEED_PERSIST=0`）:

| 条件 | instructions | cycles | CPU | wall |
|---|---|---|---|---|
| teleport（repo、13 ルール） | 287.25G → 280.14G（−2.5%） | −3.0% | 31.84s → 30.97s | +0.9% |
| teleport（depguard だけ） | 122.04G → 114.86G（−5.9%） | −5.7% | 9.79s → 9.18s | −1.4% |
| woodpecker（repo、8 ルール） | 38.58G → 38.26G（−0.8%） | −1.4% | 3.76s → 3.68s | −2.6% |

wall の差は揺れの範囲です。peak RSS は、最初の teleport の組で +6.9% と出たので、交互に 5 回ずつ測り直しました。中央値は 3,627 → 3,685 MiB で、分布は重なっています（main 3,535〜3,799、new 3,603〜3,782）。

**同一性**: corpus で depguard の設定を持つ 47 repo を、depguard だけ・`uniq-by-line: false` で main と比べて全部一致。repo の設定のままだと指摘がほとんど出ないので、全ルールを `list-mode: strict` にした設定でも比べました（約 265 万行、47 repo とも一致）。docker-cli と pulumi は両側とも読み込みに失敗する（exit 7）ので、実際に比べたのは 45 repo です。

**次の候補**（同じ profile）: SA1019 が CPU の 5.7%（1.75s）、forbidigo が 2.2%（0.66s）、govet の inline が 1.9%（0.58s）。

### V9-136 — SA1019 が、依存ファイルの関数本体を組み立てず、package の doc のためだけに開かない（**完了 / 2026-12-28。teleport で SA1019 だけの設定なら instructions −5.3%・cycles −8%・peak RSS −17%、repo config で instructions −2.6%・RSS −9%**）

V9-135 の「次の候補」です。teleport の repo config の profile では、SA1019 が CPU の 6.9%（2.13s / 30.6s）でした。大半は依存パッケージのソースから `Deprecated:` を探す `dep_facts`（1.81s）で、内訳は次の 2 つです。

- **オブジェクトの doc を読むための再パース**（パース自体で 0.96s、ほかに木の確保と解放）。読むのはトップレベルの宣言・spec・interface のメソッド・struct のフィールドの doc だけなのに、関数本体も全部組み立てていました。
- **package の doc を探す読み込み**（`read` で 0.26s、`open` で 0.04s）。seed のヒントは「`Deprecated:` がファイルのどこかにある」しか言えず、宣言側にだけ書いてあるファイルも、import されたパッケージごとに 1 回は先頭 8 KiB を読んでいました。

**直し方**:

- `crates/guff-staticcheck/src/sa1019.rs`: 再パースに `SKIP_FUNC_BODIES` を付けます（V9-108・V9-114 と同じ）。上流の `deprecated` も `FuncDecl` の中には入りません。解析対象のパッケージ側の再パース（`guff-analysis` の `facts/deprecated.rs`）も同じにしました。
- `crates/guff-packages/src/source_hints.rs`: 「`Deprecated:` が package 句より前にある」の bit を足し、package の doc だけが要るときはそれで判断します。`BITS_VERSION` を 2 に上げたので、古い seed overlay は 1 回だけ作り直しになります。
- struct リテラルのキーごとに型の式を複製していたのを、リテラルごとに 1 回にしました。

**実測**（profiling ビルド 2 本を main・new・new・main の順に走らせた。SA1019 だけの設定は各 3 連続で 1 回目を捨てた平均、repo config は各 2 連続の全平均。`--no-cache`・`GUFF_SEED_PERSIST=0`）:

| 条件 | instructions | cycles | CPU | peak RSS |
|---|---|---|---|---|
| teleport（SA1019 だけ） | 152.63G → 144.52G（−5.3%） | −7.8% | 12.11s → 11.19s | 3,756 → 3,126 MiB |
| teleport（repo） | 279.95G → 272.66G（−2.6%） | −3.7% | 31.98s → 31.03s | 4,473 → 4,075 MiB |
| cluster-api（SA1019 だけ） | 35.21G → 34.91G（−0.8%） | −2.0% | 2.86s → 2.78s | 変わらず |

wall は teleport の SA1019 だけの設定で 4.46s → 4.28s（−4%）です。repo config の wall と CPU の差は、揺れと同じくらいの大きさです。

**同一性**:

- 抽出結果の直接比較: module cache・GOROOT・corpus の `.go` 約 145 万本のうち、`Deprecated:` の doc の形を含む 79,132 本を本体スキップとフルの両方でパースし、結果の違いは 0、フルでは構文エラーなのに本体スキップで通るものも 0 でした（関数本体の中だけが壊れた依存があれば、これまで読み飛ばしていたその doc を読むようになります。seed の型検査は以前から本体を飛ばしています）。新しい bit が、package の doc がありうるファイル（8,618 本）を落とした例も 0 です。
- corpus 127 repo を SA1019 だけの設定（`max-same-issues: 0`）で main と比べ、全部一致（9,086 件）。docker-cli と pulumi は両側とも読み込みに失敗する（exit 7）ので、実際に比べたのは 125 repo です。teleport では、保存済みの seed overlay からヒントを読む 2 回目の run も同じ出力でした。

**次の候補**（同じ profile）: forbidigo が 2.2%、govet の `inline` が 2.3%（0.69s。うち 0.23s は、依存を探す import グラフの走査をパッケージごとにやり直す `DepDecls::get`）。

### V9-137 — API に C が出てこない cgo の依存のために、`go list -compiled` を起動しない（**完了 / 2026-12-29。prometheus `./tsdb/...` の cold で wall 約 −9%・CPU −13%**）

native lister は、cgo を使う package があると、cmd/cgo の生成物（`_cgo_gotypes.go`・`x.cgo1.go`）の場所を `go list -compiled=true` に聞きます。prometheus の tsdb では依存の `runtime/cgo` と `client_golang/prometheus` の 2 つだけが対象で、この 1 プロセスが `load_graph` 0.20s のうち 0.09s を**直列に**占めていました。ファイルキャッシュが冷えていた回は 0.21s でした。

**依存は、関数本体を捨てた木で API だけを型検査します**（`parse_dep_sources`）。本体の外に `C` も、cgo が生成する名前（`_Ctype_int` など）も出てこなければ、cgo を通しても通さなくても、その木は同じ API になります。違いは本体の中と、残った木のどこからも参照されない宣言だけです。

**直し方**（`crates/guff-packages/src/cgo_api.rs`）: seed と同じモードで cgo のファイル（と、`_C` を含むほかのファイル）をパースし、識別子 `C` も `_C…` も 1 つも無い依存は、元のソースのまま使います。次のものは従来どおり聞きます。

- root と、利用者が編集できる module（main・ローカルの `replace`）の package。どちらも本体まで型検査します（後者は `with_dependency_compile_errors`）。
- root と同じ module とみなされる package。contextcheck が fact のために本体まで検査します（`expand_fact_typecheck_ids`）。`in_local_module` に当たらないのは、GOPATH モードと、vendor 内の package を直接 lint する場合です。
- API に `C` が出てくる依存（`type T struct{ p *C.x }`、`const N = C.N`、`type cint = C.int` など）。
- 読めない・パースできないファイルを含む依存と、SWIG の依存。
- `guff_packages::load` の呼び出し（`Config::deps_api_only` が false）。`NEED_DEPS` では全 package の本体を検査するためです。

`go list` に落ちた場合の経路と、投機 seed の下見にも、同じ判定を使います。

**実測**（release、main と新版を交互に 4 回ずつ、Go 1.27.5、`--no-cache`・`GUFF_SEED_PERSIST=0`、prometheus の repo config、`./tsdb/...`）:

| | main | 新版 |
|---|---|---|
| wall | 0.98〜0.99s | 0.88〜0.91s |
| CPU | 3.30〜3.31s | 2.84〜2.87s |
| instructions | 31.87〜31.90G | 31.60〜31.61G |
| peak RSS | 616〜633 MiB | 608〜634 MiB |

どちらも 4 回のうち 1 回は外れ値（main 1.07s、新版 1.26s）だったので、表は残りの 3 回です。

ファイルキャッシュが冷えると差は開きます。20 秒休ませた直後にキャッシュが消えていた回は、main 1.18s、新版 0.78s でした（1 回ずつ）。後で測り直したときは main も遅くならず、0.84〜0.87s と 0.77s でした。

**同一性**: corpus 127 repo を全 linter 有効（`max-*: 0`、`uniq-by-line: false`）で main と比べ、差は 0 でした（計 約 670 万件）。46 repo は `go list` の起動が無くなりました。ただし 18 repo は、読み込みの失敗・型エラーなどで両側とも指摘が 0〜11 件しか無く、比較になっていません。この比較は、判定を 2 点厳しくする前の版で行いました（`_C…` の名前と、root と同じ module）。厳しくした分は main と同じ経路に戻るだけですが、最終版でも 8 repo を取り直して一致しています。

golden case `cgo-dependency-api`（14 keys、2.16.0）は、vendor に置いた 4 つの依存（本体だけ・API・別ファイルの alias 経由・生成された型の名指し）の型に依存する指摘を見ます。main も新版も一致します。

**残り**: ~~Linux では `net` と `os/user` が `type _C_int = C.int` のような非公開の宣言を持つので、これらを import するプログラムは今も `go list` を 1 回起動します。「C に触れる宣言が、公開された API から届くか」まで見れば省けます。~~ → V9-138。

### V9-138 — 公開 API から C に届かない cgo の依存でも、`go list -compiled` を起動しない（**完了 / 2026-12-29。Linux の CI 相当で prometheus `./tsdb/...` の cold が 2.87s → 1.38s、`net` だけのプログラムが 1.34s → 0.10s**）

V9-137 の判定は「関数本体の外に `C` があるか」をファイルごとに見ていました。Linux の `net` と `os/user` は `type _C_int = C.int` のような**非公開の**宣言を持つので、必ず外れます。標準ライブラリの `net` を import するプログラムは多く、そのたびに cmd/cgo が gcc を動かします。mac の `net` は cgo を使わないので、手元の測定には出ていませんでした。

**直し方**（`crates/guff-packages/src/cgo_api.rs`）: package の全ファイルから宣言を集め、公開の宣言から名前をたどって、`C` か cgo の生成名に触れる宣言に届くかを見ます。識別子は解決せず、名前が同じなら参照とみなします（余計に聞く側に倒れる）。名前だけでは届かないものは、次のように足しています。

- メソッドは、非公開のものも含めてレシーバの型から届く。レシーバは**別名**でも書ける（`type handle = *Handle` に付けた `Fd() C.int` は `Handle` のメソッド）ので、別名の宣言も元の型から届くことにする。
- 値を省いた定数は、直前の定数の式を引き継ぐ。
- 定数は、中に出てくる名前からも届く。`exhaustive` は package の scope から列挙型のメンバーを集める。
- `//sumtype:decl` のある package は、C に触れる宣言が 1 つでもあれば聞く。`gochecksumtype` は依存の**非公開の型まで**列挙し、中身の分からない型（`type handle C.int`）を実装の 1 つと数えてしまう。

別名と sumtype の 2 つは、レビュー用の subagent が見つけました。corpus は、直す前の版でも差 0 でした。

**warm**: `net` は約 90 ファイルあり、毎回パースすると warm の run が 2〜3ms 遅くなりました（prometheus tsdb で 34ms → 37ms）。GOROOT と module cache の package は中身が変わらないので（V9-98 と同じ鍵）、答えを `$GUFF_CACHE/cgo_api/` に保存します。判定を変えたら `Answers::VERSION` を上げてください。

**実測**（GitHub の ubuntu-latest、4 vCPU、Go 1.27.5。main と新版を交互に、中央値。cold は GOCACHE も guff の cache も空。既定の linter）:

| | main | 新版 | n |
|---|---|---|---|
| prometheus `./tsdb/...` cold | 2873ms | 1378ms | 5 |
| 同、GOCACHE だけ温かい | 1880ms | 1345ms | 3 |
| 同、warm | 38.5ms | 36.4ms | 60 |
| `net` を import するだけの main cold | 1343ms | 105ms | 5 |
| 同、GOCACHE だけ温かい | 537ms | 104ms | 3 |
| 同、warm | 18.0ms | 17.9ms | 60 |

起動直後の runner では、gcc も読み込みから始まるので差が開きます（`net` だけの最初の 1 回は main で 5.7s）。mac でも、聞く package が 1 つも無くなった repo では縮みます（`errcheck` と `ineffassign` だけの設定で、coredns 0.51s → 0.47s、colima 0.20s → 0.14s）。

**同一性**: corpus 127 repo のうち、聞く package が減ったのは 21（うち 10 は `go list` の起動が無くなった）で、8 割強の repo は main と同じ経路のままです。その 21 を全 linter 有効（`max-*: 0`、`uniq-by-line: false`）で main と比べ、差は 0 でした（計 約 695 万行。nomad と syncthing は両側とも読み込みに失敗していて、比較になっていません）。Linux では prometheus・k9s・`net` だけのプログラムを、全 linter 有効の `./...` で、cold と warm の両方を比べて一致しています。

golden case `cgo-dependency-api` に、非公開の宣言だけの依存、別名のメソッド、sumtype、`net`・`os/user` を足しました（26 keys、2.16.0）。

**測り方**: Docker Desktop が起動しなかったので、workflow だけを含むコミットを捨てブランチに push し、`on: push` で runner に main と新版を建てさせて比べました。CI の利用者と同じ環境で測れます。

### V9-139 — forbidigo が、全パターンを 1 回の照合で退け、識別子ごとの文字列を確保しない（**完了 / 2026-12-29。teleport の repo config で instructions −2.0%・cycles −2.8%、forbidigo だけの設定で −3.7%・−3.4%**）

V9-135・V9-136 の「次の候補」です。teleport（10 パターン、`analyze-types: true`）の repo config で、forbidigo は CPU の 2.4%（0.72s / 29.7s）でした。下調べでは「パッケージごとに clone した正規表現の DFA の作り直し」を疑っていましたが、`Lazy::init_cache` は forbidigo の中の 1.3% だけでした。実際の内訳は次の 2 つです。

- **照合の回数**。識別子 1 つを、パターンの数だけ別々に照合していました（`search_half` だけで 20%）。ほとんどの識別子はどれにも当たりません。
- **文字列の確保**。元のソースの文字列、解決後の文字列、パッケージのパスを、当たるかどうかに関係なく識別子ごとに作っていました（`memmove`・`format!`・`free` など）。

**直し方**（`crates/guff-style/src/forbidigo.rs`）:

- パターンが 2 本以上なら `RegexSet` にまとめ、どれにも当たらない文字列を 1 回の照合で退けます。当たったときだけ、これまでどおり 1 本ずつ設定の順に照合します。
- コンパイル結果は設定の値で引いて、プロセスで 1 つ共有します（depguard の `configured` と同じ）。ただし照合は識別子ごとで桁が違うので、**照合に使う `Regex` はパッケージごとに clone** し、作業領域を取り合わないようにしました。1 本ずつの分は、当たりが出るまで clone しません。
- 解決後の文字列は使い回しのバッファに書きます。selector の元の文字列は、照合か報告で要るときだけ組み立てます。

**実測**（profiling ビルド 2 本を main・new・new・main の順に走らせ、各組の 1 回目を捨てた平均。`--no-cache`・`GUFF_SEED_PERSIST=0`）:

| 条件 | instructions | cycles | CPU | wall |
|---|---|---|---|---|
| teleport（repo） | 273.07G → 267.73G（−2.0%） | −2.8% | 29.79s → 29.18s | −1.4% |
| teleport（forbidigo だけ） | 141.31G → 136.03G（−3.7%） | −3.4% | 10.86s → 10.42s | −0.7% |
| avalanchego（forbidigo だけ、10 パターン、型なし） | 45.46G → 44.71G（−1.6%） | −1.8% | 3.50s → 3.40s | −1.6% |

wall の差は揺れの範囲です。peak RSS は、forbidigo だけの teleport で変わりません（3,029 → 3,028 MiB）。repo config は main 同士でも 3,676〜4,101 MiB と揺れ、差は読み取れません。

**同一性**: corpus で forbidigo に触れる設定を持つ 37 repo を、forbidigo だけ・`uniq-by-line: false`・`max-*: 0` で main と比べ、全部一致。設定は、repo のパターンのまま、広いパターン 6 本を足して型あり、同じく型なし、の 3 通り（111 組、約 166 万件）です。このうち 10 repo は両側とも型検査か読み込みに失敗して forbidigo の指摘が 0 件なので、実際に比べたのは 27 repo です。

**次の候補**（同じ profile）: govet の `inline` が 2.4%（0.71s）。4 分の 1 は、依存を探す import グラフの走査をパッケージごとにやり直す `DepDecls::get`（0.19s）です。

### V9-140 — native lister の後処理で、テスト対象ごとに依存グラフ全体を歩かない（**完了 / 2026-12-29。grafana の一覧作成が 2.4s → 0.75s。repo config・cold で traefik・consul・grafana の instructions −7〜−9%・wall −6〜−10%**）

一覧キャッシュに当たらない run は、型検査の前に package の一覧ができるのを待ちます。`GUFF_DEBUG_CACHE=2` で見ると、待ち時間の半分以上は、ファイルを読み終えた後の 2 つの後処理でした。

- **`emit_fortest_dep_variants`（1 スレッド）**: テスト対象 `P` ごとに、テストから届く package を全部歩いてから「`P` を import するもの」を探し、最後に全 package の ID を写して接尾辞で絞っていました。大半の `P` は、自分のテストが link する package のどれからも import されていません。
- **`transitive_deps`（並列）**: package ごとの走査で、訪れるたびに ID の `String` を複製していました。

**直し方**（`crates/guff-golist/src/list.rs`）:

- 逆向きの import グラフを 1 回だけ作り、`P` に届く package を先に集めます。テストからの走査はその中だけで行います。`P` に届く package への道の途中にある package も、必ず `P` に届くので、取りこぼしません。`P` どうしは独立なので並列にしました。
- 推移的な依存は、名前順に振った番号の上で歩きます。訪問済みの集合がビット列なので、読み出すとそのまま整列済みです。

**実測（一覧だけ、`./...`・テストあり、2 回とも同じ傾向）**:

| repo | fortest | transitive deps | 一覧全体の wall | instructions |
|---|---|---|---|---|
| grafana | 1.1〜1.3s → 0.01s | 0.48〜0.62s → 0.10s | 2.4〜2.7s → 0.75s | 73G → 15G |
| teleport | 0.50s → 0.01s | 0.21s → 0.02s | 1.1s → 0.40s | 38G → 9.6G |
| consul | 0.27s → 0.00s | 0.09s → 0.01s | 0.55〜0.79s → 0.20s | 17〜18G → 4.4G |
| traefik | 0.10s → 0.00s | 0.06s → 0.01s | 0.29s → 0.13s | 10G → 2.9G |

**実測（`guff run`、repo config、`--no-cache`・`GUFF_SEED_PERSIST=0`）**。release 2 本を main・new・new・main・main・new の順に走らせ、最初の main を捨てた平均:

| 条件 | instructions | CPU（user） | wall |
|---|---|---|---|
| traefik `./...` | 61.8G → 57.7G（−6.8%） | 4.68s → 4.39s | 1.54s → 1.40s（new の 1 回目 1.90s を除く） |
| consul `./...` | 98.7G → 91.3G（−7.5%） | 7.01s → 6.50s | 2.69s → 2.42s |
| grafana `./pkg/services/...` | 191.7G → 174.4G（−9.0%） | 12.19s → 10.87s | 7.77s → 7.25s |

peak RSS の差は揺れの範囲です。一覧キャッシュに当たる run と、`go list` に回る repo（vendor のある workspace など）には効きません。

**同一性**: `list_packages` の応答を `Debug` で全部書き出し、corpus 127 repo × テスト有無（延べ 32.8 万 package、bail の文言も含む）で main と一致。上の 3 repo は指摘も一致しています。

**答えが変わる 2 つの形**: 乱数で作った 1,000 モジュール（テスト・vendor・cgo・紛らわしいディレクトリ名）でも比べると、名前が紛らわしい次の形だけ `go list` の答えに寄りました。

- **ディレクトリ名が `x.test` の実在する package**。main は「合成された testmain」とみなし、`[P.test]` の作り直しから外していました。`go list` は普通に作り直します。
- **`p` に外部テストがあり、`p_test` というディレクトリもある形**。main は外部テストの ID `p_test [p.test]` から実在の `p_test` までたどり、テストが link しない package まで作り直していました。

`go list -test -deps` と食い違う package は 2,309 → 2,230 個で、増えたモジュールはありません。残りの大半は import の重複や `C` の数え方と、`main` package を import する壊れた形で、main も同じ答えです。`p` の外部テストが実在の `p_test` を link すると 2 つの ID が本当に衝突し、循環と判定して `go list` に任せます（main は走査の順によって、任せるかどうかが変わる形）。古い一覧を使わないよう `NATIVE_LIST_CACHE_VERSION` を上げました。

**次の候補**: teleport の govet `inline` にある `DepDecls::get`（V9-139 の「次の候補」）。

### V9-141 — perfsprint の `concat-loop` が、ループごとにファイル全体を歩き直さない（**完了 / 2026-12-30。vitess の repo config で instructions −18%・CPU（user）−16%、perfsprint だけの設定で −42%・−40%。大きなファイルにループが多い repo だけに効く**）

vitess の repo config を `sample` すると、上位が `walk::inspect` と `check_concat_loops` でした。`concat-loop`（既定で有効）は、1 回目の走査でループの位置だけを集め、そのあとループごとに `NodeRef::File` から同じノードを位置で探し直していました。費用は「ループ数 × ファイルの大きさ」です。

**直し方**（`crates/guff-style/src/perfsprint.rs`）: 走査がループに着いた時点で、その場で判定して報告します。上流の `inspect.Preorder` と同じ形で、報告順（外側のループが先）も変わりません。

**実測**（release 2 本を main・new・new・main の順に走らせた平均。`--no-cache`・`GUFF_SEED_PERSIST=0`）:

| 条件 | instructions | CPU（user） | wall |
|---|---|---|---|
| vitess（repo） | 238.0G → 194.9G（−18%） | 38.0s → 31.8s | 9.1s → 8.0s |
| vitess（perfsprint だけ） | 105.2G → 61.2G（−42%） | 5.9s → 3.6s | 3.2s → 1.8s |

peak RSS の差は揺れの範囲です。prometheus・telegraf・gitea・traefik の repo config（main・new・main の 1 回ずつ）では、instructions の差が ±0.5% 以内で、効果は読み取れません。

**同一性**: perfsprint だけ・`loop-other-ops: true`・`max-*: 0`・`uniq-by-line: false` の設定で corpus 127 repo を main と比べ、26,499 件（うち `concat-loop` 533 件）が修正の編集内容と順序まで全部一致（`Offset` は実行ごとに変わるので除外）。上の 5 repo は repo config の出力も一致。golden には、3 重の入れ子・内側だけ・兄弟・関数リテラルの中・`switch` とラベルの下のループを足しました（上流 2.16.0 と `--fix` の結果まで一致）。

**次の候補**: modernize の `stringsbuilder`（`crates/guff-style/src/modernize.rs`）も、候補の変数ごとにファイル全体を歩きます。候補は「`+=` されるローカルの文字列変数」だけなので小さいはずですが、未測定です。ほかに govet `inline` の `DepDecls::get`（V9-139）。

### V9-142 — パッケージや文字列ごとに繰り返していた準備をやめる（`inline`・`gochecknoglobals`・`gomodguard`・`unqueryvet`）（**完了 / 2026-12-30。repo config で k6・trivy・dapr の instructions −3%、avalanchego の CPU −9%。4 つの linter だけの設定では CPU −32〜−45%**）

これまで profile を取っていなかった 16 repo を repo config で記録し、小さな linter のわりに目立つものを拾いました。4 つとも、答えがほぼ必ず「無い」と分かる準備を毎回やっていました。

| linter | 無駄 | 直し方 |
|---|---|---|
| govet `inline` | x/exp の `maps`／`slices` を import する package ごとに `go list` を起動して、依存の場所を聞いていた（子プロセスなので guff の profile に出ない） | load が解決した `imports` の `dir` を読む。分からないときだけ `go list` |
| govet `inline` | `//go:fix` を探す依存を、import グラフの深さ優先走査で見つけていた | `pkg.X` の宣言元は直接 import なので、先に `imports` を引く。走査は残す |
| govet `inline` | 依存の generic 関数を探すとき、ディレクトリの全 `.go` を読んでいた | seed の `source_hints` が「`go:fix` は無い」と言うファイルは開かない |
| `gochecknoglobals` | `//go:embed` の有無だけのために、全ファイルをコメント付きで再パースしていた | 保持しているバイト列に `//go:embed ` があるファイル（と CR のあるファイル）だけ再パースする |
| `gomodguard`・`gomodguard_v2` | 同じ go.mod を package ごとにパースしていた（#508 で読み方を移植してから） | 前回の本文と同じなら、前回の結果を返す |
| `unqueryvet` | 文字列リテラルごとに許可パターンの `Regex` を複製していた（複製は DFA を空から作り直す） | 先に `SELECT` を含みうるかを見て、該当したものだけ許可パターンに当てる |

**実測**（release 2 本を main・new・new・main の順に走らせた平均。`--no-cache`・`GUFF_SEED_PERSIST=0`）:

| 条件 | instructions | CPU | wall |
|---|---|---|---|
| k6（repo） | 56.6G → 54.9G（−3.0%） | 5.96s → 5.72s | 1.23s → 1.18s（7 回ずつの中央値） |
| trivy（repo） | 74.5G → 72.4G（−2.7%） | 7.04s → 6.90s | 差は揺れの範囲 |
| dapr（repo） | 137.2G → 133.5G（−2.7%） | 11.86s → 11.72s | 差は揺れの範囲 |
| pipeline（repo） | 59.4G → 58.9G（−0.9%） | 6.50s → 6.41s | 差は揺れの範囲 |
| avalanchego（repo） | 87.6G → 87.4G（−0.2%） | 10.54s → 9.57s（−9%） | 2.69s → 2.58s |
| vitess（4 linter だけ） | 93.6G → 65.8G（−30%） | 8.86s → 4.88s（−45%） | 2.21s → 1.70s |
| avalanchego（4 linter だけ） | 51.8G → 45.1G（−13%） | 5.16s → 3.51s（−32%） | 1.74s → 1.52s |
| k6（4 linter だけ） | 23.1G → 18.8G（−19%） | 1.79s → 1.19s（−34%） | 0.67s → 0.59s |

avalanchego の instructions がほとんど動かないのは、減ったのが `go list` の子プロセスだからです（`time -l` の instructions は子を数えず、CPU は数えます）。peak RSS の差は揺れの範囲です。

**同一性**: 4 つの linter（gomodguard は v1・v2 とも `blocked` を設定）・`max-*: 0`・`uniq-by-line: false` の設定で corpus 127 repo を main と比べ、約 12 万件が全部一致（docker-cli と pulumi は両側とも 0 件）。repo config でも上の 5 repo と woodpecker が一致。 `inline` は一時的なビルドで新旧の引き方を両方呼び、8 repo の 3,921 件の直接引きが全部、走査と同じファイルを持つ package でした。走査に落ちたのは 2 件（`runtime/cgo`）です。`go list` の答えも 18 件すべて一致しました。golden には `gochecknoglobals-embed`（CRLF・`var` ブロック・離れたコメント）と `unqueryvet-literals`（大文字小文字・`ſelect`・許可パターン）を足しました。

**見つけたが直していないもの**: `unqueryvet` は main でも上流 2.16.0 と違う形があります。`SELECT t.*` の文言、`"select\t*\tfrom t"`（上流はエスケープを解いてから見る）、`"select * from " + table`（上流は連結も見る）。

**次の候補**: gosec の SSA 解析（`check_ssa_analyzers`、milvus で 12%・photoprism で 15%）。大半は `buildir` とは別に組み立てる SSA そのものです。

### V9-143 — gosec: ルールごとのファイル走査を共有し、SSA を上流と同じ軽い形で組む（**完了 / 2026-12-30。gosec だけの設定で instructions −7〜−12%・CPU −12%・wall −5〜−9%**）

gosec だけの設定で milvus を記録すると、gosec が CPU の 45% を使っていました（共有しない SSA の組み立てと解析が 32%、AST の歩き直しが 12%）。

| 場所 | 無駄 | 直し方 |
|---|---|---|
| AST のルール | `inspect` の結果を受け取りながら使わず、ルールごとにファイル全体を歩いていた（1 ファイル 14 回） | `preorder_typed` で必要な種類のノードだけを読む |
| G102・G204・G304 | 宣言の表（`FileDecls`）を 3 回ずつ作っていた。ほとんどのファイルは一度も引かない | ファイルごとに 1 つを共有し、最初に引いたときに作る |
| G112・G124・G201・G202・G402 | 型の名前を文字列にしてから比べていた | 名前だけ先に見て、該当しうるものだけ文字列にする |
| SSA | `GLOBAL_DEBUG` で組み、`DebugRef` を作っていた。上流は `BuilderMode(0)` | 上流に合わせる |
| SSA（`buildir` も） | 推移的な import すべてに空の package（`init` と guard 付き）を作っていた | 本体が参照したときに作る（V9-121 の関数限定の組み立てと同じ） |
| `lift`（`buildir` も） | 命令 → ブロックの対応を HashMap に入れていた。referrers の表は育てながら作っていた | 命令番号で引く配列にする。大きさを先に取る |
| G119・G122・G123 | 同じ関数の一覧を 3 回計算していた | 1 回にする |
| G115・G407・G602 | 使わない関数でもブロックの表を作る。呼び出しごとに完全修飾名を組み立てる。報告が 0 件でも抑制の走査をする | 必要になってから作る |

**実測**（release 2 本を交互に、`--no-cache`・`GUFF_SEED_PERSIST=0`、gosec だけの設定、中央値）:

| repo | instructions | CPU | wall | peak RSS |
|---|---|---|---|---|
| photoprism | 33.1G → 29.3G（−11.5%） | 3.25s → 2.83s | 0.93s → 0.85s | 849 → 819 MiB |
| dapr | 58.4G → 51.3G（−12.2%） | 6.47s → 5.64s | 2.36s → 2.24s | 1208 → 1180 MiB |
| cert-manager | 23.5G → 21.7G（−7.4%） | 1.79s → 1.58s | 0.61s → 0.58s | 606 → 596 MiB |

同じバイナリ同士では instructions の差が ±0.2% でした。

repo 自身の設定（どれも gosec が有効）:

| repo | instructions | CPU | wall |
|---|---|---|---|
| photoprism | 50.9G → 46.6G（−8.5%） | 7.31s → 6.59s（−10%） | 1.64s → 1.56s |
| pipeline | 58.7G → 54.6G（−7.0%） | 8.13s → 7.35s（−10%） | 1.72s → 1.61s |
| cert-manager | 42.2G → 40.1G（−5.0%） | 5.12s → 4.63s（−10%） | 1.13s → 1.06s |
| velero | 60.7G → 57.8G（−4.7%） | 差は揺れの範囲 | 差は揺れの範囲（guff の外のプロセスが 12 秒の大半） |
| telegraf | 112.1G → 108.4G（−3.3%） | 13.93s → 13.20s（−5%） | 3.10s → 3.06s |
| traefik | 55.6G → 55.0G（−1.0%） | 5.81s → 5.54s（−5%） | 1.80s → 1.64s |

**同一性**: `max-*: 0`・`uniq-by-line: false` で corpus 127 repo を main と比べ、報告順まで含めて全部一致しました。gosec だけの設定で 72,496 件、SSA を読む linter を中心に 22 個を有効にした設定（`buildir` の変更の確認）で 282,179 件です。

**結果が変わる形**: `DebugRef` をやめると、`_ = x` を含むコードで G115 と G118 の結果が変わります。5 つの形で main が上流 2.16.0 とずれていて、変更後は一致します（COMPAT-HARDENING の 12-30、golden `gosec-blank-assign`）。corpus には 1 件もありませんでした。

**次の候補**: gosec の残りは、大半が SSA の組み立てそのものです。`no_return` を渡していない件（上流の `buildssa` は `SetNoReturn` を呼ぶはず）は結果が変わるので、互換の作業として先に上流で測ってください。

### V9-144 — どの package にも無い名前のために、外部の `goimports` に module cache を走査させない（**完了 / 2026-12-30。argo-cd・opa・velero の repo 設定で wall 8〜14s → 1.2〜2.8s**）

`KubeClientset.CoreV1()`（dot import した package の変数）や `UUIDgen.String()`（`var A, UUIDgen = …` の 2 つ目の変数）は、goimports には import していない package への参照に見えます。上流は GOROOT・ツリー・module cache 全体を走査し、何も見つけずに終わります。guff はこの形を外部の `goimports` に任せていたので、その走査が run の大半を占めていました。

**直し方**（`crates/guff-fmt/src/native/goimports/absent.rs`）: 「その名前の package は無い」と証明できたら、足りないまま確定させます。

- 上流が候補にするのは、import パスの末尾が足りない名前のどれかを示し（`matchesPath`）、かつ package 節がその名前と完全に一致するディレクトリだけです。前者に当たるディレクトリの package 節だけを読み、一致が 1 つも無ければ「無い」と言えます。距離・公開シンボル・`internal` の可視性は見ません（見なければ「あるかもしれない」に倒れ、外部に任せるだけです）。
- **module cache の索引**: `module@version` の中身は変わらないので、`.go` のあるディレクトリの一覧を `$GUFF_CACHE/goimports/` に残します。毎回読むのはモジュールの一覧だけで、増えた分だけ走査します。go コマンドが展開し終えた印（`.ziphash`）の無いモジュールは残さず、ディレクトリの変更時刻が違えば一覧を取り直します。`guff watch` は同じプロセスで繰り返すので、覚えた一覧は整形のたびに捨てます。
- **import パスがディレクトリの名前どおりでない形**: 別のモジュールへの `replace`、`findModuleByDir` の文字列の前方一致（`m@v1.0.0` を使っていると `m@v1.0.0-rc.1` は `m/rc.1` になる）、ツリーの中に置いた module cache（`.go/pkg/mod`）。どれも、ありうるパス全部で照合します。
- **`vendor/` のあるモジュール**: 上流は module cache を走査しないので、ツリーと GOROOT だけで決まります。
- **名前の分からない import が兄弟ファイルにあるとき**（Windows 専用の package など）: その import パスに来うるディレクトリの package 節と、パスから推した名前が、どれも足りない名前と違えば無視できます。
- **x/tools の索引**: gopls は module cache の索引を `<ユーザーのキャッシュ>/goimports` に作り、上流はそれがあると**パスを見ずに名前だけで**候補にします。索引にその名前があれば「無い」とは言いません。
- **外部に任せる形**: go.work がある、go コマンドが go.mod を拒む（上流はそのとき何も直さない。native lister の `modcheck` で判定）、go.mod が必要とする版と違う版のディレクトリへの `replace` がある、ファイル自身の import の名前が分からない、同じ名前の package がどこかにある、module cache の中にディレクトリへの symlink がある。

**実測**（開発機。module cache は 7,252 モジュール・`.go` のあるディレクトリ 179,079。`run --no-cache`、repo 自身の設定、main と交互に 2 回。速いほうの組）:

| repo | wall | user | sys | peak RSS |
|---|---|---|---|---|
| argo-cd | 13.6s → 2.8s | 27.0s → 12.0s | 38.8s → 1.5s | 1,543 → 1,484 MB |
| opa | 8.5s → 1.2s | 16.4s → 5.6s | 33.5s → 0.8s | 1,018 → 1,042 MB |
| velero | 13.8s → 1.5s | 21.6s → 4.3s | 40.0s → 1.1s | 863 → 871 MB |
| prometheus（足りない名前が無い） | 1.41s → 1.41s | 7.6s → 7.6s | 0.5s → 0.6s | 差は揺れの範囲 |

索引が無い初回は argo-cd で 6.8s（索引は 4.7 MB）。効果は module cache の大きさで決まるので、小さい環境ではこれより小さくなります（未測定）。`goimports` が PATH に無い環境では、足りない名前があると索引作りの分だけ初回が遅くなります。

**外部に渡す本数**（goimports だけの設定、corpus 127 repo）: argo-cd 11・cilium 3・fx 1・go-ethereum 2・go-redis 2・hydra 7・ingress-nginx 1・karpenter 10・lnd 3・logrus 1・opa 4・opentofu 1・podman 26・syncthing 7・velero 15・vitess 1 が 0 に、milvus が 16 → 1、beats が 3 → 2。main で 0 本だった repo は 0 本のままです。

**上流との一致**: 自前で答えるようになった 111 本を x/tools v0.53.0 の `imports.Process` と 1 本ずつ比べ、全部バイト一致。乱数の木（偽の module cache・`replace`・vendor・symlink・兄弟の import）で自前で答えた 2,387 本も全部一致。乱数の木は `replace` や前方一致の形をほとんど踏まなかったので、それらは 1 つずつ作って上流で測り、証明の部品を外すと誤答になることを確かめてから単体テストにしました。gopls の索引・go.mod の拒否・版違いの `replace`・`vendor_k` は、セルフレビューが両側を動かして見つけた形です。

**残り**: ~~kubernetes・datadog-agent（go.work）~~ → V9-148。~~dagger（作業ディレクトリと別のモジュール）~~ → V9-149。

### V9-145 — `go work vendor` した repo でも、`go list` を起動しない（**完了 / 2026-12-30。kubernetes `./...` の warm が 0.47s → 0.16s、`--no-cache` が約 4.4s → 1.36s。kubevirt の warm が 1.57s → 0.67s**）

go.work の隣に `vendor/` がある木は、native lister がまるごと `go list` に任せていました。kubernetes と kubevirt がこの形で、一覧作りが warm の run の大半を占めていました。

**直し方**（`crates/guff-golist/src/vendor.rs`）: `modules.txt` の読み取り（`readVendorList`）と、go.mod・go.work との突き合わせ（`checkVendorConsistency`）を移植し、cmd/go が `vendor/` を既定で使う条件（`setDefaultBuildMod`: go 1.14 以上、かつ `## workspace` の印がモードと合う）のときだけ使います。

- workspace の `vendor/` では、依存の版は `modules.txt` だけで決まるので、module graph を読みません。
- `modules.txt` が go.mod と食い違う木は `go list` に任せます。main はこれを見ずに指摘を出していましたが、上流は exit 3 です。
- `modules.txt` が無い・空、`vendor/` の下を直接指した引数、`go work vendor` した木を go.work 抜きで開いた形も任せます。

**実測**（開発機、main と交互に 3 回の中央値。出力はどの組も一致）:

| 対象 | 実行 | wall | user | peak RSS |
|---|---|---|---|---|
| kubernetes `./...`（misspell） | warm | 0.47s → 0.16s | 0.38s → 0.21s | 584 → 126 MB |
| 同上 | `--no-cache` | 4.39s → 1.36s | 7.99s → 3.54s | 2,609 → 2,161 MB |
| kubernetes `./pkg/kubelet/...`（misspell・errcheck・govet、GOOS=linux） | warm | 0.24s → 0.17s | 0.14s → 0.09s | 180 → 57 MB |
| 同上 | `--no-cache` | 1.95s → 1.25s | 4.12s → 2.63s | 1,281 → 1,153 MB |
| kubevirt `./...`（repo の設定、GOOS=linux・cgo） | warm | 1.59s → 0.67s | 2.35s → 0.94s | 522 → 460 MB |
| 同上 | `--no-cache` | 3.63s → 2.54s | 13.97s → 12.83s | 1,650 → 1,592 MB |

kubevirt の warm が 0.4s を一覧に使うのは、エラーのある一覧（次の段落）をキャッシュしないからです。

**一緒に直した誤り**: cgo を使わない package に `.c`・`.cc`・`.m`・`.f`・`.swig` などがあると、`go list` は `C source files not allowed when not using cgo or SWIG` をその package のエラーにします。native lister は黙って通していました（main から。vendor とは無関係に全 repo で）。詳しくは COMPAT-HARDENING の同日の項。

**`go list` との一致**: corpus 127 repo × tests の有無 × export の有無で一覧を main と比べ、125 repo が同一。違うのは kubernetes（一覧できるようになった）と kubevirt（任せる理由が変わった）だけです。kubernetes は linux・darwin とも `GUFF_NATIVE_LIST=verify` が OK（最大 3,866 package）。乱数の vendor の木（go の版・`## workspace`・`replace`・`explicit`・`-mod`・食い違い）を `go list` と比べ、残った差は次の「残り」の 2 つだけです（最初の 3,000 件あまりで、main の差は 99 件、いまは 20 件。20 件はどれも `Module.Version`）。

**残り**:
- ~~kubevirt を macOS で `./...` すると、Linux 専用の package を import しているので `go list` に回ります（`build constraints exclude all Go files` を native が答えない）。判定の分だけ warm が約 0.06s 遅くなります。~~ → V9-147。
- ~~native lister は go.sum の不足を見ません（main から）。~~ → V9-151。
- vendor を使わない workspace で、`replace` されたモジュールの `Module.Version` に置き換え先の版を入れます（`go list` は元の版。main から）。読むコードは無いので指摘は変わりません。
- `[P.test]` の `EmbedFiles` に、native はテスト用の embed も入れます（main から）。値を読む linter は無いので指摘は変わりません。

### V9-146 — goimports: 同じディレクトリのほかのファイルを、run で 1 回だけ読む（**完了 / 2026-12-31。minio の repo 設定で wall 5.46s → 1.62s、instructions −73%、peak RSS −360 MiB**）

import されていない名前（同じ package の変数など）があるファイルでは、goimports は同じディレクトリの `.go` を全部パースして、変数と import を調べます。guff は上流と同じく、これを対象のファイルごとにやり直していました。費用はディレクトリのファイル数の 2 乗で、minio の `cmd`（451 ファイル）では run の大半を占めていました。

**直し方**（`crates/guff-fmt/src/native/goimports/siblings.rs`）: ほかのファイルから使うのは、package 名・変数の名前・import・`X.Sel` の形の参照の 4 つだけです。AST の代わりにこの要約を、run の間だけ `SiblingMemo` に残します。

- 同じディレクトリのファイルを整形しているスレッドは、まだ誰も読んでいないファイルから分担して読みます。
- 使うのは runner が 1 ファイルを整形している間だけ（スレッドごとの印）です。`--fix` のように runner を通らない整形は、今までどおり毎回読みます。
- `guff fmt` は 1 ファイルずつ書き換えるので、書くたびに全部捨てます。リンクで別のディレクトリから見えていることがあるので、書いたディレクトリだけには絞りません。

**実測**（開発機。`run --no-cache`・`GUFF_SEED_PERSIST=0`、repo 自身の設定、main・new・new・main・main・new の順、中央値。出力はどれも一致）:

| repo | wall | CPU | instructions | peak RSS |
|---|---|---|---|---|
| minio | 5.46s → 1.62s | 17.6s → 5.7s | 203.6G → 54.2G（−73%） | 1,570 → 1,207 MiB |
| milvus | 8.09s → 7.28s | 36.2s → 30.8s | 264.7G → 215.5G（−19%） | 差は揺れの範囲 |
| cilium | 4.72s → 4.37s | 16.4s → 14.9s | 119.1G → 108.9G（−9%） | 差は揺れの範囲 |
| opa | 1.28s → 1.17s | 6.1s → 5.8s | 52.2G → 47.7G（−9%） | 差は揺れの範囲 |
| vitess | 5.26s → 4.95s | 28.5s → 27.1s | 203.4G → 193.7G（−5%） | 差は揺れの範囲 |
| pipeline | 1.35s → 1.31s | 6.1s → 5.9s | 54.9G → 53.1G（−3%） | 差は揺れの範囲 |
| prometheus | 差は揺れの範囲 | 差は揺れの範囲 | 72.4G → 70.9G（−2%） | 差は揺れの範囲 |

milvus の wall は揺れが大きく、4 回ずつの撮り直しでは中央値が 6.82s → 6.68s でした（CPU は 32.5s → 28.6s）。

`guff fmt --diff --no-config -E goimports ./cmd`（minio、1 回ずつ）は 9.78s → 0.33s、154.9G → 5.4G instructions です。同じ対象の gofumpt は 3.6G です。

**結果が変わる形**: ほかのファイルを、`read_dir` が返した順ではなく名前順（上流の `os.ReadDir`）で調べるようにしました。同じ名前の package を別々のパスから import しているファイルが 2 つあると、先のほうが選ばれます。main は、この形で上流 2.16.0 と違う import を足していました（golden と fix の `goimports-siblings`）。整形キャッシュの schema を v12 に上げました。

**同一性**: corpus 127 repo の `fmt --diff -E goimports`（空の module cache）は、33,558 行が main と全部一致。乱数の木（テスト・別の package・壊れたファイル・別名・同名の import）を x/tools v0.53.0 の `imports.Process` と比べ、外部に任せなかった 1,808 ファイルのうち 1,807 が一致（main は 1,801）。その場で書き換える `fmt` も、上流を 1 ファイルずつ順に呼んだ結果と、外部に任せなかった 211 本の木で全部一致しました（main は 210）。

**残り**:
- 合わなかった 1 ファイルは main も同じ答えです。足りない名前がほかにあって上流がツリーを探すとき、標準ライブラリで足りている `log` も一緒に探し、前にある兄弟の import `…/y/log` のほうを選びます。guff は見つかっていない名前だけを探します。
- `html/template` と `text/template` のどちらでもよいとき、上流は map の反復順で選びます。guff も同じで、実行ごとに変わりえます。
- `guff fmt` で大きなディレクトリの多くのファイルを書き換えるときは、書くたびに読み直すので 2 乗のままです。

### V9-147 — この OS では使わない package を import する repo でも、`go list` を起動しない（**完了 / 2026-12-31。macOS で kubevirt の warm が 1.60s → 0.49s、cold が 3.23s → 2.24s。同じ形の 8 repo で warm −25〜−69%**）

全ファイルが build 制約で外れる package（macOS から見た Linux 専用の package など）を import している木は、native lister がまるごと `go list` に任せていました。corpus では buildah・cri-o・dapr・datadog-agent・inspektor-gadget・k3s・kubevirt・tetragon の 8 repo がこの形です。kubevirt は、これに加えて root に `C source files not allowed` のエラーがあるため、`go list` の答えもキャッシュされず、毎回聞き直していました。

**直し方**
- `crates/guff-golist/src/list.rs`: その package を、`go list -e` と同じく `build constraints exclude all Go files in <dir>` のエラー付きの依存として一覧に入れます。cmd/go はこのエラーに位置を付けない（`setLoadPackageDataError`）ので、読み込みの順番に依りません。テストファイルだけの package を import する形は、エラー無し・ファイル無しで入れます。
- `crates/guff-packages/src/native_cache.rs`: このエラーと `… source files not allowed when not using cgo or SWIG` は、照合に入っているファイル（名前・ヘッダ・C などのソース）だけで決まるので、エラーごと保存します。`go list` の答えのキャッシュも同じ条件にしました。ほかのエラーのある一覧は、今までどおり保存しません。
- `go list` に任せたままの形: `no Go files in`（`_x.go` しか無い）、`package main` の import、cgo が無効なために外れるファイルがある package（`#cgo` の行の誤りが先に出るため）、除外されたファイルの package 句や import に誤りがある package（cmd/go の索引は制約より先にそこを読み、`expected 'package', found 'EOF'` などを package のエラーにする）、cmd/go が拒む import（`use of internal package p not allowed` など。COMPAT-HARDENING の「続き 9」）。

**実測**（開発機、`--no-config -E govet ./...`、main と交互に 3 回ずつの中央値。cold は毎回空の `GUFF_CACHE`）:

| repo | warm wall | warm CPU | warm peak RSS | cold wall | cold CPU |
|---|---|---|---|---|---|
| kubevirt | 1.60s → 0.49s | 3.95s → 1.00s | 542 → 389 MiB | 3.23s → 2.24s | 8.48s → 6.00s |
| datadog-agent | 2.02s → 1.15s | 5.33s → 4.24s | 1,036 → 770 MiB | — | — |
| k3s | 0.57s → 0.32s | 1.18s → 0.60s | 708 → 509 MiB | — | — |
| dapr | 0.54s → 0.26s | 1.09s → 0.52s | 586 → 384 MiB | — | — |
| inspektor-gadget | 0.32s → 0.17s | 0.67s → 0.32s | 498 → 354 MiB | 1.28s → 0.78s | 3.00s → 1.98s |
| tetragon | 0.34s → 0.23s | 0.75s → 0.51s | 418 → 341 MiB | 1.27s → 0.76s | 3.60s → 1.96s |
| cri-o | 0.20s → 0.15s | 0.46s → 0.36s | 303 → 246 MiB | 1.40s → 0.92s | 4.12s → 2.51s |
| buildah | 0.12s → 0.09s | 0.25s → 0.19s | 158 → 127 MiB | 0.71s → 0.53s | 2.05s → 1.24s |

CPU は子プロセス（`go list`）を含みます。cold の「—」は測っていません。

**`go list` との一致**: `GUFF_NATIVE_LIST=verify`（govet、テストあり）は、corpus のうち native で一覧できる repo で OK。例外は gorm だけで、main も同じ差です（`extra in native: gorm.io/driver/sqlite`）。指摘は上限なし（`--max-same-issues 0`）で main と同じです。既定の上限では、同じ文言のうちどの 3 件が残るかが inspektor-gadget・tetragon・datadog-agent で変わります。残るものは root の並び順で決まり、native の並びはほかの repo と同じです。

import される側の壊れ方 26 種 × 置き場所 5 の 130 通りを、1 package ずつ 2.16.0 とも比べました（書いて 2 秒以上たった木で。それより新しいと cmd/go は索引を使わず、除外されたファイルの誤りを言いません）。114 通りが一致し、残る 16 は下の「残り」の最初の 3 つです。

**一緒に直した誤り**: `/* … */` のコメントの下にある `//go:build` を読んでいませんでした（main から）。COMPAT-HARDENING の同日の項。

**残り**:
- ~~上流は、テストファイルだけの package を import する root に `could not import p (-: no non-test Go files in <dir>)` を出します（2.16.0 で確認）。guff は main も今も出しません。`go list -export` のビルドで初めて付くエラーで、guff は `-export` なしで一覧するためです。~~ → COMPAT-HARDENING の 2026-12-31「続き 10」。
- cgo が失敗する package が 1 つでもあると、`go list -compiled` の答えは丸ごと保存されません（datadog-agent・kubevirt・milvus・photoprism）。エラーを持つ根本の package だけを聞き直す案を測りましたが、縮むのは milvus の約 0.2s だけでした（ほかの 3 つは 0.06s 以下）。文言も clang の出力順で実行ごとに変わるので、見送りました。

### V9-150 — modernize の stringsbuilder が、候補の変数ごとにファイルを歩き直すのをやめる（**完了 / 2027-01-01。argo-cd で modernize だけの instructions −17%、repo の設定で約 −5%**）

候補（ループの中かどうかを問わず `s += x` される local の string）1 つごとに、宣言を探してファイル全体を 1〜2 回、使い方を調べてもう 1 回歩いていました。候補の多い大きなファイルで効きます。

**直し方**（`crates/guff-style/src/modernize.rs`）: 上流の `index.Def(v)` と `index.Uses(v)` に当たるものを、候補を含むトップレベルの宣言ごとに 1 回の `preorder_stack` で全候補ぶん集めます（`collect_stringsbuilder_vars`）。local は宣言の外から見えないので、候補の無い宣言は歩きません。識別子は名前で先にふるい、残りだけ `uses`／`defs` を引きます。手書きの文・式の walker 2 本は消えました。typeindex には戻していません（V9-39）。

**実測**（開発機、`run --no-cache`、main と A B B A で交互、中央値。argo-cd の modernize だけは 8 回ずつ、cert-manager は 10 回ずつ、ほかは 3 連続の 2・3 回目の小さいほう）:

| repo・設定 | instructions | wall |
|---|---|---|
| argo-cd（modernize だけ） | 25.0G → 20.8G（−17%） | 1.06s → 0.82s |
| argo-cd（repo の設定） | 74.4G → 70.2G（−5.5%） | 2.06s → 1.76s |
| gitea・cert-manager（modernize だけ） | 差は揺れの範囲 | 同左 |

peak RSS は変わりません。

**同一性**: corpus 127 repo（modernize だけ、上限なし、edit の位置と中身まで）で main と違ったのは kubernetes の 3 件の増加だけで、上流にもあります。書き換えで直った食い違いは COMPAT-HARDENING の 2027-01-01 の項。

**残り**: `index_aliased_or_used_after_loop`（`for i = 0; …` のループごとにファイル全体を歩く）は同じ形ですが、対象のループが稀なので測っていません。

### V9-148 — go.work のある repo でも、goimports の名前と「無い名前」を自前で答える（**完了 / 2026-12-31。goimports だけの設定で datadog-agent の wall 33.5s → 3.2s、avalanchego 6.7s → 1.0s、kubernetes 3.9s → 1.9s**）

go.work があると、native の goimports は依存の package 名を引かず（V9-133）、「どこにも無い名前」の証明（V9-144）もせずに、外部の `goimports` に任せていました。外部はファイル 1 本ごとに module cache 全体を走査します。

**直し方**
- `crates/guff-golist/src/build_list.rs`（`workspace_modules`）: 上流が聞く `go list -m -e ...` の答えを、native lister の workspace の build list（`graph::select`）から作ります。`go work vendor` した木では、main module と `vendor/` だけです。
- `crates/guff-fmt/src/native/goimports/workspace.rs`: その一覧で `findPackage` をそのまま行います（文字列の前方一致、入れ子の go.mod、展開し終えていないモジュールの除外まで）。一覧が全部わかっているので「どのモジュールにも無い」も言えて、上流と同じくパスから推した名前になります。どちらが先か上流でも決まらない形（`e.com/m` と `e.com/mx`）は外部に任せます。
- 決めるのは**作業ディレクトリの** go.work です。ファイルがその中の別モジュールにあっても答えます。
- `absent.rs` は、workspace の全モジュールと全 go.mod・go.work の `replace` を見ます。
- 整形キャッシュの鍵には、import ごとの答えそのものを入れました。版の選択はほかのモジュールの go.mod でも変わるためです。schema は v13。

**実測**（開発機、`run --no-cache`、本物の `goimports`、main と交互。datadog-agent は 2 回の速いほう、ほかは 3 回の中央値）:

| repo・設定 | 外部に渡す本数 | wall | user | sys |
|---|---|---|---|---|
| datadog-agent（goimports だけ） | 78 → 0 | 33.4s → 3.2s | 121.5s → 5.6s | 84.5s → 3.1s |
| avalanchego（同上） | 3 → 0 | 6.7s → 1.0s | 9.6s → 1.5s | 26.8s → 1.3s |
| kubernetes（同上） | 103 → 0 | 3.9s → 1.9s | 7.5s → 5.6s | 4.1s → 1.9s |
| kubevirt（同上） | 6 → 0 | 1.6s → 1.0s | 2.5s → 2.3s | 1.8s → 1.3s |
| kubevirt（repo の設定） | 6 → 0 | 2.6s → 2.4s | 12.3s → 12.2s | 2.3s → 1.7s |
| grafana・prometheus（もともと 0 本） | 0 | 差は揺れの範囲 | | |

goimports を自分の設定で有効にしているのは、この中では kubevirt・grafana・prometheus です。peak RSS の差は揺れの範囲でした。datadog-agent と avalanchego の main の時間は、開発機の大きい module cache で決まります。

**上流との一致**: 自前で答えるようになった 190 本を x/tools v0.53.0 の `imports.Process` と 1 本ずつ比べ、全部バイト一致。run の出力は kubernetes の 1 件を除き main と同じです。その 1 件（`pkg/controller/bootstrap/util.go`）は、PATH の `goimports`（v0.48）が v0.53 と違う直し方をするためで、新しいほうが v0.53 と一致します。乱数の go.work の木は 3,750 本を走らせ（後半の 1,800 本が直した後の版）、自前で答えた約 2,200 本のうち差は 6 件。6 件とも main でも同じ差が出ます（下の「残り」の 1 つ目）。

**踏んだ罠**
- **整形のスレッドの中で lister を呼ぶと止まります。** lister は go.mod を rayon で読むので、待っている worker が別のファイルの整形を拾い、同じ一覧を待って自分を待ち続けます（avalanchego で 3 回に 1 回）。専用のスレッドと pool で呼びます（`off_the_pool`）。乱数も突き合わせも 1 ファイルずつなので、これは見つけられませんでした。
- 乱数の木は、前方一致・同順位・展開途中のモジュールをほとんど踏みません（外した変異版が緑のまま）。1 つずつ作って上流で測り、単体テストにしました。
- セルフレビューが両側を動かして見つけた形: 同じ path のモジュールが 2 つある go.work、go.work が workspace のモジュールを全版 `replace` する形（どちらも go が拒む。lister も見ていなかったので一緒に直しました）、途中に `vendor` を含むモジュールパス（`...` に合わない）、`/x/mod` に対する `/x/mod-y`、module の root より下にある go.work のキャッシュの鍵。
- 独立レビューが見つけた形: `go` が別の toolchain に切り替わるとき、上流が探す GOROOT は module cache の中の切り替え先です。`vendor/` があると module cache を見ないので外部に任せる必要がありますが、workspace 側の条件が逆でした（vendor 無しのほうを任せていた）。`GOTOOLCHAIN=go1.27.5` のように環境変数だけで切り替わる形も、go.mod だけの木を含めて（main から）見ていませんでした。go.work／go.mod × vendor の有無 × `go`・`toolchain` 行 4 通り × `GOTOOLCHAIN` 7 通り × 名前 3 つの 336 本を `imports.Process` と比べ、差は 13 件から 0 件になりました（切り替え先だけにある package は、toolchain の一時コピーに足したもの）。

**残り**
- go が拒む go.work、lister が一覧を作らない workspace（同じモジュールが 2 つの path で要る形など）、作業ディレクトリが go.work の外にある形は、従来の答え方に落ちます。使っていない入れ子のモジュールの名前を引いてしまい、上流と違うことがあります（main から）。
- 足りない名前の package がツリーか module cache に**ある**ときは、workspace では外部に任せます（`search.rs` の `Tree` が go.work を知らない）。corpus には 1 本もありません。
- ~~dagger（作業ディレクトリと別のモジュール）は変わっていません。~~ → V9-149

### V9-149 — 作業ディレクトリと別のモジュールのファイルでも、goimports を自前で答える（**完了 / 2026-12-31。dagger の `fmt --diff` が約 42 分（推定）→ 3.5s、`run`（goimports だけ）が 23.2s → 2.4s**）

`fmt` は、入れ子の go.mod の下のファイルも整形します。上流はそのファイルの名前も**作業ディレクトリの** go.mod で解決し、ファイル側の go.mod は見ません。guff はこの形をまるごと外部の `goimports` に任せていて、dagger（入れ子のモジュールが多い）では 409 本ありました。外部は 1 本ごとに module cache 全体を走査します（開発機で約 6s）。

**直し方**
- `names.rs`（`names_for`・`of_other_module`）: 作業ディレクトリのモジュールの build list で `findPackage` を行います（パスの要素の多いモジュールから、文字列の前方一致で）。cmd/go がその go.mod・vendor をどう読むか確かでないとき（`GOFLAGS`・go.work・拒否される go.mod・食い違う `vendor/modules.txt`・古い go.mod）は、今までどおり外部に任せます。
- build list を「`go list -m` が `Dir` を付けうるモジュール」に絞りました。go.sum に zip の行が無いモジュールには `Dir` が付かず、上流は無視します。
- `search.rs`（`nested`）: 入れ子のモジュールの package は、置き場所から決まる import パスがそのモジュールの名前で始まるときだけ候補です。
- `absent.rs`: 同じ名前の package があっても、要る記号をどれも export していなければ「無い」と証明できます。
- ツリーの走査を、ファイルごとから run で 1 回にしました。
- 整形キャッシュの鍵に、作業ディレクトリ側の go.mod・go.sum・`vendor/modules.txt`・go.work を加えました（schema v15）。

**実測**（開発機、本物の `goimports`、main と比較）:

| dagger（goimports だけ） | 外部に渡す本数 | wall |
|---|---|---|
| `fmt --diff .` | 409 → 0 | 約 42 分（1 本 6.2s からの推定。測っていない）→ 3.4〜3.7s |
| `fmt --diff docs/recorder2` | 3 → 0 | 18.7s → 0.60s（索引を作る初回は 4.2s）、peak RSS 223 → 49 MB |
| `run ./... --no-cache` | → 0 | 23.2s → 2.4s、user 16.9s → 3.5s、sys 60.7s → 2.8s |

`run` の出力は同じです。dagger 以外の corpus では、`fmt` で外部に渡す本数が cosmos-sdk 5 → 0、controller-runtime 2 → 0、beats 2 → 1、teleport 2 → 1、flipt・inspektor-gadget・milvus が 1 → 0。増えた repo はありません。controller-runtime と cosmos-sdk の `run` の時間は変わりません。時間の差は module cache の大きさで決まるので、小さい環境では小さくなります（未測定）。

**上流との一致**: dagger の 409 本は x/tools v0.53.0 の `imports.Process` と全部バイト一致。corpus 126 repo の `fmt --diff` の出力は cosmos-sdk を除いて main と同じで、cosmos-sdk の違う 7 本は新しいほうが上流と一致します（main が誤り）。乱数の木（入れ子・`replace`・vendor・前方一致）は最終版で 900 本、途中の版を含めて約 5,000 本を走らせ、自前で答えた分の差は 0。

**踏んだ罠**
- 乱数の木は、わざと壊した 4 つの版のうち 2 つを見逃しました（`replace` 先の記号、入れ子のモジュールを確定させる条件）。1 つずつ作って上流で測り、テストにしました（`crates/guff-fmt/tests/goimports_other_module.rs`）。
- 別のエージェントのレビューが、`replace` 先の中の入れ子のモジュール、作業ディレクトリと root の間の go.work、モジュールの順序、`vendor/modules.txt` の食い違いで誤答を見つけました。どれも乱数の木には無い形でした。
- fixture の go.sum に zip の行が無いと、依存は上流にも見えません。`go mod download m@v` で書かせます。

**レビューで見つかった退行**（マージ前に修正）: import パスが、go.sum にだけあるモジュール（`e.com/a`）のパスで文字列として始まると、本来のモジュール（`e.com/ab`）を見ずに「名前は不明」としていました。外部の `goimports` が v0.53 より古いと、使っている import が消えます。今は、go.sum が合計を持つ版（`replace` があればその先）のどれにもその package が無ければ、上流と同じく次のモジュールへ進みます。手で作った 54 形で上流と違うものは無く、go.sum にだけあるモジュールを増やした乱数の木では、自前で答えた 553 本が全部一致。golden と fix は `goimports-go-sum-module`。

そのモジュールの、go.sum にあるどれかの版に同じ相対パスの package が**ある**ときは、build list を見ないと決まらないので、外部に任せます。main はここで本来のモジュールの名前を使っていて、上流と合うことも違うこともありました。`go mod tidy` した直後の go.sum で起きるのは、版が build list のものと同じときだけです。

**残り**（上流は import を変えないか失敗するが、guff は直す）
- 作業ディレクトリのモジュールの**中**のファイルで、go が go.mod を拒む形: 食い違う `vendor/`、依存がもっと新しい版を要る古い go.mod、無い toolchain、不正な `GOFLAGS`・`GO111MODULE`・`GOEXPERIMENT`・`godebug`。main から同じです。別モジュールのファイルでは、不正な環境変数と `godebug`、`exclude` のある古い go.mod、直接 require していないモジュールが新しい版を要る古い go.mod だけが残ります（最後のものは `go build` が「updates to go.mod needed」で止まる木で、版によって package 名も違うときだけ誤ります）。
- 作業ディレクトリがどのモジュールにも無い形（main から同じ差）。
- go.sum のハッシュが module cache の中身と違うモジュールを、上流は無視しますが guff は使います。

### V9-151 — `modules-download-mode: readonly` と `vendor/` がある repo でも、`go list` を起動しない（**完了 / 2027-01-01。`--no-cache` で cilium の wall 2.62s → 1.00s、karmada 1.38s → 0.49s、podman 0.53s → 0.24s**）

`-mod=readonly` を渡すと、cmd/go は `vendor/` を見ずに module cache から読みます。native lister は「既定と違う写しを読む」という理由で `go list` に任せていました。corpus では cilium・karmada・podman がこの形です。

**直し方**
- `list.rs`（`vendor_for_mod_flag`）: `readonly` なら `vendor/` を読みません。`modules.txt` の食い違いも見ません（上流と同じ）。`-mod=mod`、既定でない `-mod=vendor`、go.work と `vendor/` がある木の `readonly` は今までどおり `go list` に任せます。
- `gosum.rs`: module cache から読むなら go.sum の検査が要ります。`vendor/` のある repo では go.sum が欠けていても誰も気づかないので、これが無いと誤答します。`vendor/` の無い**普通の repo でも検査が無く**、main は誤答していました（COMPAT-HARDENING の同日の項）。合計が無い・module cache と違う（本体は `ziphash`、`go.mod` は中身のハッシュ）・行が壊れているときは `go list` に任せます。

**実測**（開発機、repo の設定に `--enable-only=ineffassign --no-cache`、main と交互、中央値。cilium は各 4 回、karmada と podman は各 3 回、prometheus は各 10 回）:

| repo | wall | CPU（user+sys） | peak RSS |
|---|---|---|---|
| cilium | 2.62s → 1.00s | 5.98s → 2.76s | 1662 → 1799 MiB（揺れの中） |
| karmada | 1.38s → 0.49s | 2.82s → 1.26s | 1013 → 917 MiB |
| podman | 0.53s → 0.24s | 1.29s → 0.68s | 378 → 355 MiB |
| prometheus（対照） | 0.52s → 0.54s | 1.17s → 1.17s | 1029 → 1026 MiB |

効くのは初回と CI です。2 回目以降は、main でも `go list` の答えのキャッシュが効きます。`go list` の CPU は guff の instructions には入りません。go.sum の検査の費用は測れませんでした（prometheus の一覧 2 回分で 4,292M → 4,290M 命令）。

**同一性**: 3 repo の設定のまま（件数の上限なし）の出力は main と同じで、cold と warm も同じ。corpus 127 repo の一覧（`-mod` なし、テストの有無）は main と全部同じで、go.sum のために `go list` に回るようになった repo はありません。

**残り**: COMPAT-HARDENING の同日の項。

### V9-152 — `run.concurrency: 0` で、解析を 1 スレッドで動かすのをやめる（**完了 / 2027-01-02。grafana の repo 設定・`--no-cache` で wall 8.8s → 3.4s**）

`concurrency: 0` は golangci-lint の既定値で、「CPU を全部使う」という意味です（`commands/run.go` は 0 なら `runtime.GOMAXPROCS` を呼ばず、負の数は `GOMAXPROCS` が無視します）。guff は設定に書かれた `0` を「ワーカー 0 本」と読み、`workers <= 1` の直列の経路に入っていました。`-j 0` も同じです。設定に書いていない repo は `None` なので影響がありません。corpus でこう書いているのは grafana だけです。

**直し方**
- `guff-runner` の `worker_count`: `Some(0)` を `None` と同じに扱います。
- `-j`: 上流と同じ Go の int として読みます（`-1`・`0x2`・`010`・`1_0`）。main は負の数・`0x2`・`1_0` を使い方のエラーにし、`010` を 10 と読んでいました（上流は 8）。

**実測**（開発機 10 core、grafana の repo 設定、`--no-cache`、main と交互に各 4 回の中央値）:

| | main | 新 |
|---|---|---|
| wall | 8.80s | 3.45s |
| CPU（user+sys） | 13.4s | 19.7s |
| instructions | 169.5G | 170.2G |
| cycles | 51.5G | 66.8G |
| peak RSS | 3460 MiB | 3516 MiB |

仕事量（instructions）は同じです。CPU 時間と cycles は増えます。並列にした分、遅いコアとメモリの取り合いが加わるためと見ていますが、切り分けてはいません。

**同一性**: grafana の出力は main とバイト単位で同じ（repo 設定のまま 252 行、件数の上限なしで 459 行）。`-j` の 15 形と設定の 3 形で、終了コードは 2.16.0 と同じ。

**見つけ方**: corpus の全 repo の wall と user を並べ、CPU の割に wall が長い repo を見ました。instructions だけを見ていると、この種の無駄は出ません。

**残り**: `--issues-exit-code`・`--max-issues-per-linter`・`--max-same-issues` も上流では Go の int ですが、guff は 10 進だけを受けます（コードを読んだだけで、上流とは比べていません）。

### V9-153 — gofmt が「このままでよい」と答えたファイルを、gci と goimports が印字し直さない。ほかに revive の設定の複製と、コメントのための再パースをやめる（**完了 / 2027-01-02。repo の設定・`--no-cache` で mimir の instructions −13%、nerdctl −8%、grype・cortex −6%、pipeline・vitess −5%、telegraf −4%**）

34 repo を 3 並列で samply して（2 分弱）、repo ごとに割合の大きい関数を並べて見つけました。

**gofmt と、gci・goimports**（`crates/guff-fmt`）: gci と goimports は、最後に gofmt をかけます。`run` はそれぞれの formatter を元のファイルに別々にかけるので、`gofmt` も有効な設定では、同じファイルを同じ形に何度も印字していました。corpus では 60 前後の repo が、`gofmt` に gci か goimports を足した設定です。

- `run` は gofmt を最初にかけます。答えが元のファイルと同じなら、残りの formatter にそれを伝えます（`Formatter::format_gofmted_or_defer`）。
- goimports は、import に直すところが無ければ、印字せずに元のファイルを答えにします。
- gci は import の部分だけをパースします（`IMPORTS_ONLY`）。並べ直した結果が元と同じなら、それで終わりです。今までは全体を 2 回パースして 1 回印字していました。
- gofmt の既定は `-s` 付きです。`gofmt -s` の答えが元と同じなら、何も簡約されていないので、`-s` の無い gofmt の答えも元と同じです。`rewrite-rules` があるときは、この省略をしません。
- エラーは今までどおり、並びの先頭の formatter のものを出します。
- gci だけの設定（telegraf）でも、gofmt は手元の構文木から印字します（全体のパースが 2 回から 1 回に）。

**revive の設定**（`crates/guff-revive/src/config.rs`）: `effective_settings` が呼ばれるたびに設定を丸ごと複製していました。ルールが有効かどうかを package ごとに約 115 回聞くので、引数や `exclude` の多い telegraf で目立ちます。借用を返すようにし、`exclude` のフィルターもプロセスで 1 回だけ作ります。

**コメントのための再パース**（`crates/guff-analysis/src/comments.rs`）: `file_comments` は、コメントの一覧だけのために、ファイル全体を名前の解決付きでパースし直していました。V9-115 の走査（`scanned_file_comments`）に替えました。modernize（`minmax`・`mapsloop` など）、nilness、unparam などが使います。

**実測**（開発機、repo の設定、`--no-cache`・`GUFF_SEED_PERSIST=0`、main と交互に各 3〜4 回の中央値）:

| repo | wall | CPU（user+sys） | instructions |
|---|---|---|---|
| mimir | 1.65s → 1.59s | 9.62s → 8.68s | 89.7G → 78.0G（−13%） |
| nerdctl | 0.54s → 0.53s | 1.92s → 1.81s | 21.4G → 19.7G（−8%） |
| grype | 1.03s → 1.02s | 3.70s → 3.51s | 42.5G → 39.8G（−6%） |
| cortex | 1.12s → 1.10s | 4.63s → 4.36s | 48.0G → 44.9G（−6%） |
| pipeline | 1.15s → 1.13s | 5.53s → 5.33s | 52.7G → 49.8G（−5%） |
| telegraf | 2.32s → 2.28s | 10.82s → 10.38s | 108.5G → 104.0G（−4%） |
| vitess（revive とコメントの分だけ） | 3.36s → 3.28s | 22.1s → 20.7s | 188.9G → 180.1G（−5%） |
| vitess（同じ分だけ、modernize のみ） | 1.95s → 1.56s | 5.54s → 4.78s | 73.8G → 64.9G（−12%） |
| prometheus（対照） | 1.47s → 1.47s | 7.39s → 7.34s | 70.4G → 70.2G |

wall の差は小さめです（−2〜−4%）。整形は package の読み込みと並んで走るためと見ています。peak RSS の差は ±2% の中でした。

**同一性**: corpus 127 repo で、repo の設定のまま（件数の上限なし）の 152,774 行と、gci・gofmt・goimports・modernize・revive だけを有効にした設定の 933,275 行が、photoprism を除いて main と全部同じ。photoprism は cgo のヘッダが無いエラーの文面が、main 同士でも実行ごとに変わります。

**直った食い違い**: gci と gofumpt を両方有効にした設定で、import の行末に `//x`（空白なし）のコメントがあると、gofumpt の行が上流とずれていました。共有の構文木を gofmt で印字すると、import の並べ替えがコメントを 1 桁左へ動かします。gofumpt はその木を見て、次のグループとの間隔を読み違えていました。印字を省くと一部の設定だけで直ってしまうので、コメントが動いた木は gofumpt に渡さないようにしました（golden と fix の `gofumpt-gci-comment`、上流 2.16.0 と全部一致。main は 3 件中 2 件が違う行）。corpus にこの形は無く、gofumpt だけ・gci と併用・gofmt も併用の 3 設定で、gofumpt の 18,105 行が全部同じです。

**やめた案**: プロファイルでは、traefik の CPU の 11.5% が exhaustruct の依存ファイルの `stat` などでした。struct ごとの繰り返しを package ごとに 1 回へ減らしても、exhaustruct だけの設定で差は出ませんでした。exhaustruct だけと ineffassign だけの run も同じ CPU です（2.2s と 2.1s）。プロファイルの割合がなぜ大きく出たのかは調べていません。

**残り**: `gofmt` と goimports の両方がある設定でも、パースはまだ 2 回です。gofmt の印字を共有の構文木から行えば 1 回になります。

### V9-154 — `guff fmt` と `guff fmt --diff` を並列にし、gofmt 済みという答えを後段に渡す（**完了 / 2027-01-02。mimir で `--diff` の wall が gofmt+goimports 1.38s → 0.21s、gofmt だけで 0.62s → 0.12s。書き込みは 2.25s → 0.84s**）

`run` の整形は前から並列でしたが、`fmt` は 1 ファイルずつでした（上流も直列）。10 コアの機械で、wall と user がほぼ同じでした。

**やり方**（`crates/guff-fmt/src/runner.rs` の `process_all`）:

- 先に木を歩いてファイルを並べ、1,024 本ずつ並列に整形します。出力・警告・書き込みは、歩いた順に行います。読めないファイルがあれば、直列のときと同じく、その手前までで終わります。
- **書き込みは、後のファイルの答えを変えることがあります。** 同じファイルの別名（二重指定・リンク）と、goimports が読む周りのファイルです。書き込みがあった後は、答えが自分のソースだけで決まり（`Basis::Source`）、ソースが読んだときのままのファイルだけ、先に出した答えを使います。残りは順番が来てから整形し直します。
- 書き込みのときは、外部の `goimports` が要るファイルを先回りしません。module cache の走査が無駄になりうるためです。
- スタックは 64 MiB です。あふれるとプロセスごと落ち、他のファイルの結果も失うので、メインスレッドより大きくしました。
- `GUFF_NATIVE_FMT=0` は直列のままです。外部の gci に渡すコピーを、外部の goimports が読んでしまうためです。

**gofmt 済みの引き継ぎ**（`meta.rs`）: V9-153 の `format_gofmted_or_defer` を、`fmt` と `--fix` の連鎖でも使います。データが変わるまで有効です。

**実測**（開発機、10 コア、`--no-config`、リポジトリ全体、main と交互に各 2 回の中央値）:

| repo・formatter（`--diff`） | wall | user | instructions | peak RSS |
|---|---|---|---|---|
| mimir gofmt | 0.62s → 0.12s | 0.56s → 0.83s | 10.5G → 10.5G | 27 → 72 MiB |
| mimir gofmt+gci | 1.37s → 0.25s | 1.31s → 1.85s | 23.4G → 22.2G | 33 → 98 MiB |
| mimir gofmt+goimports | 1.38s → 0.21s | 1.29s → 1.40s | 23.8G → 16.9G（−29%） | 32 → 98 MiB |
| mimir gofumpt+goimports+gci | 2.46s → 0.46s | 2.36s → 3.59s | 42.2G → 42.5G | 52 → 123 MiB |
| prometheus gofmt+goimports | 0.79s → 0.11s | 0.76s → 0.80s | 13.8G → 9.6G（−30%） | 31 → 86 MiB |
| prometheus gofumpt+goimports+gci | 1.28s → 0.23s | 1.24s → 1.88s | 22.3G → 22.5G | 42 → 112 MiB |

mimir の `pkg` への書き込み（gofmt+goimports+gci、3 回）は 2.25s → 0.84s です。user が増えるのは、遅いコアも使うためと見ています。RSS は 2〜3 倍になりますが、`run` よりずっと小さい値です。1 ファイルだけの `fmt` は変わりません。

**同一性**（stdout・stderr・終了コード・書いた後の木を main と比較）:

- corpus 127 repo の `--diff`（gofmt+goimports と、6 つ全部）は全部同じ。16 repo の書き込みも、2 設定とも同じ。
- 乱数の木: 二重指定、symlink、hard link、読めない・書けないファイル、構文エラー、generated、`rewrite-rules`、除外パスを混ぜた 2,250 本で差 0。
- go.work のある乱数の木 3,700 本では、16 本が main と違いました。**すべて main の側が上流と違っていて**、15 本は新しい答えが 2.16.0 と同じです。残る 1 本は `goimports` が PATH に無いときの近似で、あれば上流と同じになります。原因は COMPAT-HARDENING の同日の節にあります。

**教訓**: 先回りして計算すると、「最初に聞かれたときの答え」を覚える場所がすべて疑わしくなります。兄弟ファイルの記憶は見ていましたが、go.work の package 名の記憶（`Workspace::known`）は見落としていて、セルフレビューが見つけました。乱数の道具も、`GOFLAGS=-mod=mod` のせいで go.work が無視され、最初は何も測れていませんでした。わざと直す前の版を流して、差が出ることを確かめてから使ってください。

## 4. 次のセッションへの引き継ぎ

1. **`cargo build --release` を走らせ、`ls -l target/release/guff` の mtime を目視する**
   （第8弾 §📌 の事故。ルール11 相当として扱ってください）。
2. ~~`V9-1`（`Ident` の文字列）から始める。~~ **2026-11-28 に測って NO-GO（§3.5）。**
   代わりに **§V9-6 の表の「未着手」行**（~~`syntax_decl` の `FuncDecl` clone 0.51%~~ 完了、
   `Builder::address` の `Expr` clone 約 0.55% など）から。どれも「clone をやめて借用する」
   だけで、findings が変わらないことは prometheus の出力のバイト比較で確かめられます。
3. ~~RSS を続けるなら `V9-3` の残り＝ `ObjectData` のヴァリアント別サイズ。~~ 完了（64 B）。
   **2026-11-29: 型 slot の 5.1M は重複ではなく seed base の丸ごとコピー 5 本でした**（§V9-3）。
   要素単位の copy-on-write にして peak RSS −300 MiB。**`GUFF_DEBUG_RSS=1` の
   `type slots: bases=` が 1 でなければ、また誰かが共有 base を書いています**。
   ~~objects / scopes の base が同じ目に遭っているかは未測定~~ **2026-11-30 に測定。遭っていません（どちらも `bases=1`。§3.7）。**
4. `V9-4` はユーザー承認が要る意味論の変更を含みます。勝手に入れないでください。
5. `V9-5`（`--watch`）は**アイドル RSS の目標値を決めてから**。
   いまの実装が型を毎回捨てているのは事故ではなく設計です。
6. **2026-11-29（V9-7）: SSA は「未帰属の 900 MiB」の主因ではありません。** buildir の SSA が
   同時に生きている量は peak で約 110 MiB です。`GUFF_DEBUG_RSS=1` の `ssa live peak≈` 行で確かめられます。
   `Function` と `instr_pos` を縮めて peak RSS −33 MiB。`InstrData` は 56 B のまま
   （`CallCommon.args` を箱にしないと縮まない）。
7. **2026-11-29（V9-8、§3.6）: `post typecheck_roots` までの一時確保も主因ではありません。** seed が積んだ一時確保は
   後の phase が同じスレッドで使い直しています（cold と seed warm の差は seed 終了時に 170 MiB、
   `post typecheck_roots` では 40 MiB）。残っている取り分は「analyze が新しいスレッドで走るので
   typecheck の解放ページを使えない」ぶんで、最大でも約 90 MiB です。ただし、既定の幅のまま取る形はまだ見つかっていません。
   RSS をさらに下げるなら、次の大物は同時に生きている量です。Info maps 136 MiB と target AST 122 MiB は
   analyze が終わるまで生きています。
   **2026-11-29（V9-9）: AST は、パッケージの最後の action が終わった時点で捨てるようにしました（peak RSS −103〜112 MiB）。**
   Info maps は artifacts と `Arc` を共有しているので、package 側だけ外しても効きません。
   **2026-11-30（V9-10）: 両方の参照を同じタイミングで外して peak RSS −43〜49 MiB。** アリーナは
   fact の継承が importer 側から読むので残しています。これを落とすには「全 importer の fact action が
   終わったら」というカウンタが別に要ります。**2026-11-30: 上限を測ったら約 28 MiB でした。base が共有なので、
   落とせるのは overlay だけです。作りません（§3.7）。**
   **RSS を probe で測る前に §V9-9 の「macOS では解放しても RSS が下がらない」を読んでください。**

### 4.1 この回の手順（そのまま再利用できます）

百万単位で並ぶ型を疑うときの手順は毎回同じでした。**30 分で GO/NO-GO が出ます。**

```bash
# 1. サイズを測る（テストに 1 本足して --nocapture で出すだけ）
#    println!("{}", std::mem::size_of::<TargetType>());
# 2. ヴァリアント別に測って、最大を決めている 1〜2 個を特定する
# 3. その 1〜2 個だけを Box<...> にする
# 4. 壊れた箇所を数える
cargo check --workspace --message-format short 2>&1 \
  | grep -E "error(\[|:)" | grep -v "could not compile" | sort -u
# 5. サイズを測り直し、findings 同一性 → A/B（wall / CPU）→ RSS の順で確認する
```

実績: `Expr` は 12 箇所、`TypeData` は **2 箇所**。パターンマッチは match ergonomics で
そのまま通るので、壊れるのは**構築箇所と分解束縛だけ**です。

> **`Box` にする判断は必ず実測で**。`Expr` は wall/CPU/RSS の 3 つとも改善しましたが、
> `TypeData` と `ObjectData` は **RSS だけ**で wall/CPU は中立でした。間接参照が増える以上、
> 「アクセスが熱いのに要素数が少ない」ヴァリアントを箱に入れると損をします。
>
> **そして attribution の減り幅を peak RSS の減り幅として引用しないこと。**
> `ObjectData` は attribution で −85 MiB、peak RSS で **−38 MiB** でした。
> retained（保持し続ける量）と peak（一過性の確保を含む最大値）は別の量です。
> `objects=` は箱に出た本体も数えるようにしてあるので、**この差はもう箱のせいではありません。**
