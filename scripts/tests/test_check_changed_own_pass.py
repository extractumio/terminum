# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A Verify tree keeping its task commit's pass, checking again only what the merge changed with it, or saying why
not (spec AC-198); on real repositories, nothing run."""
from contextlib import redirect_stdout
import importlib.util
import io
import subprocess
from pathlib import Path
import tempfile
import unittest
from unittest import mock

SPEC = importlib.util.spec_from_file_location("check_changed", Path(__file__).resolve().parents[1] / "check_changed.py")
check_changed = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check_changed)
from testrun import short_tmp
from test_land import git

GIT = check_changed.git   # whose folder is the repository's own unless a test says the task's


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

    def resolved(self, text, also=None, name="a.txt"):
        """A target that changed what the task changed in `name`, merged by hand as an agent does: `name` left as
        `text`, and `also` (name, text) edited in the same merge commit. The target's commit."""
        check_changed.keep_pass(check_changed.tree_id(self.task), self.task)
        self.write(self.main, name, "target\n2\n3\n4\n5\n")
        base = self.commit(self.main, f"target: the task's {name}")
        # a conflict: exit 1; the identity as git() gives it, since a runner with none set refuses the merge at once
        merge = subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.com", "merge", "-q", "--no-edit", base],
                               cwd=self.task, capture_output=True, text=True)
        self.assertEqual(merge.returncode, 1, merge.stderr)
        self.write(self.task, name, text)
        if also:
            self.write(self.task, *also)
        self.commit(self.task, "merge the target")
        return base

    def later(self):
        """The target moved again in a file of its own, and Prepare merged it: the target's commit."""
        self.write(self.main, "later.txt", "target\n")
        base = self.commit(self.main, "target: later")
        git("merge", "-q", "--no-edit", base, cwd=self.task)
        return base

    def kept(self, base, *files):
        return (f"targeted: own pass on {self.sha[:9]} kept: checked again, what the merge of {base} changed with it: {' '.join(files)}", list(files))

    def test_a_clean_commits_id_is_its_tree(self):  # AC-198
        self.assertEqual(check_changed.tree_id(self.task), git("rev-parse", "HEAD^{tree}", cwd=self.task)[:16])

    def test_an_edit_hidden_by_assume_unchanged_is_content(self):  # AC-104
        clean = check_changed.tree_id(self.task)
        git("update-index", "--assume-unchanged", "b.txt", cwd=self.task)
        self.write(self.task, "b.txt", "edited\n")
        self.assertNotEqual(check_changed.tree_id(self.task), clean)

    def test_the_commits_pass_counts_when_the_target_changed_none_of_its_files(self):  # AC-198
        base = self.merged("b.txt")
        self.assertEqual(check_changed.own_pass(base, self.task), (f"targeted: own pass on {self.sha[:9]} reused: {base} changed none of its files", []))

    def test_no_pass_or_a_pass_with_a_warning_elsewhere_counts_for_nothing(self):  # AC-146, AC-197, AC-198
        self.assertEqual(check_changed.own_pass(self.merged("b.txt", passed=False), self.task),
                         (f"no pass recorded on {self.sha[:9]}", None))
        other = self.task.parent / "other"
        git("worktree", "add", "-q", "--detach", str(other), self.sha, cwd=self.main)
        (other / ".checks").mkdir()
        (other / ".checks" / "retried").write_text("targeted: PASSED ON RETRY page\n")
        check_changed.keep_pass(check_changed.tree_id(other), other)
        self.assertEqual(check_changed.own_pass("HEAD^2", self.task),
                         (f"its pass on {self.sha[:9]} passed only on a retry: that tree's own", None))

    def test_a_file_both_changed_is_checked_again_alone_and_a_changed_check_keeps_nothing(self):  # AC-198
        base = self.merged("a.txt", "1\n2\n3\n4\ntarget\n")   # merged by git, no conflict: still neither side's file
        self.assertEqual(check_changed.own_pass(base, self.task), self.kept(base, "a.txt"))
        git("reset", "-q", "--hard", self.sha, cwd=self.task)
        base = self.merged("scripts/land.py")
        self.assertEqual(check_changed.own_pass(base, self.task), (f"{base} changed the checks since {self.sha[:9]}: scripts/land.py", None))

    def test_a_conflict_an_agent_resolved_is_checked_again_alone(self):  # AC-198
        base = self.resolved("both\n2\n3\n4\n5\n")
        self.assertEqual(check_changed.own_pass(base, self.task), self.kept(base, "a.txt"))

    def test_its_own_change_dropped_in_the_merge_is_checked_again(self):  # AC-198
        base = self.resolved("target\n2\n3\n4\n5\n")   # the target's file as it is: the task's change is gone
        self.assertEqual(check_changed.own_pass(base, self.task), self.kept(base, "a.txt"))

    def test_the_targets_change_dropped_in_the_merge_is_checked_again(self):  # AC-198
        base = self.resolved("task\n2\n3\n4\n5\n")   # the task's file as it passed: the target's change is gone
        self.assertEqual(check_changed.own_pass(base, self.task), self.kept(base, "a.txt"))

    def test_the_targets_own_file_taken_back_in_the_merge_is_checked_again(self):  # AC-198
        check_changed.keep_pass(check_changed.tree_id(self.task), self.task)
        self.write(self.main, "b.txt", "target\n")
        base = self.commit(self.main, "target: its own file")
        git("merge", "-q", "--no-commit", base, cwd=self.task)
        git("checkout", "-q", self.sha, "--", "b.txt", cwd=self.task)
        git("commit", "-qm", "merge the target", cwd=self.task)
        self.assertEqual(check_changed.own_pass(base, self.task), self.kept(base, "b.txt"))

    def test_an_edit_inside_the_merge_is_checked_again_whoevers_file_it_is(self):  # AC-198
        base = self.resolved("both\n2\n3\n4\n5\n", also=("b.txt", "edited in the merge\n"))
        self.assertEqual(check_changed.own_pass(base, self.task), self.kept(base, "a.txt", "b.txt"))

    def test_the_pass_is_found_under_an_agents_merge_and_prepares(self):  # AC-198
        self.resolved("both\n2\n3\n4\n5\n")   # the agent's merge: no pass on it
        base = self.later()
        self.assertEqual(check_changed.own_pass(base, self.task), self.kept(base, "a.txt"))

    def test_a_commit_that_is_no_merge_ends_the_search(self):  # AC-198
        self.resolved("both\n2\n3\n4\n5\n")
        self.write(self.task, "b.txt", "a fix after the merge\n")
        fix = self.commit(self.task, "a fix")
        self.assertEqual(check_changed.own_pass(self.later(), self.task), (f"no pass recorded on {fix[:9]}", None))

    def test_a_warned_pass_under_an_agents_merge_is_named_with_its_commit(self):  # AC-146, AC-197, AC-198
        other = self.task.parent / "other"
        git("worktree", "add", "-q", "--detach", str(other), self.sha, cwd=self.main)
        (other / ".checks").mkdir()
        (other / ".checks" / "retried").write_text("targeted: PASSED ON RETRY page\n")
        check_changed.keep_pass(check_changed.tree_id(other), other)
        self.merged("b.txt", passed=False)   # the agent's merge
        self.assertEqual(check_changed.own_pass(self.later(), self.task),
                         (f"its pass on {self.sha[:9]} passed only on a retry: that tree's own", None))

    def test_no_pass_under_any_merge_names_the_commit_merged_into(self):  # AC-198
        self.merged("b.txt", passed=False)
        agents = git("rev-parse", "HEAD", cwd=self.task)
        self.assertEqual(check_changed.own_pass(self.later(), self.task), (f"no pass recorded on {agents[:9]}", None))

    def test_an_edit_after_the_merge_or_no_merge_reuses_nothing(self):  # AC-198
        base = self.merged("b.txt")
        self.write(self.task, "b.txt", "uncommitted\n")
        self.assertEqual(check_changed.own_pass(base, self.task), (f"no pass on this content, and HEAD is no clean merge of {base}", None),
                         "uncommitted: not the merge alone")
        git("checkout", "-q", "--", "b.txt", cwd=self.task)
        git("reset", "-q", "--hard", self.sha, cwd=self.task)
        self.assertIsNone(check_changed.own_pass(base, self.task)[1], "no merge of the target")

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
        self.assertEqual(check_changed.own_pass(base, self.task), (f"its pass on {self.sha[:9]} skipped timed checks: that tree's own", None))

    def test_many_files_changed_are_named_three_and_counted(self):  # AC-198
        checks = ["scripts/check_docs.py", "scripts/check_slots.py", "scripts/check_step.py"]
        for name in checks:
            self.write(self.main, name, "target\n")
        base = self.merged("scripts/land.py")
        self.assertEqual(check_changed.own_pass(base, self.task)[0],
                         f"{base} changed the checks since {self.sha[:9]}: {' '.join(checks)} and 1 more")

    def checks(self, base, whole=("docs/x.md",), force=False):
        """The checks run in the task's tree, its whole change said to be `whole`: (the steps run, what they said, the
        mocks of the pass kept and of the cases read)."""
        in_task = lambda *args, cwd=self.task, **more: GIT(*args, cwd=cwd, **more)  # noqa: E731
        with mock.patch.object(check_changed, "REPO", self.task), mock.patch.object(check_changed, "run", return_value=[]) as ran, \
                mock.patch.object(check_changed, "keep_pass") as kept, mock.patch.object(check_changed, "say_failed"), \
                mock.patch.object(check_changed, "git", in_task), \
                mock.patch.object(check_changed, "changed_files", return_value=(list(whole), base)), \
                mock.patch.object(check_changed, "touched_cases", return_value=set()) as cases, redirect_stdout(io.StringIO()) as said:
            self.assertEqual(check_changed.main(["--base", base, *(["--force"] if force else [])]), 0)
        return [name for name, _ in ran.call_args[0][0]], said.getvalue(), kept, cases

    def test_the_checks_say_why_no_pass_was_reused(self):  # AC-198
        base = self.merged("scripts/land.py")
        ran, said, _, _ = self.checks(base)
        self.assertIn(f"targeted: no pass reused: {base} changed the checks since {self.sha[:9]}: scripts/land.py\n", said)
        self.assertEqual(ran, ["security", "docs"], "the whole change's plan")

    def test_the_checks_run_only_what_the_merge_changed_with_the_commit(self):  # AC-198
        self.write(self.task, "docs/x.md", "the task's\n")
        self.write(self.task, "terminumd/src/pay.rs", "// the task's\n")
        self.sha = self.commit(self.task, "the task: a doc and code")
        base = self.resolved("both\n", name="docs/x.md")
        ran, said, kept, cases = self.checks(base, whole=("docs/x.md", "terminumd/src/pay.rs"))
        self.assertIn(f"targeted: own pass on {self.sha[:9]} kept: checked again, what the merge of {base} changed with it: docs/x.md\n", said)
        self.assertEqual(ran, ["security", "docs"], "the doc both changed: no step of the code that passed")
        ran, _, _, _ = self.checks(base, whole=("docs/x.md", "terminumd/src/pay.rs"), force=True)
        self.assertIn("cargo", ran, "the whole change's plan, which --force runs")
        kept.assert_called_once()   # the merged content passed: the next merge keeps it in turn
        cases.assert_called_once()   # the whole change's, for its plan; a doc checked again names none

    def test_code_checked_again_brings_the_cases_of_its_own_lines_alone(self):  # AC-198
        base = self.merged("a.txt", "1\n2\n3\n4\ntarget\n")
        ran, _, _, cases = self.checks(base)
        self.assertEqual(ran, ["security"], "a.txt alone: no docs step for a doc that passed")
        cases.assert_called_with(["a.txt"], base, only=["a.txt"])


if __name__ == "__main__":
    unittest.main()
