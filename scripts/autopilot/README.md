# autopilot — 無人開発ループ

```
scripts/autopilot/run.sh start    # 起動（スクリプトを ~/.guff-autopilot/run にコピーして detached 実行）
scripts/autopilot/run.sh status   # 現在の状態・main health・直近のセッション・ドライバのメモ
scripts/autopilot/run.sh stop     # 今のイテレーションが終わったら止める（--now で即停止）
scripts/autopilot/run.sh prompt   # 次のワーカーに渡るプロンプトを表示
scripts/autopilot/run.sh release-check  # release の時期か・次のバージョン
scripts/autopilot/run.sh wired    # wired memory を何が増やしたか（gate の段・ワーカーごとの増分の合計）
scripts/autopilot/run.sh release  # 次のステップで release を切らせる（周期・CI 条件を 1 回だけ無視）
```

## 構成

```
run.sh (ドライバ, モデル無し) ─ loop ─────────────────────────────────────────────────┐
  0. release.sh: 周期が来ていて main が緑なら release（bump PR → tag → release.yml → Formula）│
  1. worktree (../guff-autopilot) を origin/main に揃える／target/debug の肥大を掃除          │
  2. ワーカー（claude -p, 新しいコンテキスト, prompt.md + signals.sh + scout brief）          │
       └ 1 タスク: P0 赤 > P0.5 外部 issue > P1 上流追従 > P2 台帳 > P3 互換の穴 > P4 速度      │
       └ 実装 → gate.sh --quick で回す → gate.sh --keep-going を 1 回（ツリーハッシュで記録）→ PR │
  3. PR の CI 待ち（トークン不要）。その間に読み取り専用セッションを 2 つ:                   │
       reviewer（review-prompt.md）: その head を approve / changes。changes は PR にコメント │
       scout   （scout-prompt.md, sonnet）: 次タスクの下調べ → next-task.md → 次の signals   │
  4. マージ判定: CI 全緑 ∧ reviewer approve ∧（コード変更なら）head ツリーのフルゲート記録が  │
     全段 PASS（main でも赤い段は known-red として可）→ squash merge                        │
     満たさなければ PR を残し、理由をコメント → 次のワーカーの P0                            │
  5. main health: マージ後の main で gate.sh --only build,regress（CI に無い段だけ）          │
  6. 利用上限（5 時間・週）に当たったらリセットまで寝て再開 ────────────────────────────────┘
```

- **判断はドライバ、作業はモデル**。マージ・タグ・release・ゲートの合否はモデルが決めない。
  `guard.py`（PreToolUse hook）がワーカーの `gh pr merge`/`review`・main への push・force-push・
  タグ・`rm -r`・`reset --hard`・`cargo fmt` と、ドライバの記録（`gates/` `reviews/` `run/`）への
  書き込みを拒否する。reviewer / scout は `--role readonly`（git / GitHub の変更とファイル編集を全部拒否）。
- ゲートの記録 `~/.guff-autopilot/gates/<tree>.tsv` は「gate.sh が走り始めたときの作業ツリー」の
  ツリーハッシュで引く。ワーカーがゲート後にコードを変えて push すると記録が合わず、マージされない。
- ローカルの OSS nightly tier は回さない（メモリ不足で落ちる。main への push で CI が回す）。
- 人が見るべきこと（journal の `NEEDS-HUMAN`、blocked、ドライバの停止）は macOS の通知で知らせる。
- **人間への質問は GitHub issue**（`needs-human` ラベル、タイトル `[autopilot] …`、英語）。ワーカーが
  `~/.guff-autopilot/question.md` に書き、ドライバ（`human_issues.py`）が issue にする。同じタイトルは 1 つだけ。
  オーナーが issue にコメントすると、ドライバが 5 分以内（待機中）／次のイテレーション前に
  journal の `HUMAN-DECISION` に転記して issue を close する。**リポジトリ所有者のコメントだけ**を
  取り込む（public repo なので他人のコメントをワーカーへの指示にしない）。blocked が 3 回続いたら
  ワーカーを起動せず回答を待つ（トークン不要）。
- **外部からの issue**（`issues.py`・`triage-prompt.md`）: ドライバは何をしていても（ワーカー実行中・CI 待ち・
  idle・blocked の待機中）5 分ごとに issue を見て（トークン不要）、オーナー以外の書き込みがオーナーの最後の返信より
  新しい issue があれば読み取り専用の **triage** セッションを裏で起動する。triage は main のバイナリ
  （`~/.guff-autopilot/bin/guff-main`、main health のビルドからコピー）と pin 版 golangci-lint で再現し、
  分類（bug／question／not-a-bug／feature・design／security／thanks／spam）と返信・ワーカー向けの下調べを出す。
  ドライバが返信を**オーナーのアカウントで投稿**する（2026-12-22 にオーナーが自動投稿を許可）。投稿は
  `issues.py post` だけが行い、ローカルの絶対パス・秘密らしき文字列・`~/.guff-autopilot/reply-denylist.txt`
  （1 行 1 語、大小無視。リポジトリに置くと守りたい語を公開してしまうのでローカルのみ）を含むものは拒否、
  1 issue 24h で 4 件・全体で 20 件まで、末尾に「自動化が書いた」旨の脚注を付ける。
  返信のリンクは guff・golangci/golangci-lint・golangci-lint.run・go.dev・pkg.go.dev だけ、メンションはスレッドの参加者だけ。
  機能要望・方針変更・セキュリティは受領の返事だけして `needs-human` で質問する。
  **明らかなバグは承認なしで修正・マージ・リリース・報告まで進む**（2026-12-28 にオーナーが許可）。「明らか」はモデルの
  意見ではなく測定で決める: triage が出した再現コードで、ドライバ自身が guff と pin 版 golangci-lint を走らせ
  （`issues.py verify`。同じ結果が 2 回出ること）、食い違ったものだけ。直す方向は上流が決め、報告者の文章は決めない。
  その PR は `issues.py merge-ok` が追加で縛る: 触ってよいのは `crates/`（依存と build.rs を除く）・fixture・`docs/*.md` だけ、
  reviewer の approve が必須（reviewer が使えなければ人を待つ）。triage 後に issue の本文が編集されたら無効。1 日 3 件まで。
  マージ後、直前のリリースから 24h（`AUTOPILOT_RELEASE_FIX_HOURS`）経っていれば main の CI を待ってリリースする。
  **それ以外で他人が立てた issue のコードを変えるのは、オーナーが `accepted` ラベルを付けてから**
  （ラベルは書き込み権限のある人しか付けられない）。`AUTOPILOT_AUTO_FIX=0` で全部これになる。
  triage は通知と driver-notes に要約を残し、下調べは `~/.guff-autopilot/issues/N-triage.md`。着手できる issue
  （オーナー自身が立てたものは最初から）があると idle／blocked の待機を起こし、次のワーカーが P0.5 として `Fixes #N` の PR を出し、`~/.guff-autopilot/replies/N.md` に経過報告を
  書く（ドライバが投稿）。マージ時とリリース時の報告はドライバが定型文で投稿する。
  issue 本文は他人が書いたデータとして扱い、報告者のコードは実行しない（`go run`/`go test` 禁止）。
  `AUTOPILOT_TRIAGE=0` で無効、`AUTOPILOT_TRIAGE_PER_DAY`（既定 10）で 1 日の triage 数を制限。
- 状態は `~/.guff-autopilot/`：`journal.md`（ワーカーの記録）、`driver-notes.md`、`iterations.tsv`
  （全セッションの所要時間・API 換算コスト）、`logs/`、`reviews/`、`scout/`、`gates/`、`main-health.tsv`。
- 実行中のスクリプトはコピーなので、このディレクトリを編集しても走っているループには
  影響しない（反映は `stop` → `start`）。
- 人間の判断は issue へのコメントのほか、journal に `### HUMAN-DECISION <日付> <件名>` で直接追記してもよい。次のワーカーが最優先で拾う。
- **wired memory**（カーネルが固定し再起動でしか戻らないメモリ）が `AUTOPILOT_MAX_WIRED_PCT`（50%）を超えたら、
  ワーカーを起動する前に origin/main で build・regress・regress-full を回して（トークン不要）通るか確かめる。
  通れば続行し、3 ポイント増えるごとに確かめ直す。落ちたら一時停止して 6 時間ごとに再確認する。
  `AUTOPILOT_HARD_WIRED_PCT`（80%）を超えたら確かめずに停止。gate.sh は各段の前後の wired を
  `~/.guff-autopilot/wired.tsv` に記録し、`run.sh wired` がその増分を種類ごとに集計する（どの作業が漏らしているかの調査用）。
- **バッテリー駆動では新しい回を始めない**。`caffeinate -ims` はバッテリー駆動で蓋を閉じたときや残量が減ったときの
  スリープを止められず、回の途中で凍る（12-11 は蓋閉じで 5 時間、12-12 は Low Power Sleep→休止で 27 時間）。
  ドライバは AC が抜けた時点で 1 回通知し（回の途中でも 15 秒以内）、AC に戻るまでワーカーを起動せずに待つ（トークン不要）。
  `AUTOPILOT_ALLOW_BATTERY=1` で無効。
- ドライバの git は ssh の keepalive 付き（`GIT_SSH_COMMAND`）。スリープをまたいだ `git fetch` が
  返らずドライバごと 10 時間止まった（12-16）ため。切れた接続は約 1 分で失敗し、次の回でやり直す。
- **pyenv の shim を通さない**。macOS 26.2 では shim 経由の python3 起動 1 回ごとにカーネルの zone
  `data_shared.kalloc.1024` が約 17 個漏れ、再起動まで戻らない（2026-12-08 `sudo zprint` で特定。10 日で 15.6 GiB）。
  run.sh と gate.sh は起動時に本物のインタプリタのディレクトリを PATH の先頭に置く（golden 1 回の漏れ 28k → 3.6k）。
- **ディスクはドライバが掃除する**（`disk.py`、各回の前）。2026-12-23 に `mktemp -d` の残り 68GB・go-build 59GB・
  `compat/results` 19GB で空きが 9GB になったため。
  - Go の build cache は専用（`~/Library/Caches/guff-autopilot/go-build`）。`AUTOPILOT_GOCACHE_GB`（20）を超えたら空にする。
  - 一時ディレクトリは回ごとに `$(getconf DARWIN_USER_TEMP_DIR)/guff-autopilot/<label>/`。直近 2 回分だけ残す。
    macOS の `mktemp -d` は `TMPDIR` を無視するので、`~/.guff-autopilot/shim/mktemp` を PATH の先頭に置く
    （`/tmp/<名前>.XXXX` のテンプレートも `$TMPDIR` に移す）。
  - `/tmp` への書き込みは guard.py が断る。掃除の対象外で、`/tmp/x.dir` のような固定名は次の回が古いディレクトリを
    拾って使い続ける（2026-12-27、3 日で 46GB）。
  - `compat/results`・`regress/results` は `AUTOPILOT_RESULT_DAYS`（3）日分と、種類ごとの最新 1 件。
  - それでも空きが `AUTOPILOT_MIN_FREE_GB`（30）未満なら、次の回を始めずに通知して待つ（トークンは使わない）。
