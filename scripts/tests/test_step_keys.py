# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""scripts/step_keys.py (spec AC-201): which files and tools a full-run step's pass key covers; on real repositories in
a temporary folder."""
from pathlib import Path
import sys
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import step_keys  # noqa: E402
from test_gate_record import Repo  # noqa: E402

LIVE = ("live-webkit", "node web/test/e2e_live.mjs webkit")
CORE = ("e2e_core", "python3 scripts/e2e_core.py")
STEPS = [LIVE, CORE, ("clippy", "cd terminumd && cargo clippy"), ("test", "make test"), ("security", "bash scripts/security_check.sh"),
         ("mac", None)]


class Keys(Repo, unittest.TestCase):
    def setUp(self):
        self.make_repo()
        self.commit("web/test/e2e_live.mjs", 'import { liveMain } from "./e2e_livemain.mjs";\n// e2e_old.mjs, gone\n')
        self.commit("web/test/e2e_livemain.mjs", 'export const liveMain = new URL("./frames-60.json", import.meta.url);\n')
        self.commit("web/test/frames-60.json", "[]\n")
        self.commit("web/test/e2e_old.mjs", "x\n")
        self.commit("web/test/outparse.test.mjs", "x\n")
        self.commit("scripts/e2e_ws.py", '"""Helpers; scripts/e2e_old.py was here."""\nRUN = "scripts/runner.py"\n')
        self.commit("scripts/runner.py", 'import subprocess\nsubprocess.run(["python3", "scripts/e2e_spawned.py"])\n')
        self.commit("scripts/e2e_spawned.py", "x = 1\n")
        self.commit("scripts/e2e_core.py", 'import e2e_ws\nif __name__ == "__main__":\n    pass\n')
        self.commit("web/static/app.js", "x\n")
        patch = mock.patch.object(step_keys, "fingerprint", lambda root, env=None: self.tools)
        patch.start()
        self.addCleanup(patch.stop)
        self.tools = "tmux 3.5a"

    def test_ac302_workloads_follow_helpers_and_commands_but_survive_product_edits(self):
        def read():
            return step_keys.workloads(self.repo, [LIVE, CORE])
        old = read()
        self.commit("web/static/app.js", "changed()\n")
        self.assertEqual(old, read())
        self.commit("scripts/e2e_ws.py", "changed()\n")
        self.assertNotEqual(old[CORE[0]], read()[CORE[0]])
        self.assertEqual(old[LIVE[0]], read()[LIVE[0]])
        self.assertNotEqual(old[LIVE[0]], step_keys.workloads(self.repo, [(LIVE[0], LIVE[1] + " wide")])[LIVE[0]])

    def test_ac302_board_workload_tracks_the_selected_suites_and_common_harness(self):
        step = ("live-boards-webkit", LIVE[1] + " boards")
        self.commit("web/test/e2e_live.mjs", 'import "./e2e_liveboards.mjs"; import "./e2e_livepaste.mjs"; import "./check.mjs";')
        self.commit("web/test/e2e_liveboards.mjs", 'import "./e2e_livemain.mjs";')
        self.commit("web/test/check.mjs", "a")
        self.commit("web/test/e2e_livepaste.mjs", "a")

        def measure():
            return step_keys.workloads(self.repo, [step])

        old, before = measure(), step_keys.keys(self.repo, [step])
        self.commit("web/test/e2e_livepaste.mjs", "b")
        self.assertEqual(old, measure())
        self.assertNotEqual(before, step_keys.keys(self.repo, [step]))
        self.commit("web/test/e2e_livemain.mjs", "b")
        self.assertNotEqual(old, measure())
        current = measure()
        self.commit("web/test/check.mjs", "b")
        self.assertNotEqual(current, measure())

    def test_ac315_mac_workload_tracks_the_runner_and_suite(self):
        def read(tools="tools"):
            return step_keys.mac_workload(self.repo, tools)
        before = read()
        self.commit("web/static/app.js", "changed()\n")
        self.assertEqual(before, read())
        self.assertNotEqual(before, read("other tools"))
        self.commit("ui/package.json", '{"scripts":{"test":"node test.mjs"}}')
        self.assertNotEqual(before, read())
        before = read()
        self.commit("scripts/ci_mac_checks.sh", "make test\n")
        self.assertNotEqual(before, read())

    def test_ac302_inline_test_workload_ignores_the_function_under_test(self):
        def read():
            return step_keys.workloads(self.repo, [("test", "make test")])["test"]
        path = "terminumd/src/module.rs"
        suite = "#[cfg(test)]\nmod tests { #[test] fn checks() {} }\n"
        self.commit(path, "fn f() {}\n" + suite)
        old = read()
        self.commit(path, "fn f() -> bool { true }\n" + suite)
        self.assertEqual(old, read())
        self.commit(path, "fn f() {}\n" + suite.replace("checks", "another"))
        self.assertNotEqual(old, read())

    def keys(self):
        return step_keys.keys(self.repo, STEPS)

    def changed_by(self, path, text="changed\n"):
        before = self.keys()
        self.commit(path, text)
        after = self.keys()
        return sorted(name for name in before if before[name] != after[name])

    def test_a_steps_test_files_are_those_its_code_names(self):  # AC-201
        reads = step_keys.Reads(self.repo, step_keys.files(self.repo))
        self.assertEqual(sorted(reads.tests_of(LIVE[1])), ["web/test/e2e_live.mjs", "web/test/e2e_livemain.mjs", "web/test/frames-60.json"],
                         "by its import, a fixture by its name; a comment's name is no read")
        self.assertEqual(sorted(reads.tests_of(CORE[1])), ["scripts/e2e_core.py", "scripts/e2e_spawned.py", "scripts/e2e_ws.py"],
                         "its helper by import, a script its helper names, and what that one starts; no docstring's name")

    def test_a_test_file_changes_only_the_keys_of_steps_that_read_it(self):  # AC-201
        self.assertEqual(self.changed_by("web/test/frames-60.json"), ["live-webkit", "mac", "security", "test"])
        self.assertEqual(self.changed_by("web/test/e2e_livemain.mjs"), ["live-webkit", "mac", "security", "test"])
        self.assertEqual(self.changed_by("scripts/e2e_spawned.py"), ["e2e_core", "mac", "security", "test"])
        self.assertEqual(self.changed_by("web/test/e2e_old.mjs"), ["mac", "security", "test"],
                         "no step's code names it; make test's unit tests read every test file by glob")

    def test_a_product_file_changes_every_key(self):  # AC-201
        self.assertEqual(self.changed_by("web/static/app.js"), sorted(n for n, _ in STEPS))
        self.assertEqual(self.changed_by("scripts/runner.py"), sorted(n for n, _ in STEPS), "a script that is no test counts for all")

    def test_docs_change_the_scans_key_alone(self):  # AC-201
        self.assertEqual(self.changed_by("docs/RELEASING.md"), ["security"])
        self.assertEqual(self.changed_by("README.md"), sorted(n for n, _ in STEPS), "the package carries it")
        self.assertEqual(self.changed_by(".claude/skills/x/SKILL.md"), sorted(n for n, _ in STEPS))
        self.assertEqual(self.changed_by("terminumd/assets/skills/x/SKILL.md"), sorted(n for n, _ in STEPS),
                         "Markdown below the top is no doc: terminumd builds one in")

    def test_other_tools_change_this_machines_keys(self):  # AC-201
        before = self.keys()
        self.tools = "tmux 3.6"
        after = self.keys()
        self.assertEqual(sorted(n for n in before if before[n] != after[n]), ["clippy", "e2e_core", "live-webkit", "test"],
                         "not the scan's, nor the Mac runner's: its tools are its own")

    def test_an_uncommitted_file_counts(self):  # AC-201
        before = self.keys()
        (self.repo / "web" / "test" / "e2e_livemain.mjs").write_text("edited, not committed\n")
        self.assertNotEqual(self.keys()["live-webkit"], before["live-webkit"])

    def test_code_of_drops_comments_and_docstrings(self):  # AC-201
        modules, text = step_keys.code_of("x.py", '"""Names e2e_a.py."""\nimport e2e_b\nfrom e2e_c import y\n# e2e_d.py\nZ = "e2e_e.py"\n')
        self.assertEqual((modules, "e2e_a" in text, "e2e_d" in text, "e2e_e.py" in text), ({"e2e_b", "e2e_c"}, False, False, True))
        _, text = step_keys.code_of("x.mjs", '// a.mjs\n/* b.mjs\n */\nimport x from "./c.mjs"; // d.mjs\n')
        self.assertEqual(("a.mjs" in text, "b.mjs" in text, "c.mjs" in text), (False, False, True))
        self.assertEqual(step_keys.code_of("x.py", "def (:\n e2e_f.py")[1], "def (:\n e2e_f.py", "unparsable: its whole text")


if __name__ == "__main__":
    unittest.main()
