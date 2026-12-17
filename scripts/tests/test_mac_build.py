# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""AC-86: a package made off a Mac gets its macOS pair from the Mac test runner and its signatures
from the Mac signer. The runner's guard and the signer run here for real, in a private home, behind
a stand-in `ssh` and stand-ins of the Mac's own `cargo`, `rustup`, `codesign` and `security`; the
release signature is a real one, by a throwaway key with a passphrase."""
import contextlib
import hashlib
import io
import os
from pathlib import Path
import signal
import subprocess
import sys
import tarfile
import tempfile
import time
import unittest
from unittest import mock

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))
import agents  # noqa: E402
import mac_build  # noqa: E402
import mac_pair_guard  # noqa: E402
import package  # noqa: E402
import release  # noqa: E402
from testrun import short_tmp  # noqa: E402

MACHO = mac_build.HEADS["aarch64-apple-darwin"]
CARGO = """case "$1" in
  build) out="$CARGO_TARGET_DIR/$5/release"; mkdir -p "$out"
         [ -z "$FAIL_BUILD" ] || { echo "error: could not compile" >&2; exit 101; }
         case "$5" in aarch64*) cpu='\\014' ;; *) cpu='\\007' ;; esac
         printf "\\317\\372\\355\\376$cpu\\000\\000\\001 %s %s %s %s " "$5" "$TM_AGENT_ID" "$TM_BUILD" "$RUSTUP_TOOLCHAIN" > "$out/terminumd"
         cp "$out/terminumd" "$out/terminumd-agent"
         cat ../ui/dist/panel.js >> "$out/terminumd" ;;
esac"""
SECURITY = """state="$HOME/keychain"
printf 'argv: %s\\n' "$*" >> "$state.log"
case "$1" in
  -i) while read -r line; do
        printf 'stdin: %s\\n' "$line" >> "$state.log"
        case "$line" in
          unlock-keychain*'"kc pass"'*) : > "$state.unlocked" ;;
          add-generic-password*) [ -e "$state.item" ] && { echo "add-generic-password: returned -25299" >&2; continue; }
                                 printf '%s\\n' "$line" | sed -E 's/.* -w "([^"]*)".*/\\1/' > "$state.item" ;;
        esac
      done ;;
  show-keychain-info) [ -e "$state.unlocked" ] ;;
  lock-keychain) rm -f "$state.unlocked" ;;
  delete-generic-password) [ -e "$state.unlocked" ] && [ -e "$state.item" ] && rm "$state.item" ;;
  find-generic-password) [ -e "$state.unlocked" ] && { cat "$state.item" 2>/dev/null || printf '%s\\n' "key pass"; } ;;
esac"""
CODESIGN = """case "$1" in
  -dv) echo "Identifier=io.terminum.terminumd" >&2; echo "TeamIdentifier=${FAKE_TEAM:-ABCDE12345}" >&2 ;;
  *) [ -e "$HOME/keychain.unlocked" ] || { echo "errSecInternalComponent" >&2; exit 1; }
     for last; do :; done; printf ' signed:%s' "$*" >> "$last" ;;
esac"""


class Fixture(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="tm-macb-", dir=short_tmp())
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.home = self.root / "home"
        self.bin = self.root / "bin"
        for folder in (self.home, self.bin):
            folder.mkdir()
        env = mock.patch.dict(os.environ, {"HOME": str(self.home), "PATH": f"{self.bin}:{os.environ['PATH']}",
                                           "TM_MAC_RUNNER": "mac-runner", "TM_MAC_SIGNER": "mac-signer"})
        env.start()
        self.addCleanup(env.stop)
        for name in ("SSH_ORIGINAL_COMMAND", "SSH_CONNECTION", "SSH_CLIENT"):   # the Mac test runner works over ssh
            os.environ.pop(name, None)

    def command(self, name, script):
        path = self.bin / name
        path.write_text("#!/bin/bash\n" + script + "\n")
        path.chmod(0o700)
        return path


class RunnerTest(Fixture):
    """The Mac test runner's side: scripts/mac_pair_guard.py, sent with the command."""

    def setUp(self):
        super().setUp()
        self.command("ssh", 'exec bash -c "${@: -1}"')
        self.command("rustup", 'echo "rustup $*" >> "$HOME/rustup.log"')
        self.command("cargo", CARGO)
        source = self.root / "source"
        (source / "terminumd").mkdir(parents=True)
        (source / "ui/dist").mkdir(parents=True)
        (source / "ui/dist/panel.js").write_text("the panel as built here")
        self.archive = self.root / "source.tgz"
        with tarfile.open(self.archive, "w:gz") as tar:
            tar.add(source, arcname=".")
        staged = mock.patch.object(mac_build, "source_archive", return_value=self.archive)
        staged.start()
        self.addCleanup(staged.stop)

    def pair(self):
        into = {platform: self.root / "got" / platform for platform in mac_build.PAIR}
        with mock.patch.object(mac_build, "rust_version", return_value="1.98.1"):
            return mac_build.pair("v9.0.0", "aid123", into)

    def test_both_builds_come_back_whole_and_name_this_build(self):
        got = self.pair()
        self.assertEqual(sorted(got), sorted(mac_build.PAIR))
        for platform, path in got.items():
            self.assertTrue((path / "terminumd-agent").is_file())
            path = path / "terminumd"
            words = path.read_bytes()[8:].split(b" ")
            self.assertEqual(words[:4], [b"", agents.TARGETS[platform].encode(), b"aid123", b"v9.0.0"], "built there with this build's ids")
            self.assertEqual(words[4], b"1.98.1", "with this machine's Rust")
            self.assertTrue(path.read_bytes().endswith(b"the panel as built here"), "from the source sent, its panel included")
        self.assertIn("rustup target add aarch64-apple-darwin x86_64-apple-darwin", (self.home / "rustup.log").read_text())

    def test_a_failed_build_a_busy_runner_and_a_missing_runner_are_said(self):
        with mock.patch.dict(os.environ, {"FAIL_BUILD": "1"}), self.assertRaises(agents.Failed) as failed:
            self.pair()
        self.assertIn("exit 1", str(failed.exception))
        import fcntl
        folder = self.home / "ci/terminum-build"
        with (folder / ".lock").open("a+") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            with self.assertRaises(agents.Failed) as busy:
                self.pair()
        self.assertIn("builds another package", str(busy.exception))
        with mock.patch.dict(os.environ, {"TM_MAC_RUNNER": " "}), self.assertRaises(agents.Failed) as unset:
            self.pair()
        self.assertIn("TM_MAC_RUNNER is not set", str(unset.exception))

    def test_an_answer_that_is_cut_or_no_mach_o_is_refused(self):
        body = MACHO + b"x" * 8
        good = f"terminumd aarch64-apple-darwin {len(body)} {hashlib.sha256(body).hexdigest()}\n".encode() + body
        self.assertEqual(mac_build.taken(io.BytesIO(good), self.root / "a/terminumd", "aarch64-apple-darwin").read_bytes(), body)
        script = b"#!/bin/sh\n"
        intel = mac_build.HEADS["x86_64-apple-darwin"] + b"x" * 4   # another CPU's file under this one's name
        for answer in (good[:-3], good.replace(b"aarch64", b"x86_64"), b"",
                       f"terminumd aarch64-apple-darwin {len(intel)} {hashlib.sha256(intel).hexdigest()}\n".encode() + intel,
                       f"terminumd aarch64-apple-darwin {len(script)} {hashlib.sha256(script).hexdigest()}\n".encode() + script):
            with self.subTest(answer=answer[:40]), self.assertRaises(agents.Failed):
                mac_build.taken(io.BytesIO(answer), self.root / "b/terminumd", "aarch64-apple-darwin")
        self.assertFalse((self.root / "b").exists(), "nothing refused is written")

    def test_the_runner_unpacks_nothing_outside_its_folder(self):
        for name, link in (("../escaped", None), ("/tmp/absolute", None), ("inside", "../../outside")):
            data = io.BytesIO()
            with tarfile.open(fileobj=data, mode="w:gz") as tar:
                member = tarfile.TarInfo(name)
                if link:
                    member.type, member.linkname = tarfile.SYMTYPE, link
                tar.addfile(member, None if link else io.BytesIO(b""))
            data.seek(0)
            folder = self.root / "unpacked"
            folder.mkdir(exist_ok=True)
            with self.subTest(name=name), self.assertRaises(ValueError):
                mac_pair_guard.unpack(data, folder)
            self.assertEqual(list(folder.iterdir()), [])

    def test_a_chain_of_links_unpacks_nothing_outside_either(self):
        data = io.BytesIO()
        with tarfile.open(fileobj=data, mode="w:gz") as tar:
            for name, link in (("a", "."), ("d", "a/.."), ("d/evil", None)):   # each inside, read alone
                member = tarfile.TarInfo(name)
                if link:
                    member.type, member.linkname = tarfile.SYMTYPE, link
                tar.addfile(member, None if link else io.BytesIO(b""))
        data.seek(0)
        folder = self.root / "chained/inner"
        folder.mkdir(parents=True)
        with self.assertRaises(ValueError):
            mac_pair_guard.unpack(data, folder)
        self.assertEqual([p.name for p in (self.root / "chained").iterdir()], ["inner"], "nothing beside the folder")

    def test_a_client_that_goes_quiet_ends_the_build(self):
        lease = mac_pair_guard.Lease()
        lease.last -= mac_pair_guard.SILENCE
        with self.assertRaises(mac_pair_guard.Gone):
            lease.read(1)
        capped = mac_pair_guard.Lease()
        capped.until = capped.last
        with self.assertRaises(mac_pair_guard.Gone):
            capped.read(1)

    def test_off_a_mac_the_agents_build_takes_the_pair_from_the_runner_once(self):
        def made(build, aid, into):
            for platform, path in into.items():
                path.mkdir(parents=True, exist_ok=True)
                for name in agents.BINARIES:
                    (path / name).write_bytes(MACHO + f" {aid} {said or build} ".encode())
            return dict(into)
        said = None
        with mock.patch.object(agents, "agent_id", return_value="aid1"), mock.patch.object(agents, "DIST", self.root / "dist"), \
                mock.patch.object(agents, "native", return_value="linux-x86_64"), \
                mock.patch.object(mac_build, "pair", side_effect=made) as pair:
            got = agents.build(list(mac_build.PAIR), "v1.2.3")
            self.assertEqual(pair.call_count, 1, "both in one run of the runner")
            self.assertEqual(sorted(p.name for p in (self.root / "dist").iterdir()), sorted(mac_build.PAIR), "a folder per platform, no other")
            self.assertTrue(all(b"v1.2.3" in path.read_bytes() for path in got.values()))
            agents.build(list(mac_build.PAIR), "v1.2.3")
            self.assertEqual(pair.call_count, 1, "the same build: the cached pair")
            said = "another-build"
            with self.assertRaises(agents.Failed):
                agents.build(list(mac_build.PAIR), "v1.2.4")   # one that names another build is never kept


class SignerTest(Fixture):
    """The Mac signer's side: scripts/mac_signer.py as the forced command, with the Mac's `security` stood in."""

    def setUp(self):
        super().setUp()
        security = self.command("security", SECURITY)
        self.command("codesign", CODESIGN)
        self.signer = self.root / "terminum-signer"
        text = (SCRIPTS / "mac_signer.py").read_text()
        self.assertIn('SECURITY = "/usr/bin/security"', text)
        self.signer.write_text(text.replace('SECURITY = "/usr/bin/security"', f'SECURITY = "{security}"'))
        self.signer.chmod(0o700)
        self.command("ssh", f'SSH_ORIGINAL_COMMAND="${{@: -1}}" SSH_CONNECTION="192.0.2.7 1 192.0.2.8 22" exec /usr/bin/python3 {self.signer}')
        self.key = self.root / "release-key"
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "key pass", "-C", "test", "-f", str(self.key)], check=True)
        self.config = self.home / ".config/terminum-signer"
        self.config.mkdir(parents=True)
        (self.home / "kc-pass").write_text("kc pass\n")
        (self.config / "config").write_text(
            "# the signer's settings\nidentity = Developer ID Application: Alex (ABCDE12345)\nkeychain = ~/release.keychain-db\n"
            f"keychain_password_file = ~/kc-pass\nrelease_key = {self.key}\nlock = ~/.other-release/lock\n")
        self.signers = self.root / "signers"
        self.signers.write_text(f'{release.NAMESPACE} namespaces="{release.NAMESPACE}" {self.key.with_suffix(".pub").read_text()}')
        self.binary = self.root / "terminumd"
        self.binary.write_bytes(MACHO + b"built")
        self.binary.chmod(0o755)
        self.sums = self.root / "SHA256SUMS"
        self.sums.write_text("# release v9.0.0\n" + "".join(f"{'ab' * 32}  {name}\n" for name in (package.TARBALL, package.MAC_TARBALL, "install.sh")))

    def asks(self, request, data=b""):
        return subprocess.run(["ssh", "mac-signer", f"{request} {len(data)}".strip()], input=data, capture_output=True)

    def journal(self):
        path = self.config / "journal"
        return path.read_text().splitlines() if path.exists() else []

    def log(self):
        return (self.home / "keychain.log").read_text()

    def idle(self):
        self.assertFalse((self.home / "keychain.unlocked").exists(), "the keychain is locked again")
        self.assertFalse((self.home / ".other-release/lock").exists(), "the lock is given back")

    def test_a_release_build_comes_back_signed_and_the_keychain_is_locked_again(self):
        mac_build.codesign(self.binary, True)
        signed = self.binary.read_bytes()
        self.assertTrue(signed.startswith(MACHO + b"built signed:--force -s Developer ID Application: Alex (ABCDE12345)"))
        self.assertIn(b"-i io.terminum.terminumd --timestamp ", signed)
        self.assertTrue(os.access(self.binary, os.X_OK), "the package's file keeps its mode")
        self.idle()
        self.assertIn('stdin: unlock-keychain -p "kc pass"', self.log())
        self.assertNotIn("kc pass", "".join(line for line in self.log().splitlines() if line.startswith("argv:")),
                         "the keychain's password never shows in a process's arguments")
        self.assertIn("set-keychain-settings -l -t 300", self.log(), "a killed signer's keychain locks by itself")
        line = self.journal()[-1].split()
        self.assertEqual(line[1:4], ["192.0.2.7", "codesign", "release"])
        self.assertIn(f"out={hashlib.sha256(signed).hexdigest()}", line)
        mac_build.codesign(self.binary, False)
        self.assertIn(b"--timestamp=none", self.binary.read_bytes().split(b" signed:")[-1])

    def test_what_is_no_mach_o_a_wrong_size_or_a_teamless_result_is_refused(self):
        self.binary.write_bytes(b"#!/bin/sh\n")
        with self.assertRaises(agents.Failed) as script:
            mac_build.codesign(self.binary, True)
        self.assertIn("Mach-O", str(script.exception))
        self.assertEqual(self.binary.read_bytes(), b"#!/bin/sh\n", "what was refused stays as it was")
        cut = subprocess.run(["ssh", "mac-signer", "codesign release 100"], input=MACHO, capture_output=True)
        self.assertEqual((cut.returncode, cut.stdout), (1, b""))
        self.binary.write_bytes(MACHO + b"built")
        with mock.patch.dict(os.environ, {"FAKE_TEAM": "not set"}), self.assertRaises(agents.Failed) as team:
            mac_build.codesign(self.binary, True)
        self.assertIn("not signed by a team", str(team.exception))
        self.assertEqual([line.split()[2] for line in self.journal()], ["refused"] * 3, "each refusal is in the journal")
        self.idle()

    def test_a_failed_codesign_and_a_wrong_keychain_password_still_lock_and_give_the_lock_back(self):
        (self.home / "kc-pass").write_text("wrong\n")
        with self.assertRaises(agents.Failed) as locked:
            mac_build.codesign(self.binary, True)
        self.assertIn("did not unlock", str(locked.exception))
        self.idle()

    def test_another_release_holding_the_lock_makes_the_signer_busy_and_a_dead_one_does_not(self):
        lock = self.home / ".other-release/lock"
        lock.mkdir(parents=True)
        (lock / "run").write_text("20261205T000000Z-other\n")
        (lock / "pid").write_text(f"{os.getpid()}\n")
        self.assertEqual(self.asks("codesign release", MACHO).returncode, 3)
        self.assertTrue(lock.is_dir(), "another's lock is left alone")
        with mock.patch.object(mac_build, "SIGNER_WAIT_S", 0), self.assertRaises(agents.Failed):
            mac_build.codesign(self.binary, True)
        ended = subprocess.Popen(["true"])
        ended.wait()
        (lock / "pid").write_text(f"{ended.pid}\n")
        mac_build.codesign(self.binary, True)
        self.idle()

    def test_only_a_releases_sums_are_signed_and_the_signature_is_the_release_keys(self):
        with mock.patch.object(release, "SIGNERS", self.signers):
            release.sign(self.sums)
            self.assertTrue(release.verify(self.sums, self.sums.with_name("SHA256SUMS.sig")))
        self.assertEqual(self.journal()[-1].split()[2:4], ["sign", "v9.0.0"])
        self.assertIn(hashlib.sha256(self.sums.read_bytes()).hexdigest(), self.journal()[-1])
        self.idle()
        good = self.sums.read_text()
        for text in (good + f"{'ab' * 32}  evil.sh\n", good.replace("install.sh", "evil.sh"), good.replace("# release v9.0.0\n", ""),
                     good.replace(package.MAC_TARBALL, package.TARBALL), good.replace("v9.0.0", "v9.0.0 x"), "hello\n", good * 40):
            with self.subTest(text=text[:60]):
                done = self.asks("sign", text.encode())
                self.assertEqual((done.returncode, done.stdout), (1, b""))
        with mock.patch.object(release, "SIGNERS", self.signers), \
                mock.patch.object(mac_build, "sign", side_effect=lambda sums: sums.with_name("SHA256SUMS.sig").write_text("no signature")), \
                self.assertRaises(SystemExit) as wrong:
            release.sign(self.sums)
        self.assertIn("does not match release-signers", str(wrong.exception.code))

    def test_without_the_stored_passphrase_nothing_is_signed(self):
        self.command("security", SECURITY.replace('printf \'%s\\n\' "key pass"', "exit 44"))
        done = self.asks("sign", self.sums.read_bytes())
        self.assertEqual((done.returncode, done.stdout), (1, b""))
        self.assertIn(b"store-passphrase", done.stderr)
        self.idle()

    def test_a_wrong_passphrase_is_not_kept_the_right_one_replaces_one_that_does_not_open(self):
        def store(passphrase):
            return subprocess.run(["/usr/bin/python3", str(self.signer), "store-passphrase"], input=passphrase + "\n",
                                  capture_output=True, text=True, start_new_session=True)   # no terminal: getpass reads stdin
        item = self.home / "keychain.item"
        item.write_text("an earlier one\n")
        wrong = store("not it")
        self.assertEqual(wrong.returncode, 1)
        self.assertIn("does not open", wrong.stderr)
        self.assertFalse(item.exists(), "a passphrase that does not open the key is not kept")
        item.write_text("an earlier one\n")
        right = store("key pass")
        self.assertEqual(right.returncode, 0, right.stderr)
        self.assertIn("stored; it opens the key SHA256:", right.stdout)
        self.assertEqual(item.read_text(), "key pass\n", "it replaced the earlier item")
        again = store("not it")
        self.assertEqual(again.returncode, 1)
        self.assertIn("opens", again.stderr)
        self.assertEqual(item.read_text(), "key pass\n", "one that opens the key is never replaced")
        self.assertNotIn("key pass", "".join(line for line in self.log().splitlines() if line.startswith("argv:")), "never in arguments")
        self.idle()

    def test_a_new_key_goes_where_none_is_its_passphrase_typed_and_shown_nowhere(self):
        def new_key():
            return subprocess.run(["/usr/bin/python3", str(self.signer), "new-key"], stdin=subprocess.DEVNULL,
                                  capture_output=True, text=True, start_new_session=True)
        refused = new_key()
        self.assertEqual(refused.returncode, 1)
        self.assertIn("names a key already", refused.stderr, "an old key is never replaced")
        fresh = self.root / "keys" / "release-key-2"
        config = self.config / "config"
        config.write_text(config.read_text().replace(f"release_key = {self.key}", f"release_key = {fresh}"))
        self.command("security", SECURITY.replace("add-generic-password*)", 'add-generic-password*) echo "error: refused" >&2; continue ;; never)'))
        failed = new_key()
        self.assertEqual(failed.returncode, 1)
        self.assertEqual([path.exists() for path in (fresh, Path(f"{fresh}.pub"))], [False, False], "nothing half made stays")
        self.command("security", SECURITY)
        made = new_key()
        self.assertEqual(made.returncode, 0, made.stderr)
        line, stored = Path(f"{fresh}.pub").read_text().strip(), (self.home / "keychain.item").read_text().strip()
        self.assertEqual(made.stdout.splitlines(), [line, release.signing_key.fingerprint_of(line)])
        self.assertGreaterEqual(len(stored), 40, "random")
        argv = "".join(entry for entry in self.log().splitlines() if entry.startswith("argv:"))
        self.assertNotIn(stored, made.stdout + made.stderr + argv + "".join(self.journal()), "shown nowhere, in no arguments")
        opens = [subprocess.run(["ssh-keygen", "-y", "-P", passphrase, "-f", str(fresh)], capture_output=True).returncode
                 for passphrase in (stored, "")]
        self.assertEqual(opens[0], 0, "the stored passphrase opens it")
        self.assertNotEqual(opens[1], 0, "and the key is not left open")
        self.assertEqual(self.journal()[-1].split()[1:4], ["local", "new-key", release.signing_key.fingerprint_of(line)])
        self.signers.write_text(release.signing_key.signers_line(line) + "\n")
        with mock.patch.object(release, "SIGNERS", self.signers):
            release.sign(self.sums)
        self.assertEqual(new_key().returncode, 1, "a second run never replaces it")
        self.assertEqual(Path(f"{fresh}.pub").read_text().strip(), line)
        self.idle()

    def test_the_forced_command_takes_two_verbs_and_never_the_maintainers(self):
        for request in ("store-passphrase", "new-key", "status", "codesign release", "sign 1 2", "codesign evil 4", ""):
            with self.subTest(request=request):
                done = subprocess.run(["ssh", "mac-signer", request], input=MACHO, capture_output=True)
                self.assertEqual((done.returncode, done.stdout), (1, b""))
        self.assertNotIn("add-generic-password", self.log() if (self.home / "keychain.log").exists() else "")

    def test_a_client_never_reaches_the_passphrase_question(self):
        (self.home / "keychain.unlocked").touch()   # as while another signature is being made
        for env in ({"SSH_ORIGINAL_COMMAND": "sign 1"}, {"SSH_CONNECTION": "192.0.2.7 1 192.0.2.8 22"}):
            with self.subTest(env=env):
                done = subprocess.run(["/usr/bin/python3", str(self.signer)], input=b"x", capture_output=True,
                                      env={**os.environ, "TM_SIGNER_ASKPASS": str(self.home / "release.keychain-db"), **env})
                self.assertEqual((done.returncode, done.stdout), (1, b""), "an ssh client's variable asks nothing")
        self.assertNotIn("find-generic-password", self.log() if (self.home / "keychain.log").exists() else "")

    def test_a_dropped_client_still_locks_the_keychain_and_gives_the_lock_back(self):
        # exec: the stand-in is one process, as codesign is, so the signer's kill of codesign ends all of it
        signing = self.home / "signing"
        self.command("codesign", 'case "$1" in -dv) ;; *) echo $$ > "$HOME/pid"; mv "$HOME/pid" "$HOME/signing"; exec sleep 300 ;; esac')
        child = subprocess.Popen(["/usr/bin/python3", str(self.signer)], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL,
                                 stderr=subprocess.DEVNULL, env={**os.environ, "SSH_ORIGINAL_COMMAND": "codesign release 9"})
        codesign = None
        try:
            child.stdin.write(MACHO + b"built")
            child.stdin.flush()
            for _ in range(100):
                if signing.exists():
                    break
                time.sleep(0.1)
            codesign = int(signing.read_text())
            self.assertTrue((self.home / "keychain.unlocked").exists(), "unlocked for the signature")
            child.send_signal(signal.SIGHUP)
            self.assertEqual(child.wait(timeout=10), 1)
            with self.assertRaises(ProcessLookupError, msg="the signer ends codesign with itself"):
                os.kill(codesign, 0)
            codesign = None   # ended: nothing for the cleanup below to end
        finally:
            if child.poll() is None:
                child.kill()
            child.stdin.close()
            child.wait()
            if codesign:
                with contextlib.suppress(ProcessLookupError):
                    os.kill(codesign, signal.SIGKILL)
        self.idle()

    def test_release_signers_names_one_key(self):
        one = self.signers.read_text()
        self.assertTrue(release.signing_key.fingerprint(self.signers).startswith("SHA256:"))
        for text in (one + one, "# only a comment\n", one + "\n# a note\n\n"):
            self.signers.write_text(text)
            if text.count("ssh-") == 1:
                self.assertTrue(release.signing_key.fingerprint(self.signers).startswith("SHA256:"))
            else:
                with self.assertRaises(SystemExit):
                    release.signing_key.fingerprint(self.signers)


class PackageOffMacTest(unittest.TestCase):
    def staged(self, release_, signer="mac-signer"):
        def built(platforms, build):
            out = {}
            for platform in platforms:
                folder = Path(self.tmp) / platform
                folder.mkdir()
                out[platform] = folder / "terminumd"
                for name in agents.BINARIES:
                    (folder / name).write_bytes((MACHO if platform.startswith("macos-") else b"\x7fELF") + (b"server" if name == "terminumd" else b"x"))
            return out
        with mock.patch.object(package.agents, "this_platform", return_value="linux-x86_64"), \
                mock.patch.object(package.agents, "build", side_effect=built) as build, mock.patch.object(package, "says_its_build"), \
                mock.patch.object(package, "soundfont", return_value=Path(self.tmp)), mock.patch.object(package, "SOUNDFONT", {}), \
                mock.patch.object(package.mac_build, "codesign") as codesign, mock.patch.object(package, "codesign") as local, \
                mock.patch.dict(os.environ, {"TM_MAC_SIGNER": signer}), mock.patch("sys.stderr") as said:
            pkg = package.stage("v9.0.0", Path(self.tmp) / "out", release=release_)
        self.assertEqual(build.call_args.args, (list(package.agents.TARGETS), "v9.0.0"), "all four, the Mac pair from the runner")
        self.assertFalse(local.called, "no codesign on this machine")
        return pkg, codesign, "".join(call.args[0] for call in said.write.call_args_list)

    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="tm-macb-", dir=short_tmp())
        self.addCleanup(tmp.cleanup)
        self.tmp = tmp.name

    def test_on_linux_a_package_holds_all_four_and_its_mac_pair_goes_to_the_signer(self):
        pkg, codesign, _ = self.staged(True)
        self.assertEqual([(call.args[0].parent.name, call.args[0].name, call.args[1]) for call in codesign.call_args_list],
                         [(p, name, True) for p in mac_build.PAIR for name in agents.BINARIES])
        self.assertTrue(all((pkg / "agents" / platform / name).is_file() for platform in agents.TARGETS for name in agents.BINARIES))

    def test_without_a_signer_only_a_package_that_is_no_release_goes_on_and_says_so(self):
        _, codesign, said = self.staged(False, signer="")
        self.assertFalse(codesign.called)
        self.assertEqual(said.count("TM_MAC_SIGNER is not set"), 1, "said once")
        with mock.patch.object(package.agents, "this_platform", return_value="linux-x86_64"), \
                mock.patch.dict(os.environ, {"TM_MAC_SIGNER": ""}), self.assertRaises(package.agents.Failed) as refused:
            package.signed_elsewhere(Path(self.tmp) / "macos-aarch64/terminumd", True)
        self.assertIn("TM_MAC_SIGNER is not set", str(refused.exception))

    def test_a_release_off_a_mac_needs_both_macs_named(self):
        for missing in ("TM_MAC_RUNNER", "TM_MAC_SIGNER"):
            names = {"TM_MAC_RUNNER": "mac-runner", "TM_MAC_SIGNER": "mac-signer", "TM_CODESIGN_IDENTITY": "", missing: " "}
            with mock.patch.object(release, "off_mac", return_value=True), mock.patch.dict(os.environ, names), \
                    self.assertRaises(SystemExit) as refused:
                release.check_settings()
            self.assertIn(f"{missing} is not set", str(refused.exception.code))


if __name__ == "__main__":
    unittest.main()
