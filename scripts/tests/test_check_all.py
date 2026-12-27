# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""scripts/check_all.py, the full run (spec AC-201, AC-146, AC-104): which steps run on a content, what they see of
the environment, the retry after every first run, the record. On a real repository in a temporary folder, each step's
command stood in for, so no check of the real tree runs."""
import json
import os
from pathlib import Path
import sys
import subprocess
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_all  # noqa: E402
import gate_record  # noqa: E402
import gate_retry  # noqa: E402
import load_gate  # noqa: E402
from test_gate_record import Repo  # noqa: E402


def steps_on(system):
    """The steps' names on `system`: each test fakes its platform, so a Mac's run also proves Linux's CI (TERM-522)."""
    with mock.patch.object(check_all.platform, "system", return_value=system):
        return [name for name, _ in check_all.steps(Path("/nowhere"), "x")]


STEPS = steps_on("Linux")   # every Gate test runs on Linux, as CI does, unless it calls on_mac()
MAC = steps_on("Darwin")


class Capacity(unittest.TestCase):
    def test_ac201_two_jobs_require_available_cpus_and_memory(self):
        def choose(quota="400000 100000", memory="max", tasks="max"):
            limits = {"cpu.max": quota, "memory.max": memory, "pids.max": tasks}
            with mock.patch.object(sys, "platform", "linux"), mock.patch.object(os, "sched_getaffinity", return_value=range(8), create=True), \
                    mock.patch.object(Path, "read_text", lambda p: limits[p.name]), mock.patch.object(os, "sysconf", return_value=2**20):
                return gate_retry.two_lanes()
        self.assertTrue(choose())
        self.assertFalse(choose(quota="200000 100000"))
        self.assertFalse(choose(memory="1073741824"))
        self.assertFalse(choose(tasks="1024"))
        self.assertFalse(choose(quota="unknown"))


class Gate(Repo, unittest.TestCase):
    def setUp(self):
        self.make_repo()
        self.head = self.commit("a.txt")
        self.red, self.again, self.ran, self.envs = set(), set(), [], []
        self.lines = {}
        self.busy = None
        patches = [mock.patch.object(check_all, "REPO", self.repo), mock.patch.object(check_all, "attempt", self.attempt),
                   mock.patch.object(check_all.load_gate, "wait", lambda busy: busy() or self.busy),
                   mock.patch.object(gate_retry, "CRASH_REPORTS", self.root / "none"), mock.patch("builtins.print", self.say),
                   mock.patch.object(check_all.platform, "system", return_value="Linux"),
                   mock.patch.object(check_all.step_keys, "fingerprint", lambda root, env=None: self.tools)]
        self.tools = "tmux 3.5a | node v22"
        for patch in patches:
            patch.start()
            self.addCleanup(patch.stop)
        self.said = []

    def on_mac(self):
        patch = mock.patch.object(check_all.platform, "system", return_value="Darwin")
        patch.start()
        self.addCleanup(patch.stop)

    def key(self, step):
        """A step's pass key on the tree as it is (step_keys.py)."""
        return check_all.step_keys.keys(self.repo, check_all.steps(self.repo, "x"))[step]

    def say(self, *words, **_):
        self.said.append(" ".join(str(w) for w in words))

    def attempt(self, root, log, command, env):
        name = log.name.split(".")[1]
        self.ran.append(name)
        self.envs.append(env)
        log.write_text("".join(f"{line}\n" for line in self.lines.get(name, [])))
        if name in self.red or name in self.again and self.ran.count(name) == 1:
            return 1, 3
        return 0, 3

    def check(self, *argv):
        self.ran = []
        return check_all.main(list(argv))

    def test_ac201_either_unit_job_can_fail_the_real_make_target(self):
        makefile = Path(__file__).resolve().parents[2] / "Makefile"
        (self.repo / "terminumd").mkdir()
        (self.repo / "ui").mkdir()
        for name in ("package.json", "package-lock.json", "node_modules"):
            (self.repo / "ui" / name).touch()
        for command in ("cargo", "npm", "npx", "node", "python3"):
            stub = self.repo / command
            stub.write_text('#!/bin/sh\necho "$0 $*" >> "$TRACE"\n[ "$FAIL" != "$(basename "$0") $1" ]\n')
            stub.chmod(0o755)
        trace = self.repo / "trace"
        for failing in ("none", "cargo test", "python3 scripts/test_scripts.py"):
            trace.write_text("")
            with self.subTest(failing=failing):
                env = {"PATH": f"{self.repo}:/usr/bin:/bin", "FAIL": failing, "TRACE": str(trace)}
                result = subprocess.run(["make", "-f", str(makefile), "-j2", "test"], cwd=self.repo, env=env,
                                        capture_output=True, text=True)
                self.assertEqual(result.returncode == 0, failing == "none", result.stderr)
                calls = trace.read_text()
                self.assertEqual(calls.count("npm run -s build"), 1)
                if failing == "none":
                    for expected in ("cargo test --locked", "python3 scripts/test_scripts.py", "npx tsc", "npm test", "node --test"):
                        self.assertEqual(calls.count(expected), 1)

    def test_ac201_the_parallel_unit_command_has_its_own_key_and_a_failure_is_final(self):
        with mock.patch.object(gate_retry, "PARALLEL", False):
            serial = self.key("test")
            self.assertEqual(dict(check_all.steps(self.repo, "x"))["test"], "make test")
        with mock.patch.object(gate_retry, "PARALLEL", True):
            self.assertNotEqual(serial, self.key("test"))
            self.assertEqual(dict(check_all.steps(self.repo, "x"))["test"], "make -j2 --output-sync=target test")
            self.red.add("test")
            self.assertEqual(self.check(), 1)
            self.assertEqual(self.ran.count("test"), 1)

    def test_a_second_run_runs_the_red_step_only(self):  # AC-201
        self.red = {"clippy"}
        self.assertEqual(self.check(), 1)
        self.assertEqual(self.ran, ["build", *STEPS], "the build first, then every step")
        self.red = set()
        self.assertEqual(self.check(), 0)
        self.assertEqual(self.ran, ["build", "clippy"])
        self.assertIn("skip test: passed on", "\n".join(self.said))
        self.assertEqual(self.check(), 0)
        self.assertEqual(self.ran, [], "passed already: nothing runs")
        self.assertIn("check: passed already on", self.said[-1])
        self.assertEqual(self.check("--force"), 0)
        self.assertEqual(self.ran, ["build", *STEPS])

    def test_docs_that_change_no_verdict_keep_every_pass_but_the_scans(self):  # AC-201
        self.assertEqual(self.check(), 0)
        self.commit("docs/releases/v1.0.0.md")
        self.assertEqual(self.check(), 0)
        self.assertEqual(self.ran, ["security"], "no build either")
        self.commit("README.md")   # the package carries it
        self.assertEqual(self.check(), 0)
        self.assertEqual(self.ran, ["build", *STEPS])

    def test_a_step_sees_only_the_allow_list(self):  # AC-201
        home = str(self.root / "alex")   # in the test's folder: a machine's real /Users/alex may refuse a stat (TERM-576)
        caller = {"PATH": os.environ["PATH"], "HOME": home, "CLAUDECODE": "1", "TM_APP_DIR": "/x", "TM_PORT": "48080",
                  "SSH_AUTH_SOCK": "/agent", "TM_TEST_NO_CLAUDE": "1", "TM_GATE_PASSED": "1", "DOCKER_CONTEXT": "colima"}
        with mock.patch.dict(os.environ, caller, clear=True):
            self.check()
        self.assertEqual(self.envs[0], {"PATH": os.environ["PATH"], "HOME": home, "DOCKER_CONTEXT": "colima", "TM_TIMING": "report"})
        self.assertTrue(all(env == self.envs[0] for env in self.envs))

    def test_a_busy_machine_ends_a_run_before_any_step(self):  # AC-146
        self.busy = "load 31 over 16"
        for by in ("check", "release", "rehearse"):
            self.assertEqual(self.check("--by", by), load_gate.BUSY)
            self.assertEqual(self.ran, [])
        self.assertIn("check: the machine is busy: load 31 over 16 for 15 minutes: nothing ran", self.said)

    def test_a_release_waits_for_a_rehearsals_full_run_and_reuses_its_passes(self):  # AC-146, AC-200
        with load_gate.Turn(self.repo) as nightly:
            self.assertTrue(nightly.take())
            nightly.hold_as("rehearse 4f2a91c07")
            ended = []

            def take(turn, wait=False):
                if wait and not ended:   # the nightly ends, its passes kept
                    gate_record.keep(self.repo, check_all.tree_id(self.repo), {})
                    for step in STEPS:
                        gate_record.keep(self.repo, self.key(step), {}, step)
                    ended.append(True)
                return bool(ended)
            with mock.patch.object(load_gate.Turn, "take", take):
                self.assertEqual(check_all.main(["--by", "release"]), 0)
        self.assertIn("release: rehearse 4f2a91c07's full run holds the turn: waiting for its end, its passes reused", self.said)
        self.assertEqual(self.ran, [], "every step passed in the nightly's run")

    def test_a_red_build_runs_no_step(self):  # AC-201
        self.red = {"build"}
        self.assertEqual(self.check(), 1)
        self.assertEqual(self.ran, ["build"])
        self.assertEqual(gate_record.read(self.repo, "gate")[-1]["steps"], {"build": {"result": "fail", "seconds": 3}})

    def test_passed_and_dockers_skip(self):  # AC-146, AC-201
        self.assertEqual(self.check("--passed"), 1)
        self.lines["docker"] = []
        self.check()
        self.assertEqual(self.check("--passed"), 0)
        ident = check_all.tree_id(self.repo)
        gate_record.keep(self.repo, ident, {"skip": "Docker does not answer"})
        with mock.patch.object(check_all, "docker_can_run", return_value=False):
            self.assertEqual(self.check("--passed"), 0, "a pass without Docker counts while Docker cannot run")
        with mock.patch.object(check_all, "docker_can_run", return_value=True):
            self.assertEqual(self.check("--passed"), 1, "Docker answers now: its step has to run")

    def test_a_rehearsal_runs_every_step_and_a_release_reuses_only_young_passes(self):  # AC-201, AC-202
        self.check()
        self.assertEqual(self.check("--by", "rehearse"), 0)
        self.assertEqual(self.ran, ["build", *STEPS])
        ident = check_all.tree_id(self.repo)
        for mark in [*gate_record.marks(self.repo, ident), *(m for step in STEPS for m in gate_record.marks(self.repo, self.key(step), step))]:
            mark.write_text(json.dumps({"at": "2026-01-01 00:00"}))
        self.assertEqual(self.check(), 0)
        self.assertEqual(self.ran, [], "by hand an old pass counts")
        self.assertEqual(self.check("--by", "release"), 0)
        self.assertEqual(self.ran, ["build", *STEPS], "never for a release")

    def test_the_page_step_runs_on_a_mac_only(self):  # AC-201
        self.assertNotIn("page", STEPS, "e2e_all.mjs measures a Mac's browsers")
        self.assertEqual(MAC, [*STEPS[:-1], "page", "security"], "on a Mac, before the scan")
        self.on_mac()
        self.assertEqual(self.check(), 0)
        self.assertEqual(self.ran, ["build", *MAC])

    def test_a_flaky_page_check_passes_on_its_retry_after_every_first_run(self):  # AC-201
        self.on_mac()
        self.again = {"page"}
        self.red = {"clippy"}
        self.lines["page"] = ["FAIL [webkit] a check", "red checks: webBoardPanel"]
        self.assertEqual(self.check(), 1, "clippy stays red")
        self.assertEqual(self.ran, ["build", *MAC, "page"], "the retry after every first run, beside a red step")
        self.assertIn("ok   page (6 s) on its retry", self.said)
        self.assertIn("PASSED ONLY ON RETRY, the first run red: page webBoardPanel", "\n".join(self.said))
        ident = check_all.tree_id(self.repo)
        self.assertEqual(gate_record.passed(self.repo, self.key("page"), "page")["retried"], ["page webBoardPanel"])
        self.red = set()
        self.check()
        self.assertEqual(gate_record.passed(self.repo, ident)["retried"], ["page webBoardPanel"], "the release names it")

    def test_each_e2e_script_is_a_step_and_a_helper_is_none(self):  # AC-201, AC-104
        self.commit("scripts/e2e_core.py", 'if __name__ == "__main__":\n    pass\n')
        self.commit("scripts/e2e_ws.py", "def check():\n    pass\n")
        self.commit("scripts/e2e_remote_sshd.py", 'if __name__ == "__main__":\n    pass\n')
        names = [name for name, _ in check_all.steps(self.repo, "x")]
        self.assertIn("e2e_core", names)
        self.assertNotIn("e2e_ws", names)
        self.assertNotIn("e2e_remote_sshd", names, "Docker's own step runs it")

    def test_a_timing_line_is_kept_with_the_step(self):  # AC-201
        self.commit("scripts/e2e_hooks.py", 'if __name__ == "__main__":\n    pass\n')
        self.lines["e2e_hooks"] = ["TIMING over budget (judged on a quiet machine): AC-39 a hook (median): 62 ms, budget 50 ms"]
        self.check()
        ident = check_all.tree_id(self.repo)
        self.assertEqual(len(gate_record.passed(self.repo, self.key("e2e_hooks"), "e2e_hooks")["timing"]), 1)
        self.assertEqual(len(gate_record.passed(self.repo, ident)["timing"]), 1, "the whole run's pass says it too")

    def test_each_run_leaves_a_line_in_the_record(self):  # AC-201
        self.red = {"live-webkit"}
        self.check("--by", "release")
        entry = gate_record.read(self.repo, "gate")[-1]
        self.assertEqual((entry["by"], entry["result"], entry["commit"]), ("release", "fail", self.head))
        self.assertEqual(entry["steps"]["live-webkit"]["result"], "fail")
        self.assertEqual(entry["steps"]["live-webkit"]["cause"], "failed twice", "live retried, red again")
        self.assertEqual(entry["steps"]["live-webkit"]["key"], self.key("live-webkit"))
        self.assertEqual(self.ran.count("live-webkit"), 2)
        self.assertEqual(self.ran.count("live-chromium"), 1, "the other browser's step is its own")

    def test_a_change_to_one_steps_test_runs_that_step_alone(self):  # AC-201
        self.commit("scripts/e2e_ws.py", "def check():\n    pass\n")
        self.commit("scripts/e2e_core.py", 'import e2e_ws\nif __name__ == "__main__":\n    pass\n')
        self.commit("scripts/e2e_hooks.py", 'if __name__ == "__main__":\n    pass  # e2e_ws.py, a word in a comment\n')
        self.assertEqual(self.check(), 0)
        self.commit("scripts/e2e_core.py", 'import e2e_ws\nif __name__ == "__main__":\n    print("more")\n')
        self.assertEqual(self.check(), 0)
        self.assertEqual(self.ran, ["build", "test", "e2e_core", "security"], "make test and the scan read every file")
        self.commit("scripts/e2e_ws.py", "def check():\n    return 1\n")
        self.assertEqual(self.check(), 0)
        self.assertEqual(self.ran, ["build", "test", "e2e_core", "security"], "its helper by import; not e2e_hooks, whose comment names it")
        self.commit("web/static/app.js", "x\n")
        self.assertEqual(self.check(), 0)
        self.assertEqual(self.ran, ["build", *(n for n, _ in check_all.steps(self.repo, "x"))], "a file of the product counts for every step")

    def test_other_tools_run_every_step_again_but_the_scan(self):  # AC-201
        self.assertEqual(self.check(), 0)
        self.commit("docs/x.md")
        self.tools = "tmux 3.6 | node v22"
        self.assertEqual(self.check(), 0)
        self.assertEqual(self.ran, ["build", *STEPS])
        self.tools = "tmux 3.5a | node v22"
        self.commit("docs/y.md")
        self.assertEqual(self.check(), 0)
        self.assertEqual(self.ran, ["security"], "the first tools' passes still count")

    def test_a_forced_run_red_where_a_pass_counted_says_its_key_may_miss_an_input(self):  # AC-201, AC-202
        self.assertEqual(self.check(), 0)
        self.red = {"clippy"}
        self.assertEqual(self.check("--by", "rehearse"), 1)
        self.assertIn(f"STALE KEY? clippy is red on key {self.key('clippy')}", "\n".join(self.said))
        self.assertTrue(gate_record.read(self.repo, "gate")[-1]["steps"]["clippy"]["stale"])
        self.assertIsNone(gate_record.passed(self.repo, self.key("clippy"), "clippy"), "the red forgets the pass")


class Budget(unittest.TestCase):
    def test_in_budget_under_the_full_runs_load(self):  # AC-201
        from e2e_ws import in_budget
        with mock.patch.dict(os.environ, {"TM_TIMING": "report"}), mock.patch("builtins.print") as said:
            self.assertTrue(in_budget("AC-39 a hook", 0.062, 0.05))
            self.assertFalse(in_budget("AC-39 a hook", 0.25, 0.05), "five budgets: a hang")
            self.assertFalse(in_budget("AC-39 a hook", None, 0.05))
        self.assertIn("TIMING over budget (judged on a quiet machine): AC-39 a hook: 62 ms, budget 50 ms", said.call_args_list[0].args[0])
        with mock.patch.dict(os.environ, {}, clear=True):
            self.assertFalse(in_budget("AC-39 a hook", 0.062, 0.05), "judged anywhere else")
            self.assertTrue(in_budget("AC-39 a hook", 0.04, 0.05))


if __name__ == "__main__":
    unittest.main()
