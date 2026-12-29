# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""AC-104: run the Mac client's real transfer, lock and cancellation protocol in a private home."""
import io
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import unittest

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))
import owned_children
from testrun import short_tmp


class CiMacTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="tm-mac-test-", dir=short_tmp())
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.scripts = self.root / "repo/scripts"
        self.scripts.mkdir(parents=True)
        for name in ("ci_mac.sh", "ci_source.py", "ci_mac_guard.py", "check_cancel.py", "check_step.py",
                     "owned_children.py", "cargo_profile.py", "worktree.py", "tree_builds.py", "build_caches.py", "process_cwd.py", "ci_mac_node.sh"):
            shutil.copyfile(SCRIPTS / name, self.scripts / name)
        self.checks = self.scripts / "ci_mac_checks.sh"
        self.checks.write_text('exit "${RUN_RC:-0}"\n')
        self.home = self.root / "runner"
        self.home.mkdir()
        self.marker = self.home / "ci/terminum.lock"
        self.bin = self.root / "bin"
        self.bin.mkdir()
        self.command("ssh", 'exec bash -c "${@: -1}"')
        # The real runner's copy has no .git; this fixture supplies the source inventory.
        self.command("git", 'case "$*" in *--cached*) cd "$2" && printf "%s\\0" scripts/* local.mk ;; esac')
        self.env = {**os.environ, "HOME": str(self.home), "PATH": f"{self.bin}:{os.environ['PATH']}",
                    "TM_MAC_RUNNER": "test-runner", "TM_MAC_NODE_BIN": ""}

    def command(self, name, script, folder=None):
        p = (folder or self.bin) / name
        p.write_text("#!/bin/bash\n" + script + "\n")
        p.chmod(0o700)

    def client(self, **env):
        return subprocess.run(["bash", str(self.scripts / "ci_mac.sh")], env={**self.env, **env},
                              capture_output=True, text=True, timeout=30)

    def test_pass_failure_and_setup_status_and_literal_node_bin(self):
        self.checks.write_text('printf "%s" "$1" > node-bin; exit "$RUN_RC"\n')
        node = "/Node 26's bin; literal"
        for code, expected in ((0, 0), (1, 1), (2, 1), (3, 1), (4, 2), (127, 1)):
            with self.subTest(code=code):
                result = self.client(RUN_RC=str(code), TM_MAC_NODE_BIN=node)
                self.assertEqual(result.returncode, expected, result.stderr)
                self.assertEqual((self.home / "ci/terminum/node-bin").read_text(), node)
                self.assertFalse(self.marker.is_symlink())

    def test_upload_excludes_local_files_and_preserves_caches(self):
        tree = self.home / "ci/terminum"
        (tree / "target").mkdir(parents=True)
        (tree / "target/cache").touch()
        (tree / "obsolete").touch()
        (self.scripts.parent / "local.mk").write_text("private fixture")
        result = self.client()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((tree / "target/cache").exists())
        self.assertTrue((tree / "scripts/ci_source.py").exists())
        for name in ("local.mk", "obsolete"):
            self.assertFalse((tree / name).exists())

    def test_older_client_is_busy_and_its_checkout_is_untouched(self):
        self.marker.mkdir(parents=True)
        result = self.client()
        self.assertEqual(result.returncode, 3, result.stderr)
        self.assertIn("older runner lock", result.stderr)
        self.assertTrue(self.marker.is_dir())
        self.assertFalse((self.home / "ci/terminum").exists())

    def test_dead_owner_before_first_sync_needs_no_previous_checkout(self):
        self.marker.parent.mkdir()
        (self.marker.parent / ".terminum-owner").write_text("previous transfer\n")
        self.marker.symlink_to(".terminum-owner")
        result = self.client()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse(self.marker.is_symlink())

    def test_orphan_still_in_previous_runs_private_root_keeps_the_checkout(self):
        tree = self.home / "ci/terminum"
        tree.mkdir(parents=True)
        shutil.copytree(self.scripts, tree / "scripts")
        old_root = self.root / "previous"
        old_root.mkdir()
        (tree.parent / ".terminum-owner").write_text(f"previous run\n{old_root}\nchecks\n")
        self.marker.symlink_to(".terminum-owner")
        with subprocess.Popen(["sleep", "60"], cwd=old_root) as previous:
            try:
                result = self.client()
                self.assertEqual(result.returncode, 3, result.stderr)
                self.assertIn("previous runner still has processes", result.stderr)
                self.assertTrue(self.marker.is_symlink())
            finally:
                previous.terminate()
        result = self.client()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_network_and_setup_failures(self):
        self.command("ssh", 'exit 255')
        result = self.client()
        self.assertEqual(result.returncode, 2, result.stderr)
        self.command("ssh", 'exec bash -c "${@: -1}"')
        self.command("rsync", 'exit 12')
        result = self.client()
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertFalse(self.marker.is_symlink())

    def test_remote_preflight_precedes_setup(self):
        shutil.copyfile(SCRIPTS / "ci_mac_checks.sh", self.checks)
        result = self.client(TM_MAC_NODE_BIN="/no-such-node-for-this-test")
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn("Node 26 required", result.stderr)
        self.assertFalse(self.marker.is_symlink())

    def test_a_compiler_that_does_not_run_is_setup_not_a_failing_test(self):
        # as an Xcode license not agreed: release_turn.py says it and goes on, no red release
        shutil.copyfile(SCRIPTS / "ci_mac_checks.sh", self.checks)
        node_bin = self.root / "node26"
        node_bin.mkdir()
        # first on the runner's PATH, ahead of /opt/homebrew/bin
        self.command("node", 'echo v26.0.0', node_bin)
        self.command("cc", 'echo "You have not agreed to the Xcode license agreements." >&2; exit 69', node_bin)
        result = self.client(TM_MAC_NODE_BIN=str(node_bin))
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn("compiler does not run: You have not agreed to the Xcode license", result.stderr)
        self.assertNotIn("== ", result.stdout)
        self.assertFalse(self.marker.is_symlink())

    def test_sync_child_holds_lock_if_its_supervisor_dies(self):
        # bounded at 300 s (CLAUDE.md §6): a run stopped before the cleanup touches `end` leaves it running no longer
        self.command("rsync", 'echo "$$" > "$HOME/receiver"; for _ in $(seq 3000); do test -f "$HOME/end" && exit 0; sleep 0.1; done')
        data = io.BytesIO()
        with tarfile.open(fileobj=data, mode="w:gz"):
            pass
        payload = data.getvalue()
        with subprocess.Popen([sys.executable, str(self.scripts / "ci_mac_guard.py"), str(len(payload)), ""],
                              stdin=subprocess.PIPE, stderr=subprocess.PIPE, env=self.env) as guard:
            try:
                guard.stdin.write(payload)
                guard.stdin.flush()
                receiver = self.home / "receiver"
                until = time.monotonic() + 10
                while not receiver.exists() and time.monotonic() < until:
                    time.sleep(0.05)
                self.assertTrue(receiver.exists())
                pid = int(receiver.read_text())
                # This test deliberately kills its supervisor; retain its own private root for teardown.
                folder = Path(self.marker.read_text().splitlines()[1])
                self.addCleanup(shutil.rmtree, folder)
                guard.kill()
                guard.wait(timeout=5)
                second = self.client()
                self.assertEqual(second.returncode, 3, second.stderr)
                self.assertTrue(self.marker.is_symlink())
            finally:
                (self.home / "end").touch()
                guard.stdin.close()
        until = time.monotonic() + 10
        while owned_children.identity(pid) and time.monotonic() < until:
            time.sleep(0.1)
        self.assertIsNone(owned_children.identity(pid))
        (self.bin / "rsync").unlink()
        result = self.client()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_silent_client_releases_the_lock_during_transfer(self):
        # Keep the pipe open without writing. Use the same lease with a short deadline.
        code = ("import ci_mac_guard as guard; guard.SILENCE = 0.3\n"
                "try: guard.run(1024, '')\nexcept guard.Disconnected: pass")
        with subprocess.Popen([sys.executable, "-c", code], cwd=self.scripts, env=self.env,
                              stdin=subprocess.PIPE, stderr=subprocess.PIPE) as guard:
            self.assertEqual(guard.wait(timeout=10), 0, guard.stderr.read().decode())
        self.assertFalse(self.marker.is_symlink())
        self.assertFalse((self.home / "ci/terminum").exists())

    def test_shell_failure_also_ends_a_detached_tmux(self):
        self.checks.write_text("""
set -eu
tmux -L exiting -f /dev/null new-session -d 'exec sleep 300'
tmux -L exiting display -p '#{pid} #{pane_pid}' > "$HOME/left"
exit 2
""")
        result = self.client()
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertFalse(owned_children.identities([int(pid) for pid in (self.home / "left").read_text().split()]))
        self.assertFalse(self.marker.is_symlink())

    def test_lost_client_ends_group_and_detached_tmux_then_next_run_starts(self):
        # This fixture's tmux daemon leaves its process group. Its socket stays in the run's TMUX_TMPDIR.
        self.assertIsNotNone(shutil.which("tmux"), "interruption coverage requires tmux")
        self.checks.write_text('''
set -eu
tmux -L interrupted -f /dev/null new-session -d 'exec sleep 300'
tmux -L interrupted display -p '#{pid} #{pane_pid}' > "$HOME/tmux-pids"
echo "$$" >> "$HOME/tmux-pids"
exec sleep 300
''')
        archive = io.BytesIO()
        with tarfile.open(fileobj=archive, mode="w:gz") as tar:
            tar.add(self.scripts, arcname="scripts")
        data = archive.getvalue()
        with subprocess.Popen([sys.executable, str(self.scripts / "ci_mac_guard.py"), str(len(data)), ""],
                              stdin=subprocess.PIPE, stderr=subprocess.PIPE, env=self.env) as guard:
            try:
                guard.stdin.write(data)
                guard.stdin.flush()
                ready = self.home / "tmux-pids"
                deadline = time.monotonic() + 15
                while (not ready.exists() or len(ready.read_text().split()) < 3) and time.monotonic() < deadline:
                    if guard.poll() is not None:
                        self.fail(guard.stderr.read().decode())
                    time.sleep(0.05)
                self.assertTrue(ready.exists())
                children = owned_children.identities([int(pid) for pid in ready.read_text().split()])
                self.assertEqual(len(children), 3)
                second = self.client()
                self.assertEqual(second.returncode, 3, second.stderr)
                self.assertIn(f"pid {guard.pid}, started", second.stderr)
            finally:
                guard.stdin.close()  # a dropped SSH connection
                guard.wait(timeout=45)
            self.assertEqual(guard.returncode, 2, guard.stderr.read().decode())
            for pid, started in children.items():
                self.assertNotEqual(owned_children.identity(pid), started, f"surviving run PID {pid}")
        self.checks.write_text("exit 0\n")
        result = self.client()
        self.assertEqual(result.returncode, 0, result.stderr)


if __name__ == "__main__":
    unittest.main()
