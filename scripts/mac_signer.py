#!/usr/bin/python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""AC-86: the Mac signer, for a release made on another OS. The maintainer installs this file on
a Mac account that holds the Developer ID and the release key, as the forced command of an ssh
key only the release's machine holds (docs/RELEASING.md "From Linux"); macOS's own Python runs it.
It signs bytes and runs nothing it receives:

  codesign dev|release <bytes>   a terminumd for macOS on stdin; back: `signed <bytes> <sha256>`
                                 and the signed file (release: timestamped, its Team ID checked)
  sign <bytes>                   a release's SHA256SUMS on stdin, in package.py's exact shape;
                                 back: its signature in the terminum-release namespace
  store-passphrase               the maintainer's, at this Mac, never over the forced command:
                                 asks for the release key's passphrase and keeps it in the keychain
  new-key                        likewise: a new release key at release_key, where none is, its
                                 passphrase random and kept in the keychain alone (no one types or
                                 sees it); back: its public line, for scripts/signing_key.py

Settings: ~/.config/terminum-signer/config, `name = value` lines: identity, keychain,
keychain_password_file, release_key, lock (a folder; another product's releases on this Mac take
the same one). The keychain is unlocked only around one signature and locks itself after five
minutes if this program is killed (that setting stays on the keychain named). The account's sshd must
accept no TM_* variable from a client. Every request is a line in ~/.config/terminum-signer/journal.
Exit: 0 signed; 1 refused or failed; 3 busy."""
import getpass
import hashlib
import os
from pathlib import Path
import re
import secrets
import shutil
import signal
import subprocess
import sys
import tempfile
import time

HOME = Path.home() / ".config/terminum-signer"
SIGN_ID = "io.terminum.terminumd"
NAMESPACE = "terminum-release"
SERVICE = "terminum-release-key"
SECURITY = "/usr/bin/security"
MACHO = (b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe")
BINARY_MAX = 256 * 1024 * 1024
SUMS = re.compile(rb"# release (v\d+(?:\.\d+)*)\n(?:[0-9a-f]{64}  (?:terminum\.tar\.gz|terminum-macos\.tar\.gz|install\.sh)\n){3}")


class Refused(Exception):
    pass


class Busy(Exception):
    pass


def settings():
    path = HOME / "config"
    if not path.is_file():
        raise Refused(f"no settings at {path}")
    found = {}
    for line in path.read_text().splitlines():
        name, mark, value = line.partition("=")
        if mark and not line.lstrip().startswith("#"):
            found[name.strip()] = os.path.expanduser(value.strip())
    missing = [name for name in ("identity", "keychain", "keychain_password_file") if not found.get(name)]
    if missing:
        raise Refused(f"{path} lacks {', '.join(missing)}")
    return found


def journal(*words):
    HOME.mkdir(parents=True, exist_ok=True, mode=0o700)
    client = os.environ.get("SSH_CONNECTION", "local").split()[0]
    with open(HOME / "journal", "a") as log:
        log.write(" ".join([time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), client, *words]) + "\n")


def received(limit):
    """Exactly the bytes the request names, from stdin."""
    words = os.environ.get("SSH_ORIGINAL_COMMAND", "").split()
    size = int(words[-1]) if words and re.fullmatch(r"[0-9]{1,10}", words[-1]) else 0
    if not 0 < size <= limit:
        raise Refused(f"a request names its input's size, at most {limit} bytes")
    data = sys.stdin.buffer.read(size)
    if len(data) != size:
        raise Refused(f"the input ended after {len(data)} of {size} bytes")
    return data


def security(*lines):
    """`security`'s commands through its stdin: a password never shows in a process's arguments."""
    done = subprocess.run([SECURITY, "-i"], input="\n".join(lines) + "\n", capture_output=True, text=True, timeout=60)
    if done.returncode or "error" in done.stderr.lower():
        raise Refused(f"the keychain refused ({done.stderr.strip().splitlines()[-1] if done.stderr.strip() else done.returncode})")


def quoted(text):
    return '"' + text.replace("\\", "\\\\").replace('"', '\\"') + '"'


class Keychain:
    """The keychain unlocked for one signature, alone: under the lock folder another product's
    releases on this Mac take (their `run` and `pid` files; a dead holder's lock is cleared)."""

    def __init__(self, found):
        self.path = found["keychain"]
        self.password = Path(found["keychain_password_file"])
        self.lock = Path(found.get("lock") or HOME / "lock")

    def held(self):
        try:
            os.kill(int((self.lock / "pid").read_text().split()[0]), 0)
            return True
        except PermissionError:
            return True   # alive, another user's
        except (OSError, ValueError, IndexError):
            return not (self.lock / "run").is_file()   # no `run` yet: being taken just now, by someone

    def __enter__(self):
        self.lock.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
        for attempt in (1, 2):
            try:
                self.lock.mkdir()
                break
            except FileExistsError:
                if attempt == 2 or self.held():
                    raise Busy()
                stale = self.lock.with_name(f"{self.lock.name}.stale-{os.getpid()}")
                try:
                    self.lock.rename(stale)   # one of two signers that both saw it dead wins; the other is busy
                except OSError:
                    raise Busy()
                shutil.rmtree(stale, ignore_errors=True)
        try:
            (self.lock / "pid").write_text(f"{os.getpid()}\n")
            (self.lock / "run").write_text(f"terminum-signer-{os.getpid()}\n")
            security(f"unlock-keychain -p {quoted(self.password.read_text().strip())} {quoted(self.path)}",
                     f"set-keychain-settings -l -t 300 {quoted(self.path)}")
            if subprocess.run([SECURITY, "show-keychain-info", self.path], capture_output=True, timeout=30).returncode:
                raise Refused("the keychain did not unlock")
        except BaseException:
            self.__exit__()
            raise
        return self

    def __exit__(self, *_):
        if subprocess.run([SECURITY, "lock-keychain", self.path], capture_output=True).returncode:
            journal("warning", "lock-keychain failed: the keychain locks itself within five minutes")
        shutil.rmtree(self.lock, ignore_errors=True)


def codesign(kind, found):
    data = received(BINARY_MAX)
    if kind not in ("dev", "release") or data[:4] not in MACHO:
        raise Refused("codesign dev|release <bytes>, of a Mach-O file")
    with tempfile.TemporaryDirectory(prefix="tm-signer-") as folder:
        binary = Path(folder) / "terminumd"
        binary.write_bytes(data)
        stamp = "--timestamp" if kind == "release" else "--timestamp=none"
        with Keychain(found):
            done = subprocess.run(["codesign", "--force", "-s", found["identity"], "--keychain", found["keychain"],
                                   "-i", SIGN_ID, stamp, str(binary)], capture_output=True, text=True, timeout=300)
        if done.returncode:
            raise Refused(f"codesign: {done.stderr.strip()}")
        info = subprocess.run(["codesign", "-dv", str(binary)], capture_output=True, text=True).stderr
        team = re.search(r"^TeamIdentifier=(?!not set)(\S+)$", info, re.M)
        if f"Identifier={SIGN_ID}\n" not in info or (kind == "release" and not team):
            raise Refused(f"the result is not signed by a team as {SIGN_ID}")
        signed = binary.read_bytes()
    digest = hashlib.sha256(signed).hexdigest()
    journal("codesign", kind, f"in={hashlib.sha256(data).hexdigest()}", f"out={digest}", f"team={team.group(1) if team else 'none'}")
    sys.stdout.buffer.write(f"signed {len(signed)} {digest}\n".encode() + signed)


def with_key(found, command, **options):
    """`command` (ssh-keygen on the release key) with this program as its askpass: the passphrase comes from the
    unlocked keychain, the key is never put in an agent."""
    env = {name: value for name, value in os.environ.items() if not name.startswith("SSH_")}   # no agent; no sign of ssh
    env.update(SSH_ASKPASS=str(Path(__file__).resolve()), SSH_ASKPASS_REQUIRE="force", TM_SIGNER_ASKPASS=found["keychain"])
    with Keychain(found):
        return subprocess.run(command, env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True,
                              timeout=60, start_new_session=True, **options)


def release_key(found):
    key = Path(found.get("release_key") or "")
    if not key.is_file():
        raise Refused(f"no release key at {key or 'release_key (unset)'}")
    return key


def sign(found):
    text = received(4096)
    shape = SUMS.fullmatch(text)
    if not shape or len(set(text.split()[4::2])) != 3:
        raise Refused("sign takes a release's SHA256SUMS as package.py writes it, nothing else")
    key = release_key(found)
    with tempfile.TemporaryDirectory(prefix="tm-signer-") as folder:
        sums = Path(folder) / "SHA256SUMS"
        sums.write_bytes(text)
        done = with_key(found, ["ssh-keygen", "-Y", "sign", "-q", "-f", str(key), "-n", NAMESPACE, str(sums)])
        signature = Path(folder) / "SHA256SUMS.sig"
        if done.returncode or not signature.is_file():
            raise Refused(f"ssh-keygen: {done.stderr.strip()} (the passphrase: store-passphrase, at this Mac)")
        journal("sign", shape.group(1).decode(), f"sha256={hashlib.sha256(text).hexdigest()}")
        sys.stdout.write(signature.read_text())


def forget(found):
    """The stored passphrase deleted, if there is one (the keychain unlocked)."""
    subprocess.run([SECURITY, "delete-generic-password", "-s", SERVICE, "-a", "terminum", found["keychain"]],
                   capture_output=True, timeout=60)


def keep(found, secret):
    """`secret` the stored passphrase, over any earlier one, through security's stdin."""
    with Keychain(found):
        forget(found)
        security(f"add-generic-password -s {SERVICE} -a terminum -T {SECURITY} -w {quoted(secret)} {quoted(found['keychain'])}")


def fingerprint(public):
    words = subprocess.run(["ssh-keygen", "-lf", "-"], input=public, capture_output=True, text=True).stdout.split()
    return words[1] if len(words) > 1 else "?"


def store_passphrase(found):
    """The maintainer's own step: the passphrase typed here is kept; one that does not open the key is not. A stored
    one that opens the key is never replaced: new-key's is known to no one but the keychain and its backup."""
    key = release_key(found)
    if not with_key(found, ["ssh-keygen", "-y", "-f", str(key)]).returncode:
        raise Refused(f"the stored passphrase opens {key} already: nothing changed")
    keep(found, getpass.getpass(f"Passphrase of {key}: "))
    shown = with_key(found, ["ssh-keygen", "-y", "-f", str(key)])
    if shown.returncode:
        with Keychain(found):
            forget(found)
        raise Refused(f"the passphrase does not open {key}, nothing kept: {shown.stderr.strip()}")
    print(f"stored; it opens the key {fingerprint(shown.stdout)}")


def new_key(found):
    """A new release key where release_key names no file: an old key there is the maintainer's to move. Its
    passphrase is random and only in the keychain; a key that it does not open goes, with the passphrase."""
    key = Path(found.get("release_key") or "")
    public = Path(f"{key}.pub")
    if not key.name:
        raise Refused("release_key is not set")
    if key.exists() or public.exists():
        raise Refused(f"release_key {key} names a key already: a new one goes to a path of its own")
    key.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    try:
        keep(found, secrets.token_urlsafe(32))
        made = with_key(found, ["ssh-keygen", "-q", "-t", "ed25519", "-C", NAMESPACE, "-f", str(key)])
        shown = made if made.returncode else with_key(found, ["ssh-keygen", "-y", "-f", str(key)])
        line = public.read_text().strip() if public.is_file() else ""
        if shown.returncode or not line or line.split()[:2] != shown.stdout.split()[:2]:
            raise Refused(f"no new key: {shown.stderr.strip() or 'it did not open'}")
    except BaseException:   # a refusal, a timeout, a busy keychain or a dropped client: nothing half made stays
        key.unlink(missing_ok=True)
        public.unlink(missing_ok=True)
        try:
            with Keychain(found):
                forget(found)
        except (Busy, Refused, OSError):
            journal("warning", "new-key: the stored passphrase of a key not made could not be deleted")
        raise
    journal("new-key", fingerprint(line))
    print(f"{line}\n{fingerprint(line)}")


def main():
    over_ssh = any(name in os.environ for name in ("SSH_ORIGINAL_COMMAND", "SSH_CONNECTION"))
    if os.environ.get("TM_SIGNER_ASKPASS") and not over_ssh:   # ssh-keygen's question inside with_key, never a client's
        os.execv(SECURITY, [SECURITY, "find-generic-password", "-s", SERVICE, "-a", "terminum", "-w", os.environ["TM_SIGNER_ASKPASS"]])
    forced = "SSH_ORIGINAL_COMMAND" in os.environ
    words = os.environ["SSH_ORIGINAL_COMMAND"].split() if forced else sys.argv[1:]
    verb = words[0] if words else ""
    for number in (signal.SIGTERM, signal.SIGHUP):   # a dropped client: the keychain is locked, the lock given back
        signal.signal(number, lambda *_: sys.exit(1))
    try:
        if verb == "codesign" and len(words) == 3:
            codesign(words[1], settings())
        elif verb == "sign" and len(words) == 2:
            sign(settings())
        elif verb == "store-passphrase" and not forced:
            store_passphrase(settings())
        elif verb == "new-key" and not forced:
            new_key(settings())
        else:
            raise Refused("codesign dev|release <bytes> | sign <bytes>")
    except Busy:
        print("mac_signer: the signer is busy with another release", file=sys.stderr)
        return 3
    except (Refused, subprocess.TimeoutExpired, OSError) as error:
        journal("refused", verb or "-", str(error).replace("\n", " ")[:200])
        print(f"mac_signer: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
