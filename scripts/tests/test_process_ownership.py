# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""AC-102: cleanup queries metadata, never environments or path mentions in commands."""
import os
import contextlib
import io
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_step
import worktree
import process_cwd


class Ownership(unittest.TestCase):
    def test_ps_never_requests_environments_on_either_platform(self):
        for platform in ("darwin", "linux"):
            with self.subTest(platform=platform), mock.patch.object(sys, "platform", platform), \
                    mock.patch.object(check_step.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, "42 1 7 S sleep 60\n")) as run:
                self.assertEqual(list(check_step.listing()), [(42, 1, "7", "sleep 60")])
                args = run.call_args.args[0]
                self.assertEqual(args, ["ps", "-axo", "pid=,ppid=,pgid=,stat=,command="])

    def test_ownership_uses_group_and_directory_not_command_mentions(self):
        with mock.patch.object(check_step, "listing", return_value=[
                (42, 1, "7", "sleep 60"), (43, 1, "8", "program /tmp/private"), (44, 1, "8", "detached")]), \
                mock.patch.object(check_step, "working_in", return_value={44: "detached"}, create=True), \
                mock.patch.object(check_step, "bound_in", return_value=set()), \
                mock.patch.object(check_step.owned_children, "active", return_value={}):
            self.assertEqual(dict(check_step.own_processes("/tmp/private", 7)), {42: "sleep 60", 44: "detached"})

    def test_a_socket_in_the_folder_owns_its_process_and_its_descendants(self):  # AC-102, TERM-912
        with mock.patch.object(check_step, "listing", return_value=[
                (50, 1, "50", "tmux -L tm-test-live-7"), (51, 50, "51", "-bash"), (52, 51, "51", "sleep 300"),
                (53, 1, "53", "tmux -L terminum"), (54, 53, "54", "-bash")]), \
                mock.patch.object(check_step, "working_in", return_value={}), \
                mock.patch.object(check_step, "bound_in", return_value={50}), \
                mock.patch.object(check_step.owned_children, "active", return_value={}):
            self.assertEqual([pid for pid, _ in check_step.own_processes("/tmp/private", 7)], [50, 51, 52])

    def test_a_failed_process_query_is_not_a_clean_run(self):
        with mock.patch.object(check_step.subprocess, "run", side_effect=subprocess.CalledProcessError(1, "ps")):
            with self.assertRaises(subprocess.CalledProcessError):
                list(check_step.listing())

    def test_mac_directory_lookup_preserves_boundaries_and_excludes_itself(self):
        folder = str(Path("/tmp/private").resolve())
        output = f"p42\ncown\nn{folder}/remote\np43\ncother\nn{folder}-other\np{os.getpid()}\ncself\nn{folder}\n"
        with mock.patch.object(worktree.Path, "exists", return_value=False), \
                mock.patch.object(worktree.shutil, "which", return_value="/usr/sbin/lsof"), \
                mock.patch.object(worktree.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, output)) as run:
            self.assertEqual(worktree.working_in("/tmp/private"), {42: "own"})
            self.assertEqual(run.call_args.args[0], ["lsof", "-a", "-d", "cwd", "-F", "pcn"])
            self.assertTrue(run.call_args.kwargs["check"])
            self.assertLessEqual(run.call_args.kwargs["timeout"], 30)

    def test_mac_directory_lookup_failure_is_not_an_empty_list(self):
        with mock.patch.object(worktree.Path, "exists", return_value=False), \
                mock.patch.object(worktree.shutil, "which", return_value="/usr/sbin/lsof"), \
                mock.patch.object(worktree.subprocess, "run", side_effect=subprocess.CalledProcessError(1, "lsof")):
            with self.assertRaises(process_cwd.InspectionError):
                worktree.working_in("/tmp/private")

    def test_a_timeout_retries_once_and_discards_partial_output(self):
        folder = Path("/tmp/private").resolve()
        timeout = subprocess.TimeoutExpired("lsof", 15, output=f"p42\ncworker\nn{folder}\n")
        complete = subprocess.CompletedProcess([], 0, f"p43\ncworker\nn{folder}\n")
        with mock.patch.object(process_cwd.Path, "exists", return_value=False), \
                mock.patch.object(process_cwd.shutil, "which", return_value="lsof"), \
                mock.patch.object(process_cwd.subprocess, "run", side_effect=[timeout, complete]) as run:
            self.assertEqual(worktree.working_in("/tmp/private"), {43: "worker"})
            self.assertEqual(run.call_count, 2)
            self.assertTrue(all(call.kwargs["timeout"] == 15 for call in run.call_args_list))

    def test_two_timeouts_are_an_explicit_unknown_state(self):
        with mock.patch.object(process_cwd.Path, "exists", return_value=False), \
                mock.patch.object(process_cwd.shutil, "which", return_value="lsof"), \
                mock.patch.object(process_cwd.subprocess, "run", side_effect=subprocess.TimeoutExpired("lsof", 15)) as run:
            with self.assertRaisesRegex(process_cwd.InspectionError, "timed out"):
                worktree.working_in("/tmp/private")
            self.assertEqual(run.call_count, 2)

    def test_empty_or_invalid_metadata_never_authorizes_cleanup(self):
        for output in ("", "n/tmp/private\n", "p42\nn/tmp/private\n", "p42\ncworker\nnrelative\n"):
            with self.subTest(output=output), \
                    mock.patch.object(process_cwd.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, output)) as run:
                with self.assertRaises(process_cwd.InspectionError):
                    process_cwd.mac_directories()
                run.assert_called_once()

    def test_a_socket_bound_in_the_folder_owns_its_process_not_a_peer_or_a_neighbour(self):  # AC-102, TERM-912
        folder = str(Path("/tmp/private").resolve())
        output = (f"p42\nctmux\nf6\nn{folder}/tmux-501/tm-test-live-7\np43\ncother\nf3\nn->0x1234\n"
                  f"f4\nn{folder}-other/sock\n")
        with mock.patch.object(process_cwd.Path, "exists", return_value=False), \
                mock.patch.object(process_cwd.shutil, "which", return_value="lsof"), \
                mock.patch.object(process_cwd.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, output)) as run:
            self.assertEqual(process_cwd.bound_in("/tmp/private"), {42})
            self.assertEqual(run.call_args.args[0], ["lsof", "-a", "-u", str(os.getuid()), "-U", "-F", "pcn"])

    def test_linux_names_the_bound_path_of_each_socket_a_process_holds(self):  # AC-102, TERM-912
        with tempfile.TemporaryDirectory(prefix="tm-proc-") as proc:
            root = Path(proc)
            (root / "net").mkdir()
            (root / "net/unix").write_text(
                "Num       RefCount Protocol Flags    Type St Inode Path\n"
                "0000: 00000002 00000000 00010000 0001 01 23456 /tmp/tmc.x/tmux-1000/tm-test-live-7\n"
                "0000: 00000002 00000000 00010000 0001 01 23457 @abstract\n"
                "0000: 00000003 00000000 00000000 0001 03 23458\n")
            for pid, links in (("42", ["socket:[23456]", "socket:[23458]", "/dev/null"]), ("43", ["socket:[23457]"])):
                (root / pid / "fd").mkdir(parents=True)
                (root / pid / "comm").write_text("tmux\n")
                for fd, link in enumerate(links):
                    os.symlink(link, root / pid / "fd" / str(fd))
            (root / "self").mkdir()
            self.assertEqual(process_cwd.linux_socket_paths(os.path.isabs, root), [(42, "/tmp/tmc.x/tmux-1000/tm-test-live-7")])
            self.assertEqual(process_cwd.linux_socket_paths(lambda path: process_cwd.within(path, "/elsewhere"), root), [])

    def test_no_socket_at_all_is_an_empty_list_and_any_other_failure_is_unknown(self):
        for error, expect in ((subprocess.CalledProcessError(1, "lsof", output=""), []),
                              (subprocess.CalledProcessError(1, "lsof", output="p42\n"), None),
                              (subprocess.CalledProcessError(1, "lsof", output="", stderr="lsof: WARNING: can't stat()"), None),
                              (subprocess.CalledProcessError(2, "lsof", output=""), None)):
            with self.subTest(status=error.returncode, output=error.output, said=error.stderr), \
                    mock.patch.object(process_cwd.Path, "exists", return_value=False), \
                    mock.patch.object(process_cwd.shutil, "which", return_value="lsof"), \
                    mock.patch.object(process_cwd.subprocess, "run", side_effect=error):
                if expect is None:
                    with self.assertRaises(process_cwd.InspectionError):
                        process_cwd.socket_paths()
                else:
                    self.assertEqual(process_cwd.socket_paths(), expect)

    def test_directory_failure_preserves_only_proven_group_and_registered_processes(self):
        with mock.patch.object(check_step, "listing", return_value=[
                (42, 1, "7", "group"), (43, 1, "8", "unrelated /tmp/private"), (44, 1, "8", "registered")]), \
                mock.patch.object(check_step, "working_in", side_effect=process_cwd.InspectionError("query failed")), \
                mock.patch.object(check_step.owned_children, "active", return_value={44}):
            with self.assertRaisesRegex(check_step.OwnershipError, "query failed") as error:
                check_step.own_processes("/tmp/private", 7)
            self.assertEqual(error.exception.processes, [(42, "group"), (44, "registered")])

    def test_failed_inspection_preserves_cancellation_grace_and_rechecks_ownership(self):
        for before_query in (False, True):
            with self.subTest(cancellation_already_forwarded=before_query):
                events = []
                clock = [100]
                cancelled = check_step.GuardCancellation()
                if before_query:
                    cancelled.receive(signal.SIGHUP, None)
                def fail(_folder):
                    clock[0] += 2
                    cancelled.receive(signal.SIGHUP, None)
                    raise process_cwd.InspectionError("query timed out")
                # The first group member's PID is reused by an unrelated process during grace.
                snapshots = [[(42, 1, "7", "owned")], [(42, 1, "8", "unrelated")]]
                with mock.patch.object(check_step, "run", return_value=(mock.Mock(), 0, 7)), \
                        mock.patch.object(check_step, "working_in", side_effect=fail), \
                        mock.patch.object(check_step, "listing", side_effect=snapshots), \
                        mock.patch.object(check_step.owned_children, "active", return_value={}), \
                        mock.patch.object(check_step.owned_children, "cleanup_identities", side_effect=lambda pids, _: dict.fromkeys(pids, "start")), \
                        mock.patch.object(check_step.os, "killpg", side_effect=lambda group, number: events.append((group, number))), \
                        mock.patch.object(check_step.time, "monotonic", side_effect=lambda: clock[0]), \
                        mock.patch.object(check_step.time, "sleep", side_effect=lambda seconds: events.append(("grace", seconds))), \
                        mock.patch.object(check_step, "end_pids", side_effect=lambda pids, _: events.append(("end", pids))), \
                        mock.patch.object(check_step, "files_in", return_value=["x"]), \
                        mock.patch.object(check_step.shutil, "rmtree") as remove, contextlib.redirect_stderr(io.StringIO()) as err:
                    self.assertNotEqual(check_step.check(["unused"], "private", cancelled), 0)
                    self.assertEqual(events, [(7, signal.SIGHUP), ("grace", 13 if before_query else 15), ("end", [])])
                    self.assertIn("LEFT x", err.getvalue())
                    self.assertIn("inspection failed", err.getvalue())
                    remove.assert_not_called()

    def test_linux_directory_lookup_preserves_boundaries_and_excludes_itself(self):
        folder = Path("/tmp/private").resolve()
        entries = [Path("/proc/42"), Path("/proc/43"), Path(f"/proc/{os.getpid()}")]
        directories = {"42": str(folder / "remote"), "43": str(folder) + "-other", str(os.getpid()): str(folder)}
        with mock.patch.object(worktree.Path, "resolve", return_value=folder), \
                mock.patch.object(worktree.Path, "exists", return_value=True), \
                mock.patch.object(worktree.Path, "iterdir", return_value=entries), \
                mock.patch.object(worktree.os, "readlink", side_effect=lambda p: directories[p.parent.name]), \
                mock.patch.object(worktree.Path, "read_text", return_value="worker"):
            self.assertEqual(worktree.working_in(folder), {42: "worker"})

    def test_linux_disappearance_and_other_users_are_distinct_from_query_failure(self):
        folder = Path("/tmp/private").resolve()
        plain = "Name:\tworker\nUid:\t501\t501\t501\t501\nGid:\t20\t20\t20\t20\n"
        # a setgid program (tmux's utempter, ssh-agent): its own user cannot read its cwd, as another user's (TERM-1289)
        setgid = plain.replace("Gid:\t20\t20\t20\t20", "Gid:\t20\t5\t5\t5")
        cases = [(FileNotFoundError(), os.getuid(), plain, False), (ProcessLookupError(), os.getuid(), plain, False),
                 (PermissionError(), os.getuid() + 1, plain, False), (PermissionError(), os.getuid(), plain, True),
                 (PermissionError(), os.getuid(), setgid, False), (PermissionError(), os.getuid(), "Name:\tworker\n", True),
                 (OSError("query failed"), os.getuid(), plain, True)]
        for error, uid, status, fails in cases:
            with self.subTest(error=type(error), uid=uid, status=status), \
                    mock.patch.object(worktree.Path, "resolve", return_value=folder), \
                    mock.patch.object(worktree.Path, "exists", return_value=True), \
                    mock.patch.object(worktree.Path, "iterdir", return_value=[Path("/proc/42")]), \
                    mock.patch.object(worktree.os, "readlink", side_effect=error), \
                    mock.patch.object(worktree.Path, "read_text", return_value=status), \
                    mock.patch.object(worktree.Path, "stat", return_value=SimpleNamespace(st_uid=uid)):
                if fails:
                    with self.assertRaises(process_cwd.InspectionError):
                        worktree.working_in(folder)
                else:
                    self.assertEqual(worktree.working_in(folder), {})

    def test_linux_a_capability_this_process_lacks_keeps_a_cwd_as_another_users(self):
        """AC-102: the user's own systemd manager holds a permitted capability, so /proc refuses its cwd to its
        own user; a process with no more capabilities than this one that is refused still fails the inspection."""
        folder = Path("/tmp/private").resolve()
        ids = "Name:\tsystemd\nUid:\t501\t501\t501\t501\nGid:\t20\t20\t20\t20\n"
        more, none = ids + "CapPrm:\t0000000800000000\n", ids + "CapPrm:\t0000000000000000\n"
        for theirs, mine, fails in [(more, none, False), (more, more, True), (none, more, True), (none, none, True)]:
            def read_text(path, *_, theirs=theirs, mine=mine, **__):
                return mine if str(path) == "/proc/self/status" else theirs
            with self.subTest(theirs=theirs[-17:], mine=mine[-17:]), \
                    mock.patch.object(worktree.Path, "resolve", return_value=folder), \
                    mock.patch.object(worktree.Path, "exists", return_value=True), \
                    mock.patch.object(worktree.Path, "iterdir", return_value=[Path("/proc/42")]), \
                    mock.patch.object(worktree.os, "readlink", side_effect=PermissionError()), \
                    mock.patch.object(worktree.Path, "read_text", autospec=True, side_effect=read_text), \
                    mock.patch.object(worktree.Path, "stat", return_value=SimpleNamespace(st_uid=os.getuid())):
                if fails:
                    with self.assertRaises(process_cwd.InspectionError):
                        worktree.working_in(folder)
                else:
                    self.assertEqual(worktree.working_in(folder), {})


if __name__ == "__main__":
    unittest.main()
