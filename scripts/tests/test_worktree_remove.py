# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""scripts/worktree.py's remove: what it keeps, deletes and refuses, against a throwaway origin and primary."""
from pathlib import Path
import subprocess
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_worktree import commit, Repo, sh, worktree  # noqa: E402


class Remove(Repo):
    def test_remove_keeps_work_and_never_touches_the_primarys_files(self):
        path, _ = worktree.add("gone", cwd=self.primary)
        (path / "new.txt").write_text("unsaved")
        with self.assertRaisesRegex(worktree.Refused, "uncommitted"):
            worktree.remove("gone", cwd=self.primary)
        commit(path, "new.txt", "work")
        lines = worktree.remove("gone", cwd=self.primary)
        self.assertFalse(path.exists())
        self.assertIn("kept branch feat/gone: 1 commits", "\n".join(lines))
        self.assertEqual((self.primary / ".toolchain/bin/zig").read_text(), "zig")
        self.assertEqual((self.primary / "local.mk").read_text(), "TM_CODESIGN_IDENTITY=x\n")
        self.assertEqual((self.primary / "ui/node_modules/pkg/index.js").read_text(), "module")

    def test_remove_deletes_a_merged_branch_and_discard_drops_changes(self):
        path, _ = worktree.add("done", cwd=self.primary)
        (path / "scratch.txt").write_text("throwaway")
        lines = worktree.remove(str(path), discard=True, cwd=self.primary)
        self.assertFalse(path.exists())
        self.assertIn("deleted branch feat/done", "\n".join(lines))
        self.assertNotIn("feat/done", sh(self.primary, "git", "branch"))

    def test_remove_refuses_ignored_files_that_are_not_build_output(self):
        path, _ = worktree.add("notes", cwd=self.primary)
        (path / "ui/node_modules").mkdir(parents=True, exist_ok=True)
        (path / ".ruff_cache/0.15.5").mkdir(parents=True)   # ruff's own cache: ignored by its own .gitignore, rebuilt
        (path / ".ruff_cache/.gitignore").write_text("*\n")
        (path / "local.mk").unlink()
        (path / "local.mk").write_text("the tree's own settings")
        with self.assertRaisesRegex(worktree.Refused, "ignored files that are not build output:\nlocal.mk"):
            worktree.remove("notes", cwd=self.primary)
        (path / "local.mk").unlink()
        worktree.remove("notes", cwd=self.primary)
        self.assertFalse(path.exists())

    def test_remove_refuses_commits_on_a_detached_head(self):
        path, _ = worktree.add("loose", cwd=self.primary)
        sh(path, "git", "switch", "-q", "--detach")
        commit(path, "loose.txt")
        with self.assertRaisesRegex(worktree.Refused, "detached HEAD"):
            worktree.remove("loose", cwd=self.primary)
        self.assertIn("detached", "\n".join(worktree.listing(self.primary)))
        worktree.remove("loose", discard=True, cwd=self.primary)
        self.assertFalse(path.exists())

    def test_remove_refuses_while_a_process_works_in_the_tree(self):
        path, _ = worktree.add("busy", cwd=self.primary)
        sleeper = subprocess.Popen(["sleep", "30"], cwd=path)
        try:
            with self.assertRaisesRegex(worktree.Refused, f"{sleeper.pid} sleep"):
                worktree.remove("busy", cwd=self.primary)
            self.assertTrue(path.exists())
        finally:
            sleeper.kill()
            sleeper.wait()
        worktree.remove("busy", cwd=self.primary)
        self.assertFalse(path.exists())

    def test_remove_refuses_the_primary_and_strangers(self):
        with self.assertRaisesRegex(worktree.Refused, "primary"):
            worktree.remove(str(self.primary), cwd=self.primary)
        with self.assertRaisesRegex(worktree.Refused, "no worktree"):
            worktree.remove("nothing", cwd=self.primary)


if __name__ == "__main__":
    unittest.main()
