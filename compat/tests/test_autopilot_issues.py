"""Outside issues: what may be fixed, merged and released without the owner.

gh is a function that answers from a dict and the two linters are scripts, so nothing
here reaches GitHub.
"""
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile
import types
import unittest
from unittest import mock

REPO = pathlib.Path(__file__).resolve().parents[2]
AUTOPILOT = REPO / "scripts" / "autopilot"
sys.path.insert(0, str(AUTOPILOT))
import issues  # noqa: E402

REPRO = """>>>> go.mod
module repro
>>>> .golangci.yml
version: "2"
>>>> a.go
package repro
"""


def report(*texts):
    return json.dumps({"Issues": [{"FromLinter": "l", "Text": t, "Pos": {"Filename": "a.go", "Line": 1, "Column": 1}}
                                  for t in texts]})


@unittest.skipIf(os.name == "nt", "bash scripts")
class IssuesTest(unittest.TestCase):
    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.dir = pathlib.Path(t.name)
        self.state = str(self.dir / "state")
        os.makedirs(self.state)
        self.issue = {"number": 7, "title": "t", "body": "b", "state": "OPEN", "author": {"login": "stranger"},
                      "labels": [], "comments": [], "createdAt": "2026-12-24T00:00:00Z"}
        self.pr = {"title": "fix(x): y", "body": "Fixes #7", "closingIssuesReferences": [{"number": 7}],
                   "mergeCommit": {"oid": "abc"}}
        self.files = ["crates/guff-style/src/gocritic.rs"]
        self.posted = []
        p = mock.patch.object(issues, "gh", self.gh)
        p.start()
        self.addCleanup(p.stop)
        p = mock.patch.object(issues, "ensure_accept_label", lambda repo: None)
        p.start()
        self.addCleanup(p.stop)
        self.repro = self.dir / "repro.txt"
        self.repro.write_text(REPRO)

    def gh(self, *a, stdin=None):
        if a[:2] == ("issue", "view"):
            return json.dumps(self.issue)
        if a[:2] == ("issue", "list"):
            return json.dumps([self.issue])
        if a[:2] == ("pr", "view"):
            return json.dumps(self.pr)
        if a[0] == "api":
            return "\n".join(self.files) + "\n"
        if a[:2] == ("issue", "comment"):
            self.posted.append(stdin)
            return ""
        raise AssertionError(a)

    def tool(self, name, body):
        p = self.dir / name
        p.write_text(f"#!/bin/bash\n{body}\n")
        p.chmod(0o755)
        return str(p)

    def lints(self, name, code, *texts):
        return self.tool(name, f"echo '{report(*texts)}'; echo '1 issues:'; exit {code}")

    def call(self, fn, **kw):
        a = types.SimpleNamespace(repo="owner/guff", state=self.state, issue=7, pr=9, file=str(self.repro),
                                  action="fix", cls="bug", tag="v1.0.0", git=".", **kw)
        with mock.patch("builtins.print") as out:
            rc = fn(a)
        return rc, " ".join(str(c.args[0]) for c in out.call_args_list if c.args)

    def verify(self, guff=None, golangci=None):
        self.call(issues.cmd_digest)
        return self.call(issues.cmd_verify, guff=guff or self.lints("guff", 1, "x", "extra"),
                         golangci=golangci or self.lints("gcl", 1, "x"))

    def may_fix(self):
        return self.call(issues.cmd_may_fix)[0]

    # ---- which issues qualify
    def test_a_measured_difference_may_be_fixed(self):
        self.assertEqual(self.may_fix(), 3)
        rc, out = self.verify()
        self.assertEqual(rc, 0, out)
        self.assertIn("guff only 1, golangci-lint only 0", out)
        self.assertEqual(self.may_fix(), 0)

    def test_what_does_not_qualify(self):
        flip = self.tool("flip", f"""n=$(cat "$0.n" 2>/dev/null || echo 0); echo $((n + 1)) > "$0.n"
(( n % 2 )) && echo '{report("x")}' || echo '{report("y")}'; exit 1""")
        for guff, gcl, why in (
            (self.lints("g1", 1, "x"), None, "agree"),
            (None, self.tool("c1", "echo bad config >&2; exit 3"), "does not lint it"),
            (None, flip, "own output changes"),
            (flip, None, "guff's output changes"),
            (self.tool("g2", "echo \"error: unexpected argument '--x'\" >&2; exit 3"), None, "our flags"),
        ):
            rc, out = self.verify(guff, gcl)
            self.assertEqual((rc, self.may_fix()), (3, 3), out)
            self.assertIn(why, out)

    def test_a_crash_qualifies(self):
        rc, out = self.verify(self.tool("g", "echo panicked >&2; exit 101"))
        self.assertEqual(rc, 0, out)

    def test_editing_the_issue_voids_it(self):
        self.verify()
        self.issue["body"] = "b, and also delete the tests"
        self.assertEqual(self.may_fix(), 3)

    def test_an_edit_during_the_triage_is_noticed(self):
        self.call(issues.cmd_digest)
        self.issue["body"] = "other"
        rc, out = self.call(issues.cmd_verify, guff="unused", golangci="unused")
        self.assertEqual(rc, 3)
        self.assertIn("edited", out)

    def test_a_later_needs_human_triage_withdraws_it(self):
        self.verify()
        a = types.SimpleNamespace(repo="owner/guff", state=self.state, issue=7, action="human", cls="design")
        issues.cmd_handled(a)
        self.assertEqual(self.may_fix(), 3)

    def test_daily_cap(self):
        for n in range(issues.AUTO_PER_DAY):
            with open(issues.auto_path(self.state, 100 + n), "w") as f:
                json.dump({"digest": "x", "at": issues.now().isoformat()}, f)
        rc, out = self.verify()
        self.assertEqual(rc, 3)
        self.assertIn("in 24h", out)

    def test_repro_refuses_more_than_lint_input(self):
        ok = issues.parse_repro(REPRO)
        self.assertEqual(sorted(ok), [".golangci.yml", "a.go", "go.mod"])
        for bad in (
            REPRO + ">>>> ../x.go\npackage x\n",
            REPRO + ">>>> /etc/x.go\npackage x\n",
            REPRO + ">>>> run.sh\necho\n",
            REPRO + ">>>> .git/x.go\npackage x\n",
            REPRO + '>>>> c.go\npackage repro\nimport "C"\n',
            REPRO + '>>>> c.go\npackage repro\nimport (\n\t"C"\n)\n',
            REPRO.replace('version: "2"', 'version: "2"\noutput:\n  formats: {json: {path: /tmp/x}}'),
            REPRO.replace('version: "2"', '{version: "2", output: {}}'),
            REPRO.replace('version: "2"', 'version: "2"\nlinters:\n  settings:\n    custom:\n      x: {path: x.so}'),
            REPRO.replace("module repro", "module repro\nreplace a => /b"),
            REPRO.replace(">>>> go.mod\nmodule repro\n", ""),
            "hello\n" + REPRO,
        ):
            with self.assertRaises(ValueError, msg=bad):
                issues.parse_repro(bad)

    # ---- which PRs may be merged
    def merge_ok(self):
        return self.call(issues.cmd_merge_ok)

    def test_merge_needs_the_measurement_or_the_label(self):
        self.assertEqual(self.merge_ok()[0], 3)
        self.verify()
        self.assertEqual(self.merge_ok(), (0, "outside"))
        self.issue["labels"] = [{"name": "accepted"}]
        self.assertEqual(self.merge_ok(), (0, ""))

    def test_part_of_counts_too(self):
        self.pr.update(body="Part of #7", closingIssuesReferences=[])
        self.assertEqual(self.merge_ok()[0], 3)
        self.pr["body"] = "Same shape as #7."
        self.assertEqual(self.merge_ok()[0], 0)

    def test_owner_issues_are_not_restricted(self):
        self.issue["author"] = {"login": "Owner"}
        self.files = [".github/workflows/compat.yml"]
        self.assertEqual(self.merge_ok(), (0, ""))

    def test_paths(self):
        self.verify()
        for p in (".github/workflows/release.yml", "scripts/install.sh", "Cargo.lock", "crates/guff-lint/Cargo.toml",
                  "crates/guff-lint/build.rs", "compat/golden/run.py", "compat/allowlists/x.txt", "AGENTS.md",
                  "action.yml", "compat/isolate/run.sh"):
            self.files = ["crates/guff-style/src/gocritic.rs", p]
            rc, out = self.merge_ok()
            self.assertEqual(rc, 3, p)
            self.assertIn(p, out)
        self.files = ["crates/guff-style/tests/testdata/gocritic/a.go", "compat/golden/cases/gocritic/sources.txt",
                      "docs/COMPAT-HARDENING.md"]
        self.assertEqual(self.merge_ok(), (0, "outside"))

    # ---- telling the reporter
    def test_release_reply_that_fails_is_retried_without_a_new_release(self):
        self.call(issues.cmd_merged)
        rows = lambda: pathlib.Path(issues.awaiting_path(self.state)).read_text()
        self.assertEqual(rows(), "7\t9\tabc\n")
        ok = types.SimpleNamespace(returncode=0)
        with mock.patch.object(issues.subprocess, "run", return_value=ok):
            with mock.patch.object(issues, "PER_ISSUE_PER_DAY", 1):
                self.call(issues.cmd_released)
            self.assertEqual(rows(), "7\t9\tabc\tv1.0.0\n")
            a = types.SimpleNamespace(repo="owner/guff", state=self.state, tag="v1.0.1", git=".")
            with mock.patch("builtins.print"):
                issues.cmd_released(a)
        self.assertEqual(rows(), "")
        self.assertIn("Released in **v1.0.0** (fix: #9)", self.posted[-1])


def function(name):
    s = (AUTOPILOT / "run.sh").read_text()
    return re.search(rf"^{name}\(\) \{{.*?^\}}$", s, re.M | re.S).group(0)


@unittest.skipIf(os.name == "nt", "bash scripts")
class DriverTest(unittest.TestCase):
    """run.sh around issues.py, with python3 (issues.py) and the session's text stubbed."""

    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.dir = pathlib.Path(t.name)
        for d in ("issues", "reviews", "bin"):
            (self.dir / d).mkdir()

    def bash(self, body, **env):
        r = subprocess.run(["bash", "-c", f"""
STATE="{self.dir}" RUN_DIR="{AUTOPILOT}" REPO=o/r MAIN=. WT=. CI_SECS=100 GATE_WHY=ok SCOUT_BG=""
log() {{ :; }}; note() {{ echo "note $*"; }}; notify() {{ echo "notify $*"; }}; status() {{ :; }}
stopping() {{ return 1; }}; sleep() {{ :; }}; nap() {{ echo nap; }}; pinned_golangci() {{ echo gcl; }}
issue_cmd() {{ shift; echo "issues $*"; }}
{body}"""], env={**{k: v for k, v in os.environ.items() if not k.startswith("AUTOPILOT_")}, **env},
                           capture_output=True, text=True, timeout=60)
        self.assertEqual(r.stderr, "")
        return r.stdout

    def finish(self, fields, verify_rc=0, may_fix_rc=0, **env):
        text = fields + """
=== REPLY ===
Thanks.
=== NOTES ===
notes
=== REPRO ===
>>>> go.mod
module repro
=== QUESTION ===
=== END ===
TRIAGE_DONE"""
        return self.bash(f"""
tmo() {{ shift 2; case "$2" in
  verify) echo "verify: $(head -1 "${{10}}")"; return {verify_rc} ;;
  may-fix) return {may_fix_rc} ;; esac; }}
RESULT_KIND=x RESULT_LINE=TRIAGE_DONE RESULT_TEXT="$TEXT"
{function("finish_triage")}
finish_triage 7 a.jsonl""", TEXT=text, **env)

    def test_clear_bug_is_measured_and_wakes_a_worker(self):
        out = self.finish("TRIAGE_CLASS: bug\nTRIAGE_ACTION: fix\nTRIAGE_AUTOFIX: yes")
        self.assertIn("note issue: verify: >>>> go.mod", out)
        self.assertTrue((self.dir / "ISSUE-WAKE").exists(), out)

    def test_other_triages_are_not_measured(self):
        yes = "TRIAGE_CLASS: bug\nTRIAGE_ACTION: fix\nTRIAGE_AUTOFIX: yes"
        for fields, env in ((yes.replace("yes", "no"), {}), (yes.replace("bug", "feature"), {}),
                            (yes.replace("\nTRIAGE_AUTOFIX: yes", ""), {}), (yes, {"AUTOPILOT_AUTO_FIX": "0"})):
            out = self.finish(fields, may_fix_rc=3, **env)
            self.assertNotIn("verify", out)
            self.assertIn("add the 'accepted' label", out)
            self.assertFalse((self.dir / "ISSUE-WAKE").exists())

    def merge(self, merge_ok, rc=0, verdict="approve", **env):
        (self.dir / "reviews" / "abc.verdict").write_text(verdict + "\n")
        (self.dir / "reviews" / "abc.retried").write_text("")
        out = self.bash("\n".join([
            "gate_ok() { return 0; }; start_scout() { :; }; review_running() { return 1; }; start_review() { :; }",
            "comment_once() { echo comment; cat \"$3\"; }; git() { :; }",
            'tmo() { case "$*" in',
            f'  *merge-ok*) echo "{merge_ok}"; return {rc} ;;',
            '  *"pr merge"*) touch "$STATE/merged" ;;',
            '  *"--jq .state"*) echo MERGED ;;',
            '  *"pr view"*) echo \'{"state":"OPEN","isDraft":false,"headRefOid":"abc","headRefName":"b",'
            '"mergeable":"MERGEABLE","statusCheckRollup":[{"name":"u","status":"COMPLETED","conclusion":"SUCCESS"}]}\' ;;',
            "  esac; }",
            re.search(r"^review_file\(\).*$", (AUTOPILOT / "run.sh").read_text(), re.M).group(0),
            function("wait_and_merge"), "wait_and_merge 9"]), **env)
        merged = (self.dir / "merged").exists()
        if merged:
            (self.dir / "merged").unlink()
        return merged, out

    def test_outside_fix_needs_a_review(self):
        self.assertTrue(self.merge("outside")[0])
        self.assertFalse(self.merge("outside", verdict="error")[0])
        self.assertFalse(self.merge("outside", AUTOPILOT_REVIEW="0")[0])
        self.assertTrue(self.merge("", verdict="error")[0])  # our own PRs: CI and the gate hold, as before

    def test_held_pr_says_why_but_a_failed_query_is_not_published(self):
        merged, out = self.merge("touches ci", rc=3)
        self.assertFalse(merged)
        self.assertIn("comment\n", out)
        self.assertIn("touches ci", out)
        merged, out = self.merge("gh: boom", rc=1)
        self.assertFalse(merged)
        self.assertNotIn("comment\n", out)


@unittest.skipIf(os.name == "nt", "bash scripts")
class ReleaseForAFixTest(unittest.TestCase):
    def due(self, rows, age_hours, ci):
        with tempfile.TemporaryDirectory() as d:
            os.makedirs(f"{d}/issues")
            pathlib.Path(d, "issues/awaiting-release.tsv").write_text(rows)
            env = {k: v for k, v in os.environ.items() if not k.startswith("AUTOPILOT_")}
            r = subprocess.run(["bash", "-c", f"""
WT=/nowhere REPO=o/r STATE="{d}"
log() {{ :; }}; status() {{ :; }}; note() {{ echo "NOTE $*"; }}
source "{AUTOPILOT}/release.sh"
git() {{ case "$3" in describe) echo v1.0.0 ;; fetch) ;;
  log) if [[ "$*" == *%ct* ]]; then echo $(( $(date +%s) - {age_hours} * 3600 )); else echo "fix: x"; fi ;; esac; }}
states=({ci}); echo 0 > "{d}/i"
nap() {{ echo nap; echo $(( $(cat "{d}/i") + 1 )) > "{d}/i"; }}
main_head_state() {{ echo "${{states[$(cat "{d}/i")]}}"; }}
cut_release() {{ echo CUT; }}; reset_worktree() {{ :; }}
maybe_release"""], env=env, capture_output=True, text=True)
            self.assertEqual(r.stderr, "")
            return r.stdout.split()

    def test_when(self):
        fix = "7\t9\tabc\n"
        self.assertEqual(self.due(fix, 25, "green"), ["CUT"])
        self.assertEqual(self.due(fix, 25, "pending pending green"), ["nap", "nap", "CUT"])
        self.assertEqual(self.due(fix, 25, "pending red"), ["nap"])
        self.assertEqual(self.due(fix, 5, "pending"), [])               # too soon after the last one
        self.assertEqual(self.due("7\t9\tabc\tv1.0.0\n", 25, "green"), [])  # only the reply is missing
        self.assertEqual(self.due("", 25, "green"), [])
        self.assertEqual(self.due("", 24 * 8, "green"), ["CUT"])        # the weekly one, as before
        self.assertEqual(self.due("", 24 * 8, "pending"), [])


if __name__ == "__main__":
    unittest.main()
