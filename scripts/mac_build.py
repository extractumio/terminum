# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""AC-86: a package's macOS half when it is made on another OS. Two Macs' accounts, by their ssh
names in local.mk, do what only a Mac can:

  TM_MAC_RUNNER   the Mac test runner compiles terminumd for both Apple targets from this tree's
                  staged source (scripts/mac_pair_guard.py, sent with the command); it holds no
                  signing identity
  TM_MAC_SIGNER   the Mac signer codesigns those files and signs a release's SHA256SUMS
                  (scripts/mac_signer.py, the forced command of this machine's key there); it runs
                  nothing it is sent

A Mac needs neither: package.py and release.py build and sign there themselves."""
import hashlib
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import tarfile
import tempfile
import threading
import time

import agents
import ci_source

SSH = ["ssh", "-T", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10", "-o", "ServerAliveInterval=30", "-o", "ServerAliveCountMax=3"]
# a 64-bit Mach-O's first eight bytes: its magic, then its CPU
HEADS = {"aarch64-apple-darwin": b"\xcf\xfa\xed\xfe\x0c\x00\x00\x01", "x86_64-apple-darwin": b"\xcf\xfa\xed\xfe\x07\x00\x00\x01"}
PAIR = ("macos-aarch64", "macos-x86_64")
BUSY = 3
SIGNER_WAIT_S = 600


def host(name, what):
    value = os.environ.get(name, "").strip()
    if not value:
        raise agents.Failed(f"{name} is not set: off a Mac, {what} (docs/RELEASING.md \"From Linux\")")
    return value


def rust_version(env):
    """The Rust this machine builds with: the runner builds the Mac pair with the same one."""
    said = subprocess.run(["rustc", "-V"], cwd=agents.TERMINUMD, env=env, capture_output=True, text=True).stdout.split()
    if len(said) < 2:
        raise agents.Failed("rustc does not say its version: the Mac runner cannot be told which Rust to build with")
    return said[1]


def source_archive(folder):
    """This tree's source as the Mac checks stage it, with the Files panel as built here: all four builds embed one UI."""
    built = agents.REPO / "ui/dist"
    if not built.is_dir():
        raise agents.Failed("no ui/dist: build the Files panel first (make ui)")
    source = folder / "source"
    source.mkdir()
    ci_source.stage(agents.REPO, source)
    shutil.copytree(built, source / "ui/dist")
    archive = folder / "source.tgz"
    with tarfile.open(archive, "w:gz") as tar:
        tar.add(source, arcname=".")
    return archive


def beats(pipe, archive, child):
    """The archive, then a heartbeat every two seconds while the runner works: the stream's end stops its build."""
    try:
        with open(archive, "rb") as source:
            shutil.copyfileobj(source, pipe)
        while child.poll() is None:
            pipe.write(b".")
            pipe.flush()
            time.sleep(2)
    except (BrokenPipeError, ValueError):
        pass


def pair(build, aid, into):
    """Both macOS builds, unsigned, compiled on the Mac test runner: written to `into`'s {platform: file}, returned."""
    runner = host("TM_MAC_RUNNER", "the Mac test runner compiles a package's macOS builds")
    env = agents.tool_env()
    guard = Path(__file__).with_name("mac_pair_guard.py").read_text()
    date = env.get("TM_BUILD_DATE") or time.strftime("%Y-%m-%d")
    with tempfile.TemporaryDirectory(prefix="tm-mac-pair-") as folder:
        archive = source_archive(Path(folder))
        size = archive.stat().st_size
        remote = "exec " + shlex.join(["python3", "-c", guard, str(size), rust_version(env), build, aid, date])
        print(f"+ ssh {runner}: both macOS builds, from {size} bytes of source", flush=True)
        with open(Path(folder) / "answer", "w+b") as answer:
            child = subprocess.Popen([*SSH, runner, remote], stdin=subprocess.PIPE, stdout=answer)
            feeder = threading.Thread(target=beats, args=(child.stdin, archive, child), daemon=True)
            feeder.start()
            try:
                status = child.wait()
            finally:
                if child.returncode is None:
                    child.kill()
                    child.wait()
                feeder.join(timeout=5)
                try:
                    child.stdin.close()
                except BrokenPipeError:
                    pass
            if status:
                why = "it builds another package: try again" if status == BUSY else f"exit {status}"
                raise agents.Failed(f"the macOS builds were not made on the Mac test runner ({why})")
            answer.seek(0)
            return {platform: taken(answer, into[platform], agents.TARGETS[platform]) for platform in PAIR}


def taken(answer, path, target):
    """One file of the runner's answer: `terminumd <target> <bytes> <sha256>`, then its bytes."""
    words = answer.readline().decode(errors="replace").split()
    if len(words) != 4 or words[:2] != ["terminumd", target] or not words[2].isdigit():
        raise agents.Failed(f"the Mac test runner's answer lacks {target}")
    data = answer.read(int(words[2]))
    if hashlib.sha256(data).hexdigest() != words[3] or data[:8] != HEADS[target]:
        raise agents.Failed(f"{target} did not arrive whole from the Mac test runner")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)
    return path


def asked(request, data):
    """The signer's answer to one request, waited for while it is busy with another release."""
    signer = host("TM_MAC_SIGNER", "the Mac signer signs a package's macOS builds and a release's SHA256SUMS")
    until = time.monotonic() + SIGNER_WAIT_S
    while True:
        done = subprocess.run([*SSH, signer, f"{request} {len(data)}"], input=data, capture_output=True)
        if done.returncode != BUSY or time.monotonic() >= until:
            break
        time.sleep(20)
    if done.returncode:
        raise agents.Failed(f"the Mac signer refused `{request}`: {done.stderr.decode(errors='replace').strip() or done.returncode}")
    return done.stdout


def codesign(binary, release):
    """`binary` (a macOS terminumd) replaced by the signer's signed copy; a release's is timestamped, by a team."""
    sent = binary.read_bytes()
    head, _, signed = asked(f"codesign {'release' if release else 'dev'}", sent).partition(b"\n")
    words = head.decode(errors="replace").split()
    whole = len(words) == 3 and words[0] == "signed" and words[1] == str(len(signed)) and hashlib.sha256(signed).hexdigest() == words[2]
    if not whole or signed[:8] != sent[:8]:   # the file sent, for the same CPU
        raise agents.Failed(f"the signed {binary.name} did not arrive whole from the Mac signer: not packed")
    with tempfile.NamedTemporaryFile(dir=binary.parent, delete=False) as fresh:
        fresh.write(signed)
    os.chmod(fresh.name, 0o755)
    os.replace(fresh.name, binary)


def sign(sums):
    """SHA256SUMS.sig beside `sums`, from the signer's release key; release.py checks it against release-signers."""
    sums.with_name("SHA256SUMS.sig").write_bytes(asked("sign", sums.read_bytes()))
