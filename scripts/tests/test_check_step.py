# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""The guard of AC-102 on real commands: a clean run passes, what a run leaves fails it and goes,
and a folder of the temporary folder outside the run never counts."""
import contextlib
import importlib.util
import io
import os
from pathlib import Path
import signal
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import Mock, patch

GUARD = str(Path(__file__).resolve().parents[1] / "check_step.py")
GUARD_WAIT_S = 60   # 15 s settling, bounded native directory queries, and process termination


def guard_command(setup=""):
    # These fixtures check outcomes; cancellation grace is exercised by test_check_cancel.
    harness = (f"import sys; sys.path.insert(0, {str(Path(GUARD).parent)!r}); "
               f"import check_step; check_step.SETTLE_S=0.2; {setup}args=sys.argv[1:]; "
               "owned=args[:1]==['--owned-root']; "
               "sys.exit(check_step.main(args[2:] if owned else args, folder=args[1] if owned else None))")
    return [sys.executable, "-I", "-c", harness]


def guarded(script, *, setup=""):
    """Runs `script` under the guard; (exit status, its stderr, the folder it was given)."""
    with tempfile.NamedTemporaryFile("r", suffix=".where") as where:
        command = f'echo "$TMPDIR" > {where.name}; {script}'
        done = subprocess.run([*guard_command(setup), "sh", "-c", command],
                              capture_output=True, text=True, timeout=GUARD_WAIT_S)
        return done.returncode, done.stderr, where.read().strip()


class OwnSockets(unittest.TestCase):
    """testrun.own: when the run exits its servers end, and their socket files go."""
    def run_child(self, after):
        with tempfile.TemporaryDirectory(prefix="tm-own-", dir="/tmp") as base:
            code = ("import subprocess, sys\n"
                    f"sys.path.insert(0, {str(Path(GUARD).parent)!r})\n"
                    "from testrun import own\n"
                    "name = own('tm-test-own')\n"
                    "subprocess.run(['tmux', '-f', '/dev/null', '-L', name, 'new-session', '-d', '-s', 'm'], check=True)\n"
                    f"{after}\nprint(name)\n")
            env = {**os.environ, "TMUX_TMPDIR": base}
            name = subprocess.run([sys.executable, "-I", "-c", code], capture_output=True, text=True, check=True, env=env, timeout=20).stdout.strip()
            socket_file = Path(base, f"tmux-{os.getuid()}", name)
            there = socket_file.exists()
            subprocess.run(["tmux", "-L", name, "kill-server"], env=env, stderr=subprocess.DEVNULL)
            return there

    def test_a_dead_servers_socket_goes(self):
        self.assertFalse(self.run_child("subprocess.run(['tmux', '-L', name, 'kill-server'], check=True)"))

    def test_a_live_server_ends_with_its_run_and_its_socket_goes(self):
        self.assertFalse(self.run_child("pass"))


class SignalForwarding(unittest.TestCase):
    """AC-102: a ready child may run before Popen returns its process group to the guard."""
    def setUp(self):
        spec = importlib.util.spec_from_file_location("check_step_signal", GUARD)
        self.step = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.step)

    def test_a_signal_during_spawn_reaches_only_the_new_group(self):
        for number in (signal.SIGTERM, signal.SIGHUP, signal.SIGINT):
            for ended in (False, True):
                with self.subTest(signal=number, group_already_ended=ended):
                    child = Mock(pid=421)
                    kill = Mock(side_effect=ProcessLookupError if ended else None)

                    def spawn(*args, **kwargs):
                        signal.getsignal(number)(number, None)
                        signal.getsignal(signal.SIGINT)(signal.SIGINT, None)
                        kill.assert_not_called()
                        self.assertTrue(kwargs["start_new_session"])
                        return child

                    with patch.object(self.step.subprocess, "Popen", side_effect=spawn), \
                         patch.object(self.step.owned_children, "register"), patch.object(self.step.os, "killpg", kill):
                        with self.assertRaises(SystemExit) as exit_:
                            with self.step.GuardCancellation() as cancelled:
                                self.assertEqual(self.step.run(["unused"], "unused", cancelled),
                                                 (child, 128 + number, child.pid))
                                self.assertTrue(cancelled.forward(child.pid))
                                self.assertFalse(cancelled.forward(child.pid))
                    self.assertEqual(exit_.exception.code, 128 + number)
                    kill.assert_called_once_with(child.pid, number)

    def test_a_signal_while_waiting_reaches_the_child_group(self):
        child = Mock(pid=422)

        def waiting(_):
            signal.getsignal(signal.SIGINT)(signal.SIGINT, None)
            return None

        with patch.object(self.step.subprocess, "Popen", return_value=child), \
             patch.object(self.step.owned_children, "register"), patch.object(self.step, "unreaped_status", side_effect=waiting), \
             patch.object(self.step.os, "killpg") as kill:
            with self.assertRaises(SystemExit) as exit_:
                with self.step.GuardCancellation() as cancelled:
                    self.assertEqual(self.step.run(["unused"], "unused", cancelled),
                                     (child, 128 + signal.SIGINT, child.pid))
                    cancelled.forward(child.pid)
            self.assertEqual(exit_.exception.code, 130)
        kill.assert_called_once_with(child.pid, signal.SIGINT)


class Guard(unittest.TestCase):
    def test_failed_directory_inspection_reports_files_ends_known_children_and_keeps_root(self):  # AC-102
        setup = ("from unittest.mock import Mock; "
                 "check_step.working_in=Mock(side_effect=check_step.InspectionError('lsof timed out')); ")
        folder = None
        pid = None
        with tempfile.NamedTemporaryFile("r", suffix=".where") as where:
            try:
                command = f'touch "$TMPDIR/x"; sleep 61 >/dev/null 2>&1 & echo "$TMPDIR $!" > {where.name}'
                run = subprocess.run([*guard_command(setup), "sh", "-c", command],
                                     capture_output=True, text=True, timeout=GUARD_WAIT_S)
                folder, pid_text = where.read().strip().split()
                pid = int(pid_text)
                self.assertNotEqual(run.returncode, 0, run.stderr)
                self.assertIn("ownership inspection failed", run.stderr)
                self.assertIn("lsof timed out", run.stderr)
                self.assertIn(f"private root retained: {folder}", run.stderr)
                self.assertIn("LEFT x", run.stderr)
                self.assertIn(f"LEFT process {pid}", run.stderr)
                self.assertTrue(Path(folder, "x").exists(), "unknown ownership must retain the root")
                self.assertTrue(gone(pid), f"known child {pid} still runs")
            finally:
                if pid is not None and not gone(pid, seconds=0.1):
                    os.kill(pid, signal.SIGKILL)
                if folder:
                    shutil.rmtree(folder)

    def test_a_clean_run_passes(self):
        status, err, folder = guarded('[ "$TMUX_TMPDIR" = "$TMPDIR" ] && mkdir "$TMPDIR/d" && touch "$TMPDIR/d/f" && rm -r "$TMPDIR/d"')
        self.assertEqual((status, err), (0, ""))
        self.assertTrue(folder.startswith(("/tmp/tmc.", "/private/tmp/tmc.")), folder)
        self.assertLessEqual(len(folder), 40)
        self.assertFalse(os.path.exists(folder))

    def test_tmuxs_own_empty_folder_does_not_count(self):
        status, err, _ = guarded(f'mkdir "$TMPDIR/tmux-{os.getuid()}"')
        self.assertEqual((status, err), (0, ""))

    def test_a_real_claude_codes_own_scratch_does_not_count(self):
        """AC-102: on Linux Claude Code keeps claude-<uid> and cc-socks in TMPDIR, the step's own folder."""
        scratch = f'mkdir -p "$TMPDIR/claude-{os.getuid()}/-work/session" "$TMPDIR/cc-socks"; touch "$TMPDIR/claude-{os.getuid()}/-work/session/f"'
        status, err, folder = guarded(scratch)
        self.assertEqual((status, err), (0, ""))
        self.assertFalse(os.path.exists(folder), "it goes with the step's folder")
        status, err, _ = guarded(scratch + f'; mkdir "$TMPDIR/claude-{os.getuid() + 1}" "$TMPDIR/tm-x"; touch "$TMPDIR/tm-x/cc-socks"')
        self.assertEqual(status, 3, "another user's name, or the same name deeper, is a leftover")
        self.assertIn(f"LEFT claude-{os.getuid() + 1}", err)
        self.assertIn("LEFT tm-x/cc-socks", err)
        self.assertNotIn(f"LEFT claude-{os.getuid()}/", err)

    def test_a_left_file_fails_a_passing_run_and_goes(self):
        status, err, folder = guarded(f'mkdir -p "$TMPDIR/tmux-{os.getuid()}" "$TMPDIR/tm-x"; touch "$TMPDIR/tmux-{os.getuid()}/tm-test-a" "$TMPDIR/tm-x/f"')
        self.assertEqual(status, 3)
        self.assertIn(f"LEFT tmux-{os.getuid()}/tm-test-a", err)
        self.assertIn("LEFT tm-x/f", err)
        self.assertFalse(os.path.exists(folder))

    def test_a_left_empty_folder_fails(self):
        status, err, _ = guarded('mkdir "$TMPDIR/tm-empty"')
        self.assertEqual(status, 3)
        self.assertIn("LEFT tm-empty", err)

    def assert_failed_step_is_cleaned(self):
        status, err, folder = guarded('touch "$TMPDIR/x"; exit 7')
        try:
            self.assertEqual(status, 7, err)
            self.assertIn("LEFT x", err)
            self.assertFalse(os.path.exists(folder), f"guard retained {folder}: {err!r}")
        finally:
            if folder and os.path.exists(folder):
                shutil.rmtree(folder)

    def test_a_failure_keeps_its_own_status(self):  # AC-102
        self.assert_failed_step_is_cleaned()

    def test_an_unrelated_cwd_with_a_unicode_line_separator_does_not_block_cleanup(self):  # AC-102
        sys.path.insert(0, str(Path(GUARD).parent))
        from testrun import short_tmp

        with tempfile.TemporaryDirectory(prefix="tm-other-", dir=short_tmp()) as other:
            cwd = Path(other, "line\u2028name")
            cwd.mkdir()
            with subprocess.Popen(["cat"], cwd=cwd, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as other_process:
                self.assert_failed_step_is_cleaned()
                self.assertIsNone(other_process.poll())

    def test_failed_root_removal_is_reported_and_preserves_a_nonzero_status(self):  # AC-102
        setup = ("from unittest.mock import Mock; "
                 "check_step.shutil.rmtree=Mock(side_effect=PermissionError('permission denied')); ")
        for child_status, expected in ((7, 7), (0, 1)):
            with self.subTest(child_status=child_status):
                status, err, folder = guarded(f"exit {child_status}", setup=setup)
                try:
                    self.assertEqual(status, expected, err)
                    self.assertIn("could not remove private root: permission denied", err)
                    self.assertIn(f"private root retained: {folder}", err)
                    self.assertTrue(os.path.isdir(folder), err)
                finally:
                    if folder and os.path.exists(folder):
                        shutil.rmtree(folder)

    def test_a_root_removed_during_cleanup_counts_as_removed(self):  # AC-102
        setup = ("from unittest.mock import Mock; remove=check_step.shutil.rmtree; "
                 "check_step.shutil.rmtree=Mock(side_effect=lambda folder: (remove(folder), remove(folder))); ")
        status, err, folder = guarded("exit 0", setup=setup)
        self.assertEqual((status, err), (0, ""))
        self.assertFalse(os.path.exists(folder))

    def test_a_left_process_fails_and_is_ended(self):
        status, err, _ = guarded("sleep 61 >/dev/null 2>&1 &")
        self.assertEqual(status, 3)
        self.assertIn("LEFT process", err)
        self.assertIn("sleep 61", err)
        pid = int(err.split("LEFT process ")[1].split(":")[0])
        for _ in range(50):
            if subprocess.run(["ps", "-o", "stat=", "-p", str(pid)], capture_output=True, text=True).stdout.strip()[:1] in ("", "Z"):
                break
            time.sleep(0.1)
        else:
            self.fail(f"{pid} still runs")

    def test_a_detached_process_in_the_private_folder_is_ended(self):
        code = "import subprocess; subprocess.Popen(['sleep', '64'], start_new_session=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)"
        status, err, _ = guarded(f'cd "$TMPDIR"; {shlex.quote(sys.executable)} -c {shlex.quote(code)}')
        self.assertEqual(status, 3)
        self.assertIn("LEFT process", err)
        pid = int(err.split("LEFT process ")[1].split(":")[0])
        self.assertTrue(gone(pid), f"detached process {pid} still runs")

    def test_registered_detached_child_outside_the_folder_is_ended(self):
        code = ("import os, subprocess, sys; "
                f"sys.path.insert(0, {str(Path(GUARD).parent)!r}); import owned_children; "
                "p = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(60)'], "
                "cwd='/', start_new_session=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL); "
                "owned_children.register(os.environ['TM_TEST_CHILDREN_FILE'], p.pid)")
        status, err, _ = guarded(shlex.join([sys.executable, "-c", code]))
        self.assertEqual(status, 3)
        self.assertIn("LEFT process", err)
        self.assertNotIn("LEFT .owned-children", err)
        pid = int(err.split("LEFT process ")[1].split(":")[0])
        self.assertTrue(gone(pid), f"registered child {pid} still runs")

    def test_another_runs_folder_never_counts(self):
        with tempfile.TemporaryDirectory(prefix="tm-other-", dir="/tmp") as other:
            status, err, _ = guarded(f'touch "{other}/theirs"')
            self.assertEqual((status, err), (0, ""))
            self.assertTrue(os.path.exists(f"{other}/theirs"))

    def test_a_signal_still_removes_the_folder(self):
        with tempfile.NamedTemporaryFile("r", suffix=".where") as where:
            with subprocess.Popen([*guard_command(), "sh", "-c", f'touch "$TMPDIR/x"; echo "$TMPDIR" > {where.name}; exec sleep 30'],
                                  stderr=subprocess.PIPE, text=True) as run:
                for _ in range(1200):    # a signal before the step starts tests nothing
                    folder = where.read().strip()
                    where.seek(0)
                    if folder:
                        break
                    time.sleep(0.05)
                self.assertTrue(folder, "the step never started")
                run.send_signal(signal.SIGTERM)
                _, err = run.communicate(timeout=GUARD_WAIT_S)
                self.assertNotEqual(run.returncode, 0)
                self.assertIn("LEFT x", err)
                self.assertFalse(os.path.exists(folder))


class DaemonTmux(unittest.TestCase):
    """AC-102: a tmux server a step starts daemonizes out of the step's process group, its working
    directory elsewhere, its socket alone in the guard's TMUX_TMPDIR: it ends before that folder goes,
    whether the step passes, fails or gets SIGINT, and no `tmux -L tm-test-live-…` process remains; nor
    does its pane's program, which ignores SIGHUP and SIGTERM as a shell spinning on a lost terminal."""
    def guard(self, then, interrupt=False):
        name = f"tm-test-live-{os.getpid()}"
        with tempfile.NamedTemporaryFile("r", suffix=".pid") as noted:
            script = (f'cd /; tmux -f /dev/null -L {name} new-session -d -s main "trap \\"\\" HUP TERM; exec sleep 300" && '
                      f'tmux -L {name} display -p "#{{pid}} #{{pane_pid}} $TMPDIR" > {noted.name}; {then}')
            with subprocess.Popen([*guard_command(), "sh", "-c", script], stderr=subprocess.PIPE, text=True) as run:
                for _ in range(400):
                    started = noted.read().split()
                    noted.seek(0)
                    if len(started) == 3 or run.poll() is not None:
                        break
                    time.sleep(0.05)
                self.assertEqual(len(started), 3, "the step's tmux server never started")
                pid, pane, folder = int(started[0]), int(started[1]), started[2]
                self.addCleanup(lambda: ours(pid, f"-L {name} ") and os.kill(pid, signal.SIGKILL))   # a failed check leaves nothing
                self.addCleanup(lambda: ours(pane, "sleep 300") and os.kill(pane, signal.SIGKILL))
                if interrupt:
                    run.send_signal(signal.SIGINT)
                _, err = run.communicate(timeout=GUARD_WAIT_S)
        self.assertIn(f"LEFT process {pid}: tmux", err)
        self.assertTrue(gone(pid), f"tmux server {pid} outlived its guard")
        self.assertTrue(gone(pane), f"its pane's program {pane} outlived its guard")
        self.assertFalse(os.path.exists(folder))
        from testrun import own_server_pids
        left = subprocess.run(["ps", "-axo", "pid=,command="], capture_output=True, text=True).stdout
        self.assertEqual(own_server_pids(left, {name}), [])
        return run.returncode

    def test_a_passing_step_fails_and_its_server_ends(self):
        self.assertEqual(self.guard("exit 0"), 3)

    def test_a_failing_step_keeps_its_status_and_its_server_ends(self):
        self.assertEqual(self.guard("exit 1"), 1)

    def test_an_interrupted_step_ends_its_server(self):
        self.assertEqual(self.guard("exec sleep 30", interrupt=True), 128 + signal.SIGINT)


def ours(pid, mention):
    """Whether `pid` still runs this test's program (a reused pid is someone else's)."""
    return mention in subprocess.run(["ps", "-o", "command=", "-p", str(pid)], capture_output=True, text=True).stdout


def gone(pid, seconds=5):
    """Whether `pid` has ended within `seconds` (not this test's child: launchd reaps it)."""
    for _ in range(int(seconds * 10)):
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return True
        time.sleep(0.1)
    return False


class Stubborn(unittest.TestCase):
    """A leftover that ignores SIGTERM and SIGHUP, as macOS's bash spinning on a terminal gone does."""
    def test_the_guard_ends_one_that_ignores_sigterm(self):
        status, err, _ = guarded("(trap '' TERM HUP; exec sleep 62) >/dev/null 2>&1 &")
        self.assertEqual(status, 3)
        pid = int(err.split("LEFT process ")[1].split(":")[0])
        self.assertTrue(gone(pid), f"{pid} still runs")

    def test_a_landings_steps_run_under_the_guard(self):
        spec = importlib.util.spec_from_file_location("check_changed", Path(GUARD).with_name("check_changed.py"))
        check_changed = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(check_changed)
        root = Path(GUARD).parents[1]
        try:
            real_guard = check_changed.run_guard
            with contextlib.redirect_stdout(io.StringIO()) as said, \
                    patch.object(check_changed, "run_guard", side_effect=lambda guard, command, **kw: real_guard(guard_command(), command, **kw)):
                self.assertEqual(check_changed.run([("guard-probe", 'touch "$TMPDIR/left"')], root=root), ["guard-probe"])
            self.assertIn("FAIL guard-probe", said.getvalue())
            self.assertIn("LEFT left", (root / ".checks" / "changed.guard-probe.log").read_text())
        finally:
            (root / ".checks" / "changed.guard-probe.log").unlink(missing_ok=True)

    def test_end_tmux_ends_a_pane_program_that_outlives_kill_server(self):
        sys.path.insert(0, str(Path(GUARD).parent))
        from e2e_ws import end_tmux
        from testrun import own
        name = own("tm-test-stubborn")
        try:
            subprocess.run(["tmux", "-f", "/dev/null", "-L", name, "new-session", "-d", "sh -c \"trap '' HUP TERM; exec sleep 63\""], check=True)
            pid = int(subprocess.run(["tmux", "-L", name, "display", "-p", "#{pane_pid}"], capture_output=True, text=True).stdout)
        finally:
            end_tmux(name)
        self.assertTrue(gone(pid), f"{pid} still runs")


if __name__ == "__main__":
    unittest.main()
