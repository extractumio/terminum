# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""scripts/build_caches.py (spec AC-206): terminumd/target on a disk of its own, against a throwaway repository."""
import contextlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import threading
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
        self.assertEqual([f.name for f in self.cache("billing").iterdir()], ["CACHEDIR.TAG"])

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

    def test_a_cache_whose_disk_is_gone_leaves_the_tree_a_folder_cargo_can_make(self):  # AC-206
        path, _ = worktree.add("billing", cwd=self.primary)
        shutil.rmtree(self.caches)
        self.caches.write_text("no folder can be made here")
        self.assertRegex("\n".join(build_caches.sweep(self.primary)), "not on the build caches' disk: .*\nbuild caches not swept: ")
        (path / "terminumd/target/debug").mkdir(parents=True)

    def test_a_link_made_by_hand_is_never_removed(self):  # AC-206
        path, _ = worktree.add("billing", cwd=self.primary)
        target = path / "terminumd/target"
        target.unlink()
        target.symlink_to("/Volumes/away/target")
        for config in ([build_caches.KEY, str(self.caches)], ["--unset", build_caches.KEY]):
            sh(self.primary, "git", "config", *config)
            build_caches.sweep(self.primary)
            self.assertEqual(os.readlink(target), "/Volumes/away/target")

    def test_a_link_another_session_made_again_stays(self):  # AC-206
        path, _ = worktree.add("billing", cwd=self.primary)
        shutil.rmtree(self.caches)
        real = build_caches.turn

        @contextlib.contextmanager
        def late(primary):   # the other session had the turn first, and a build began
            (self.cache("billing") / "debug").mkdir(parents=True)
            with real(primary):
                yield
        with mock.patch.object(build_caches, "turn", late):
            self.assertIsNone(build_caches.place(path, self.primary))
        self.assertTrue((path / "terminumd/target/debug").is_dir())

    def test_a_sweep_never_takes_the_cache_of_a_tree_made_meanwhile(self):  # AC-206
        path, _ = worktree.add("billing", cwd=self.primary)
        aside = path.rename(self.primary / "aside")
        real = build_caches.turn

        @contextlib.contextmanager
        def late(primary):   # the tree is back by the time the sweep has its turn
            aside.rename(path)
            with real(primary):
                yield
        with mock.patch.object(build_caches, "turn", late):
            self.assertEqual(build_caches.sweep(self.primary), [])
        self.assertTrue(self.cache("billing").is_dir())

    def test_trees_that_cannot_be_read_are_not_gone(self):  # AC-206
        worktree.add("billing", cwd=self.primary)
        with mock.patch.object(build_caches.os, "listdir", side_effect=OSError("Input/output error")):
            self.assertEqual(build_caches.sweep(self.primary), ["build caches not swept: Input/output error"])
        with mock.patch.object(build_caches.Path, "exists", side_effect=PermissionError("denied")):   # Python before 3.14
            self.assertEqual(build_caches.sweep(self.primary), ["build caches not swept: denied"])
        self.assertTrue(self.cache("billing").is_dir())

    def test_one_session_at_a_time(self):  # AC-206
        path, _ = worktree.add("billing", cwd=self.primary)
        (path / "terminumd/target").unlink()
        said = []
        with build_caches.turn(self.primary):
            other = threading.Thread(target=lambda: said.append(build_caches.place(path, self.primary)))
            other.start()
            other.join(0.3)
            self.assertEqual(said, [], "waits for its turn")
        other.join(10)
        self.assertEqual(said, [f"kept in {self.cache('billing')}"])

    def test_a_process_in_the_cache_keeps_the_tree(self):  # AC-206
        path, _ = worktree.add("billing", cwd=self.primary)
        shell = subprocess.Popen(["sleep", "300"], cwd=path / "terminumd/target")
        try:
            with self.assertRaisesRegex(worktree.Refused, "processes work in"):
                worktree.remove("billing", cwd=self.primary)
        finally:
            shell.kill()
            shell.wait()

    def test_the_folder_judged_is_the_folder_used(self):  # AC-206
        other = Path(self.tmp.name).resolve() / "other"
        (other / ".worktrees/billing/terminumd/target").mkdir(parents=True)
        (other / build_caches.OWNER).write_text("/Users/alex/another\n")
        path, _ = worktree.add("billing", cwd=self.primary)
        (path / "terminumd/target").unlink()
        with mock.patch.object(build_caches, "named", side_effect=[other, self.caches, None]):   # the setting changes meanwhile
            self.assertRegex(build_caches.place(path, self.primary), "holds /Users/alex/another's caches")
        self.assertTrue((other / ".worktrees/billing/terminumd/target").is_dir())

    def test_links_and_files_of_others_are_left_alone(self):  # AC-206
        worktree.add("billing", cwd=self.primary)
        work = Path(self.tmp.name).resolve() / "work"
        (work / "gone/terminumd/target").mkdir(parents=True)
        trees = self.caches / ".worktrees"
        (trees / ".DS_Store").touch()
        (trees / "gone").symlink_to(work / "gone")
        (trees / "left").mkdir()
        self.assertEqual(build_caches.sweep(self.primary), [f"removed the build cache {trees / 'left'}: its tree is gone"])
        path, lines = worktree.add("gone", cwd=self.primary)
        self.assertRegex("\n".join(lines), "not on the build caches' disk: .* leads out of")
        trees.rename(work / "trees")
        trees.symlink_to(work / "trees")
        (work / "trees/left").mkdir()
        self.assertRegex("\n".join(build_caches.sweep(self.primary)), "build caches not swept: .* is a link")
        self.assertTrue((work / "gone/terminumd/target").is_dir() and (work / "trees/left").is_dir())

    def test_an_ignored_folder_named_like_the_target_keeps_the_tree(self):  # AC-104
        path, _ = worktree.add("billing", cwd=self.primary)
        with (self.primary / ".git/info/exclude").open("a") as ignored:
            ignored.write("/terminumd/target-*\n")
        (path / "terminumd/target-backup").mkdir()
        (path / "terminumd/target-backup/work.txt").write_text("saved by hand")
        self.assertEqual(worktree.kept_files(path), ["terminumd/target-backup/"])

    def test_a_folder_that_is_not_its_own_is_never_written_or_cleaned(self):  # AC-206
        foreign = Path(self.tmp.name).resolve() / "foreign"
        (foreign / ".worktrees/other").mkdir(parents=True)
        claimed = Path(self.tmp.name).resolve() / "claimed"
        (claimed / ".worktrees/other").mkdir(parents=True)
        (claimed / build_caches.OWNER).write_text("/Users/alex/another\n")
        broken = Path(self.tmp.name).resolve() / "broken"
        broken.mkdir()
        (broken / build_caches.OWNER).write_bytes(b"\xff\xfe")
        linked = Path(self.tmp.name).resolve() / "linked"
        linked.symlink_to(self.caches)
        for n, (folder, why) in enumerate(((foreign, "holds other files"), (claimed, "/Users/alex/another's caches"), (broken, "name another"),
                                           ("caches", "no absolute path"), (linked, "no absolute path free of links"),
                                           (self.primary, "not outside this"), (self.primary / "x", "not outside this"),
                                           (self.primary.parent, "not outside this"))):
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
