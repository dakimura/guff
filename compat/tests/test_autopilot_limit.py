"""scripts/autopilot/run.sh: a session that ran out of usage is a `limit`, not a failure."""

import json
import re
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

RUN_SH = Path(__file__).resolve().parents[2] / "scripts" / "autopilot" / "run.sh"


def rate(status, resets):
    return {"type": "rate_limit_event", "rate_limit_info": {"status": status, "resetsAt": resets}}


def result(text, is_error):
    return {"type": "result", "result": text, "is_error": is_error, "total_cost_usd": 0, "num_turns": 1}


def function(name):
    return re.search(rf"^{name}\(\) \{{.*?^\}}$", RUN_SH.read_text(), re.M | re.S).group(0)


def parse(*events):
    with tempfile.TemporaryDirectory() as d:
        log = Path(d) / "s.jsonl"
        log.write_text("".join(json.dumps(e) + "\n" for e in events))
        script = function("parse_session") + '\nparse_session "$1" AUTOPILOT_RESULT:\necho "$RESULT_KIND $LIMIT_UNTIL"'
        out = subprocess.run(["bash", "-c", script, "x", str(log)], capture_output=True, text=True, check=True)
    kind, until = out.stdout.split()
    return kind, int(until)


class ParseSession(unittest.TestCase):
    def test_weekly_limit_waits_for_the_reset_in_the_event(self):
        resets = int(time.time()) + 4 * 86400
        text = "You've hit your weekly limit · resets Jan 1 at 11am (Asia/Tokyo)"
        self.assertEqual(parse(rate("rejected", resets), result(text, True)), ("limit", resets))

    def test_limit_wording_without_an_event(self):
        for name in ("weekly", "5-hour", "Opus"):
            kind, until = parse(result(f"You've hit your {name} limit · resets Jan 1", True))
            self.assertEqual(kind, "limit", name)
            self.assertGreater(until, time.time())

    def test_finished_session_keeps_its_result(self):
        ev = rate("rejected", int(time.time()) + 3600)
        self.assertEqual(parse(ev, result("AUTOPILOT_RESULT: pr-open #1 x", False)), ("pr-open", 0))

    def test_other_errors_are_still_errors(self):
        ev = rate("allowed", int(time.time()) + 3600)
        self.assertEqual(parse(ev, result("something broke", True)), ("error", 0))


class ReviewLimit(unittest.TestCase):
    """A review that hit the limit is run again after the reset; the PR is not merged without it."""

    def test_review_is_repeated_then_merged(self):
        with tempfile.TemporaryDirectory() as d:
            state = Path(d)
            (state / "reviews").mkdir()
            (state / "reviews" / "abc.verdict").write_text("limit\n")
            (state / "reviews" / "abc.limit-until").write_text(str(int(time.time()) + 5000))
            script = "\n".join([
                f'STATE="{state}"; REPO=r; MAIN=.; CI_SECS=100; GATE_WHY=ok; SCOUT_BG=""',
                'log() { :; }; note() { echo "note $*"; }; status() { :; }; stopping() { return 1; }; sleep() { :; }',
                'nap() { echo "nap $1"; }; gate_ok() { return 0; }; start_scout() { :; }; review_running() { return 1; }',
                'start_review() { echo "review $1"; echo approve > "$(review_file "$2" verdict)"; }',
                "git() { :; }",
                'tmo() { case "$*" in *"pr merge"*) echo merge >&2; touch "$STATE/merged" ;;',
                '  *"--jq .state"*) echo MERGED ;;',
                '  *"pr view"*) echo \'{"state":"OPEN","isDraft":false,"headRefOid":"abc","headRefName":"b",'
                '"mergeable":"MERGEABLE","statusCheckRollup":[{"name":"u","status":"COMPLETED","conclusion":"SUCCESS"}]}\' ;;',
                "  esac; }",
                re.search(r"^review_file\(\).*$", RUN_SH.read_text(), re.M).group(0),
                function("wait_and_merge"),
                'wait_and_merge 7; echo "rc $?"',
            ])
            out = subprocess.run(["bash", "-c", script], capture_output=True, text=True, timeout=60).stdout.splitlines()
            self.assertRegex(out[0], r"^nap 51\d\d$")
            self.assertEqual(out[1], "review 7")
            self.assertEqual(out[-1], "rc 0")
            self.assertFalse([line for line in out if "unavailable" in line])
            self.assertTrue((state / "merged").exists())


if __name__ == "__main__":
    unittest.main()
