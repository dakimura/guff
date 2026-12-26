#!/usr/bin/env python3
"""Keep what the autopilot leaves on disk bounded (called by run.sh between iterations).

    disk.py shim DIR                         write the `mktemp` wrapper into DIR
    disk.py prune-tmp BASE --keep N          keep the N newest iteration dirs in BASE
    disk.py prune-results DIR --days D       drop harness result dirs older than D days
    disk.py cap-gocache DIR --gb N           empty the Go build cache in DIR above N GB
    disk.py free PATH                        print the free space at PATH in whole GB

Measured 2026-12-23, after four weeks unattended: 68 GB of `mktemp -d` leftovers, 59 GB
of Go build cache, 19 GB of compat/results, 9 GB free. The worker may not delete
recursively (guard.py), so cleaning up is the driver's job, and it only ever deletes
inside directories that belong to the autopilot.
"""
import argparse
import os
import re
import shutil
import stat
import subprocess
import sys
import time

# Names the driver itself gives to iteration directories.
ITER_RE = re.compile(r"^iter-\d{8}-\d{4}$")
# `<kind>-<stamp>` or `<stamp>`, as the compat / regress harnesses name a run.
RESULT_RE = re.compile(r"^(?:(?P<kind>.+)-)?20\d{6}T\d{6}Z")

# macOS `mktemp` without a template ignores $TMPDIR (it asks confstr for the per-user
# directory), so exporting TMPDIR alone would not catch `mktemp -d`, which is what
# nearly every leftover came from. A template directly under /tmp is moved as well: by
# 2026-12-27 sessions had left 23 GB in /tmp/<name>.XXXX and the like.
SHIM = r"""#!/bin/bash
# Written by scripts/autopilot/disk.py: `mktemp` that honours $TMPDIR, also for a
# template directly under /tmp.
real=/usr/bin/mktemp
[[ -n "${TMPDIR:-}" && -d "$TMPDIR" ]] || exec "$real" "$@"
opts=(); prefix=tmp; template=
args=("$@")
while (( $# )); do
  case "$1" in
    -d|-q|-u|-dq|-qd|-du|-ud) opts+=("$1"); shift ;;
    -t) [[ $# == 2 ]] || exec "$real" "${args[@]}"; prefix="$2"; shift 2 ;;
    /tmp/*|/private/tmp/*)
      name="${1#/private}"; name="${name#/tmp/}"
      [[ $# == 1 && -n "$name" && "$name" != */* ]] || exec "$real" "${args[@]}"
      template="$name"; shift ;;
    *) exec "$real" "${args[@]}" ;;   # another template or an option we do not know
  esac
done
exec "$real" ${opts[@]+"${opts[@]}"} "${TMPDIR%/}/${template:-$prefix.XXXXXXXXXX}"
"""


def remove_tree(path):
    """rmtree that gets through read-only directories (Go module caches)."""
    if os.path.islink(path):
        os.unlink(path)
        return
    for root, dirs, _ in os.walk(path):
        for d in dirs:
            p = os.path.join(root, d)
            if not os.path.islink(p):
                try:
                    os.chmod(p, stat.S_IRWXU)
                except OSError:
                    pass
    shutil.rmtree(path, ignore_errors=True)


def shim(directory):
    os.makedirs(directory, exist_ok=True)
    path = os.path.join(directory, "mktemp")
    with open(path, "w") as f:
        f.write(SHIM)
    os.chmod(path, 0o755)


def prune_tmp(base, keep):
    try:
        names = sorted(n for n in os.listdir(base) if ITER_RE.match(n))
    except FileNotFoundError:
        return []
    gone = names[: max(0, len(names) - keep)]
    for n in gone:
        remove_tree(os.path.join(base, n))
    return gone


def prune_results(directory, days, now=None):
    """Drop old runs, but keep the newest of each kind: compat/coverage.py and a
    before/after comparison read the last one however old it is."""
    cutoff = (now or time.time()) - days * 86400
    runs = {}
    try:
        entries = list(os.scandir(directory))
    except FileNotFoundError:
        return []
    for e in entries:
        m = RESULT_RE.match(e.name)
        if m and e.is_dir(follow_symlinks=False):
            runs.setdefault(m.group("kind"), []).append((e.stat().st_mtime, e.path))
    gone = []
    for group in runs.values():
        group.sort()
        gone += [p for mtime, p in group[:-1] if mtime < cutoff]
    for p in gone:
        remove_tree(p)
    return gone


def tree_bytes(path):
    out = subprocess.run(["du", "-sk", path], capture_output=True, text=True).stdout
    return int(out.split()[0]) * 1024 if out.split() else 0


def cap_gocache(directory, gb):
    """Go drops entries unused for about five days but has no size limit."""
    if not os.path.isdir(directory):
        return 0
    size = tree_bytes(directory)
    if size <= gb * 1e9:
        return 0
    env = {**os.environ, "GOCACHE": directory}
    subprocess.run(["go", "clean", "-cache"], env=env, check=True)
    return size


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("shim").add_argument("dir")
    p = sub.add_parser("prune-tmp"); p.add_argument("dir"); p.add_argument("--keep", type=int, required=True)
    p = sub.add_parser("prune-results"); p.add_argument("dir"); p.add_argument("--days", type=float, required=True)
    p = sub.add_parser("cap-gocache"); p.add_argument("dir"); p.add_argument("--gb", type=float, required=True)
    sub.add_parser("free").add_argument("dir")
    a = ap.parse_args()
    if a.cmd == "shim":
        shim(a.dir)
    elif a.cmd == "prune-tmp":
        gone = prune_tmp(a.dir, a.keep)
        if gone:
            print(f"removed {len(gone)} temp dir(s): {' '.join(gone)}")
    elif a.cmd == "prune-results":
        gone = prune_results(a.dir, a.days)
        if gone:
            print(f"removed {len(gone)} old result dir(s) from {a.dir}")
    elif a.cmd == "cap-gocache":
        size = cap_gocache(a.dir, a.gb)
        if size:
            print(f"emptied the Go build cache ({size / 1e9:.0f} GB > {a.gb:g} GB)")
    elif a.cmd == "free":
        print(int(shutil.disk_usage(a.dir).free / 1e9))
    return 0


if __name__ == "__main__":
    sys.exit(main())
