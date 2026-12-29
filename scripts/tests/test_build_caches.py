# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""scripts/build_caches.py (spec AC-206): terminumd/target on a disk of its own, against a throwaway repository."""
import os
from pathlib import Path
import shutil
import sys
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import build_caches  # noqa: E402
import target_bound  # noqa: E402
import tree_builds  # noqa: E402
import worktree  # noqa: E402
from test_worktree import Repo, commit, sh  # noqa: E402


class Caches(Repo):
    def setUp(self):
        super().setUp()
        commit(self.primary, "terminumd/Cargo.toml")
        sh(self.primary, "git", "push", "-q", "origin", "main")
        self.caches = Path(self.tmp.name).resolve() / "caches"
        self.name(self.caches)

    def name(self, folder):
        sh(self.primary, "git", "config", build_caches.KEY, str(folder))

    def cache(self, slug):
        return self.caches / ".worktrees" / slug / "terminumd/target"

    def test_a_new_trees_builds_go_there_and_git_sees_nothing(self):  # AC-206
        with mock.patch.object(tree_builds, "CLONE", ["cp", "-R"]):   # any disk
            path, lines = worktree.add("billing", cwd=self.primary)
        target = path / "terminumd/target"
        self.assertEqual(Path(os.readlink(target)), self.cache("billing"))
        self.assertIn(f"terminumd/target: kept in {self.cache('billing')}", "\n".join(lines))
        self.assertEqual((self.cache("billing") / "debug/deps/libdep.rlib").read_text(), "dep", "the primary's builds cloned")
        self.assertEqual(sh(path, "git", "status", "--porcelain"), "", "a link is no change, whatever the branch's .gitignore says")
        self.assertEqual(worktree.kept_files(path), [])
        self.assertIsNone(build_caches.place(path, self.primary), "nothing to do again")

    def test_no_clone_leaves_an_empty_cache_for_cargo(self):  # AC-206
        with mock.patch.object(tree_builds, "CLONE", ["false"]):   # the primary's target on another disk
            path, lines = worktree.add("billing", cwd=self.primary)
        self.assertIn("no clone on this disk; cargo builds it", "\n".join(lines))
        self.assertTrue((path / "terminumd/target").is_dir())
        self.assertEqual(list(self.cache("billing").iterdir()), [])

    def test_a_target_a_checkout_has_stays_until_it_is_removed(self):  # AC-206
        said = []
        target_bound.keep(self.primary, said.append)
        self.assertFalse((self.primary / "terminumd/target").is_symlink())
        self.assertRegex(said[0], f"^target: stays on this disk; delete it while nothing builds or runs there.*{self.caches}$")
        shutil.rmtree(self.primary / "terminumd/target")
        target_bound.keep(self.primary, said.append)
        self.assertEqual(Path(os.readlink(self.primary / "terminumd/target")), self.caches / "terminumd/target")
        self.assertIn(f"target: kept in {self.caches / 'terminumd/target'}", said)

    def test_a_tree_that_goes_takes_its_cache(self):  # AC-206
        for slug in ("removed", "by-hand", "stays"):
            path, _ = worktree.add(slug, cwd=self.primary)
            (path / "terminumd/target/debug").mkdir(exist_ok=True)
        lines = worktree.remove("removed", cwd=self.primary)
        self.assertIn(f"removed the build cache {self.caches / '.worktrees/removed'}: its tree is gone", lines)
        sh(self.primary, "git", "worktree", "remove", "--force", ".worktrees/by-hand")
        worktree.sweep(self.primary)
        self.assertEqual([p.name for p in (self.caches / ".worktrees").iterdir()], ["stays"])

    def test_a_cache_that_is_gone_is_made_again(self):  # AC-206
        path, _ = worktree.add("billing", cwd=self.primary)
        target = path / "terminumd/target"
        for again in (worktree.link, lambda *_: build_caches.sweep(self.primary)):
            shutil.rmtree(self.caches)
            self.assertFalse(target.exists())
            self.assertIn(f"kept in {self.cache('billing')}", "\n".join(again(path, self.primary)))
            self.assertTrue(target.is_dir())

    def test_a_folder_that_is_not_its_own_is_never_written_or_cleaned(self):  # AC-206
        foreign = Path(self.tmp.name).resolve() / "foreign"
        (foreign / ".worktrees/other").mkdir(parents=True)
        claimed = Path(self.tmp.name).resolve() / "claimed"
        (claimed / ".worktrees/other").mkdir(parents=True)
        (claimed / build_caches.OWNER).write_text("/Users/alex/another\n")
        for n, (folder, why) in enumerate(((foreign, "holds other files"), (claimed, "/Users/alex/another's caches"),
                                           ("caches", "no absolute path outside"), (self.primary, "no absolute path outside"),
                                           (self.primary / "x", "no absolute path outside"), (self.primary.parent, "no absolute path outside"))):
            with self.subTest(folder=folder):
                self.name(folder)
                path, lines = worktree.add(f"tree-{n}", cwd=self.primary)
                self.assertRegex("\n".join(lines), f"terminumd/target: not on the build caches' disk: .*{why}")
                self.assertFalse((path / "terminumd/target").is_symlink())
                self.assertRegex("\n".join(build_caches.sweep(self.primary)), f"^build caches not swept: .*{why}")
        self.assertTrue((foreign / ".worktrees/other").is_dir() and (claimed / ".worktrees/other").is_dir())
        self.assertFalse((foreign / build_caches.OWNER).exists())

    def test_a_tree_outside_the_primary_builds_in_itself(self):  # AC-206
        tree = Path(self.tmp.name) / "candidate"
        sh(self.primary, "git", "worktree", "add", "-q", "--detach", str(tree), "origin/main")
        self.assertIsNone(build_caches.place(tree, self.primary))
        self.assertFalse((tree / "terminumd/target").is_symlink())

    def test_none_named_changes_nothing(self):  # AC-206
        sh(self.primary, "git", "config", "--unset", build_caches.KEY)
        path, _ = worktree.add("billing", cwd=self.primary)
        self.assertFalse((path / "terminumd/target").is_symlink())
        self.assertEqual(build_caches.sweep(self.primary), [])


if __name__ == "__main__":
    unittest.main()
