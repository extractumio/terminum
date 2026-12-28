# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""Compilers of terminumd take turns, whichever cargo run started them (spec AC-104): real processes and kernel locks."""
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time
import tomllib
import unittest

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))
import check_slots  # noqa: E402
import rustc_slots  # noqa: E402
from testrun import short_tmp  # noqa: E402

# the wrapper as cargo runs it, for a repository and a machine of the test's own
RUN = """import sys; from pathlib import Path; sys.path.insert(0, {scripts!r})
import heavy_slots, rustc_slots
heavy_slots.builds = lambda: {slots}
rustc_slots.main(sys.argv[1:], Path({root!r}))"""


class Compilers(unittest.TestCase):
    def setUp(self):
        home = tempfile.TemporaryDirectory(prefix="tms-", dir=short_tmp())
        self.addCleanup(home.cleanup)
        self.home = Path(home.name)
        self.repo = self.home / "tree"
        subprocess.run(["git", "init", "-q", str(self.repo)], check=True)

    def compiler(self, name, own=True, slots=1, root=None, script="echo $$ > {started}; while [ ! -e {end} ]; do sleep 0.05; done; exit 7"):
        """A stand-in compiler run through the wrapper: it says it started, and ends with 7 when told."""
        words = script.format(started=self.home / f"{name}.started", end=self.home / f"{name}.end")
        env = {k: v for k, v in os.environ.items() if k != "CARGO_PRIMARY_PACKAGE"} | ({"CARGO_PRIMARY_PACKAGE": "1"} if own else {})
        code = RUN.format(scripts=str(SCRIPTS), slots=slots, root=str(root or self.repo))
        run = subprocess.Popen([sys.executable, "-c", code, "sh", "-c", words], env=env)
        self.addCleanup(lambda: (run.poll() is None and run.kill(), run.wait()))
        return run

    def started(self, name, within=15):
        end = time.monotonic() + within
        while time.monotonic() < end:
            if (self.home / f"{name}.started").exists():
                return True
            time.sleep(0.02)
        return False

    def end(self, name, run):
        (self.home / f"{name}.end").touch()
        return run.wait(15)

    def test_a_compiler_waits_for_a_slot_and_its_exit_status_is_its_own(self):  # AC-104
        one, two = self.compiler("one", slots=2), self.compiler("two", slots=2)
        self.assertTrue(self.started("one") and self.started("two"), "two slots: both at once")
        three = self.compiler("three", slots=2)
        self.assertFalse(self.started("three", within=1.5), "no slot is free")
        self.assertEqual(check_slots.holders(self.repo, "rustc"), ["tree rustc", "tree rustc"])
        self.assertEqual(self.end("one", one), 7)
        self.assertTrue(self.started("three"), "it takes the slot freed")
        self.assertEqual((self.end("two", two), self.end("three", three)), (7, 7))
        self.assertEqual(check_slots.holders(self.repo, "rustc"), [])

    def test_the_compiler_takes_the_wrappers_place_and_a_killed_one_frees_its_slot(self):  # AC-104
        one = self.compiler("one")
        self.assertTrue(self.started("one"))
        self.assertEqual((self.home / "one.started").read_text().strip(), str(one.pid), "no process of ours stays beside it")
        two = self.compiler("two")
        one.send_signal(signal.SIGKILL)   # as the kernel ends one when memory is out
        one.wait(15)
        self.assertTrue(self.started("two"))
        self.assertEqual(self.end("two", two), 7)

    def test_a_dependency_and_a_copy_without_git_wait_for_nobody(self):  # AC-104
        one = self.compiler("one")
        self.assertTrue(self.started("one"))
        dependency = self.compiler("dependency", own=False)
        copy = self.home / "copy"   # the Mac runners' source
        copy.mkdir()
        elsewhere = self.compiler("elsewhere", root=copy)
        self.assertTrue(self.started("dependency") and self.started("elsewhere"))
        self.assertEqual([self.end("dependency", dependency), self.end("elsewhere", elsewhere), self.end("one", one)], [7, 7, 7])

    def test_every_cargo_run_of_the_crate_goes_through_the_wrapper(self):  # AC-104
        folder = SCRIPTS.parent / "terminumd" / ".cargo"
        wrapper = tomllib.loads((folder / "config.toml").read_text())["build"]["rustc-wrapper"]
        found = (folder.parent / wrapper).resolve()   # cargo reads it from the folder that holds .cargo
        self.assertEqual(found, Path(rustc_slots.__file__).resolve())
        self.assertTrue(os.access(found, os.X_OK))


if __name__ == "__main__":
    unittest.main()
