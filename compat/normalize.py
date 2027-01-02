#!/usr/bin/env python3
"""Normalize golangci-lint / guff JSON issue dumps for set-diff comparison (R21).

Canonical key: ``relpath:line:linter:message``

Paths are relativized to the target module root. A small set of known
message phrasings (errcheck / unused prefixes) are canonicalized so that
equivalent findings from the two tools collide on the same key.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
from collections import defaultdict
from dataclasses import dataclass, field
from pathlib import Path
from typing import Iterable


def extract_issues_json(raw: str) -> dict:
    """Parse the first JSON object that contains an ``Issues`` key.

    Both tools may emit logs before/after the JSON blob (golangci-lint
    prints a text summary after ``--output.json.path=stdout``).
    """
    decoder = json.JSONDecoder()
    for i, ch in enumerate(raw):
        if ch != "{":
            continue
        try:
            obj, _end = decoder.raw_decode(raw, i)
        except json.JSONDecodeError:
            continue
        if isinstance(obj, dict) and "Issues" in obj:
            return obj
    raise ValueError("no JSON object with an Issues key found")


def load_issues(path: Path | str) -> list[dict]:
    raw = Path(path).read_text(encoding="utf-8", errors="replace")
    return list(extract_issues_json(raw).get("Issues") or [])


def normalize_path(filename: str, root: str) -> str:
    """Return ``filename`` relative to ``root`` when possible."""
    filename = filename.replace("\\", "/")
    while filename.startswith("./"):
        filename = filename[2:]
    root_n = os.path.realpath(root).replace("\\", "/")
    root_slash = root_n.rstrip("/") + "/"
    base = os.path.basename(root_n)

    def under_root(abs_path: str) -> str | None:
        abs_path = os.path.realpath(abs_path).replace("\\", "/")
        if abs_path.startswith(root_slash):
            return abs_path[len(root_slash) :]
        if abs_path == root_n:
            return ""
        return None

    # Absolute paths: strip the root prefix when present.
    if os.path.isabs(filename):
        rel = under_root(filename)
        if rel is not None:
            return rel
        return filename

    # Relative path that already lives under root. This has to be tried
    # *before* the module-prefix heuristic below: when a package directory
    # happens to share the root's basename (``.work/nonascii`` holding
    # ``nonascii/nonascii.go``), that heuristic would strip a component the
    # path genuinely has, and the two tools would disagree only because one
    # of them reports absolute paths and takes the branch above.
    if (Path(root_n) / filename).exists():
        return filename

    # golangci sometimes prefixes the module directory name
    # (e.g. ``fixture/main.go`` when root ends with ``fixture``). Only reachable
    # now when no such file exists under root, which is exactly when the
    # prefix is spurious.
    parts = filename.split("/")
    if parts and parts[0] == base:
        stripped = "/".join(parts[1:])
        if stripped:
            return stripped

    joined = under_root(os.path.join(root_n, filename))
    if joined is not None:
        return joined

    return filename


_STATICCHECK_CODE = re.compile(r"^(?:SA|ST|S|QF)\d{4}:\s*")
# guff errcheck often includes the callee; golangci may omit it.
_ERRCHECK_OF = re.compile(r"^Error return value of `.+?` is not checked$")

# Four normalizations were removed on 2026-08-13 after each was *measured*
# rather than assumed (COMPAT-HARDENING §5). The method: re-key an existing
# run's finding sets with one normalization switched off and see whether the
# diff grows. Two were doing nothing at all and two were hiding real bugs:
#
#   unused prefix / method qual  — hiding a bug. guff omitted the `func` / `var`
#       / `const` / `type` kind word honnef puts in front of the name
#       (`lintcmd/lint.go`: "%s %s is unused") and wrapped a value receiver in
#       parentheses where upstream does not. Both fixed in guff-unused.
#   modernize check prefix       — hiding a bug. Two of twenty-five checks set
#       `Diagnostic::category` and the rest left it empty, so `minmax` and
#       `rangeint` shipped their messages without the `name: ` prefix. Now
#       stamped centrally.
#   staticcheck trailing period  — dead. Removing it moved nothing.
#   govet pass prefix            — dead. Removing it moved nothing; guff has
#       emitted the prefix for some time.
#
# What is left below is what the measurement says is still load-bearing.

# Known equivalent phrasings across guff and golangci-lint.
_ERRCHECK_EQUIV = {
    "unchecked error",
    "Error return value is not checked",
}


# SA9007 calls `os.TempDir()` and friends in the linter's own process and puts
# the result in its related row, so the text depends on who runs it: a golden
# written on one machine names a directory no other machine has.
_SA9007_EXAMPLE = re.compile(
    r"^(SA9007\(related information\): this call to os\.\w+ returns the user's \w+ directory), for example .*$",
    re.S,
)


def strip_machine_dir(text: str) -> str:
    """Replace the example directory of an SA9007 related row."""
    return _SA9007_EXAMPLE.sub(r"\1, for example <dir>", text)


def normalize_message(linter: str, text: str) -> str:
    text = strip_machine_dir(text or "")
    # Collapse whitespace so multiline staticcheck / regex dumps stay one key.
    t = re.sub(r"\s+", " ", (text or "").strip())
    if linter == "errcheck":
        if t in _ERRCHECK_EQUIV or _ERRCHECK_OF.match(t):
            return "Error return value is not checked"
    if linter == "staticcheck":
        # golangci prefixes check codes (`QF1003: …`); guff often omits them.
        # Measured cost: exactly one diff hides behind this, the ST1023 /
        # QF1011 pair below — the two checks report the same line with
        # different codes *and* different wording.
        t = _STATICCHECK_CODE.sub("", t)
        # QF1011 ("could omit type") and ST1023 ("should omit type") are the
        # same finding with different wording; collapse so enable-set drift
        # does not count as a mismatch.
        t = re.sub(
            r"^(could|should) omit type ",
            "omit type ",
            t,
        )
    if linter == "govet":
        # golangci embeds the Go version that built its binary (`go1.26.2`);
        # guff uses the local GOROOT (`go1.26.5`). Patch is noise for matching,
        # and this one is genuinely environmental — it is the only row of §5
        # that was always marked intentional.
        t = re.sub(
            r"\(declared using (go1\.\d+)(?:\.\d+)+\)",
            r"(declared using \1)",
            t,
        )
    return t


def issue_key(issue: dict, root: str) -> str:
    pos = issue["Pos"]
    path = normalize_path(pos["Filename"], root)
    linter = issue["FromLinter"]
    msg = normalize_message(linter, issue.get("Text") or "")
    return f"{path}:{pos['Line']}:{linter}:{msg}"


# Checks whose `report.Related` output guff does not yet reproduce.
#
# golangci-lint turns every `analysis.Diagnostic.Related` entry into its own
# issue (`goanalysis.buildIssues`), text `"<Analyzer>(related information): …"`.
# Until 2026-09-08 this module dropped **every** such row, from both tools, in
# every tier — so the whole class was invisible: 39 rows across four golden
# cases, 32 of them in `staticcheck-sa` alone. guff built RelatedInformation in
# three checks and emitted none of it, and nothing could see that.
#
# The rows are compared now. These are the checks still excluded, each for a
# measured reason (COMPAT-HARDENING §4, 2026-09-08 and 2026-12-26):
#
#   * `grouper` — no related information is built at all; it needs its own port.
#
# This set only shrinks. A check that starts matching comes out of it, and one
# that never modelled related info was never in the comparison to begin with —
# so removing a name here is a tightening, and adding one needs a measurement
# in §4 saying why.
RELATED_NOT_MODELLED = frozenset({"grouper"})

_RELATED_RE = re.compile(r"^(\S+)\(related information\)")


def related_information_check(issue: dict) -> str | None:
    """The check a `…(related information): …` row belongs to, else None."""
    m = _RELATED_RE.match(issue.get("Text") or "")
    return m.group(1) if m else None


def is_unmodelled_related(issue: dict) -> bool:
    """True for a related row from a check guff does not model yet."""
    name = related_information_check(issue)
    return name is not None and name in RELATED_NOT_MODELLED


def issue_keys(issues: Iterable[dict], root: str) -> set[str]:
    return {issue_key(i, root) for i in issues if not is_unmodelled_related(i)}


def confirm(runs: list[set[str]], confirmations: int) -> int | None:
    """Return the index of the first run whose key set was seen `confirmations` times.

    golangci-lint is not a deterministic function of its input: it drops whole
    packages' findings on some runs, and revive's memoization race *moves* a
    finding between files (measured — see compat/golden/README.md, "Upstream is
    not a function"). ``compat/golden/golden.py`` refuses to write a golden until
    it has seen the same answer twice and ``compat/fuzz.py`` re-runs a
    disagreeing mutant before reporting it; this is the same rule for the OSS
    tier, whose single run used to decide a target's verdict on its own.

    Both directions of that gamble matter. A truncated upstream run turns guff's
    correct findings into "guff-only" noise (loud, and that is how k9s's goconst
    was noticed at all), but it can just as easily hide a real guff recall bug by
    dropping the very finding guff is missing — silently, and green.

    "Seen N times", never the union of all runs: a union assumes the only
    failure mode is loss, and would happily accept both positions of a finding
    that moved.
    """
    tally: defaultdict[tuple[str, ...], int] = defaultdict(int)
    for i, run in enumerate(runs):
        k = tuple(sorted(run))
        tally[k] += 1
        if tally[k] >= confirmations:
            return i
    return None


def format_unconfirmed(target: str, runs: list[set[str]]) -> str:
    """Explain which keys moved across `runs`, largest run as the base."""
    base = max(runs, key=len)
    lines = [
        f"{target}: {len(runs)} run(s) of golangci-lint did not agree "
        f"(sizes {[len(r) for r in runs]})"
    ]
    unstable: set[str] = set()
    for run in runs:
        unstable |= base ^ run
    for k in sorted(unstable)[:20]:
        seen = sum(1 for r in runs if k in r)
        lines.append(f"  {seen}/{len(runs)} runs {k}")
    if len(unstable) > 20:
        lines.append(f"  ... and {len(unstable) - 20} more")
    return "\n".join(lines)


@dataclass
class AllowEntry:
    target: str
    side: str  # "guff-only" | "golangci-only"
    key: str


def parse_allowlist(path: Path | str | None) -> list[AllowEntry]:
    if path is None:
        return []
    p = Path(path)
    if not p.is_file():
        return []
    out: list[AllowEntry] = []
    for raw in p.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        # target side key…  (key may contain spaces)
        parts = line.split(None, 2)
        if len(parts) != 3:
            raise ValueError(f"bad allowlist line: {raw!r}")
        target, side, key = parts
        if side not in ("guff-only", "golangci-only"):
            raise ValueError(f"bad allowlist side {side!r} in {raw!r}")
        out.append(AllowEntry(target=target, side=side, key=key))
    return out


def allowlist_paths_for_target(allowlist_dir: Path | str, target: str) -> list[Path]:
    """Return allowlist files to load for ``target`` (``_default`` + ``<target>``)."""
    d = Path(allowlist_dir)
    paths: list[Path] = []
    default = d / "_default.txt"
    if default.is_file():
        paths.append(default)
    specific = d / f"{target}.txt"
    if specific.is_file():
        paths.append(specific)
    return paths


def parse_allowlist_dir(allowlist_dir: Path | str | None, targets: Iterable[str]) -> list[AllowEntry]:
    """Load ``_default.txt`` plus each target's ``<name>.txt`` under ``allowlist_dir``."""
    if allowlist_dir is None:
        return []
    seen: set[Path] = set()
    out: list[AllowEntry] = []
    for target in targets:
        for path in allowlist_paths_for_target(allowlist_dir, target):
            if path in seen:
                continue
            seen.add(path)
            out.extend(parse_allowlist(path))
    return out


def resolve_allowlist(
    *,
    allowlist: Path | str | None = None,
    allowlist_dir: Path | str | None = None,
    targets: Iterable[str] | None = None,
) -> list[AllowEntry]:
    """Load entries from a single file and/or a per-target allowlist directory."""
    entries: list[AllowEntry] = []
    if allowlist is not None:
        entries.extend(parse_allowlist(allowlist))
    if allowlist_dir is not None:
        entries.extend(parse_allowlist_dir(allowlist_dir, targets or ["_default"]))
    return entries


@dataclass
class DiffResult:
    target: str
    guff: set[str]
    golangci: set[str]
    both: set[str] = field(init=False)
    guff_only: set[str] = field(init=False)
    golangci_only: set[str] = field(init=False)
    unexpected_guff: set[str] = field(default_factory=set)
    unexpected_golangci: set[str] = field(default_factory=set)
    allowed_guff: set[str] = field(default_factory=set)
    allowed_golangci: set[str] = field(default_factory=set)
    # Entries written for *this* target that no longer match a diff. A diff
    # that went away — fixed, or upstream changed its mind — leaves its row
    # behind, and a row that allows nothing still allows the same diff to come
    # back unnoticed. Wildcard (`*`) rows are shared and not judged here.
    stale_guff: set[str] = field(default_factory=set)
    stale_golangci: set[str] = field(default_factory=set)

    def __post_init__(self) -> None:
        self.both = self.guff & self.golangci
        self.guff_only = self.guff - self.golangci
        self.golangci_only = self.golangci - self.guff

    def apply_allowlist(self, entries: Iterable[AllowEntry]) -> None:
        allow_guff = {e.key for e in entries if e.target == self.target and e.side == "guff-only"}
        allow_gcl = {
            e.key for e in entries if e.target == self.target and e.side == "golangci-only"
        }
        # Also accept wildcard target "*"
        allow_guff |= {e.key for e in entries if e.target == "*" and e.side == "guff-only"}
        allow_gcl |= {e.key for e in entries if e.target == "*" and e.side == "golangci-only"}

        self.allowed_guff = self.guff_only & allow_guff
        self.allowed_golangci = self.golangci_only & allow_gcl
        self.unexpected_guff = self.guff_only - allow_guff
        self.unexpected_golangci = self.golangci_only - allow_gcl
        own_guff = {e.key for e in entries if e.target == self.target and e.side == "guff-only"}
        own_gcl = {
            e.key for e in entries if e.target == self.target and e.side == "golangci-only"
        }
        self.stale_guff = own_guff - self.guff_only
        self.stale_golangci = own_gcl - self.golangci_only

    @property
    def precision(self) -> float:
        return len(self.both) / len(self.guff) if self.guff else 1.0

    @property
    def recall(self) -> float:
        return len(self.both) / len(self.golangci) if self.golangci else 1.0

    @property
    def ok(self) -> bool:
        return (
            not self.unexpected_guff
            and not self.unexpected_golangci
            and not self.stale_guff
            and not self.stale_golangci
        )

    def per_linter(self) -> dict[str, dict[str, float | int]]:
        def lint_of(key: str) -> str:
            # path:line:linter:message — path may contain ":" on Windows drive;
            # we always emit POSIX-style keys, so split from the right carefully:
            # last two separators around line/linter are stable.
            # Format is fixed: relpath:line:linter:message
            parts = key.split(":", 3)
            if len(parts) < 4:
                return "?"
            return parts[2]

        stats: dict[str, dict[str, float | int]] = {}
        linters = {lint_of(k) for k in self.guff | self.golangci}
        for lint in sorted(linters):
            g = {k for k in self.guff if lint_of(k) == lint}
            c = {k for k in self.golangci if lint_of(k) == lint}
            both = g & c
            stats[lint] = {
                "guff": len(g),
                "golangci": len(c),
                "both": len(both),
                "precision": (len(both) / len(g)) if g else 1.0,
                "recall": (len(both) / len(c)) if c else 1.0,
            }
        return stats


def diff_sets(
    target: str,
    guff_keys: set[str],
    golangci_keys: set[str],
    allowlist: Iterable[AllowEntry] | None = None,
) -> DiffResult:
    result = DiffResult(target=target, guff=guff_keys, golangci=golangci_keys)
    result.apply_allowlist(allowlist or [])
    return result


def format_report(results: list[DiffResult]) -> str:
    lines: list[str] = [
        "# Compatibility report (guff vs golangci-lint)",
        "",
        "| Target | guff | golangci | both | P | R | unexpected |",
        "|--------|-----:|---------:|-----:|--:|--:|-----------:|",
    ]
    for r in results:
        unexpected = len(r.unexpected_guff) + len(r.unexpected_golangci)
        mark = "" if r.ok else " **"
        lines.append(
            f"| {r.target} | {len(r.guff)} | {len(r.golangci)} | {len(r.both)} | "
            f"{r.precision:.1%} | {r.recall:.1%} | {unexpected}{mark} |"
        )
    lines.append("")
    lines.append(
        "Precision = |intersection| / |guff|; Recall = |intersection| / |golangci|. "
        "`unexpected` counts diffs not covered by the allowlist "
        "(`compat/allowlists/`)."
    )
    lines.append("")

    for r in results:
        lines.append(f"## {r.target}")
        lines.append("")
        lines.append("| Linter | guff | golangci | both | P | R |")
        lines.append("|--------|-----:|---------:|-----:|--:|--:|")
        for lint, s in r.per_linter().items():
            lines.append(
                f"| {lint} | {s['guff']} | {s['golangci']} | {s['both']} | "
                f"{s['precision']:.1%} | {s['recall']:.1%} |"
            )
        lines.append("")
        if r.unexpected_guff:
            lines.append("### Unexpected guff-only")
            for k in sorted(r.unexpected_guff):
                lines.append(f"- `{k}`")
            lines.append("")
        if r.unexpected_golangci:
            lines.append("### Unexpected golangci-only")
            for k in sorted(r.unexpected_golangci):
                lines.append(f"- `{k}`")
            lines.append("")
        if r.stale_guff or r.stale_golangci:
            lines.append("### Stale allowlist entries (no longer a diff: delete them)")
            for k in sorted(r.stale_guff):
                lines.append(f"- guff-only: `{k}`")
            for k in sorted(r.stale_golangci):
                lines.append(f"- golangci-only: `{k}`")
            lines.append("")
        if r.allowed_guff or r.allowed_golangci:
            n = len(r.allowed_guff) + len(r.allowed_golangci)
            lines.append(f"### Allowed known diffs ({n})")
            # Keep RESULTS.md readable; full keys live in allowlists/.
            shown = 0
            for k in sorted(r.allowed_guff):
                if shown >= 8:
                    break
                lines.append(f"- guff-only: `{k}`")
                shown += 1
            for k in sorted(r.allowed_golangci):
                if shown >= 8:
                    break
                lines.append(f"- golangci-only: `{k}`")
                shown += 1
            remaining = n - shown
            if remaining > 0:
                lines.append(f"- … and {remaining} more (see `compat/allowlists/`)")
            lines.append("")
    return "\n".join(lines).rstrip() + "\n"


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    sub = ap.add_subparsers(dest="cmd", required=True)

    p_keys = sub.add_parser("keys", help="Print normalized keys from one JSON dump")
    p_keys.add_argument("json")
    p_keys.add_argument("--root", required=True)

    p_diff = sub.add_parser("diff", help="Diff two JSON dumps")
    p_diff.add_argument("--target", required=True)
    p_diff.add_argument("--root", required=True)
    p_diff.add_argument("--guff", required=True)
    p_diff.add_argument("--golangci", required=True)
    p_diff.add_argument("--allowlist", default=None)
    p_diff.add_argument(
        "--allowlist-dir",
        default=None,
        help="Directory of per-target allowlists (_default.txt + <target>.txt)",
    )
    p_diff.add_argument("--report", default=None, help="Write markdown report path")
    p_diff.add_argument(
        "--json-out",
        default=None,
        help="Write machine-readable summary JSON",
    )

    p_confirm = sub.add_parser(
        "confirm",
        help="Pick the JSON dump whose key set repeated across independent runs",
    )
    p_confirm.add_argument("json", nargs="+", help="Independent runs of the same target")
    p_confirm.add_argument("--target", required=True)
    p_confirm.add_argument("--root", required=True)
    p_confirm.add_argument(
        "--confirmations",
        type=int,
        default=2,
        help="Runs that must produce identical keys (1 disables confirmation)",
    )

    p_report = sub.add_parser(
        "report",
        help="Build a multi-target report from a TSV of target\\troot\\tguff.json\\tgcl.json",
    )
    p_report.add_argument("manifest")
    p_report.add_argument("--allowlist", default=None)
    p_report.add_argument(
        "--allowlist-dir",
        default=None,
        help="Directory of per-target allowlists (_default.txt + <target>.txt)",
    )
    p_report.add_argument("--report", required=True)
    p_report.add_argument("--json-out", default=None)

    args = ap.parse_args(argv)

    if args.cmd == "keys":
        for k in sorted(issue_keys(load_issues(args.json), args.root)):
            print(k)
        return 0

    if args.cmd == "confirm":
        runs = [issue_keys(load_issues(p), args.root) for p in args.json]
        idx = confirm(runs, max(1, args.confirmations))
        if idx is None:
            print(format_unconfirmed(args.target, runs), file=sys.stderr)
            return 1
        # stdout is the dump the caller should diff against; everything else
        # goes to stderr so `$(... confirm ...)` stays a path.
        print(args.json[idx])
        if len(runs) > max(1, args.confirmations):
            print(
                f"  {args.target}: golangci-lint agreed with itself on run "
                f"{idx + 1} of {len(runs)}",
                file=sys.stderr,
            )
        return 0

    if args.cmd == "diff":
        allow = resolve_allowlist(
            allowlist=args.allowlist,
            allowlist_dir=args.allowlist_dir,
            targets=[args.target],
        )
        result = diff_sets(
            args.target,
            issue_keys(load_issues(args.guff), args.root),
            issue_keys(load_issues(args.golangci), args.root),
            allow,
        )
        text = format_report([result])
        if args.report:
            Path(args.report).write_text(text, encoding="utf-8")
        else:
            sys.stdout.write(text)
        if args.json_out:
            Path(args.json_out).write_text(
                json.dumps(
                    {
                        "target": result.target,
                        "guff": len(result.guff),
                        "golangci": len(result.golangci),
                        "both": len(result.both),
                        "precision": result.precision,
                        "recall": result.recall,
                        "ok": result.ok,
                        "unexpected_guff": sorted(result.unexpected_guff),
                        "unexpected_golangci": sorted(result.unexpected_golangci),
                        "stale_guff": sorted(result.stale_guff),
                        "stale_golangci": sorted(result.stale_golangci),
                    },
                    indent=2,
                )
                + "\n",
                encoding="utf-8",
            )
        return 0 if result.ok else 1

    if args.cmd == "report":
        rows: list[tuple[str, str, str, str]] = []
        for raw in Path(args.manifest).read_text(encoding="utf-8").splitlines():
            line = raw.strip()
            if not line or line.startswith("#"):
                continue
            target, root, guff_json, gcl_json = line.split("\t")
            rows.append((target, root, guff_json, gcl_json))
        allow = resolve_allowlist(
            allowlist=args.allowlist,
            allowlist_dir=args.allowlist_dir,
            targets=[t for t, *_ in rows],
        )
        results: list[DiffResult] = []
        for target, root, guff_json, gcl_json in rows:
            results.append(
                diff_sets(
                    target,
                    issue_keys(load_issues(guff_json), root),
                    issue_keys(load_issues(gcl_json), root),
                    allow,
                )
            )
        text = format_report(results)
        Path(args.report).write_text(text, encoding="utf-8")
        if args.json_out:
            Path(args.json_out).write_text(
                json.dumps(
                    [
                        {
                            "target": r.target,
                            "guff": len(r.guff),
                            "golangci": len(r.golangci),
                            "both": len(r.both),
                            "precision": r.precision,
                            "recall": r.recall,
                            "ok": r.ok,
                            "unexpected_guff": sorted(r.unexpected_guff),
                            "unexpected_golangci": sorted(r.unexpected_golangci),
                        }
                        for r in results
                    ],
                    indent=2,
                )
                + "\n",
                encoding="utf-8",
            )
        return 0 if all(r.ok for r in results) else 1

    return 2


if __name__ == "__main__":
    raise SystemExit(main())
