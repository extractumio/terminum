# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A Verify tree reusing its task commit's pass, or saying why not (spec AC-198); on real repositories, nothing run."""
from contextlib import redirect_stdout
import importlib.util
import io
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

SPEC = importlib.util.spec_from_file_location("check_changed", Path(__file__).resolve().parents[1] / "check_changed.py")
check_changed = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check_changed)
from testrun import short_tmp
from test_land import git


class OwnPass(unittest.TestCase):
    """A tree that merged the target into the commit it checks: terminumd's Verify after Prepare (AC-198)."""
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(dir=short_tmp())
        self.addCleanup(tmp.cleanup)
        self.main, self.task = Path(tmp.name) / "main", Path(tmp.name) / "task"
        self.main.mkdir()
        git("init", "-q", cwd=self.main)
        self.write(self.main, ".gitignore", ".checks/\n")   # as the repository's: a run's notes are no content
        self.write(self.main, "a.txt", "1\n2\n3\n4\n5\n")
        self.write(self.main, "b.txt", "one\n")
        self.write(self.main, "scripts/land.py", "one\n")
        self.commit(self.main, "one")
        git("worktree", "add", "-q", "--detach", str(self.task), "HEAD", cwd=self.main)
        self.write(self.task, "a.txt", "task\n2\n3\n4\n5\n")
        self.sha = self.commit(self.task, "the task")

    def write(self, root, name, text):
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_text(text)

    def commit(self, root, message):
        git("add", "-A", cwd=root)
        git("commit", "-qm", message, cwd=root)
        return git("rev-parse", "HEAD", cwd=root)

    def merged(self, name, text="target\n", passed=True):
        """The task's commit, its pass kept (or not), merged with a target that changed `name`: the target's commit."""
        if passed:
            check_changed.keep_pass(check_changed.tree_id(self.task), self.task)
        self.write(self.main, name, text)
        base = self.commit(self.main, f"target: {name}")
        git("merge", "-q", "--no-edit", base, cwd=self.task)
        return base

    def test_a_clean_commits_id_is_its_tree(self):  # AC-198
        self.assertEqual(check_changed.tree_id(self.task), git("rev-parse", "HEAD^{tree}", cwd=self.task)[:16])

    def test_an_edit_hidden_by_assume_unchanged_is_content(self):  # AC-104
        clean = check_changed.tree_id(self.task)
        git("update-index", "--assume-unchanged", "b.txt", cwd=self.task)
        self.write(self.task, "b.txt", "edited\n")
        self.assertNotEqual(check_changed.tree_id(self.task), clean)

    def test_the_commits_pass_counts_when_the_target_changed_none_of_its_files(self):  # AC-198
        base = self.merged("b.txt")
        self.assertEqual(check_changed.own_pass(base, self.task), (True, f"targeted: own pass on {self.sha[:9]} reused: {base} changed none of its files"))

    def test_no_pass_or_a_pass_with_a_warning_elsewhere_counts_for_nothing(self):  # AC-146, AC-197, AC-198
        self.assertEqual(check_changed.own_pass(self.merged("b.txt", passed=False), self.task),
                         (False, f"no pass recorded on {self.sha[:9]}"))
        other = self.task.parent / "other"
        git("worktree", "add", "-q", "--detach", str(other), self.sha, cwd=self.main)
        (other / ".checks").mkdir()
        (other / ".checks" / "retried").write_text("targeted: PASSED ON RETRY page\n")
        check_changed.keep_pass(check_changed.tree_id(other), other)
        self.assertEqual(check_changed.own_pass("HEAD^2", self.task),
                         (False, f"its pass on {self.sha[:9]} passed only on a retry: that tree's own"))

    def test_the_target_changing_one_of_its_files_or_a_check_runs_them_again(self):  # AC-198
        base = self.merged("a.txt", "1\n2\n3\n4\ntarget\n")
        self.assertEqual(check_changed.own_pass(base, self.task), (False, f"{base} changed its files since {self.sha[:9]}: a.txt"))
        git("reset", "-q", "--hard", self.sha, cwd=self.task)
        base = self.merged("scripts/land.py")
        self.assertEqual(check_changed.own_pass(base, self.task), (False, f"{base} changed the checks since {self.sha[:9]}: scripts/land.py"))

    def test_an_edit_after_the_merge_or_no_merge_reuses_nothing(self):  # AC-198
        base = self.merged("b.txt")
        self.write(self.task, "b.txt", "uncommitted\n")
        self.assertEqual(check_changed.own_pass(base, self.task), (False, f"no pass on this content, and HEAD is no clean merge of {base}"),
                         "uncommitted: not the merge alone")
        git("checkout", "-q", "--", "b.txt", cwd=self.task)
        git("reset", "-q", "--hard", self.sha, cwd=self.task)
        self.assertFalse(check_changed.own_pass(base, self.task)[0], "no merge of the target")

    def test_the_checks_say_the_reuse_and_run_nothing(self):  # AC-198
        base = self.merged("b.txt")
        def main(argv, run):
            with mock.patch.object(check_changed, "REPO", self.task), mock.patch.object(check_changed, "run", run), \
                    mock.patch.object(check_changed, "tree_id", return_value="merged0content00"), \
                    mock.patch.object(check_changed, "changed_files", return_value=(["docs/x.md"], base)), \
                    mock.patch.object(check_changed, "touched_cases", return_value=set()), redirect_stdout(io.StringIO()) as said:
                return check_changed.main(["--base", base, *argv]), said.getvalue()
        code, said = main([], mock.Mock(side_effect=AssertionError("ran")))
        self.assertEqual(code, 0)
        self.assertIn(f"targeted: own pass on {self.sha[:9]} reused", said)
        ran = mock.Mock(return_value=[])
        self.assertEqual(main(["--force"], ran)[0], 0)
        ran.assert_called_once()

    def test_a_pass_that_skipped_timed_checks_is_named_as_why(self):  # AC-146, AC-198
        other = self.task.parent / "other"   # the task's own tree; self.task stands for the Verify tree
        git("worktree", "add", "-q", "--detach", str(other), self.sha, cwd=self.main)
        (other / ".checks").mkdir()
        (other / ".checks" / "skipped").write_text("targeted: SKIPPED timed checks, the machine busy: critical\n")
        check_changed.keep_pass(check_changed.tree_id(other), other)
        base = self.merged("b.txt", passed=False)
        self.assertEqual(check_changed.own_pass(base, self.task), (False, f"its pass on {self.sha[:9]} skipped timed checks: that tree's own"))

    def test_many_files_changed_are_named_three_and_counted(self):  # AC-198
        checks = ["scripts/check_docs.py", "scripts/check_slots.py", "scripts/check_step.py"]
        for name in checks:
            self.write(self.main, name, "target\n")
        base = self.merged("scripts/land.py")
        self.assertEqual(check_changed.own_pass(base, self.task)[1],
                         f"{base} changed the checks since {self.sha[:9]}: {' '.join(checks)} and 1 more")

    def test_the_checks_say_why_no_pass_was_reused(self):  # AC-198
        base = self.merged("a.txt", "1\n2\n3\n4\ntarget\n")
        with mock.patch.object(check_changed, "REPO", self.task), mock.patch.object(check_changed, "run", return_value=[]), \
                mock.patch.object(check_changed, "keep_pass"), \
                mock.patch.object(check_changed, "changed_files", return_value=(["docs/x.md"], base)), \
                mock.patch.object(check_changed, "touched_cases", return_value=set()), redirect_stdout(io.StringIO()) as said:
            self.assertEqual(check_changed.main(["--base", base]), 0)
        self.assertIn(f"targeted: no pass reused: {base} changed its files since {self.sha[:9]}: a.txt\n", said.getvalue())


if __name__ == "__main__":
    unittest.main()
