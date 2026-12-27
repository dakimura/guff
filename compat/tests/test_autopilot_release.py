"""The release path runs unattended about once a week and nothing else exercises it.

git and gh are stubs that log their arguments, so nothing here can reach a remote.
"""
import os
import pathlib
import re
import shutil
import subprocess
import tempfile
import unittest

REPO = pathlib.Path(__file__).resolve().parents[2]
RELEASE_SH = REPO / "scripts" / "autopilot" / "release.sh"
UPDATE = REPO / "scripts" / "autopilot" / "update_formula.py"
TAG_WRAPPER = REPO / "scripts" / "ci" / "tag-go-wrapper.sh"
PLATFORMS = ("darwin_arm64", "darwin_amd64", "linux_arm64", "linux_amd64")
DOCS = ("docs/INSTALL.md", "docs/CI.md")


def formula_version(root):
    return re.search(r'version "([^"]+)"', (root / "Formula/guff.rb").read_text()).group(1)


@unittest.skipIf(os.name == "nt", "bash scripts")
class Base(unittest.TestCase):
    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.dir = pathlib.Path(t.name)
        self.bin = self.dir / "bin"
        self.bin.mkdir()
        self.calls = self.dir / "calls"
        self.calls.write_text("")

    def stub(self, name, body):
        p = self.bin / name
        p.write_text(f'#!/bin/bash\necho "{name} $*" >> "$CALLS"\n{body}\n')
        p.chmod(0o755)

    def run_cmd(self, *argv, **env):
        # AUTOPILOT_RELEASE=0 is how a human turns releases off; the gate inherits it.
        inherited = {k: v for k, v in os.environ.items() if not k.startswith("AUTOPILOT_")}
        e = dict(inherited, PATH=f"{self.bin}:{os.environ['PATH']}", CALLS=str(self.calls), **env)
        return subprocess.run(argv, env=e, capture_output=True, text=True)

    def called(self, prefix):
        return [l for l in self.calls.read_text().splitlines() if l.startswith(prefix)]

    def tree(self):
        """A copy of the files a release rewrites."""
        root = self.dir / "wt"
        for f in ("Formula/guff.rb",) + DOCS:
            (root / f).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(REPO / f, root / f)
        return root

    def shas(self, ver):
        d = self.dir / f"sha-{ver}"
        d.mkdir()
        for i, p in enumerate(PLATFORMS):
            (d / f"guff_{ver}_{p}.tar.gz.sha256").write_text(f"{str(i) * 64}  guff_{ver}_{p}.tar.gz\n")
        return d


class TagWrapperTest(Base):
    def tag(self, ls_remote_exit):
        self.stub("git", f'[[ "$1" == ls-remote ]] && exit {ls_remote_exit}\nexit 0')
        return self.run_cmd("bash", str(TAG_WRAPPER), "v1.2.3")

    def test_absent_is_pushed(self):
        self.assertEqual(self.tag(2).returncode, 0)
        self.assertEqual(self.called("git push"), ["git push origin HEAD:refs/tags/cmd/guff/v1.2.3"])

    def test_present_is_left_alone(self):
        self.assertEqual(self.tag(0).returncode, 0)
        self.assertEqual(self.called("git push"), [])

    def test_failed_query_is_not_absent(self):
        self.assertEqual(self.tag(128).returncode, 128)
        self.assertEqual(self.called("git push"), [])

    def test_workflow_uses_it_after_publishing(self):
        yml = (REPO / ".github/workflows/release.yml").read_text()
        job = yml.split("\n  tag-go-wrapper:\n")[1].split("\n  docker:\n")[0]
        self.assertIn("needs: release\n", job)
        self.assertIn('./scripts/ci/tag-go-wrapper.sh "$GITHUB_REF_NAME"', job)
        self.assertNotIn("fetch --tags", yml)
        self.assertTrue(os.access(TAG_WRAPPER, os.X_OK))


class UpdateFormulaTest(Base):
    def update(self, root, ver):
        r = self.run_cmd("python3", str(UPDATE), str(root), ver, str(self.shas(ver)))
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_docs_follow_through_digit_growth(self):
        root = self.tree()
        first = formula_version(root)
        counts = {f: (root / f).read_text().count(first) for f in DOCS}
        self.assertTrue(all(counts.values()), counts)
        # Every install example is current, so the next release moves all of them.
        for f in DOCS:
            pins = set(re.findall(r"dakimura/guff(?:@v|:)([0-9.]+[0-9])", (root / f).read_text()))
            self.assertEqual(pins, {first}, f)
        prev = first
        for ver in ("7.9.1", "7.10.0", "7.10.10", "17.10.1"):
            self.update(root, ver)
            self.assertEqual(formula_version(root), ver)
            for f in DOCS:
                s = (root / f).read_text()
                self.assertEqual(s.count(ver), counts[f], f)
                self.assertNotRegex(s, r"(?<![0-9.])" + re.escape(prev) + r"(?![0-9])")
            prev = ver

    def test_only_whole_versions_that_name_an_install(self):
        root = self.tree()
        old = formula_version(root)
        keep = f"v{old}0 v1{old} v1.{old} v{old}.1 guff:{old}0 (measured with guff {old}, go1.25.10)"
        (root / "docs/CI.md").write_text(f"{keep} guff@v{old}. guff:{old} guff_{old}_x\n")
        self.update(root, "7.0.0")
        self.assertEqual((root / "docs/CI.md").read_text(), f"{keep} guff@v7.0.0. guff:7.0.0 guff_7.0.0_x\n")


class ReleaseShTest(Base):
    def bash(self, body, **env):
        state = self.dir / "state"
        state.mkdir(exist_ok=True)
        prelude = f"""
WT="$TREE"; REPO=o/r; STATE="{state}"; SELF_DIR="{RELEASE_SH.parent}"
log() {{ :; }}; status() {{ :; }}; nap() {{ echo nap >> "$CALLS"; }}; reset_worktree() {{ :; }}
note() {{ echo "NOTE $*"; }}
source "{RELEASE_SH}"
release_pr() {{ echo "release_pr $1" >> "$CALLS"; }}
"""
        return self.run_cmd("bash", "-c", prelude + body, TREE=str(self.dir / "wt"), **env)

    def test_failed_tag_fetch_is_noted_once(self):
        self.stub("git", 'echo " ! [rejected]  v0.11.0 -> v0.11.0  (would clobber existing tag)" >&2; exit 1')
        r = self.bash("release_due; echo $?; release_due; echo $?")
        notes = [l for l in r.stdout.splitlines() if l.startswith("NOTE")]
        self.assertEqual(len(notes), 1, r.stdout)
        self.assertIn("would clobber existing tag", notes[0])
        self.assertEqual(r.stdout.splitlines()[1:], ["1", "1"])

    def cut(self, first_attempt_job, rerun_job="success", view_fails_once=""):
        """cut_release for a version Cargo.toml already has; the run is on disk as `attempt`."""
        self.tree()
        self.shas("7.0.0")
        (self.dir / "attempt").write_text("1")
        self.stub("git", """case "$3 $4" in
  "describe --tags") echo v6.0.0 ;;
  "show "*) printf '[workspace.package]\\nversion = "7.0.0"\\n' ;;
  "rev-parse origin/main") echo abc123 ;;
  "rev-parse -q"|"diff --cached") exit 1 ;;
esac""")
        self.stub("gh", """attempt=$(cat "$D/attempt")
job=$FIRST; (( attempt > 1 )) && job=$SECOND
case "$1 $2" in
  "run list")
    # the first query after a re-run still shows the old attempt
    if [[ -f "$D/stale" ]]; then rm "$D/stale"; echo "9 completed 1 failure"; exit 0; fi
    c=failure; [[ $job == success ]] && c=success
    echo "9 completed $attempt $c" ;;
  "run view")
    # one failed query (network) is not an answer
    if [[ -n "$VIEW_FAILS_ONCE" && ! -f "$D/viewed" ]]; then touch "$D/viewed"; exit 1; fi
    echo "$job" ;;
  "run rerun") echo $(( attempt + 1 )) > "$D/attempt"; touch "$D/stale" ;;
  "release download") while [[ "$1" != -D ]]; do shift; done; cp "$D"/sha-7.0.0/* "$2" ;;
esac""")
        return self.bash("cut_release; echo rc=$?", D=str(self.dir), FIRST=first_attempt_job, SECOND=rerun_job,
                         VIEW_FAILS_ONCE=view_fails_once)

    def test_tag_is_lightweight_and_docs_are_staged(self):
        r = self.cut("success")
        self.assertIn("rc=0", r.stdout, r.stdout + r.stderr)
        wt = self.dir / "wt"
        self.assertEqual(self.called(f"git -C {wt} push"), [f"git -C {wt} push -q origin abc123:refs/tags/v7.0.0"])
        self.assertEqual(self.called(f"git -C {wt} tag"), [])
        self.assertEqual(self.called("gh run rerun"), [])
        self.assertEqual(formula_version(wt), "7.0.0")
        self.assertEqual(self.called(f"git -C {wt} add"), [f"git -C {wt} add Formula/guff.rb {' '.join(DOCS)}"])
        self.assertEqual(self.called("release_pr"), ["release_pr release/v7.0.0-formula"])

    def test_lost_runner_is_rerun_once(self):
        r = self.cut("skipped")
        self.assertIn("rc=0", r.stdout, r.stdout + r.stderr)
        self.assertEqual(self.called("gh run rerun"), ["gh run rerun 9 -R o/r --failed"])
        self.assertEqual(self.called("nap"), ["nap"])  # did not judge the stale attempt
        self.assertEqual(self.called("release_pr"), ["release_pr release/v7.0.0-formula"])

    def test_unreadable_jobs_are_asked_again(self):
        r = self.cut("success", view_fails_once="1")
        self.assertIn("rc=0", r.stdout, r.stdout + r.stderr)
        self.assertEqual(self.called("gh run rerun"), [])
        self.assertEqual(self.called("release_pr"), ["release_pr release/v7.0.0-formula"])

    def test_second_failure_gives_up(self):
        r = self.cut("skipped", "skipped")
        self.assertIn("rc=1", r.stdout, r.stdout + r.stderr)
        self.assertEqual(len(self.called("gh run rerun")), 1)
        self.assertEqual(self.called("release_pr"), [])


if __name__ == "__main__":
    unittest.main()
