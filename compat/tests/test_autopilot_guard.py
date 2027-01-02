"""scripts/autopilot/guard.py: sessions keep their files in $TMPDIR, not in /tmp."""
import json
import pathlib
import subprocess
import sys
import unittest

GUARD = pathlib.Path(__file__).resolve().parents[2] / "scripts" / "autopilot" / "guard.py"


def guard(tool, role="worker", **inp):
    r = subprocess.run([sys.executable, str(GUARD), "--role", role], text=True, capture_output=True,
                       input=json.dumps({"tool_name": tool, "tool_input": inp}))
    return r.returncode


class SharedTmpTest(unittest.TestCase):
    def test_refused(self):
        for cmd in (
            "mkdir -p /tmp/rv/fxa",
            "cd x && mkdir /private/tmp/rv",
            "CARGO_TARGET_DIR=/tmp/rv/target cargo build",
            'D="/tmp/v122"; ls',
            "cargo build --target-dir /tmp/rev/tgt",
            "cargo build --target-dir=/tmp/rev/tgt",
            "git worktree add --detach /tmp/v122/main origin/main >/dev/null 2>&1",
            "git -C repo clone . /tmp/c",
            "echo $D > /tmp/wa.dir",
            "make 2>/tmp/err",
            "make | tee /tmp/log",
            "cp -R $T/objects /tmp/rv/o1",
            "cp a /tmp/b; ls",
        ):
            for role in ("worker", "readonly"):
                self.assertEqual(guard("Bash", role, command=cmd), 2, cmd)
        self.assertEqual(guard("Write", file_path="/tmp/g.sh"), 2)
        self.assertEqual(guard("Edit", file_path="/private/tmp/g.sh"), 2)

    def test_allowed(self):
        for cmd in (
            'mkdir -p "$TMPDIR/work"',
            "cat /tmp/old.log",
            "cp /tmp/old.log $TMPDIR/",
            "mktemp -d /tmp/rev.XXXX",  # the shim moves it
            "make > $TMPDIR/tmp/log 2>/dev/null",
            "D=$(mktemp -d); mkdir $D/tmp/ && ls /tmp/",
            "tail /private/tmp/claude-501/x/tasks/a.output > /private/tmp/claude-501/x/scratchpad/a",
        ):
            for role in ("worker", "readonly"):
                self.assertEqual(guard("Bash", role, command=cmd), 0, cmd)
        self.assertEqual(guard("Write", file_path="/private/tmp/claude-501/x/scratchpad/a.py"), 0)
        self.assertEqual(guard("Write", file_path="/repo/tmp/a.go"), 0)


class ApprovalTest(unittest.TestCase):
    """`accepted` and issues/auto/ decide what ships for a stranger's issue: not the sessions' to write."""

    def test_refused(self):
        for cmd in (
            "gh api -X POST repos/o/r/issues/7/labels -f 'labels[]=accepted'",
            "gh issue edit 7 --add-label accepted",
            "echo '{}' > ~/.guff-autopilot/issues/auto/7.json",
        ):
            self.assertEqual(guard("Bash", command=cmd), 2, cmd)
        self.assertEqual(guard("Write", file_path="/Users/x/.guff-autopilot/issues/auto/7.json"), 2)

    def test_allowed(self):
        self.assertEqual(guard("Bash", command="cat ~/.guff-autopilot/issues/7-triage.md 2>/dev/null"), 0)
        self.assertEqual(guard("Bash", command="gh issue view 7 --comments"), 0)


if __name__ == "__main__":
    unittest.main()
