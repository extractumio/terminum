# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""Compilers of terminumd take turns, whichever cargo run started them (spec AC-104): real processes and kernel locks."""
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time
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

    def compiler(self, name, own=True, slots=1, root=None, before=(), script="echo $$ > {started}; while [ ! -e {end} ]; do sleep 0.05; done; exit 7"):
        """A stand-in compiler run through the wrapper: it says it started, and ends with 7 when told."""
        words = script.format(started=self.home / f"{name}.started", end=self.home / f"{name}.end")
        env = {k: v for k, v in os.environ.items() if k != "CARGO_PRIMARY_PACKAGE"} | ({"CARGO_PRIMARY_PACKAGE": "1"} if own else {})
        code = RUN.format(scripts=str(SCRIPTS), slots=slots, root=str(root or self.repo))
        tree = self.home / name / "terminumd"   # where cargo runs it, in a tree of the compiler's name
        tree.mkdir(parents=True)
        run = subprocess.Popen([*before, sys.executable, "-c", code, "sh", "-c", words], env=env, cwd=tree, stderr=subprocess.PIPE, text=True)
        self.addCleanup(run.stderr.close)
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
        self.assertEqual(sorted(check_slots.holders(self.repo, "rustc")), ["one rustc", "two rustc"])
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
        copy = self.home / "copy"   # the source on a Mac runner
        copy.mkdir()
        elsewhere = self.compiler("elsewhere", root=copy)
        self.assertTrue(self.started("dependency") and self.started("elsewhere"))
        self.assertEqual([self.end("dependency", dependency), self.end("elsewhere", elsewhere), self.end("one", one)], [7, 7, 7])

    def test_a_waiting_compiler_ends_with_its_cargo(self):  # AC-104
        one = self.compiler("one")
        self.assertTrue(self.started("one"))
        # a shell in cargo's place, which says the wrapper's pid
        cargo = self.compiler("two", before=("sh", "-c", f'"$@" & echo $! > {self.home}/wrapper; wait', "sh"))
        line = check_slots.Line(self.repo, "terminum-rustc.line")
        end = time.monotonic() + 15
        while not line.tickets() and time.monotonic() < end:
            time.sleep(0.02)
        self.assertEqual(len(line.tickets()), 1, "it waits")
        cargo.kill()
        cargo.wait(15)
        while line.tickets() and time.monotonic() < end:
            time.sleep(0.02)
        self.assertEqual(line.tickets(), [], "gone from the line")
        self.assertEqual(self.end("one", one), 7)
        self.assertFalse(self.started("two", within=1), "nobody waits for its work")

    def test_without_a_usable_git_folder_it_compiles_and_says_why(self):  # AC-104
        lost = self.home / "lost"
        lost.mkdir()
        (lost / ".git").write_text("gitdir: /nowhere\n")
        run = self.compiler("alone", root=lost)
        self.assertTrue(self.started("alone"))
        self.assertEqual(self.end("alone", run), 7)
        self.assertIn("rustc_slots: compiles without a slot: git rev-parse", run.stderr.read())

    def test_cargo_itself_starts_every_compiler_through_the_wrapper(self):  # AC-104
        repo = SCRIPTS.parent
        self.assertTrue(os.access(repo / "scripts" / "rustc_slots.py", os.X_OK))
        (self.repo / ".cargo").mkdir()   # a crate in the place of terminumd, a wrapper that writes down what it runs
        (self.repo / ".cargo" / "config.toml").write_bytes((repo / ".cargo" / "config.toml").read_bytes())
        crate, wrapper, runs = self.repo / "terminumd", self.repo / "scripts" / "rustc_slots.py", self.home / "runs"
        (crate / "src").mkdir(parents=True)
        (crate / "src" / "lib.rs").touch()
        (crate / "Cargo.toml").write_text('[package]\nname = "small"\nversion = "0.1.0"\nedition = "2021"\n')
        wrapper.parent.mkdir()
        wrapper.write_text(f'#!/bin/sh\necho "own=$CARGO_PRIMARY_PACKAGE $*" >> {runs}\nexec "$@"\n')
        wrapper.chmod(0o755)
        older = self.repo / ".worktrees" / "older"   # a tree made before the primary checkout had the wrapper
        shutil.copytree(crate, older / "terminumd")
        env = {k: v for k, v in os.environ.items() if k not in ("RUSTC_WRAPPER", "CARGO_TARGET_DIR")}
        for folder, words in ((crate, ["check"]), (self.repo, ["build", "--manifest-path", "terminumd/Cargo.toml"]),
                              (crate, ["test", "--no-run"]), (older / "terminumd", ["check"])):
            with self.subTest(folder=folder.name, words=words):
                runs.write_text("")
                done = subprocess.run(["cargo", *words, "--offline", "--quiet"], cwd=folder, env=env, capture_output=True, text=True)
                self.assertEqual(done.returncode, 0, done.stderr)
                self.assertTrue([line for line in runs.read_text().splitlines()
                                 if line.startswith("own=1") and "--crate-name small" in line], runs.read_text())


if __name__ == "__main__":
    unittest.main()
