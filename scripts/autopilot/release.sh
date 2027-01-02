# scripts/autopilot/release.sh — periodic releases, cut by the driver (no model).
#
# Sourced by run.sh; uses its globals (MAIN WT REPO STATE SELF_DIR) and helpers
# (log note status nap reset_worktree wait_and_merge).
#
# A release is due when all of these hold:
#   - AUTOPILOT_RELEASE is not 0
#   - at least AUTOPILOT_RELEASE_DAYS (default 7) days since the newest v* tag
#     (or there is no tag at all)
#   - at least one commit since that tag that is not itself release plumbing
#   - every workflow that ran on origin/main's head finished green, ignoring
#     AUTOPILOT_RELEASE_IGNORE (default "Action self-test", which tests the
#     *previous* release and so cannot gate the next one)
# A merged fix for an outside contributor's issue (a row of issues/awaiting-release.tsv
# without a tag) makes one due AUTOPILOT_RELEASE_FIX_HOURS (default 24) after the last
# release instead, and the driver waits for main's CI rather than trying again after the
# next iteration: by then another merge has usually started it over.
# `touch $STATE/RELEASE-NOW` skips the day count and the CI check once.
#
# Version: if Cargo.toml is already ahead of the newest tag, that version.
# Otherwise minor bump when compat/pins.json or .go-version changed since the
# tag (a new golangci-lint or Go target), patch bump otherwise.
#
# Steps: bump PR (merged only when green, like any PR) → lightweight tag on the
# merge commit → wait for release.yml (re-running its failed jobs once) → PR
# pointing Formula/guff.rb at the new assets' sha256 and the versions in
# docs/INSTALL.md and docs/CI.md at the release.

RELEASE_DAYS="${AUTOPILOT_RELEASE_DAYS:-7}"
RELEASE_FIX_HOURS="${AUTOPILOT_RELEASE_FIX_HOURS:-24}"
RELEASE_IGNORE="${AUTOPILOT_RELEASE_IGNORE:-Action self-test}"
RELEASE_PLUMBING='^(Bump version to |Formula: |Release v)'

cargo_version_at() {  # $1 = rev
  git -C "$WT" show "$1:Cargo.toml" | sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' | head -1
}

last_tag() {
  git -C "$WT" describe --tags --abbrev=0 --match 'v[0-9]*' origin/main 2>/dev/null
}

ver_gt() {  # $1 > $2 (semver, numeric parts only)
  python3 -c 'import sys
a, b = (tuple(int(x) for x in v.split(".")) for v in sys.argv[1:3])
sys.exit(0 if a > b else 1)' "$1" "$2"
}

main_head_state() {  # green | red | pending
  local sha; sha="$(git -C "$WT" rev-parse origin/main)"
  gh run list -R "$REPO" --branch main --limit 40 \
    --json headSha,workflowName,status,conclusion 2>/dev/null | python3 -c '
import json, sys
sha, ignore = sys.argv[1], set(filter(None, sys.argv[2].split(",")))
latest = {}
for r in json.load(sys.stdin):
    if r["headSha"] == sha:
        latest.setdefault(r["workflowName"], r)
runs = [r for n, r in latest.items() if n not in ignore]
done = [r for r in runs if r["status"] == "completed"]
if any(r["conclusion"] not in ("success", "skipped", "neutral") for r in done):
    print("red")
else:
    print("green" if runs and len(done) == len(runs) else "pending")
' "$sha" "$RELEASE_IGNORE"
}

main_head_green() { [[ "$(main_head_state)" == green ]]; }

fix_awaits_release() { awk -F'\t' 'NF == 3 { n++ } END { exit !n }' "$STATE/issues/awaiting-release.tsv" 2>/dev/null; }

release_age() {  # seconds since the newest tag's commit
  local last; last="$(last_tag)"
  [[ -n "$last" ]] || { echo 999999999; return; }
  echo $(( $(date +%s) - $(git -C "$WT" log -1 --format=%ct "$last") ))
}

# Only when main's CI is all that is missing for the release of a reporter's fix.
wait_for_main_ci() {
  [[ "${AUTOPILOT_RELEASE:-1}" == 0 || -f "$STATE/RELEASE-NOW" ]] && return 0
  fix_awaits_release && (( $(release_age) >= RELEASE_FIX_HOURS * 3600 )) || return 0
  local t0; t0=$(date +%s)
  while [[ "$(main_head_state)" != green ]]; do
    [[ "$(main_head_state)" == red ]] && return 0
    (( $(date +%s) - t0 > 5400 )) && { note "release: main's CI not done in 90 min; the fix waits for the next step"; return 0; }
    status "waiting for main's CI to release a reported fix"
    nap 60 || return 0
  done
}

next_version() {
  local last cur lastv
  last="$(last_tag)"
  cur="$(cargo_version_at origin/main)"
  lastv="${last#v}"
  if [[ -z "$last" ]] || ver_gt "$cur" "$lastv"; then
    echo "$cur"; return
  fi
  if git -C "$WT" diff --quiet "$last" origin/main -- compat/pins.json .go-version; then
    echo "$lastv" | awk -F. '{printf "%d.%d.%d\n", $1, $2, $3 + 1}'
  else
    echo "$lastv" | awk -F. '{printf "%d.%d.0\n", $1, $2 + 1}'
  fi
}

RELEASE_FETCH_WARNED=0
release_due() {
  [[ "${AUTOPILOT_RELEASE:-1}" == 0 ]] && return 1
  # A local tag that differs from the remote one fails every fetch from then on, so
  # say so (once per streak): it went unnoticed for three iterations on 12-28. No -q,
  # which would drop the "[rejected] … would clobber existing tag" line.
  local out
  if ! out="$(git -C "$WT" fetch --tags --prune origin 2>&1)"; then
    (( RELEASE_FETCH_WARNED )) \
      || note "release: fetching tags failed, no release until it works: $(echo "$out" | grep -E 'rejected|fatal|error' | head -3 | tr -s ' \n' ' ')"
    RELEASE_FETCH_WARNED=1
    return 1
  fi
  RELEASE_FETCH_WARNED=0
  if [[ -f "$STATE/RELEASE-NOW" ]]; then
    return 0
  fi
  local last age n
  last="$(last_tag)"
  if [[ -n "$last" ]]; then
    age=$(( ( $(date +%s) - $(git -C "$WT" log -1 --format=%ct "$last") ) / 86400 ))
    if (( age < RELEASE_DAYS )); then
      fix_awaits_release && (( $(release_age) >= RELEASE_FIX_HOURS * 3600 )) || return 1
    fi
    n="$(git -C "$WT" log --format=%s "$last..origin/main" | grep -cvE "$RELEASE_PLUMBING")"
    (( n == 0 )) && return 1
  fi
  main_head_green
}

# Commit what is staged in $WT on a new branch, open a PR, merge it when green.
release_pr() {  # $1 = branch, $2 = title, $3 = body
  local pr
  git -C "$WT" commit -q -m "$2" || return 1
  git -C "$WT" push -q -u origin "$1" || return 1
  pr="$(gh pr create -R "$REPO" --base main --head "$1" --title "$2" --body "$3" | sed -nE 's#.*/pull/([0-9]+).*#\1#p')"
  [[ -n "$pr" ]] || return 1
  log "release: opened PR #$pr ($2)"
  wait_and_merge "$pr" mech
}

cut_release() {
  local ver cur last sha run tmp concl
  ver="$(next_version)"
  cur="$(cargo_version_at origin/main)"
  last="$(last_tag)"
  status "releasing v$ver"
  note "release: cutting v$ver (last tag ${last:-none}, Cargo.toml $cur)"

  # 1. version bump PR, unless Cargo.toml is already there.
  if [[ "$cur" != "$ver" ]]; then
    reset_worktree || return 1
    git -C "$WT" switch -q -C "release/v$ver" || return 1
    (
      cd "$WT" || exit 1
      sed -i '' "/^\[workspace.package\]/,/^\[/s/^version = \"$cur\"/version = \"$ver\"/" Cargo.toml
      sed -i '' -E "s#dakimura/guff@v${cur//./\\.}#dakimura/guff@v$ver#g; s#ghcr\.io/dakimura/guff:${cur//./\\.}#ghcr.io/dakimura/guff:$ver#g" README*.md
      sed -i '' "s/(e.g. v$cur)/(e.g. v$ver)/" action.yml
      cargo update -w --offline -q
      git add Cargo.toml Cargo.lock README*.md action.yml
    ) || return 1
    release_pr "release/v$ver" "Bump version to $ver" \
"Periodic release by the autopilot driver (\`scripts/autopilot/release.sh\`).

- workspace version $cur → $ver
- README / \`action.yml\` examples follow

After merge the driver tags \`v$ver\` on the merge commit and updates the Homebrew formula once \`release.yml\` has published the assets." \
      || { note "release: bump PR for v$ver did not merge; giving up this round"; return 1; }
    git -C "$WT" fetch -q origin
  fi

  # 2. tag the commit that carries the version.
  sha="$(git -C "$WT" rev-parse origin/main)"
  if [[ "$(cargo_version_at "$sha")" != "$ver" ]]; then
    note "release: origin/main ${sha:0:10} is not at $ver; not tagging"; return 1
  fi
  # Lightweight, pushed straight from the commit: actions/checkout writes the tag it
  # was triggered by as a lightweight one, so an annotated tag makes any later
  # `fetch --tags` in release.yml fail. It also leaves no local tag behind when the
  # push fails, which the check below would take for a pushed one next time.
  if ! git -C "$WT" rev-parse -q --verify "refs/tags/v$ver" >/dev/null; then
    git -C "$WT" push -q origin "$sha:refs/tags/v$ver" \
      || { note "release: pushing tag v$ver failed"; return 1; }
  fi
  rm -f "$STATE/RELEASE-NOW"
  note "release: tagged v$ver at ${sha:0:10}"

  # 3. wait for release.yml. If it did not publish, re-run its failed jobs once:
  # v0.12.1 lost a build to "not acquired by Runner", GitHub's capacity, not ours.
  local t0 rel_job want=1
  while :; do
    t0=$(date +%s)
    while :; do
      run="$(gh run list -R "$REPO" --workflow Release --branch "v$ver" --limit 1 --json databaseId,status,attempt,conclusion \
             --jq '.[0] | "\(.databaseId) \(.status) \(.attempt) \(.conclusion)"' 2>/dev/null)"
      set -- $run
      # Right after a re-run the list can still show the previous attempt.
      if [[ "${2:-}" == completed ]] && (( ${3:-0} >= want )); then concl="${4:-}"; break; fi
      (( $(date +%s) - t0 > 7200 )) && { note "release: release.yml for v$ver not done in 2h"; return 1; }
      nap 60 || return 1
    done
    # Judge by the job that publishes the assets: Docker (GHCR) can fail on its own
    # (e.g. package permissions) without affecting the tarballs the formula needs.
    # Always one of the jobs, so no answer means the query failed: ask again.
    while :; do
      rel_job="$(gh run view "$1" -R "$REPO" --json jobs --jq '.jobs[] | select(.name == "GitHub Release") | .conclusion' 2>/dev/null)"
      [[ -n "$rel_job" ]] && break
      (( $(date +%s) - t0 > 7200 )) && { note "release: cannot read the jobs of run $1; formula not updated"; return 1; }
      nap 60 || return 1
    done
    [[ "$rel_job" == success ]] && break
    note "release: release.yml for v$ver attempt $3 ended '$concl', GitHub Release job '${rel_job:-missing}' (run $1)"
    if (( want > 1 )) || ! gh run rerun "$1" -R "$REPO" --failed; then
      note "release: v$ver not published; formula not updated"; return 1
    fi
    want=$(( $3 + 1 ))
    note "release: re-running the failed jobs of run $1"
  done
  [[ "$concl" != success ]] && note "release: v$ver assets published, but release.yml ended '$concl' (run $1) — check the Docker and Go wrapper tag jobs"
  # Tell outside reporters whose merged fix this release carries (issues.py merged queued them).
  # The tag was pushed from the commit, so there is no local one yet for issues.py to read.
  git -C "$WT" fetch -q origin "refs/tags/v$ver:refs/tags/v$ver"
  issue_cmd "release v$ver" released --tag "v$ver" --git "$WT"

  # 4. formula / INSTALL.md PR.
  tmp="$(mktemp -d "$STATE/release-v$ver.XXXXXX")"
  gh release download "v$ver" -R "$REPO" -p '*.sha256' -D "$tmp" || { note "release: downloading v$ver sha256 failed"; return 1; }
  reset_worktree || return 1
  git -C "$WT" switch -q -C "release/v$ver-formula" || return 1
  python3 "$SELF_DIR/update_formula.py" "$WT" "$ver" "$tmp" || { note "release: update_formula.py failed for v$ver"; return 1; }
  git -C "$WT" add Formula/guff.rb docs/INSTALL.md docs/CI.md
  if git -C "$WT" diff --cached --quiet; then
    note "release: v$ver published; formula already current"; return 0
  fi
  release_pr "release/v$ver-formula" "Formula: guff $ver" \
"Points \`Formula/guff.rb\` at the v$ver release assets (sha256 taken from the \`.sha256\` files \`release.yml\` uploaded), and the versions in \`docs/INSTALL.md\` and \`docs/CI.md\` at v$ver." \
    || { note "release: formula PR for v$ver did not merge"; return 1; }
  note "release: v$ver published, formula updated"
}

maybe_release() {
  wait_for_main_ci
  release_due || return 0
  cut_release
  reset_worktree
}
