# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""AC-104: the runner owns its checkout from source transfer through cancellation cleanup.
Sent as the SSH command so acquiring the lock does not depend on the previous checkout."""
from contextlib import contextmanager
import fcntl
import os
from pathlib import Path
import select
import shutil
import signal
import subprocess
import sys
import tempfile
import time

SILENCE = 90
EXCLUDES = (".git", "target", "node_modules", "ui/dist", "dist", ".toolchain", "local.mk",
            "CLAUDE.local.md", "MEMORY.md", "project-memory", ".env*", "workspaces.json", ".claude", ".codex")


class Disconnected(Exception):
    pass


class CleanupFailed(Exception):
    """Preserve the lock marker and private root when recovery cannot verify ownership."""


class Lease:
    def __init__(self):
        self.stopped = False
        self.last = time.monotonic()

    def stop(self, *_):
        self.stopped = True

    def read(self, size):
        if self.stopped or time.monotonic() - self.last >= SILENCE:
            raise Disconnected()
        if not select.select([0], [], [], 0.25)[0]:
            return b""
        data = os.read(0, size)
        if not data:
            raise Disconnected()
        self.last = time.monotonic()
        return data


def check_abandoned(ci, folder):
    """The supervisor can be gone while its check shell or detached tmux is still alive."""
    if not folder or not Path(folder).is_dir():
        return
    sys.path.insert(0, str(ci / "terminum/scripts"))
    from check_step import own_processes
    from worktree import working_in
    if own_processes(folder, None) or working_in(ci / "terminum"):
        print(f"ci_mac: previous runner still has processes; inspect {folder}", file=sys.stderr)
        raise SystemExit(3)


@contextmanager
def checkout(ci):
    # flock is released by the kernel. The symlink keeps pinned mkdir-based clients out;
    # their final rmdir cannot remove it. Only this flock's holder can replace our marker.
    ci.mkdir(exist_ok=True)
    record = ci / ".terminum-owner"
    marker = ci / "terminum.lock"
    with record.open("a+") as owner:
        try:
            fcntl.flock(owner, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            owner.seek(0)
            print("ci_mac: runner busy:", owner.readline(160).strip(), file=sys.stderr)
            raise SystemExit(3)
        try:
            marker.symlink_to(record.name)
        except FileExistsError:
            if not (marker.is_symlink() and os.readlink(marker) == record.name):
                print("ci_mac: older runner lock at ~/ci/terminum.lock; verify its owner before removal", file=sys.stderr)
                raise SystemExit(3)
            owner.seek(0)
            previous = owner.readline(256)
            if previous.startswith("cleanup incomplete"):
                raise CleanupFailed(previous.strip())
            previous_root = owner.readline(256).strip()
            if owner.readline(32).strip() == "checks":
                check_abandoned(ci, previous_root)
            if previous_root and Path(previous_root).is_dir():
                print(f"ci_mac: prior supervisor exited abruptly; its temporary files remain in {previous_root}", file=sys.stderr)
        owner.seek(0)
        owner.truncate()
        owner.write(f"pid {os.getpid()}, started {time.strftime('%Y-%m-%d %H:%M:%S UTC', time.gmtime())}\n")
        owner.flush()
        work = None
        keep = False
        try:
            work = tempfile.mkdtemp(prefix="tm-mac-", dir="/tmp")
            owner.write(os.path.realpath(work) + "\n")
            owner.flush()
            yield os.path.realpath(work), owner
        except CleanupFailed as error:
            keep = True
            owner.seek(0)
            owner.truncate()
            owner.write(f"cleanup incomplete in {work}: {error}\n")
            raise
        finally:
            if not keep:
                try:
                    if work:
                        shutil.rmtree(work)
                finally:
                    marker.unlink()


def setup(command, lease, lock, stdin=subprocess.DEVNULL):
    child = subprocess.Popen(command, start_new_session=True, stdin=stdin, pass_fds=(lock,))
    try:
        while child.poll() is None:
            lease.read(4096)
        if child.returncode:
            raise RuntimeError(f"{command[0]} exited {child.returncode}")
    finally:
        if child.returncode is None:
            os.killpg(child.pid, signal.SIGKILL)
            child.wait()


def checks(tree, node, lease, folder, lock):
    sys.path.insert(0, str(tree / "scripts"))
    from check_cancel import recover, unreaped_status
    import owned_children

    env = {**os.environ, "TMPDIR": folder, "TMUX_TMPDIR": folder, "TM_TEST_CHILDREN_FILE": owned_children.path(folder)}
    child = subprocess.Popen(["bash", "-l", "scripts/ci_mac_checks.sh", node], cwd=tree, env=env,
                             stdin=subprocess.DEVNULL, start_new_session=True, pass_fds=(lock,))
    try:
        while (status := unreaped_status(child)) is None:
            lease.read(4096)
        return 2 if status == 4 else int(status != 0)
    finally:
        try:
            # Keep the leader unreaped: its PID and private group cannot be reused.
            # A shell that already exited (e.g. on a broken output pipe) can still
            # have left a daemonized tmux or a pane in the private root.
            if unreaped_status(child) is None:
                os.killpg(child.pid, signal.SIGTERM)
                until = time.monotonic() + 15
                while unreaped_status(child) is None and time.monotonic() < until:
                    time.sleep(0.1)
            recover(child, owned_children.identity(child.pid), folder)
        except Exception as error:
            if child.returncode is None:
                try:
                    os.killpg(child.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                child.wait()
            raise CleanupFailed(f"inspect {folder} before releasing ~/ci/terminum.lock: {error}") from error


def run(length, node):
    lease = Lease()
    for number in (signal.SIGTERM, signal.SIGHUP, signal.SIGINT):
        signal.signal(number, lease.stop)
    ci = Path.home() / "ci"
    with checkout(ci) as (work, owner):
        return transfer_and_run(length, node, ci, work, lease, owner)


def transfer_and_run(length, node, ci, work, lease, owner):
    lock = owner.fileno()
    source = Path(work) / "source"
    source.mkdir()
    with tempfile.TemporaryFile(dir=work) as archive:
        while length:
            chunk = lease.read(min(length, 65536))
            archive.write(chunk)
            length -= len(chunk)
        archive.seek(0)
        setup(["tar", "-xzf", "-", "-C", str(source)], lease, lock, stdin=archive)
    tree = ci / "terminum"
    tree.mkdir(exist_ok=True)
    setup(["rsync", "-a", "--delete", *["--exclude=" + name for name in EXCLUDES],
           str(source) + "/", str(tree) + "/"], lease, lock)
    # During transfer the tar/rsync group inherits the lock; no test can exist yet.
    # Enable stale-process inspection only once its code is installed.
    shutil.rmtree(source)
    owner.write("checks\n")
    owner.flush()
    return checks(tree, node, lease, work, lock)


if __name__ == "__main__":
    try:
        sys.exit(run(int(sys.argv[1]), sys.argv[2]))
    except Disconnected:
        print("ci_mac: client disconnected; runner ended its checks", file=sys.stderr)
        sys.exit(2)
    except Exception as error:
        print(f"ci_mac: runner setup or cleanup failed: {error}", file=sys.stderr)
        sys.exit(2)
