# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""AC-08 / AC-86: the package holds terminumd and data only (no script for an interpreter),
its tarball names no owner, and the build id follows every packaged source."""
import os
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest import mock
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import package  # noqa: E402


class PackageTest(unittest.TestCase):
    def test_a_staged_package_is_terminumd_and_data_only(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = Path(tmp) / "terminumd"
            binary.write_text("#!/bin/sh\n")
            pkg = package.stage("v9.0.0", Path(tmp) / "out", given=str(binary), only_stage=True)
            files = sorted(str(p.relative_to(pkg)) for p in pkg.rglob("*") if p.is_file())
            self.assertIn(f"agents/{package.agents.this_platform()}/terminumd", files)
            self.assertIn("release-signers", files)
            self.assertEqual((pkg / "BUILD").read_text(), "v9.0.0\n")
            self.assertFalse([f for f in files if f.endswith((".py", ".sh")) or f == "terminum"], files)

    def test_the_package_tarball_names_no_owner(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            pkg = root / "out/terminum"
            (pkg / "agents/macos-aarch64").mkdir(parents=True)
            (pkg / "BUILD").write_text("v9.0.0\n")
            (pkg / "agents/macos-aarch64/terminumd").write_text("x")
            package.archive(pkg, root / "out")
            with tarfile.open(root / "out" / package.TARBALL) as t:
                for m in t.getmembers():
                    self.assertEqual((m.uid, m.gid, m.uname, m.gname, m.mtime), (0, 0, "", "", 0), m.name)
            self.assertTrue((root / "out/SHA256SUMS").read_text().startswith("# release v9.0.0\n"))
            # one package for every OS, under the Mac's old name too (installs before Linux ask for it)
            sums = dict(reversed(l.split("  ")) for l in (root / "out/SHA256SUMS").read_text().splitlines()[1:])
            self.assertEqual(sums[package.TARBALL], sums[package.MAC_TARBALL])
            self.assertEqual(package.TARBALL, "terminum.tar.gz")

    def test_a_release_without_the_linux_builds_fails(self):
        with mock.patch.object(package, "build_macos", return_value={}), \
             mock.patch.object(package.agents, "this_platform", return_value="macos-aarch64"), \
             mock.patch.object(package.agents, "build", side_effect=package.agents.Failed("no zig")):
            self.assertEqual(package.binaries("v9", None, False), {}, "make install: said, not refused")
            with self.assertRaises(package.agents.Failed):
                package.binaries("v9", None, False, release=True)

    def test_a_builds_warnings_are_said_and_block_nothing(self):
        warned = ["warning: ignoring deprecated linker optimization setting '1'"]
        with mock.patch.object(package.agents, "WARNINGS", warned), mock.patch("sys.stderr") as err:
            package.warned(release=True)
            package.warned(release=False)
        self.assertIn("deprecated linker", "".join(c.args[0] for c in err.write.call_args_list))
        with mock.patch.object(package.agents, "WARNINGS", []):
            package.warned(release=True)

    def test_run_collects_the_builds_warnings_only(self):
        # a stand-in named cargo printing what cargo does: a warning, one whose text says
        # "generated", its count line; cargo install's PATH note is not the code's
        script = ("print('warning: unused variable: x'); print('warning: the generated table is unused'); "
                  "print('warning: terminumd (bin) generated 2 warnings'); print('ok')")
        with mock.patch.object(package.agents, "WARNINGS", []) as got, mock.patch("builtins.print"):
            with tempfile.TemporaryDirectory() as tmp:
                cargo = Path(tmp) / "cargo"
                cargo.write_text(f"#!/bin/sh\nexec {sys.executable} -c \"{script}\"\n")
                cargo.chmod(0o755)
                env = {**os.environ, "PATH": f"{tmp}:{os.environ['PATH']}"}
                package.agents.run(["cargo", "build"], env=env, cwd=tmp)
                package.agents.run(["cargo", "install", "x"], env=env, cwd=tmp)
            self.assertEqual(got, ["warning: unused variable: x", "warning: the generated table is unused"])


class SigningTest(unittest.TestCase):
    """AC-08: macOS terminumd is signed as io.terminum.terminumd, with the maintainer's Developer ID
    only when TM_CODESIGN_IDENTITY names it; a release refuses less."""

    def ran(self, code=0, err=""):
        return mock.Mock(returncode=code, stderr=err, stdout="")

    def test_the_identity_is_only_ever_the_one_named(self):
        with mock.patch.dict(os.environ, {"TM_CODESIGN_IDENTITY": ""}), mock.patch("sys.stderr") as said:
            self.assertEqual(package.signer(False), "-")
            self.assertIn("signed ad hoc", "".join(c.args[0] for c in said.write.call_args_list))
            with self.assertRaises(package.agents.Failed) as e:
                package.signer(True)
            self.assertIn("TM_CODESIGN_IDENTITY is not set", str(e.exception))
        with mock.patch.dict(os.environ, {"TM_CODESIGN_IDENTITY": "Developer ID Application: Alex (TEAM)"}):
            self.assertEqual(package.signer(True), "Developer ID Application: Alex (TEAM)")

    def test_codesign_names_the_identifier_and_a_release_checks_the_team(self):
        b = Path("/tmp/x/terminumd")
        with mock.patch.object(package.subprocess, "run", return_value=self.ran()) as run:
            package.codesign(b, "-", False)
        self.assertEqual(run.call_args.args[0], ["codesign", "--force", "-s", "-", "-i", "io.terminum.terminumd", "--timestamp=none", str(b)])
        signed = "Identifier=io.terminum.terminumd\nTeamIdentifier=ABCDE12345\n"
        with mock.patch.object(package.subprocess, "run", side_effect=[self.ran(), self.ran(err=signed)]) as run:
            package.codesign(b, "Developer ID Application: Alex (TEAM)", True)
        self.assertIn("--timestamp", run.call_args_list[0].args[0])
        for info in ("Identifier=io.terminum.terminumd\nTeamIdentifier=not set\n", "Identifier=terminumd-1234\nTeamIdentifier=ABCDE12345\n"):
            with mock.patch.object(package.subprocess, "run", side_effect=[self.ran(), self.ran(err=info)]), \
                    self.assertRaises(package.agents.Failed):
                package.codesign(b, "Developer ID Application: Alex (TEAM)", True)

    def test_a_failed_or_hung_codesign_stops_the_package(self):
        b = Path("/tmp/x/terminumd")
        with mock.patch.object(package.subprocess, "run", return_value=self.ran(1, "errSecInternalComponent")), \
                self.assertRaises(package.agents.Failed) as e:
            package.codesign(b, "-", False)
        self.assertIn("errSecInternalComponent", str(e.exception))
        with mock.patch.object(package.subprocess, "run", side_effect=subprocess.TimeoutExpired("codesign", 60)), \
                self.assertRaises(package.agents.Failed) as e:
            package.codesign(b, "-", False)
        self.assertIn("over 60 s", str(e.exception))

    @unittest.skipUnless(sys.platform == "darwin", "a package made on Linux holds that machine's terminumd only, never signed")
    def test_a_mach_o_is_signed_and_a_wrapper_script_is_not(self):
        with tempfile.TemporaryDirectory() as tmp:
            for body, signed in ((b"\xcf\xfa\xed\xfe" + b"\0" * 60, True), (b"#!/bin/sh\n", False)):
                binary = Path(tmp) / "terminumd"
                binary.write_bytes(body)
                with mock.patch.object(package, "codesign") as sign, mock.patch.dict(os.environ, {"TM_CODESIGN_IDENTITY": "x"}):
                    pkg = package.stage("v9.0.0", Path(tmp) / "out", given=str(binary), only_stage=True)
                self.assertEqual(sign.called, signed, body[:4])
                if signed:
                    self.assertEqual(sign.call_args.args, (pkg / "agents" / package.agents.mac_platform() / "terminumd", "x", False))


class BuildIdTest(unittest.TestCase):
    def test_every_packaged_source_changes_the_id_and_build_output_does_not(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            inputs = ["terminumd/src/main.rs", "terminumd/src/cli/mod.rs", "terminumd/Cargo.lock",
                      "terminumd/assets/themes/local.json", "ui/src/main.ts", "ui/package.json", "web/static/app.js",
                      "release-signers"]
            for rel in inputs:
                (root / rel).parent.mkdir(parents=True, exist_ok=True)
                (root / rel).write_text("original")
            env = {**os.environ, "HOME": str(root / "home"), "PYTHONPATH": str(Path(package.__file__).parent)}
            code = "import package,sys; from pathlib import Path; print(package.build_id(Path(sys.argv[1])))"

            def build_id():
                return subprocess.run([sys.executable, "-c", code, str(root)], env=env,
                                      check=True, capture_output=True, text=True).stdout.strip()

            before = build_id()
            self.assertEqual(before, build_id(), "same sources, same id")
            for rel in inputs:
                with self.subTest(path=rel):
                    (root / rel).write_text("changed")
                    after = build_id()
                    self.assertNotEqual(before, after)
                    before = after
            for generated in ("ui/dist/main.js", "terminumd/target/release/terminumd", "ui/.build-id"):
                (root / generated).parent.mkdir(parents=True, exist_ok=True)
                (root / generated).write_text("generated")
            self.assertEqual(before, build_id())



class LinuxBuildTest(unittest.TestCase):
    """AC-08: a package's Linux terminumd names the package's build (its installer checks it
    against BUILD), whatever TM_BUILD the shell has and whatever an earlier build cached."""

    def build(self, root, build_id, says=None, zigbuild=None, aid="aid1"):
        """agents.build of linux-x86_64 on a Mac, cargo stubbed: the binary it makes holds the
        agent id and the build it was given in TM_BUILD (or `says`); returns (path, cargo runs)."""
        agents, target = package.agents, root / "target"
        runs = []

        def cargo(cmd, env=None, cwd=None):
            runs.append(env["TM_BUILD"])
            out = target / agents.TARGETS["linux-x86_64"] / "release/terminumd"
            out.parent.mkdir(parents=True, exist_ok=True)
            out.write_bytes(f"\0{env['TM_AGENT_ID']}\0{says or env['TM_BUILD']}\0".encode())
            out.with_name("terminumd-agent").write_bytes(out.read_bytes() + b"helper")
        (root / "tc/bin").mkdir(parents=True, exist_ok=True)
        stub = root / "tc/bin/cargo-zigbuild"   # it names its version, as `cargo-zigbuild --version` does
        stub.write_text(f"#!/bin/sh\necho cargo-zigbuild {zigbuild or agents.ZIGBUILD}\n")
        stub.chmod(0o755)
        with mock.patch.object(agents, "agent_id", return_value=aid), mock.patch.object(agents, "run", side_effect=cargo), \
             mock.patch.object(agents, "DIST", root / "dist"), mock.patch.object(agents, "TERMINUMD", root), \
             mock.patch.object(agents, "TOOLCHAIN", root / "tc"), mock.patch.object(agents, "native", return_value="macos-aarch64"), \
             mock.patch.dict(os.environ, {"TM_BUILD": "checkout-id"}):
            return agents.build(["linux-x86_64"], build_id)["linux-x86_64"], runs

    def test_the_package_build_is_built_in_and_a_cached_other_is_built_again(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path, runs = self.build(root, None)
            self.assertEqual(runs, ["checkout-id"], "agents alone: the shell's build")
            path, runs = self.build(root, "v1.2.3")
            self.assertEqual(runs, ["v1.2.3"], "the package's build, not the one cached for this agent id")
            self.assertIn(b"\0v1.2.3\0", path.read_bytes())
            self.assertEqual(self.build(root, "v1.2.3")[1], [], "the same build: the cached one")
            path.with_name("terminumd-agent").unlink()
            self.assertEqual(self.build(root, "v1.2.3")[1], ["v1.2.3"], "AC-86: incomplete cache rebuilt")
            with self.assertRaises(package.agents.Failed):
                self.build(root, "v1.2.4", says="checkout-id")   # one that names another build is never packed

    def test_ac206_another_agent_id_is_built_in_the_same_place(self):
        """One build a platform: another source's replaces it, and an older layout's per-id folders go."""
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "dist/0123456789ab/linux-x86_64").mkdir(parents=True)   # the per-id layout of before
            first, _ = self.build(root, "v1")
            second, runs = self.build(root, "v1", aid="aid2")
            self.assertEqual(runs, ["v1"], "the same build of another source: built again")
            self.assertEqual(first, second)
            self.assertIn(b"\0aid2\0", second.read_bytes())
            self.assertEqual((second.parent / "BUILD").read_text(), "aid2 v1\n")
            self.assertEqual(sorted(p.name for p in (root / "dist").iterdir()), ["linux-x86_64"])

    def test_an_older_cargo_zigbuild_is_refused_until_make_toolchain(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaises(package.agents.Failed) as e:
                self.build(Path(tmp), None, zigbuild="0.23.4")   # warns of rustc's -Wl,-O1 under zig 0.12+
            self.assertIn("make toolchain", str(e.exception))

    def test_a_package_asks_for_its_own_build(self):
        with mock.patch.object(package, "build_macos", return_value={}), \
             mock.patch.object(package.agents, "this_platform", return_value="macos-aarch64"), \
             mock.patch.object(package.agents, "build", return_value={}) as built:
            package.binaries("v9.9.9", None, False, release=True)
        self.assertEqual(built.call_args.args, (["linux-x86_64", "linux-aarch64"], "v9.9.9"))

    def test_the_hosts_own_terminumd_is_make_builds_so_install_compiles_once(self):
        """TERM-227: make build, then make install: the host's terminumd from cargo's plain release
        folder, the command make build ran (cargo compiles only what changed); other Macs' by --target."""
        with mock.patch.object(package, "rust_host", return_value="aarch64-apple-darwin"), \
             mock.patch.object(package.agents, "run") as run:
            found = package.build_macos("v9", ["macos-aarch64", "macos-x86_64"])
        cmds = [c.args[0] for c in run.call_args_list]
        self.assertEqual(cmds, [["cargo", "build", "--locked", "--release"],
                                ["cargo", "build", "--locked", "--release", "--target", "x86_64-apple-darwin"]])
        self.assertEqual(found["macos-aarch64"], package.agents.TERMINUMD / "target/release/terminumd")
        self.assertEqual(found["macos-x86_64"], package.agents.TERMINUMD / "target/x86_64-apple-darwin/release/terminumd")
        env = run.call_args_list[0].kwargs["env"]
        self.assertEqual((env["TM_BUILD"], env["TM_AGENT_ID"]), ("v9", package.agents.agent_id()), "the build id compiled in")

    def test_without_a_known_host_every_mac_build_names_its_target(self):
        with mock.patch.object(package, "rust_host", return_value=None), \
             mock.patch.object(package.agents, "run") as run:
            package.build_macos("v9", ["macos-aarch64"])
        self.assertEqual(run.call_args.args[0][-2:], ["--target", "aarch64-apple-darwin"])

    def test_the_hosts_terminumd_is_packed_only_when_it_answers_this_build(self):
        """A target/release another cargo run wrote (another build id) fails the package, loudly."""
        aid = package.agents.agent_id()
        with tempfile.TemporaryDirectory() as tmp:
            binary = Path(tmp) / "terminumd"
            binary.write_text(f'#!/bin/sh\n# server\n[ "$1" = --version ] && echo v9 || echo {aid}\n')
            binary.chmod(0o755)
            with mock.patch.object(package.agents, "this_platform", return_value="macos-aarch64"), \
                 mock.patch.object(package, "build_macos", return_value={"macos-aarch64": binary}), \
                 mock.patch.object(package.agents, "build", return_value={}), \
                 mock.patch.object(package, "soundfont", return_value=Path(tmp)), \
                 mock.patch.object(package, "SOUNDFONT", {}):
                helper = binary.with_name("terminumd-agent")
                helper.write_text(binary.read_text())
                helper.chmod(0o755)
                with self.assertRaisesRegex(package.agents.Failed, "as large as the server"):
                    package.stage("v9", Path(tmp) / "out", only_stage=True)
                small = binary.read_text().replace("# server\n", "")
                helper.write_text(small)
                with self.assertRaises(package.agents.Failed) as e:
                    package.stage("v8", Path(tmp) / "out", only_stage=True)
                self.assertIn("build v9; expected", str(e.exception))
                helper.write_text(small.replace("v9", "v8"))
                with self.assertRaisesRegex(package.agents.Failed, "terminumd-agent says"):
                    package.stage("v9", Path(tmp) / "out", only_stage=True)
                helper.write_text(small)
                self.assertTrue(package.stage("v9", Path(tmp) / "out", only_stage=True).is_dir())

    def test_rust_host_reads_rustcs_host_line(self):
        out = "rustc 1.90.0\nbinary: rustc\nhost: aarch64-apple-darwin\nrelease: 1.90.0\n"
        with mock.patch.object(package.subprocess, "run", return_value=mock.Mock(stdout=out)):
            self.assertEqual(package.rust_host({}), "aarch64-apple-darwin")
        with mock.patch.object(package.subprocess, "run", return_value=mock.Mock(stdout="")):
            self.assertIsNone(package.rust_host({}))


if __name__ == "__main__":
    unittest.main()
