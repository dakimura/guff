#!/usr/bin/env bash
# scripts/autopilot/run.sh — unattended development loop for guff.
#
#   scripts/autopilot/run.sh start     # copy scripts to $STATE/run, launch the loop detached
#   scripts/autopilot/run.sh stop      # ask the loop to stop after the current step
#   scripts/autopilot/run.sh status    # what it is doing, last results
#   scripts/autopilot/run.sh once      # one iteration in the foreground (debugging)
#   scripts/autopilot/run.sh prompt    # print the prompt the next worker would get
#   scripts/autopilot/run.sh release   # cut a release at the loop's next step (see release.sh)
#   scripts/autopilot/run.sh release-check  # is one due, and which version
#
# One iteration = one fresh `claude -p` *worker* session in a dedicated git worktree
# doing exactly one task and ending with a pull request (prompt.md). The *driver* —
# this script, no model — then decides the merge. While the PR's CI runs it uses the
# idle machine for two read-only sessions:
#
#   reviewer (review-prompt.md)  fresh context, judges the PR; "changes" blocks the merge
#                                and is posted on the PR for the next worker (P0)
#   scout    (scout-prompt.md)   prepares the next task; its brief goes into the next
#                                worker's signals
#
# A PR is squash-merged only when all of these hold on its current head:
#   1. every CI check that ran is green
#   2. the reviewer approved this head
#   3. if it touches code (crates/ Cargo.* compat/ regress/ corpus/): a full gate.sh
#      record exists for the head's exact tree, and every step in it passed — or failed
#      the same way on main (known-red, from the main-health check)
# After each merge the driver re-runs the local-only gate steps (build, regress) on the
# new main ("main health"), so a red that is already on main is known as such.
#
# Usage limits: when a session ends on a usage/rate limit the loop sleeps until the
# reset (or 30 min) and continues — it runs until `stop`, MAX_ITERS, or
# MAX_FAILS consecutive non-limit failures.
#
# Env (all optional):
#   AUTOPILOT_STATE        state dir (default ~/.guff-autopilot): journal, logs, STOP
#   AUTOPILOT_WORKTREE     worker checkout (default <repo>/../guff-autopilot)
#   AUTOPILOT_MODEL        worker / reviewer model (claude --model)
#   AUTOPILOT_SCOUT_MODEL  scout model (default sonnet; "off" disables the scout)
#   AUTOPILOT_REVIEW       0 disables the reviewer gate
#   AUTOPILOT_MAX_ITERS    default 10000
#   AUTOPILOT_ITER_HOURS   wall-clock cap per iteration (default 5)
#   AUTOPILOT_CI_HOURS     how long to wait for a PR's CI (default 3)
#   AUTOPILOT_GOCACHE_GB   empty the autopilot's own Go build cache above this (default 20)
#   AUTOPILOT_MIN_FREE_GB  start no iteration with less free disk than this (default 30)
#   AUTOPILOT_TRIAGE       0 disables the first answer to outside issues (triage-prompt.md)
#   AUTOPILOT_TRIAGE_PER_DAY  triage sessions per day (default 10)
#   AUTOPILOT_AUTO_FIX     0 makes every outside issue wait for the `accepted` label
#   AUTOPILOT_AUTO_FIX_PER_DAY  outside bugs fixed without that label per day (default 3)
set -uo pipefail

# Call the real python3, not a version manager's shim. On macOS 26.2 every launch
# through pyenv's shim (a bash script running `pyenv exec`) leaves ~17 kernel
# allocations in zone data_shared.kalloc.1024 that are never freed: a golden run
# (3 python3 calls per case) leaked 28k of them, and ~10 days of autopilot left
# 15.6 GiB wired until the timing gates failed and only a reboot helped
# (2026-12-08, `sudo zprint`). The same golden run with the real interpreter
# first on PATH leaked 3.6k. Everything started from here inherits this PATH.
if _py="$(python3 -c 'import sys; print(sys.executable)' 2>/dev/null)" && [[ -x "$_py" ]]; then
  PATH="$(dirname "$_py"):$PATH"; export PATH
fi
unset _py

SELF_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
STATE="${AUTOPILOT_STATE:-$HOME/.guff-autopilot}"
RUN_DIR="$STATE/run"
mkdir -p "$STATE/logs" "$STATE/reviews" "$STATE/scout" "$STATE/gates" "$STATE/questions"

# The main checkout is wherever these scripts came from; when running from the
# copied $RUN_DIR it is recorded in $STATE/main-checkout.
if [[ -f "$SELF_DIR/../../Cargo.toml" ]]; then
  MAIN="$(cd "$SELF_DIR/../.." && pwd)"
else
  MAIN="$(cat "$STATE/main-checkout")"
fi
WT="${AUTOPILOT_WORKTREE:-$(dirname "$MAIN")/guff-autopilot}"
REPO="$(git -C "$MAIN" remote get-url origin | sed -E 's#(git@github.com:|https://github.com/)##; s#\.git$##')"
# A git fetch over ssh that was open when the Mac slept never returns: 12-16 one in
# release.sh hung for 10 h after a wake, the driver with it (and 12-15 "worktree reset
# failed"). Keepalives make a dead connection fail in about a minute; callers retry.
export GIT_SSH_COMMAND="${GIT_SSH_COMMAND:-ssh} -o ServerAliveInterval=15 -o ServerAliveCountMax=4 -o ConnectTimeout=30"
MEMORY_DIR="${AUTOPILOT_MEMORY_DIR:-$HOME/.claude-personal/projects/$(echo "$MAIN" | sed 's#[/.]#-#g')/memory}"
MAX_ITERS="${AUTOPILOT_MAX_ITERS:-10000}"
ITER_SECS=$(( ${AUTOPILOT_ITER_HOURS:-5} * 3600 ))
CI_SECS=$(( ${AUTOPILOT_CI_HOURS:-3} * 3600 ))
SCOUT_MODEL="${AUTOPILOT_SCOUT_MODEL:-sonnet}"
MAX_FAILS=5
# Steps a full gate record must contain (gate.sh's default list).
GATE_REQUIRED="hygiene unit-py build build-fmt golden fix fmt reject smoke cargo-test isolate filesets oss-pr regress"
CODE_PATHS='^(crates/|Cargo\.(toml|lock)$|compat/|regress/|corpus/)'
GATE_WHY=""

log()  { echo "[$(date '+%Y-%m-%d %H:%M:%S')] $*"; }
note() { echo "- $(date '+%m-%d %H:%M') $*" >> "$STATE/driver-notes.md"; log "NOTE: $*"; }
status() { echo "$(date '+%Y-%m-%d %H:%M:%S') $*" > "$STATE/status.txt"; }
stopping() { [[ -f "$STATE/STOP" ]]; }
# macOS notification for the few things a human should look at.
notify() {
  log "NOTIFY: $*"
  osascript -e "display notification \"$(echo "$*" | tr '"' "'" | cut -c1-200)\" with title \"guff autopilot\"" >/dev/null 2>&1 || true
}
# Run a command with a wall-clock limit (gh has hung after a successful merge).
tmo() {
  local secs="$1"; shift
  "$@" &
  local pid=$! w
  ( sleep "$secs"; kill -TERM "$pid" 2>/dev/null ) >/dev/null 2>&1 &
  w=$!
  wait "$pid"; local rc=$?
  kill "$w" 2>/dev/null; wait "$w" 2>/dev/null
  return $rc
}

# shellcheck source=release.sh
source "$SELF_DIR/release.sh"

# Sleep in small steps so `stop` is honoured promptly.
# $2 = "wake": also return early (0) when a triaged issue is waiting for a fix
# (ISSUE-WAKE), so an idle or blocked driver starts a worker for it. Only the long
# idle/blocked waits pass it — a short poll that returned early would spin.
nap() {
  local end=$(( $(date +%s) + $1 ))
  while (( $(date +%s) < end )); do
    stopping && return 1
    maybe_triage
    [[ "${2:-}" == wake && -f "$STATE/ISSUE-WAKE" ]] && { log "issue waiting for a fix; waking"; return 0; }
    sleep 30
  done
  return 0
}

ensure_worktree() {
  if [[ ! -e "$WT/.git" ]]; then
    log "creating worktree $WT"
    git -C "$MAIN" fetch -q origin
    git -C "$MAIN" worktree add --detach "$WT" origin/main || return 1
  fi
  # Untracked, machine-local inputs the gates need. Shared read-mostly with the
  # main checkout; the loop is serial so nothing writes them concurrently.
  local p
  for p in compat/.tools corpus/cache benchmarks/corpus prometheus; do
    if [[ -e "$MAIN/$p" && ! -e "$WT/$p" ]]; then
      mkdir -p "$(dirname "$WT/$p")"
      ln -s "$(cd "$MAIN/$p" && pwd -P)" "$WT/$p"
    fi
    # .gitignore's `/dir/` patterns do not match a symlink; without this every
    # iteration would stash the links as leftovers.
    local ex; ex="$(git -C "$MAIN" rev-parse --git-common-dir)/info/exclude"
    [[ "$ex" == /* ]] || ex="$MAIN/$ex"
    grep -qxF "/$p" "$ex" 2>/dev/null || echo "/$p" >> "$ex"
  done
}

# Put the worker checkout on a fresh detached origin/main. Leftovers from a
# crashed iteration are stashed, never discarded.
reset_worktree() {
  git -C "$WT" fetch -q --prune origin || return 1
  if [[ -n "$(git -C "$WT" status --porcelain)" ]]; then
    local tag="autopilot-leftover-$(date +%Y%m%dT%H%M%S)"
    git -C "$WT" stash push -u -m "$tag" >/dev/null && note "stashed leftovers in worktree as '$tag'"
  fi
  git -C "$WT" switch -q --detach origin/main || return 1
}

# cargo never collects target/debug/deps; past ~40k files builds crawl (memory:
# cargo-test-slow-when-target-debug-bloats). A dev-profile clean costs one debug rebuild.
target_hygiene() {
  local n
  n="$(find "$WT/target/debug/deps" -maxdepth 1 2>/dev/null | wc -l | tr -d ' ')"
  if (( ${n:-0} > 30000 )); then
    note "target/debug/deps has $n entries; cargo clean --profile dev"
    ( cd "$WT" && cargo clean --profile dev -q ) || true
  fi
}

# Fill {{KEY}} placeholders in a template from KEY=value arguments.
render() {  # $1 = template, then KEY=value...
  local tpl="$1"; shift
  python3 - "$tpl" "$@" <<'EOF'
import sys
s = open(sys.argv[1]).read()
for kv in sys.argv[2:]:
    k, _, v = kv.partition("=")
    s = s.replace("{{" + k + "}}", v)
print(s)
EOF
}

# P4 (speed) is last in the task order, so with a ledger full of needs-port rows it
# never comes up (0 of the first 32 iterations). Every PERF_EVERY-th iteration is
# a speed turn unless one of the previous PERF_EVERY-1 already was.
PERF_EVERY="${AUTOPILOT_PERF_EVERY:-4}"
next_focus() {
  (( PERF_EVERY > 0 )) || return
  local recent
  recent="$(grep -oE '^### iter-[0-9-]+ P[0-4]' "$STATE/journal.md" 2>/dev/null | awk '{print $3}' | tail -n $(( PERF_EVERY - 1 )))"
  (( $(printf '%s\n' "$recent" | grep -c '^P') >= PERF_EVERY - 1 )) || return
  grep -q '^P4$' <<<"$recent" || echo perf
}

current_signals() { (cd "$WT" && AUTOPILOT_STATE="$STATE" AUTOPILOT_FOCUS="$(next_focus)" "$RUN_DIR/signals.sh" 2>&1); }

render_prompt() {  # $1 = iteration label
  render "$RUN_DIR/prompt.md" \
    "MEMORY_DIR=$MEMORY_DIR" "STATE_DIR=$STATE" "REPO=$REPO" "GATE=$RUN_DIR/gate.sh" \
    "ITER_LABEL=$1" "DEADLINE=$(date -r $(( $(date +%s) + ITER_SECS - 1800 )) '+%Y-%m-%d %H:%M')" \
    "SIGNALS=$(current_signals)"
}

settings_for() {  # $1 = worker | readonly
  local role_arg=""
  [[ "$1" == readonly ]] && role_arg=" --role readonly"
  cat <<EOF
{"hooks":{"PreToolUse":[
  {"matcher":"Bash","hooks":[
    {"type":"command","command":"python3 $RUN_DIR/guard.py$role_arg","timeout":10},
    {"type":"command","if":"Bash(cargo *)","command":"$WT/scripts/target-hygiene.sh --hook","timeout":15}]},
  {"matcher":"Write|Edit|MultiEdit|NotebookEdit","hooks":[
    {"type":"command","command":"python3 $RUN_DIR/guard.py$role_arg","timeout":10}]}
]}}
EOF
}

# Run one claude session to completion (or timeout). Writes the stream to $logf.
#   $1 role (worker|readonly)  $2 prompt  $3 logf  $4 timeout secs  $5 model ("" = default)
run_claude() {
  local role="$1" prompt="$2" logf="$3" secs="$4" model="${5:-}" claude_bin pid t0
  claude_bin="$(command -v claude)"
  local args=(-p "$prompt" --dangerously-skip-permissions --output-format stream-json --verbose
              --settings "$(settings_for "$role")" --add-dir "$MEMORY_DIR" --add-dir "$STATE")
  [[ "$role" == readonly ]] && args+=(--disallowedTools "Edit" "Write" "MultiEdit" "NotebookEdit")
  [[ -n "$model" ]] && args+=(--model "$model")
  t0=$(date +%s)
  ( cd "$WT" && exec "$claude_bin" "${args[@]}" ) > "$logf" 2>&1 < /dev/null &
  pid=$!
  echo "$pid" > "${logf%.jsonl}.pid"
  while kill -0 "$pid" 2>/dev/null; do
    if (( $(date +%s) - t0 > secs )); then
      echo "{\"type\":\"driver\",\"timeout\":$secs}" >> "$logf"
      kill -TERM "$pid" 2>/dev/null; sleep 20; kill -KILL "$pid" 2>/dev/null
      break
    fi
    if [[ -f "$STATE/STOP-NOW" ]]; then kill -TERM "$pid" 2>/dev/null; break; fi
    battery_watch
    [[ "$role" == worker ]] && maybe_triage
    sleep 15
  done
  wait "$pid" 2>/dev/null
  rm -f "${logf%.jsonl}.pid"
  echo $(( $(date +%s) - t0 )) > "${logf%.jsonl}.secs"
}

# Parse a session log. $2 = marker prefix of the machine-readable last line.
# Sets RESULT_TEXT RESULT_LINE RESULT_KIND LIMIT_UNTIL COST TURNS.
parse_session() {
  eval "$(python3 - "$1" "$2" <<'EOF'
import json, re, shlex, sys, time
path, marker = sys.argv[1], sys.argv[2]
result, is_err, cost, turns = None, True, 0.0, 0
rate = {}
raw = open(path, errors="replace").read()
for line in raw.splitlines():
    try:
        ev = json.loads(line)
    except Exception:
        continue
    if not isinstance(ev, dict):
        continue
    if ev.get("type") == "rate_limit_event":
        rate = ev.get("rate_limit_info") or {}
    if ev.get("type") == "result":
        result = ev.get("result") or ""
        is_err = bool(ev.get("is_error"))
        cost = ev.get("total_cost_usd") or 0.0
        turns = ev.get("num_turns") or 0
text = result if result is not None else raw[-4000:]
m = None
for l in (result or "").splitlines():
    if l.strip().startswith(marker):
        m = l.strip()
limit_until = 0
# The last rate_limit_event says it exactly. The wording does not: "hit your weekly
# limit · resets Jan 1 at 11am" matches nothing below, so it counted as a failure and
# MAX_FAILS of those ended the driver.
if rate.get("status") == "rejected" and (is_err or not m):
    limit_until = int(rate.get("resetsAt") or time.time() + 1800)
elif re.search(r"usage limit|rate limit|hit your (?:[\w-]+ )?limit|limit reached|resets? (at )?\d|overloaded", text, re.I) and (is_err or not m):
    e = re.search(r"\|(\d{10})\b", text)
    limit_until = int(e.group(1)) if e else int(time.time()) + 1800
kind = "error"
if m:
    rest = m[len(marker):].split()
    kind = rest[0] if rest else "error"
elif limit_until:
    kind = "limit"
last = text.strip().splitlines()[-1][:300] if text.strip() else ""
print("RESULT_TEXT=" + shlex.quote(result or ""))
print("RESULT_LINE=" + shlex.quote(m or last))
print("RESULT_KIND=" + shlex.quote(kind))
print("LIMIT_UNTIL=%d" % limit_until)
print("COST=%s TURNS=%s" % (cost, turns))
EOF
)"
}

record_session() {  # $1 label  $2 logf
  printf '%s\t%s\t%ss\t$%s\t%s turns\t%s\n' "$(date '+%F %T')" "$1" "$(cat "${2%.jsonl}.secs" 2>/dev/null)" \
    "${COST:-0}" "${TURNS:-0}" "$RESULT_LINE" >> "$STATE/iterations.tsv"
}

run_worker() {  # $1 label $2 logf
  local prompt
  prompt="$(render_prompt "$1")"
  echo "$prompt" > "${2%.jsonl}.prompt.md"
  run_claude worker "$prompt" "$2" "$ITER_SECS" "${AUTOPILOT_MODEL:-}"
  parse_session "$2" "AUTOPILOT_RESULT:"
  record_session "$1" "$2"
}

# ---------------------------------------------------------------- reviewer / scout
# Both run in the background while the driver waits for CI. One reviewer per PR head.

review_file() { echo "$STATE/reviews/$1.$2"; }   # $1 head sha, $2 jsonl|verdict|md|pid

start_review() {  # $1 pr $2 head $3 branch
  local pr="$1" head="$2" branch="$3" logf prompt
  logf="$(review_file "$head" jsonl)"
  prompt="$(render "$RUN_DIR/review-prompt.md" "PR=$pr" "REPO=$REPO" "HEAD=$head" "HEAD_SHORT=${head:0:10}" \
            "BRANCH=$branch" "WT=$WT" "MEMORY_DIR=$MEMORY_DIR")"
  log "reviewer: PR #$pr @ ${head:0:10}"
  (
    run_claude readonly "$prompt" "$logf" 3600 "${AUTOPILOT_MODEL:-}"
    parse_session "$logf" "REVIEW_VERDICT:"
    record_session "review-#$pr" "$logf"
    printf '%s\n' "$RESULT_TEXT" > "$(review_file "$head" md)"
    echo "$LIMIT_UNTIL" > "$(review_file "$head" limit-until)"
    case "$RESULT_KIND" in approve|changes) echo "$RESULT_KIND" ;; limit) echo limit ;; *) echo error ;; esac \
      > "$(review_file "$head" verdict)"
  ) >> "$STATE/driver.log" 2>&1 &
  echo $! > "$(review_file "$head" bgpid)"
}

review_running() { local p; p="$(cat "$(review_file "$1" bgpid)" 2>/dev/null)"; [[ -n "$p" ]] && kill -0 "$p" 2>/dev/null; }

SCOUT_BG=""
start_scout() {  # $1 = pr being waited on
  [[ "$SCOUT_MODEL" == off ]] && return
  [[ -n "$SCOUT_BG" ]] && kill -0 "$SCOUT_BG" 2>/dev/null && return
  local label logf prompt
  label="scout-$(date +%Y%m%d-%H%M)"
  logf="$STATE/scout/$label.jsonl"
  prompt="$(render "$RUN_DIR/scout-prompt.md" "PR=$1" "WT=$WT" "STATE_DIR=$STATE" "RUN_DIR=$RUN_DIR" \
            "MEMORY_DIR=$MEMORY_DIR" "SIGNALS=$(current_signals)")"
  log "scout: $label"
  (
    run_claude readonly "$prompt" "$logf" 1800 "$SCOUT_MODEL"
    parse_session "$logf" "SCOUT_DONE"
    record_session "$label" "$logf"
    if [[ "$RESULT_KIND" != limit && "$RESULT_LINE" == SCOUT_DONE* ]]; then
      { echo "<!-- $label, origin/main $(git -C "$WT" rev-parse --short origin/main) -->"; printf '%s\n' "$RESULT_TEXT"; } \
        > "$STATE/next-task.md"
    fi
  ) >> "$STATE/driver.log" 2>&1 &
  SCOUT_BG=$!
}

# The worker must not start while the scout still reads the worktree.
# The driver runs from a copy in $RUN_DIR, so merged changes to scripts/autopilot
# never reached it: #18 (PR-number parse) sat unused for 8h while the old parse
# left #22 and #28 unmerged. After each worktree reset, adopt origin/main's copy
# and re-exec (same pid, so the lock stays ours; drain_open_prs then runs again).
RUN_FILES=(run.sh gate.sh signals.sh guard.py prompt.md review-prompt.md scout-prompt.md
           release.sh update_formula.py human_issues.py disk.py issues.py triage-prompt.md)
self_update() {
  local f changed=()
  for f in "${RUN_FILES[@]}"; do
    [[ -f "$WT/scripts/autopilot/$f" ]] || continue
    cmp -s "$WT/scripts/autopilot/$f" "$RUN_DIR/$f" || changed+=("$f")
  done
  (( ${#changed[@]} )) || return 0
  bash -n "$WT/scripts/autopilot/run.sh" || { note "self-update skipped: run.sh on main fails bash -n"; return 0; }
  wait_scout
  for f in "${RUN_FILES[@]}"; do
    [[ -f "$WT/scripts/autopilot/$f" ]] && cp "$WT/scripts/autopilot/$f" "$RUN_DIR/$f"
  done
  note "self-update from origin/main $(git -C "$WT" rev-parse --short origin/main): ${changed[*]}; re-exec"
  trap - EXIT
  exec bash "$RUN_DIR/run.sh" loop
}

wait_scout() {
  [[ -z "$SCOUT_BG" ]] && return
  local t0; t0=$(date +%s)
  while kill -0 "$SCOUT_BG" 2>/dev/null; do
    (( $(date +%s) - t0 > 900 )) && { pkill -TERM -P "$SCOUT_BG" 2>/dev/null; kill "$SCOUT_BG" 2>/dev/null; break; }
    sleep 15
  done
  SCOUT_BG=""
}

# ---------------------------------------------------------------- merge decision

# 0 when the PR's head tree has an acceptable full gate record (or needs none).
gate_ok() {  # $1 pr  $2 head ; sets GATE_WHY
  local files tree rec
  files="$(tmo 60 gh pr diff "$1" -R "$REPO" --name-only 2>/dev/null)"
  if ! echo "$files" | grep -qE "$CODE_PATHS"; then GATE_WHY="no code paths touched"; return 0; fi
  git -C "$WT" fetch -q origin "$2" 2>/dev/null
  tree="$(git -C "$WT" rev-parse "$2^{tree}" 2>/dev/null)"
  rec="$STATE/gates/$tree.tsv"
  if [[ -z "$tree" || ! -f "$rec" ]]; then GATE_WHY="no gate.sh record for head tree ${tree:0:10}"; return 1; fi
  GATE_WHY="$(python3 - "$rec" "$STATE/main-health.tsv" "$GATE_REQUIRED" <<'EOF'
import sys
rec, health, required = sys.argv[1], sys.argv[2], sys.argv[3].split()
meta, steps = {}, {}
for l in open(rec):
    p = l.rstrip("\n").split("\t")
    if l.startswith("#"):
        meta[p[0][1:]] = p[1] if len(p) > 1 else ""
    elif len(p) >= 2:
        steps[p[0]] = p[1]
known_red = set()
try:
    for l in open(health):
        p = l.rstrip("\n").split("\t")
        if not l.startswith("#") and len(p) >= 2 and p[1] == "FAIL":
            known_red.add(p[0])
except FileNotFoundError:
    pass
if meta.get("mode") != "full":
    print("gate record is mode=%s, not full" % meta.get("mode")); sys.exit(1)
missing = [s for s in required if s not in steps]
if missing:
    print("gate stopped before: " + ",".join(missing)); sys.exit(1)
bad = [s for s, r in steps.items() if r != "PASS" and s not in known_red]
if bad:
    print("gate FAIL: " + ",".join(bad)); sys.exit(1)
kr = [s for s, r in steps.items() if r != "PASS"]
print("gate PASS" + (" (known-red on main: %s)" % ",".join(kr) if kr else ""))
EOF
)"
}

comment_once() {  # $1 pr  $2 key  $3 body-file
  local mark="$STATE/reviews/commented-$1-$2"
  [[ -f "$mark" ]] && return
  tmo 60 gh pr comment "$1" -R "$REPO" --body-file "$3" >/dev/null && touch "$mark"
}

# Wait for a PR's checks and decide. Returns 0 merged/closed, 1 left open, 2 stopped.
#   $2 = "mech" for the driver's own release PRs: no reviewer, no gate record.
wait_and_merge() {
  local n="$1" mode="${2:-}" t0 js verdict head branch seen="" rv tmpf scouted=0 until now outside="" rc
  t0=$(date +%s)
  while :; do
    stopping && return 2
    if (( $(date +%s) - t0 > CI_SECS )); then
      note "PR #$n: CI did not finish within ${AUTOPILOT_CI_HOURS:-3}h; left open"
      return 1
    fi
    js="$(tmo 60 gh pr view "$n" -R "$REPO" --json state,isDraft,headRefOid,headRefName,mergeable,statusCheckRollup 2>/dev/null)" \
      || { nap 60 || return 2; continue; }
    verdict="$(echo "$js" | python3 -c '
import json, sys
p = json.load(sys.stdin)
if p["state"] != "OPEN":
    print("closed " + p["state"]); sys.exit()
if p["isDraft"]:
    print("draft"); sys.exit()
checks = p.get("statusCheckRollup") or []
if not checks:
    print("nochecks"); sys.exit()
pend, bad = [], []
for c in checks:
    name = c.get("name") or c.get("context") or "?"
    if c.get("__typename") == "StatusContext":
        st = c.get("state")
        if st in ("PENDING", "EXPECTED"): pend.append(name)
        elif st != "SUCCESS": bad.append(name)
        continue
    if c.get("status") != "COMPLETED":
        pend.append(name)
    elif c.get("conclusion") not in ("SUCCESS", "SKIPPED", "NEUTRAL"):
        bad.append(name + ":" + str(c.get("conclusion")))
if pend:
    print("pending " + ",".join(pend))
elif bad:
    print("red " + ",".join(bad))
elif p.get("mergeable") == "CONFLICTING":
    print("conflict")
else:
    print("green")
')"
    head="$(echo "$js" | python3 -c 'import json,sys;print(json.load(sys.stdin)["headRefOid"])')"
    branch="$(echo "$js" | python3 -c 'import json,sys;print(json.load(sys.stdin)["headRefName"])')"
    status "PR #$n @ ${head:0:10}: CI ${verdict%% *}"

    # Reviewer for this head (once), then the scout (once per wait).
    if [[ "$mode" != mech && "${AUTOPILOT_REVIEW:-1}" != 0 && "$verdict" != closed* ]]; then
      if [[ "$head" != "$seen" ]]; then
        seen="$head"
        [[ -f "$(review_file "$head" verdict)" ]] || review_running "$head" || start_review "$n" "$head" "$branch"
      fi
      if [[ $scouted == 0 ]] && ! review_running "$head"; then
        scouted=1; start_scout "$n"
      fi
    fi

    case "$verdict" in
      green)
        if [[ "$mode" != mech ]]; then
          outside="$(tmo 120 python3 "$RUN_DIR/issues.py" merge-ok --repo "$REPO" --state "$STATE" --pr "$n" 2>&1)"; rc=$?
          if (( rc != 0 )); then
            note "PR #$n @ ${head:0:10}: not merging — $outside"
            (( rc == 3 )) || return 1   # could not tell (gh failed); asked again next time
            tmpf="$(mktemp "$STATE/reviews/gate-msg.XXXXXX")"
            printf '**autopilot driver**: not merging `%s` — %s.\n' "${head:0:10}" "$outside" > "$tmpf"
            comment_once "$n" "outside-${head:0:10}" "$tmpf"
            return 1
          fi
          if [[ "$outside" == outside && "${AUTOPILOT_REVIEW:-1}" == 0 ]]; then
            note "PR #$n: fixes an outside issue without the owner's label and reviews are off; left open"; return 1
          fi
          if ! gate_ok "$n" "$head"; then
            note "PR #$n @ ${head:0:10}: not merging — $GATE_WHY"
            tmpf="$(mktemp "$STATE/reviews/gate-msg.XXXXXX")"
            printf '**autopilot driver**: not merging `%s` yet — %s.\n\nRun the full `gate.sh` on exactly this tree (commit everything it tested, nothing it rewrote) and push.\n' "${head:0:10}" "$GATE_WHY" > "$tmpf"
            comment_once "$n" "gate-${head:0:10}" "$tmpf"
            return 1
          fi
          if [[ "${AUTOPILOT_REVIEW:-1}" != 0 ]]; then
            if review_running "$head"; then nap 60 || return 2; continue; fi
            rv="$(cat "$(review_file "$head" verdict)" 2>/dev/null)"
            case "$rv" in
              approve) ;;
              changes)
                note "PR #$n @ ${head:0:10}: reviewer requested changes; left open"
                comment_once "$n" "review-${head:0:10}" "$(review_file "$head" md)"
                return 1 ;;
              limit)
                # Out of usage is not "reviewer unavailable": wait for the reset and
                # review then, instead of merging unreviewed.
                until="$(cat "$(review_file "$head" limit-until)" 2>/dev/null)"; now=$(date +%s)
                if (( ${until:-0} > now )); then
                  status "PR #$n: review waits for the usage limit, until $(date -r $((until + 120)) '+%F %T')"
                  log "usage limit; review of PR #$n waits $(( until + 120 - now ))s"
                  nap $(( until + 120 - now )) || return 2
                fi
                mv -f "$(review_file "$head" verdict)" "$(review_file "$head" verdict-limit)"
                t0=$(date +%s)   # the wait is not CI time
                start_review "$n" "$head" "$branch"; nap 60 || return 2; continue ;;
              *)
                # One retry for an errored review; after that, fail open
                # with a note (CI and the gate record still hold).
                if [[ ! -f "$(review_file "$head" retried)" ]]; then
                  touch "$(review_file "$head" retried)"
                  mv -f "$(review_file "$head" verdict)" "$(review_file "$head" verdict-1)" 2>/dev/null
                  start_review "$n" "$head" "$branch"; nap 60 || return 2; continue
                fi
                if [[ "$outside" == outside ]]; then
                  note "PR #$n @ ${head:0:10}: reviewer unavailable twice ($rv); an outside issue's fix needs a review, left open"
                  notify "PR #$n needs your review (outside issue)"; return 1
                fi
                note "PR #$n @ ${head:0:10}: reviewer unavailable twice ($rv); merging on CI + gate" ;;
            esac
          fi
        fi
        log "PR #$n green at ${head:0:10} ($GATE_WHY); merging"
        tmo 120 gh pr merge "$n" -R "$REPO" --squash --match-head-commit "$head" >/dev/null 2>&1
        sleep 5
        if [[ "$(tmo 60 gh pr view "$n" -R "$REPO" --json state --jq .state)" == "MERGED" ]]; then
          note "merged PR #$n ($branch) at ${head:0:10}"
          [[ "$mode" != mech ]] && issue_cmd "merged #$n" merged --pr "$n"
          tmo 60 git -C "$MAIN" push -q origin --delete "$branch" 2>/dev/null || true
          return 0
        fi
        note "PR #$n: merge command failed; left open for the next iteration"
        return 1 ;;
      red*)      note "PR #$n CI red on ${head:0:10}: ${verdict#red }"; return 1 ;;
      conflict)  note "PR #$n conflicts with main; merge origin/main into the branch and push (no force)"; return 1 ;;
      draft)     note "PR #$n is draft; not merging"; return 1 ;;
      closed*)   note "PR #$n is ${verdict#closed }"; return 0 ;;
      nochecks)  if (( $(date +%s) - t0 > 900 )); then note "PR #$n: no checks started in 15 min"; return 1; fi
                 nap 60 || return 2 ;;
      *)         nap 120 || return 2 ;;
    esac
  done
}

# Re-run the local-only gate steps on the new main: CI covers everything else.
main_health() {
  reset_worktree || return
  status "main health on $(git -C "$WT" rev-parse --short origin/main)"
  local out
  out="$(mktemp -d "$STATE/logs/main-health.XXXXXX")"
  ( cd "$WT" && GATE_OUT="$out" AUTOPILOT_STATE="$STATE" "$RUN_DIR/gate.sh" --only build,regress ) > "$out/gate.out" 2>&1
  { printf '#sha\t%s\n#date\t%s\n' "$(git -C "$WT" rev-parse origin/main)" "$(date '+%F %T')"
    cat "$out/record.tsv" 2>/dev/null; } > "$STATE/main-health.tsv"
  # The triage session reproduces reports with main's binary without building one.
  if grep -q $'^build\tPASS' "$STATE/main-health.tsv" && [[ -x "$WT/target/release/guff" ]]; then
    mkdir -p "$STATE/bin" && cp -f "$WT/target/release/guff" "$STATE/bin/guff-main"
  fi
  if grep -q $'\tFAIL' "$STATE/main-health.tsv"; then
    note "main health: $(grep $'\tFAIL' "$STATE/main-health.tsv" | cut -f1 | tr '\n' ' ')FAIL on $(git -C "$WT" rev-parse --short origin/main) (logs $out)"
  fi
}

# Open autopilot PRs left by a previous run (e.g. after a restart) get one pass.
drain_open_prs() {
  local n
  for n in $(tmo 60 gh pr list -R "$REPO" --state open --json number,headRefName,isDraft \
              --jq '.[] | select(.headRefName|startswith("autopilot/")) | select(.isDraft|not) | .number'); do
    wait_and_merge "$n" && main_health
  done
}

# ---------------------------------------------------------------- spin guards
# 2026-11-28: `blocked` had no wait, so a worker that kept answering "blocked
# (machine memory)" was restarted every 30s for 5h: ~385 iterations, ~$170, and
# the 5-hour usage limit. Every guard below costs no tokens and holds regardless
# of the result kind, so a new failure shape cannot spin either.
BLOCKED_MAX="${AUTOPILOT_BLOCKED_MAX:-3}"      # consecutive `blocked` → driver exits
SPIN_SECS="${AUTOPILOT_SPIN_SECS:-300}"        # a worker shorter than this is "short"
SPIN_MAX="${AUTOPILOT_SPIN_MAX:-4}"            # this many short ones without a merge → exit
DAILY_USD="${AUTOPILOT_DAILY_USD:-150}"        # all sessions (worker+review+scout) per day
# Wired memory: above MAX_WIRED_PCT the driver first *proves* the timing gates still
# pass on origin/main (wired_probe, no tokens) and only pauses when they do not; above
# HARD_WIRED_PCT it pauses without asking. Probes 12-05..12-07 passed build, regress
# and regress-full at 57/60/63/66/69%, so wired alone does not break the gates; the
# 11-28 failure (72%) came with a full swap. 80% keeps a margin below that state.
MAX_WIRED_PCT="${AUTOPILOT_MAX_WIRED_PCT:-50}"   # above this, probe before spending tokens
HARD_WIRED_PCT="${AUTOPILOT_HARD_WIRED_PCT:-80}" # above this, pause without probing
WIRED_PROBE_STEP="${AUTOPILOT_WIRED_PROBE_STEP:-3}" # re-probe after this many more points
WIRED_RETRY_SECS=$(( 6 * 3600 ))                 # a failed probe is retried this often
# Battery: `caffeinate -ims` does not hold a MacBook awake on battery once the lid is
# closed or the charge runs low. 12-11 (lid closed, 5 h) and 12-12 (Low Power Sleep then
# hibernate, 27 h) a worker was frozen mid-iteration that way. So on battery the driver
# does not start an iteration, and tells the human as soon as the power goes. 1 = ignore.
ALLOW_BATTERY="${AUTOPILOT_ALLOW_BATTERY:-0}"

spent_today() {
  awk -F'\t' -v d="$(date +%F)" 'index($1, d) == 1 { c = $4; gsub(/\$/, "", c); t += c }
    END { printf "%d", t }' "$STATE/iterations.tsv" 2>/dev/null || echo 0
}

# Wired memory is the kernel's and only a reboot returns it (92 days up: 17.3 of
# 24 GiB). With it, regress and the gates fail on main too, and the worker can
# only say "blocked" — so check it here, before spending tokens.
wired_pct() {
  local page total wired
  page="$(sysctl -n hw.pagesize 2>/dev/null)"; total="$(sysctl -n hw.memsize 2>/dev/null)"
  wired="$(vm_stat 2>/dev/null | awk '/Pages wired down/ { gsub(/\./, "", $4); print $4 }')"
  [[ -n "$page" && -n "$total" && -n "$wired" ]] || { echo 0; return; }
  echo $(( wired * page * 100 / total ))
}

wired_mib() { vm_stat 2>/dev/null | awk -v p="$(sysctl -n hw.pagesize 2>/dev/null)" \
  '/Pages wired down/ { gsub(/\./, "", $4); printf "%d", $4 * p / 1048576 }'; }
# $STATE/wired.tsv: time, event, wired MiB before, after, detail. gate.sh adds one row
# per step; `run.sh wired` sums the growth per kind of event.
wired_log() {  # $1 event $2 before-MiB ("-" for a point sample) $3 detail
  printf '%s\t%s\t%s\t%s\t%s\n' "$(date '+%F %T')" "$1" "$2" "$(wired_mib)" "${3:-}" >> "$STATE/wired.tsv"
}

# Do build / regress / regress-full pass on origin/main at this wired level?
wired_probe() {  # $1 wired %
  local out
  reset_worktree || return 1
  out="$(mktemp -d "$STATE/logs/wired-probe.XXXXXX")"
  status "wired $1% > ${MAX_WIRED_PCT}%: probing build/regress/regress-full on origin/main (no tokens)"
  log "wired probe at $1% (logs $out)"
  ( cd "$WT" && GATE_OUT="$out" AUTOPILOT_STATE="$STATE" "$RUN_DIR/gate.sh" --only build,regress,regress-full ) \
    > "$out/gate.out" 2>&1
  wired_log probe - "$1% $(tr '\t\n' ': ' < "$out/record.tsv" 2>/dev/null)"
  [[ -s "$out/record.tsv" ]] && ! grep -q $'\tFAIL' "$out/record.tsv"
}

pause_wired() {  # $1 wired %, $2 why
  if [[ ! -f "$STATE/wired-noted" ]]; then
    touch "$STATE/wired-noted"
    note "kernel wired memory $1%: $2 — reboot the machine. Waiting (no tokens spent)"
    notify "wired memory $1%: reboot the Mac; autopilot is waiting"
  fi
  status "paused: wired memory $1% — $2 (reboot needed); rechecking every 30 min"
}

# "Battery Power" / "AC Power"; empty on a Mac without a battery (counts as AC).
on_battery() { [[ "$ALLOW_BATTERY" != 1 ]] && pmset -g batt 2>/dev/null | head -1 | grep -q "'Battery Power'"; }
battery_pct() { pmset -g batt 2>/dev/null | grep -Eo '[0-9]+%' | head -1; }

# Notify once per unplugging (also called every 15 s while a session runs, so the
# human hears of it while the Mac is still awake); note the return of AC power.
battery_watch() {
  if on_battery; then
    [[ -f "$STATE/battery-noted" ]] && return 0
    touch "$STATE/battery-noted"
    note "on battery power ($(battery_pct)): plug in the Mac — on battery it sleeps with the lid closed or when low, and the loop freezes; no new iteration starts until AC is back"
    notify "on battery ($(battery_pct)): plug in the Mac — autopilot pauses before the next iteration"
  elif [[ -f "$STATE/battery-noted" ]]; then
    rm -f "$STATE/battery-noted"
    note "AC power back; resuming"
  fi
  return 0
}

# Wait (no tokens) until AC power is back. 0 = back (or 30 min passed), 1 = STOP.
nap_for_ac() {
  local end=$(( $(date +%s) + 1800 ))
  while on_battery && (( $(date +%s) < end )); do
    stopping && return 1
    status "paused: on battery power ($(battery_pct)) — plug in the Mac; resumes on AC (no tokens spent)"
    sleep 30
  done
  return 0
}

human_decisions() { local n; n="$(grep -c '^### HUMAN-DECISION' "$STATE/journal.md" 2>/dev/null)"; echo "${n:-0}"; }

# ------------------------------------------------------ human decisions via issues
# A blocked worker writes $QFILE (title + background + options); the driver opens a
# `needs-human` issue from it, so the question reaches the owner's phone instead of
# only this Mac's notification centre. The owner answers with a comment; the driver
# copies it into the journal as a HUMAN-DECISION and closes the issue. Polling costs
# no tokens. Only the repo owner's comments count (human_issues.py: public repo).
QFILE="$STATE/question.md"

ask_human() {  # $1 label, $2 fallback reason when the worker wrote no question file
  local qf="$QFILE" out
  if [[ ! -s "$qf" ]]; then
    [[ -n "$2" ]] || return 0
    qf="$(mktemp)"
    printf '# %s\n\n%s\n\n(The worker did not write a question file. Details are in the local journal.)\n' \
      "$(printf '%s' "$2" | cut -c1-90)" "$2" > "$qf"
  fi
  if out="$(python3 "$RUN_DIR/human_issues.py" ask --repo "$REPO" --file "$qf" 2>&1)"; then
    note "human question ($1): $out"
    [[ "$out" == opened* ]] && notify "question for you: ${out#opened }"
  else
    note "could not open a needs-human issue ($1): $out"
  fi
  [[ -s "$QFILE" ]] && mv -f "$QFILE" "$STATE/questions/$1.md"
  return 0
}

ingest_answers() {
  local out
  out="$(python3 "$RUN_DIR/human_issues.py" ingest --repo "$REPO" \
           --journal "$STATE/journal.md" --seen "$STATE/ingested-comments" 2>&1)" \
    || { log "ingest_answers: $out"; return 0; }
  [[ -n "$out" ]] && note "$out"
  return 0
}

# ------------------------------------------------------ outside contributors' issues
# Someone files an issue → within ~5 min (whatever the driver is doing: a worker, a CI
# wait, an idle or blocked nap) the driver notices it (issues.py scan, no tokens) and
# starts a read-only *triage* session (triage-prompt.md) that reproduces the report
# with main's binary and the pinned golangci-lint, and drafts (1) a reply and (2) notes
# for the worker. The driver posts the reply under the owner's account (issues.py post:
# path/denylist/secret checks, per-issue and per-day caps, an automation footer),
# opens a needs-human question when the issue needs a decision, and wakes an idle
# driver when there is something to fix. A clear bug is fixed, released and announced
# without the owner. Clear is not the model's word for it: the triage hands over a
# reproduction, and the driver itself runs guff and the pinned golangci-lint on it
# (issues.py verify), so golangci-lint decides what the fix must do, not a stranger's
# text. Such a PR may touch only code, fixtures and docs and must be approved by the
# reviewer (issues.py merge-ok). Anything else from outside is fixed only after the
# owner labels the issue `accepted`. The next worker takes it before P1
# (prompt.md), says `Fixes #N`, and leaves a reply in $STATE/replies/N.md that the
# driver posts; the merge and the release are announced on the issue by the driver.
TRIAGE="${AUTOPILOT_TRIAGE:-1}"
TRIAGE_PER_DAY="${AUTOPILOT_TRIAGE_PER_DAY:-10}"
TRIAGE_PID="$STATE/issues/triage.pid"
mkdir -p "$STATE/issues" "$STATE/replies"

issue_cmd() {  # $1 what (for the note), then issues.py arguments
  local what="$1" out; shift
  if out="$(tmo 300 python3 "$RUN_DIR/issues.py" "$@" --repo "$REPO" --state "$STATE" 2>&1)"; then
    [[ -n "$out" ]] && note "issue ($what): $out"
    return 0
  fi
  note "issue ($what) failed: $out"
  notify "issue step failed ($what) — see driver-notes"
  return 1
}

pinned_golangci() {
  local v; v="$(git -C "$WT" show origin/main:compat/pins.json | python3 -c 'import json,sys;print(json.load(sys.stdin)["golangci_lint"])')"
  echo "$MAIN/compat/.tools/golangci-lint-$v/golangci-lint"
}

triage_running() { local p; p="$(cat "$TRIAGE_PID" 2>/dev/null)"; [[ -n "$p" ]] && kill -0 "$p" 2>/dev/null; }

# Called from every wait of the driver; scans at most every 5 min, runs one triage at a time.
maybe_triage() {
  [[ "$TRIAGE" == 0 ]] && return 0
  local stamp="$STATE/issues/.scanned" n f fails
  [[ -f "$stamp" ]] && (( $(date +%s) - $(stat -f %m "$stamp") < 300 )) && return 0
  touch "$stamp"
  # The owner accepted an outside issue: wake an idle driver for it.
  if [[ -n "$(tmo 120 python3 "$RUN_DIR/issues.py" accepted --repo "$REPO" --state "$STATE" 2>/dev/null)" ]]; then
    log "issue accepted by the owner; waking"; touch "$STATE/ISSUE-WAKE"
  fi
  triage_running && return 0
  (( $(spent_today) >= DAILY_USD )) && return 0
  local today; today="$(grep -c "^$(date +%F).*	triage-#" "$STATE/iterations.tsv" 2>/dev/null)"
  (( ${today:-0} >= TRIAGE_PER_DAY )) && return 0
  for n in $(tmo 120 python3 "$RUN_DIR/issues.py" scan --repo "$REPO" --state "$STATE" 2>/dev/null \
               | python3 -c 'import json,sys; [print(json.loads(l)["number"]) for l in sys.stdin if l.strip()]'); do
    # A failed triage (limit, crash, refused post) is retried after an hour, twice at most.
    f="$STATE/issues/$n.fail"
    if [[ -f "$f" ]]; then
      fails="$(wc -l < "$f" | tr -d ' ')"
      (( fails >= 3 )) && continue
      (( $(date +%s) - $(stat -f %m "$f") < 3600 )) && continue
    fi
    start_triage "$n"
    return 0
  done
  return 0
}

start_triage() {  # $1 issue number
  local n="$1" label logf prompt
  label="triage-#$n-$(date +%Y%m%d-%H%M)"
  logf="$STATE/issues/$label.jsonl"
  prompt="$(render "$RUN_DIR/triage-prompt.md" "ISSUE=$n" "REPO=$REPO" "WT=$WT" "MAIN=$MAIN" \
            "MEMORY_DIR=$MEMORY_DIR" "GUFF_BIN=$STATE/bin/guff-main")"
  log "triage: issue #$n"
  issue_cmd "digest #$n" digest --issue "$n" || return
  (
    run_claude readonly "$prompt" "$logf" 2400 "${AUTOPILOT_MODEL:-}"
    parse_session "$logf" "TRIAGE_DONE"
    record_session "triage-#$n" "$logf"
    finish_triage "$n" "$logf"
  ) >> "$STATE/driver.log" 2>&1 &
  echo $! > "$TRIAGE_PID"
}

finish_triage() {  # $1 issue, $2 log. Runs in the triage's background subshell.
  local n="$1" d cls action out rc
  if [[ "$RESULT_LINE" != TRIAGE_DONE* ]]; then
    echo "$(date '+%F %T') $RESULT_KIND" >> "$STATE/issues/$n.fail"
    note "triage of issue #$n ended without a result ($RESULT_KIND); retrying in 1h (log $2)"
    return
  fi
  d="$(mktemp -d "$STATE/issues/triage-$n.XXXXXX")"
  printf '%s\n' "$RESULT_TEXT" | python3 -c '
import re, sys
out, text = sys.argv[1], sys.stdin.read()
def sec(name):
    m = re.search(r"^=== " + name + r" ===[ \t]*\n(.*?)(?=^=== [A-Z]+ ===)", text, re.S | re.M)
    return m.group(1).strip() if m else ""
def field(name):
    m = re.search(r"^" + name + r":\s*([a-z-]+)", text, re.M)
    return m.group(1) if m else ""
for k, v in (("class", field("TRIAGE_CLASS")), ("action", field("TRIAGE_ACTION")),
             ("reply.md", sec("REPLY")), ("notes.md", sec("NOTES")), ("question.md", sec("QUESTION")),
             ("autofix", field("TRIAGE_AUTOFIX")), ("repro.txt", sec("REPRO"))):
    open(out + "/" + k, "w").write(v + "\n" if v else "")
' "$d"
  cls="$(tr -d '\n' < "$d/class")"; action="$(tr -d '\n' < "$d/action")"
  case "$action" in fix|reply-only|human|silent) ;; *)
    echo "$(date '+%F %T') bad action '$action'" >> "$STATE/issues/$n.fail"
    note "triage of issue #$n: unknown action '$action' (log $2)"; return ;;
  esac
  { echo "<!-- $(basename "$2" .jsonl): $cls / $action -->"; cat "$d/notes.md"; } > "$STATE/issues/$n-triage.md"
  if [[ "$action" != silent && -s "$d/reply.md" ]]; then
    if ! issue_cmd "triage #$n" post --issue "$n" --file "$d/reply.md" --kind triage; then
      echo "$(date '+%F %T') post refused" >> "$STATE/issues/$n.fail"
      return   # the draft stays in $d for the owner
    fi
  fi
  issue_cmd "triage #$n handled" handled --issue "$n" --class "$cls" --action "$action"
  rm -f "$STATE/issues/$n.fail"
  note "triage of issue #$n: $cls / $action"
  case "$action" in
    human)
      if [[ -s "$d/question.md" ]] && out="$(python3 "$RUN_DIR/human_issues.py" ask --repo "$REPO" --file "$d/question.md" 2>&1)"; then
        note "human question (issue #$n): $out"
      fi
      notify "issue #$n needs your decision ($cls)" ;;
    fix)
      if [[ "${AUTOPILOT_AUTO_FIX:-1}" != 0 && "$cls" == bug && "$(tr -d '\n' < "$d/autofix")" == yes ]]; then
        out="$(tmo 1800 python3 "$RUN_DIR/issues.py" verify --repo "$REPO" --state "$STATE" --issue "$n" --file "$d/repro.txt" \
                 --guff "$STATE/bin/guff-main" --golangci "$(pinned_golangci)" 2>&1)"
        note "issue: $out"
      fi
      tmo 120 python3 "$RUN_DIR/issues.py" may-fix --repo "$REPO" --state "$STATE" --issue "$n" >/dev/null 2>&1; rc=$?
      if (( rc == 0 )); then
        touch "$STATE/ISSUE-WAKE"; notify "issue #$n: answered; a worker will fix it"
      else
        note "issue #$n ($cls) is waiting for the owner: add the 'accepted' label to let a worker fix it (triage notes: $STATE/issues/$n-triage.md)"
        notify "issue #$n: answered. Label it 'accepted' to let autopilot fix it"
      fi ;;
    *)   notify "issue #$n answered ($cls)" ;;
  esac
}

# Replies the worker left in $STATE/replies/<issue>.md (e.g. "the fix is up in #N").
post_worker_replies() {  # $1 label
  local f n
  for f in "$STATE"/replies/*.md; do
    [[ -f "$f" ]] || continue
    n="$(basename "$f" .md)"
    [[ "$n" =~ ^[0-9]+$ ]] || { mv -f "$f" "$STATE/replies/bad-$1-$(basename "$f")"; continue; }
    mkdir -p "$STATE/replies/posted" "$STATE/replies/failed"
    if issue_cmd "worker reply #$n" post --issue "$n" --file "$f" --kind worker; then
      mv -f "$f" "$STATE/replies/posted/$1-$n.md"
    else
      mv -f "$f" "$STATE/replies/failed/$1-$n.md"
    fi
  done
}

# Sleep up to $1 seconds, waking early on STOP (→ 1) or a new HUMAN-DECISION (→ 0),
# whether written into the journal by hand or answered on an issue (checked every 5 min).
nap_for_human() {
  local end=$(( $(date +%s) + $1 )) h0 n=0; h0="$(human_decisions)"
  while (( $(date +%s) < end )); do
    stopping && return 1
    (( n++ % 10 == 0 )) && ingest_answers
    (( $(human_decisions) > h0 )) && { log "new HUMAN-DECISION; resuming"; return 0; }
    maybe_triage
    [[ -f "$STATE/ISSUE-WAKE" ]] && { log "issue waiting for a fix; resuming"; return 0; }
    sleep 30
  done
  return 0
}

# ------------------------------------------------------------------------- disk
# Nothing used to clean up after the workers (guard.py refuses `rm -r`), and by
# 2026-12-23 the disk was at 98%. Sessions now get their own Go build cache and one
# temp directory per iteration, and the driver prunes both between iterations.
GOCACHE_GB="${AUTOPILOT_GOCACHE_GB:-20}"
MIN_FREE_GB="${AUTOPILOT_MIN_FREE_GB:-30}"
RESULT_DAYS="${AUTOPILOT_RESULT_DAYS:-3}"
AP_GOCACHE="$HOME/Library/Caches/guff-autopilot/go-build"
# Under the per-user temp dir, where these files have always been, so paths in
# findings look the same as before.
AP_TMP="$(getconf DARWIN_USER_TEMP_DIR 2>/dev/null || echo /tmp/)guff-autopilot"
disk() { python3 "$RUN_DIR/disk.py" "$@"; }

disk_env() {  # environment every session and gate inherits
  mkdir -p "$AP_GOCACHE" "$AP_TMP"
  export GOCACHE="$AP_GOCACHE"
  disk shim "$STATE/shim" && PATH="$STATE/shim:$PATH" && export PATH
}

use_tmp() {  # $1 = iteration label
  mkdir -p "$AP_TMP/$1" && export TMPDIR="$AP_TMP/$1/"
}

# Runs with no session alive (after wait_scout). $1 = temp dirs to keep: the journal
# points the next worker at measurements left in the last one or two.
disk_prune() {
  local out
  out="$(disk prune-tmp "$AP_TMP" --keep "$1"
         disk prune-results "$WT/compat/results" --days "$RESULT_DAYS"
         disk prune-results "$WT/regress/results" --days "$RESULT_DAYS"
         disk cap-gocache "$AP_GOCACHE" --gb "$2")"
  [[ -n "$out" ]] && log "disk: $(printf '%s' "$out" | tr '\n' ';')"
  return 0
}

# 0 = enough free space, 1 = still short after dropping everything we own.
disk_ok() {
  local free
  disk_prune 2 "$GOCACHE_GB"
  free="$(disk free "$STATE")"
  if (( ${free:-0} < MIN_FREE_GB )); then
    disk_prune 0 0
    free="$(disk free "$STATE")"
  fi
  if (( ${free:-0} >= MIN_FREE_GB )); then rm -f "$STATE/disk-noted"; return 0; fi
  if [[ ! -f "$STATE/disk-noted" ]]; then
    touch "$STATE/disk-noted"
    note "only ${free} GB free (< ${MIN_FREE_GB}) after clearing the autopilot's own caches; waiting (no tokens spent)"
    notify "disk: ${free} GB free — free some space; autopilot is waiting"
  fi
  status "paused: ${free} GB of disk free, needs ${MIN_FREE_GB}; rechecking every 30 min"
  return 1
}

# Pre-flight before each worker. Returns 1 when the loop should go round again
# (after waiting), 2 when it should stop.
preflight() {
  local spent w until ok
  ingest_answers
  spent="$(spent_today)"
  if (( spent >= DAILY_USD )); then
    until=$(( $(date -j -v+1d -v0H -v5M -v0S +%s) ))
    if [[ "$(cat "$STATE/budget-noted" 2>/dev/null)" != "$(date +%F)" ]]; then
      date +%F > "$STATE/budget-noted"
      note "daily budget reached (\$$spent >= \$$DAILY_USD); pausing until $(date -r "$until" '+%m-%d %H:%M')"
      notify "daily budget \$$DAILY_USD reached; paused until tomorrow"
    fi
    status "paused: daily budget \$$spent/\$$DAILY_USD — until $(date -r "$until" '+%F %T')"
    nap $(( until - $(date +%s) )) || return 2
    return 1
  fi
  battery_watch
  if on_battery; then
    nap_for_ac || return 2
    battery_watch
    return 1
  fi
  if ! disk_ok; then
    nap 1800 || return 2
    return 1
  fi
  w="$(wired_pct)"
  if (( w <= MAX_WIRED_PCT )); then
    rm -f "$STATE/wired-noted" "$STATE/wired-ok" "$STATE/wired-bad"   # e.g. after a reboot
    return 0
  fi
  if (( w > HARD_WIRED_PCT )); then
    pause_wired "$w" "above the hard limit ${HARD_WIRED_PCT}%"
    nap 1800 || return 2
    return 1
  fi
  ok="$(cat "$STATE/wired-ok" 2>/dev/null)"
  (( ${ok:-0} > 0 && w < ok + WIRED_PROBE_STEP )) && return 0
  if [[ -f "$STATE/wired-bad" ]] \
     && (( $(date +%s) - $(stat -f %m "$STATE/wired-bad") < WIRED_RETRY_SECS )); then
    pause_wired "$w" "main's timing gates failed at $(cat "$STATE/wired-bad")%"
    nap 1800 || return 2
    return 1
  fi
  if wired_probe "$w"; then
    echo "$w" > "$STATE/wired-ok"; rm -f "$STATE/wired-bad" "$STATE/wired-noted"
    note "wired memory ${w}% > ${MAX_WIRED_PCT}%, but build/regress/regress-full pass on main — continuing (next probe at $(( w + WIRED_PROBE_STEP ))%)"
    return 0
  fi
  echo "$w" > "$STATE/wired-bad"; rm -f "$STATE/wired-noted"
  pause_wired "$w" "main's timing gates fail at this level"
  nap 1800 || return 2
  return 1
}

needs_human_count() { local n; n="$(grep -c 'NEEDS-HUMAN' "$STATE/journal.md" 2>/dev/null)"; echo "${n:-0}"; }

loop() {
  if ! mkdir "$STATE/lock.d" 2>/dev/null && [[ "$(cat "$STATE/lock.d/pid" 2>/dev/null)" != "$$" ]]; then
    if kill -0 "$(cat "$STATE/lock.d/pid" 2>/dev/null)" 2>/dev/null; then
      log "another driver is running (pid $(cat "$STATE/lock.d/pid"))"; exit 1
    fi
  fi
  echo $$ > "$STATE/lock.d/pid"
  trap 'rm -rf "$STATE/lock.d"; status "stopped"' EXIT
  rm -f "$STATE/STOP" "$STATE/STOP-NOW"
  [[ -f "$STATE/journal.md" ]] || printf '# guff autopilot journal\n\n' > "$STATE/journal.md"
  ensure_worktree || { log "worktree setup failed"; exit 1; }
  disk_env
  use_tmp "iter-$(date +%Y%m%d-%H%M)"   # the reviews of PRs left open run before the first iteration
  log "driver up: repo=$REPO worktree=$WT state=$STATE"

  local i=0 fails=0 idle=0 blocked=0 short=0 secs label logf pr nh0 rc w0
  drain_open_prs
  [[ -f "$STATE/main-health.tsv" ]] || main_health
  while (( i < MAX_ITERS )); do
    stopping && break
    maybe_release   # release.sh: weekly-ish, only from a green main
    stopping && break
    wait_scout
    preflight; rc=$?
    (( rc == 2 )) && break
    (( rc == 1 )) && continue
    i=$((i + 1))
    label="iter-$(date +%Y%m%d-%H%M)"
    logf="$STATE/logs/$label.jsonl"
    reset_worktree || { note "worktree reset failed"; nap 600 || break; continue; }
    rm -f "$STATE/ISSUE-WAKE"
    self_update
    target_hygiene
    use_tmp "$label"
    status "$label running (worker log $logf)"
    log "$label start"
    nh0="$(needs_human_count)"
    w0="$(wired_mib)"
    run_worker "$label" "$logf"
    wired_log "worker:$label" "$w0" "$RESULT_KIND"
    log "$label -> [$RESULT_KIND] $RESULT_LINE (cost \$${COST:-?}, ${TURNS:-?} turns)"
    # The scout's brief was for this iteration; it is stale now.
    [[ -f "$STATE/next-task.md" ]] && mv -f "$STATE/next-task.md" "$STATE/scout/used-$label.md"
    (( $(needs_human_count) > nh0 )) && notify "NEEDS-HUMAN in journal ($label)"
    post_worker_replies "$label"
    if [[ "$RESULT_KIND" == blocked ]]; then
      ask_human "$label" "$(printf '%s' "$RESULT_LINE" | sed -E 's/^.*AUTOPILOT_RESULT:[[:space:]]*blocked[[:space:]]*//')"
    else
      ask_human "$label" ""   # a NEEDS-HUMAN question raised alongside a PR
    fi

    secs="$(cat "${logf%.jsonl}.secs" 2>/dev/null)"
    if [[ "$RESULT_KIND" != limit ]] && (( ${secs:-0} < SPIN_SECS )); then
      short=$((short + 1))
    else
      short=0
    fi
    if (( short >= SPIN_MAX )); then
      note "$short consecutive workers under ${SPIN_SECS}s with no merge (last: $RESULT_LINE); driver exiting"
      notify "autopilot stopped: $short short iterations in a row — see $STATE/driver-notes.md"
      break
    fi
    [[ "$RESULT_KIND" == blocked ]] || blocked=0

    case "$RESULT_KIND" in
      pr-open)
        fails=0; idle=0
        # The first `#N` after "pr-open" is the PR; later ones may be ledger
        # rows ("ledger #21/#22") — a greedy `.*#` once picked those instead.
        pr="$(echo "$RESULT_LINE" | sed -nE 's/.*pr-open[^#]*#([0-9]+).*/\1/p' | head -1)"
        if [[ -n "$pr" ]]; then
          wait_and_merge "$pr"; rc=$?
          [[ $rc == 2 ]] && break
          [[ $rc == 0 ]] && { short=0; main_health; }
        else note "$label said pr-open without a number: $RESULT_LINE"; fi ;;
      no-task)
        fails=0; idle=$((idle + 1))
        status "idle (no task) — next check in $(( idle * 2 ))h"
        nap $(( idle > 6 ? 43200 : idle * 7200 )) wake || break ;;
      blocked)
        # Blocked means a human must act; asking again changes nothing. Back off
        # (1h, 2h, …), wake early on a new HUMAN-DECISION, and give up after
        # BLOCKED_MAX in a row so the driver never spins on it.
        fails=0; blocked=$((blocked + 1))
        note "$label blocked ($blocked/$BLOCKED_MAX): $RESULT_LINE"
        notify "blocked: $RESULT_LINE"
        # After BLOCKED_MAX the driver no longer asks again on a timer: it waits
        # (no tokens) until an answer arrives on the issue or in the journal.
        if (( blocked >= BLOCKED_MAX )); then
          note "blocked $blocked times in a row; waiting for an answer (needs-human issue or journal HUMAN-DECISION) — no more workers until then"
          status "blocked — waiting for an answer on the needs-human issue (no tokens spent)"
          nap_for_human $(( 30 * 86400 )) || break
        else
          status "blocked ($blocked/$BLOCKED_MAX) — waiting for a HUMAN-DECISION, at most $(( 1 << (blocked - 1) ))h"
          nap_for_human $(( 3600 << (blocked - 1) )) || break
        fi ;;
      limit)
        local now; now=$(date +%s)
        local wait=$(( LIMIT_UNTIL > now ? LIMIT_UNTIL - now + 120 : 1800 ))
        status "usage limit — sleeping until $(date -r $((now + wait)) '+%F %T')"
        log "usage limit; sleeping ${wait}s"
        nap "$wait" || break ;;
      *)
        fails=$((fails + 1))
        note "$label ended without a result line ($fails/$MAX_FAILS): $RESULT_LINE"
        if (( fails >= MAX_FAILS )); then
          note "too many consecutive failures; driver exiting"
          notify "driver exiting after $MAX_FAILS failed iterations — see $STATE/driver-notes.md"
          break
        fi
        nap $(( fails * 300 )) || break ;;
    esac
  done
  wait_scout
  log "driver exiting after $i iteration(s)"
}

case "${1:-}" in
  start)
    mkdir -p "$RUN_DIR"
    for f in "${RUN_FILES[@]}"; do cp "$SELF_DIR/$f" "$RUN_DIR/"; done
    echo "$MAIN" > "$STATE/main-checkout"
    nohup caffeinate -ims bash "$RUN_DIR/run.sh" loop >> "$STATE/driver.log" 2>&1 &
    echo "started (pid $!). log: $STATE/driver.log  status: $0 status  stop: $0 stop" ;;
  stop)
    touch "$STATE/STOP"
    [[ "${2:-}" == "--now" ]] && touch "$STATE/STOP-NOW"
    echo "stop requested (the current worker finishes unless --now)" ;;
  status)
    echo "status : $(cat "$STATE/status.txt" 2>/dev/null)"
    echo "driver : $(kill -0 "$(cat "$STATE/lock.d/pid" 2>/dev/null)" 2>/dev/null && echo running || echo not running)"
    echo "health : $(grep -v '^#' "$STATE/main-health.tsv" 2>/dev/null | cut -f1,2 | tr '\t\n' ': ')"
    echo; echo "recent sessions:"; tail -n 10 "$STATE/iterations.tsv" 2>/dev/null
    echo; echo "driver notes:"; tail -n 10 "$STATE/driver-notes.md" 2>/dev/null ;;
  release)  # ask the running loop to cut a release at its next step, regardless of cadence
    touch "$STATE/RELEASE-NOW"
    echo "release requested; the loop cuts it before its next iteration (still needs a mergeable bump PR)" ;;
  wired)  # how much wired memory each kind of activity left behind (wired.tsv)
    echo "now: $(wired_mib) MiB wired ($(wired_pct)%), up$(uptime | sed -E 's/.* up ([^,]*),.*/ \1/')"
    echo; echo "growth MiB  runs  max MiB  kind (worker rows include their own gate steps)"
    awk -F'\t' '$3 != "-" && $3 != "" { k = $2; if (k ~ /^worker:/) k = "worker"
           d = $4 - $3; n[k]++; s[k] += d; if (d > m[k]) m[k] = d }
         END { for (k in n) printf "%10d %5d %8d  %s\n", s[k], n[k], m[k], k }' "$STATE/wired.tsv" 2>/dev/null | sort -rn
    echo; echo "probes:"; awk -F'\t' '$2 == "probe"' "$STATE/wired.tsv" 2>/dev/null | tail -5 ;;
  release-check)  # would a release be due now, and which version?
    ensure_worktree >/dev/null && git -C "$WT" fetch -q --tags origin
    echo "last tag : $(last_tag)"; echo "next     : v$(next_version)"
    if release_due; then echo "due      : yes"; else echo "due      : no"; fi ;;
  prompt)  # preview what the next worker would be told
    RUN_DIR="$SELF_DIR"; ensure_worktree && render_prompt preview ;;
  loop) loop ;;
  once) MAX_ITERS=1 loop ;;
  *) sed -n '2,10p' "$0"; exit 2 ;;
esac
