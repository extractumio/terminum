# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""AC-86: on the Mac test runner, build terminumd for both Apple targets from the source a package's
maker on another OS sends. Sent as the SSH command (as ci_mac_guard.py), so nothing is installed
on the runner; Python 3.9 runs it. The source arrives as a gzipped tar of a known length on stdin,
which then carries the client's heartbeats: silence, an end of input or the time cap ends the build
and its process group. One build at a time, in ~/ci/terminum-build, its cargo target kept between
runs under a bound. Each binary goes back on stdout after a line `<name> <target> <bytes>
<sha256>`; the build's own output goes to stderr. Nothing is signed here: this account holds no
signing identity (scripts/mac_signer.py signs).
Exit: 0 built; 1 the build failed; 2 it could not run or the client went; 3 busy."""
import fcntl
import hashlib
import os
from pathlib import Path
import select
import shutil
import signal
import subprocess
import sys
import tarfile
import tempfile
import time

SILENCE = 90
CAP_S = 1800
BOUND_KIB = 15 * 1024 * 1024   # the kept cargo target: past it, built anew
TARGETS = ("aarch64-apple-darwin", "x86_64-apple-darwin")


class Gone(Exception):
    """The client went quiet, closed its end, or the build ran past its cap."""


class Lease:
    """As ci_mac_guard.py's (each guard is sent alone, so neither imports the other), with a cap."""

    def __init__(self):
        self.stopped = False
        self.last = time.monotonic()
        self.until = self.last + CAP_S

    def stop(self, *_):
        self.stopped = True

    def read(self, size):
        now = time.monotonic()
        if self.stopped or now - self.last >= SILENCE or now >= self.until:
            raise Gone()
        if not select.select([0], [], [], 0.25)[0]:
            return b""
        data = os.read(0, size)
        if not data:
            raise Gone()
        self.last = time.monotonic()
        return data


def unpack(archive, folder):
    """The source into `folder`, member by member: one that would land outside it through the links already
    unpacked, points outside it, or is no file, folder or link ends the unpacking."""
    root = os.path.realpath(folder)
    with tarfile.open(fileobj=archive, mode="r:gz") as tar:
        for member in tar:
            target = os.path.realpath(os.path.join(root, member.name))
            link = os.path.realpath(os.path.join(os.path.dirname(target), member.linkname)) if member.issym() else root
            inside = all(p == root or p.startswith(root + os.sep) for p in (target, link))
            if not inside or not (member.isfile() or member.isdir() or member.issym()):
                raise ValueError(f"the source archive holds {member.name!r}: not unpacked")
            tar.extract(member, root)


def waited(command, lease, **options):
    """`command`'s exit status, in a process group of its own that ends with the lease."""
    child = subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=sys.stderr, start_new_session=True, **options)
    try:
        while child.poll() is None:
            lease.read(4096)
        return child.returncode
    finally:
        if child.returncode is None:
            os.killpg(child.pid, signal.SIGKILL)
            child.wait()


def bounded(target):
    """The kept cargo target, removed once past its bound: the next build is from nothing."""
    if not target.is_dir():
        return
    used = subprocess.run(["du", "-sk", str(target)], capture_output=True, text=True).stdout.split()
    if used and used[0].isdigit() and int(used[0]) > BOUND_KIB:
        shutil.rmtree(target)


def build(home, lease, rust, values):
    env = {**os.environ, **values, "CARGO_TARGET_DIR": str(home / "target"), "RUSTUP_TOOLCHAIN": rust, "NO_COLOR": "1",
           "PATH": f"{Path.home() / '.cargo/bin'}:{os.environ.get('PATH', '')}"}
    steps = [["rustup", "toolchain", "install", rust, "--profile", "minimal"], ["rustup", "target", "add", *TARGETS]]
    steps += [["cargo", "build", "--locked", "--release", "--target", target] for target in TARGETS]
    for step in steps:
        print("+", " ".join(step), file=sys.stderr, flush=True)
        status = waited(step, lease, cwd=home / "src/terminumd", env=env)
        if status:
            print(f"mac_pair: {step[0]} exited {status}", file=sys.stderr)
            return 2 if step[0] == "rustup" else 1
    return 0


def run(length, rust, values):
    lease = Lease()
    for number in (signal.SIGTERM, signal.SIGHUP, signal.SIGINT):
        signal.signal(number, lease.stop)
    home = Path.home() / "ci/terminum-build"
    home.mkdir(parents=True, exist_ok=True)
    with (home / ".lock").open("a+") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            print("mac_pair: the runner builds another package", file=sys.stderr)
            return 3
        shutil.rmtree(home / "src", ignore_errors=True)
        (home / "src").mkdir()
        with tempfile.TemporaryFile(dir=home) as archive:
            while length:
                chunk = lease.read(min(length, 65536))
                archive.write(chunk)
                length -= len(chunk)
            archive.seek(0)
            unpack(archive, home / "src")
        bounded(home / "target")
        status = build(home, lease, rust, values)
        if status:
            return status
        for target in TARGETS:
            for name in ("terminumd", "terminumd-agent"):
                data = (home / "target" / target / "release" / name).read_bytes()
                sys.stdout.buffer.write(f"{name} {target} {len(data)} {hashlib.sha256(data).hexdigest()}\n".encode() + data)
        sys.stdout.buffer.flush()
        return 0


if __name__ == "__main__":
    try:
        names = ("TM_BUILD", "TM_AGENT_ID", "TM_BUILD_DATE")
        sys.exit(run(int(sys.argv[1]), sys.argv[2], dict(zip(names, sys.argv[3:6]))))
    except Gone:
        print("mac_pair: the client went, or the build ran past its cap: ended", file=sys.stderr)
        sys.exit(2)
    except Exception as error:
        print(f"mac_pair: {error}", file=sys.stderr)
        sys.exit(2)
