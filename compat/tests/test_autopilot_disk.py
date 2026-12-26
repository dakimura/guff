"""scripts/autopilot/disk.py deletes things unattended: pin down what it may touch."""
import importlib.util
import os
import pathlib
import subprocess
import sys
import tempfile
import time
import unittest

SRC = pathlib.Path(__file__).resolve().parents[2] / "scripts" / "autopilot" / "disk.py"
spec = importlib.util.spec_from_file_location("autopilot_disk", SRC)
disk = importlib.util.module_from_spec(spec)
spec.loader.exec_module(disk)


class DiskTest(unittest.TestCase):
    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.dir = os.path.realpath(t.name)

    def mk(self, name, age_days=0):
        p = os.path.join(self.dir, name)
        os.makedirs(p)
        t = time.time() - age_days * 86400
        os.utime(p, (t, t))
        return p

    def test_prune_tmp_keeps_newest_and_foreign_names(self):
        for n in ("iter-20261221-0100", "iter-20261222-0100", "iter-20261223-0100", "tmp.abc", "iter-x"):
            self.mk(n)
        self.assertEqual(disk.prune_tmp(self.dir, 2), ["iter-20261221-0100"])
        self.assertEqual(sorted(os.listdir(self.dir)),
                         ["iter-20261222-0100", "iter-20261223-0100", "iter-x", "tmp.abc"])

    def test_prune_tmp_missing_base(self):
        self.assertEqual(disk.prune_tmp(os.path.join(self.dir, "none"), 2), [])

    def test_removes_read_only_trees_but_not_symlink_targets(self):
        outside = self.mk("outside")
        it = self.mk("iter-20261221-0100")
        ro = os.path.join(it, "mod")
        os.makedirs(os.path.join(ro, "sub"))
        open(os.path.join(ro, "sub", "f"), "w").close()
        os.symlink(outside, os.path.join(it, "link"))
        os.chmod(os.path.join(ro, "sub"), 0o555)
        os.chmod(ro, 0o555)
        os.chmod(outside, 0o755)
        disk.prune_tmp(self.dir, 0)
        self.assertEqual(os.listdir(self.dir), ["outside"])

    def test_prune_results_keeps_recent_newest_of_kind_and_reports(self):
        self.mk("golden-20261201T000000Z", 9)
        self.mk("golden-20261202T000000Z", 8)
        self.mk("golden-20261223T000000Z", 0)
        self.mk("hunt-20261101T000000Z", 30)
        self.mk("20261201T000000Z", 9)
        self.mk("20261202T000000Z", 8)
        self.mk("notes", 90)
        open(os.path.join(self.dir, "RESULTS.md"), "w").close()
        disk.prune_results(self.dir, 3)
        self.assertEqual(sorted(os.listdir(self.dir)),
                         ["20261202T000000Z", "RESULTS.md", "golden-20261223T000000Z",
                          "hunt-20261101T000000Z", "notes"])

    @unittest.skipUnless(sys.platform == "darwin", "the shim exists for macOS mktemp")
    def test_shim_puts_templateless_calls_under_tmpdir(self):
        disk.shim(os.path.join(self.dir, "bin"))
        tmp = self.mk("t")
        run = lambda *a: subprocess.run([os.path.join(self.dir, "bin", "mktemp"), *a], check=True, text=True,
                                        capture_output=True, env={**os.environ, "TMPDIR": tmp + "/"}).stdout.strip()
        self.assertTrue(os.path.isfile(run()))
        for args in (("-d",), ("-d", "-t", "pre")):
            p = run(*args)
            self.assertTrue(os.path.isdir(p))
            self.assertEqual(os.path.dirname(p), tmp)
        self.assertTrue(run("-d", self.dir + "/own.XXXXXX").startswith(self.dir + "/own."))
        for prefix in ("/tmp/", "/private/tmp/"):
            p = run("-d", prefix + "rev.XXXX")
            self.assertTrue(os.path.isdir(p))
            self.assertTrue(p.startswith(tmp + "/rev."), p)


if __name__ == "__main__":
    unittest.main()
