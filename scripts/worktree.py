#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""One task, one branch, one worktree in <primary>/.worktrees/<slug> (CONTRIBUTING.md "Worktrees").

  add <slug> [--kind feat|fix|test|docs|chore] [--from <ref>]
      fetch origin, then branch <kind>/<slug> (no upstream) from <ref> (default origin/main),
      check it out in .worktrees/<slug> and link it; warns when main has unpushed commits
  link [<path>]   share the primary checkout's local files with the tree at <path> (default:
      this one): symlinks to its .toolchain, local.mk, CLAUDE.local.md, project-memory and
      .claude/settings.local.json; clones (copy-on-write where the disk can) of ui/node_modules
      when the lockfiles match and of idle release and debug dependency builds in terminumd/target
  list            every worktree: branch, uncommitted files, commits not in origin/main, processes working in it
  remove <slug|path> [--discard]
      refuse while a process works in the tree, or (without --discard) while it holds uncommitted changes,
      ignored files that are not build output, or commits on a detached HEAD; then remove the tree, and its
      branch only when that branch is in origin/main or main (an unmerged branch is kept and named)
  sweep           remove a tree in .worktrees whose last move was its own work, all in origin/main or main, idle
      for an hour, as remove would (never --discard); empty the debug builds of one idle a day (target_bound.py);
      run by Claude Code's Stop hook (.claude/settings.json), by add and by a landing's Cleanup

worktree_fresh.py keeps agents and installs on a fresh origin/main. Nothing here starts, stops or kills a process or container.
"""
import argparse
import fcntl
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

import cargo_profile
from process_cwd import directories, InspectionError, within

KINDS = ("feat", "fix", "test", "docs", "chore")
SLUG = re.compile(r"^[a-z0-9][a-z0-9-]{0,40}$")
# the primary checkout's local files every tree uses as they are: linked, never copied
SHARED = (".toolchain", "local.mk", "CLAUDE.local.md", "project-memory", ".claude/settings.local.json")
# repository-wide and append-only; no trailing slash: a symlink to a folder is no folder to git
EXCLUDES = ("/.worktrees", *(f"/{name}" for name in SHARED))
# ignored but rebuilt by make or cargo: removing a tree may drop them
REBUILT = ("ui/node_modules/", "ui/dist/", "ui/.build-id", "terminumd/target/", "dist/", ".checks/",
           ".playwright-cli/", ".ruff_cache/")
REBUILT_NAMES = ("__pycache__", ".DS_Store")
IDLE = 3600            # seconds with no commit, no index write: an agent between commands is no process to see


class Refused(Exception):
    """A refusal the user acts on: printed without a traceback, exit 1."""


def git(*args, cwd, check=True):
    run = subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True)
    if check and run.returncode != 0:
        raise Refused(f"git {' '.join(args)}: {run.stderr.strip() or f'exit {run.returncode}'}")
    return run.stdout.strip() if check else run


def has_ref(ref, cwd):
    return git("rev-parse", "--verify", "--quiet", ref, cwd=cwd, check=False).returncode == 0


def count(range_, cwd):
    """Commits in `range_`, or None when a ref of it is absent."""
    run = git("rev-list", "--count", range_, cwd=cwd, check=False)
    return int(run.stdout) if run.returncode == 0 else None


def trees(cwd):
    """{path: branch or None} of every worktree, the primary checkout first."""
    found = {}
    for block in git("worktree", "list", "--porcelain", cwd=cwd).split("\n\n"):
        fields = dict(line.split(" ", 1) for line in block.splitlines() if " " in line)
        if "worktree" in fields:
            found[Path(fields["worktree"])] = fields.get("branch", "").removeprefix("refs/heads/") or None
    return found


def primary_of(cwd):
    return next(iter(trees(cwd)))


def common_dir(cwd):
    """The repository's git folder, the one every worktree shares."""
    return Path(git("rev-parse", "--path-format=absolute", "--git-common-dir", cwd=cwd))


class Turn:
    """A turn among this repository's trees, a file in git's common folder: the kernel frees it with its holder."""
    def __init__(self, cwd, name):
        self.path = common_dir(cwd) / name

    def __enter__(self):
        self.file = self.path.open("w")   # not inherited: a build it starts holds nothing
        return self

    def __exit__(self, *_):
        self.file.close()

    def take(self, wait=False, shared=False):
        """True once held, by this alone or, `shared`, with other shared holders; without `wait`, False while
        another holds it."""
        try:
            fcntl.flock(self.file, (fcntl.LOCK_SH if shared else fcntl.LOCK_EX) | (0 if wait else fcntl.LOCK_NB))
        except BlockingIOError:
            return False
        return True

    def hold_as(self, name):
        """Says who holds it, for those who find it held: written once taken."""
        self.path.with_name(self.path.name + ".holder").write_text(name)

    def take_as(self, name, waiting):
        """Held as `name`: at once when free, else after `waiting(its holder)` and that holder's end."""
        if not self.take():
            waiting(self.holder())
            self.take(wait=True)
        self.hold_as(name)

    def holder(self, unknown="another tree"):
        """Who holds it, as its holder said."""
        try:
            return self.path.with_name(self.path.name + ".holder").read_text().strip() or unknown
        except OSError:
            return unknown


# held by an install in the primary checkout (land.py install_pending) and by a queue's After from its first look to
# its install's end
INSTALL_TURN = "terminum-install.turn"


def ours(cwd):
    """Whether `cwd` is in the repository this script is from: a hook runs wherever its session has
    moved to, and another project's trees and remote are not its business."""
    try:
        return primary_of(cwd) == Path(__file__).resolve().parents[1]
    except Refused:
        return False


LOCK_WAIT_MS = 5000
# newer git (2.49's batched fetch) says a ref whose lock another fetch holds "already exists", not "cannot lock ref"
HELD = re.compile(r"fetching ref (\S+) failed: reference already exists")


def fetched(cwd, timeout):
    """`git fetch origin`: None, or the failure's words. It never asks, ends by SIGTERM at `timeout`
    (a kill could leave a ref's lock), waits up to LOCK_WAIT_MS for a ref or packed-refs a parallel fetch of
    the same repository holds (its trees, the integration queue's), and tries again once when it still could not
    lock one ("cannot lock ref", newer git's "reference already exists") or the other fetch moved it meanwhile."""
    env = dict(os.environ, GIT_TERMINAL_PROMPT="0", LC_ALL="C")  # C: the lock's words below
    if "GIT_SSH_COMMAND" not in env and git("config", "core.sshCommand", cwd=cwd, check=False).returncode != 0:
        env["GIT_SSH_COMMAND"] = "ssh -o BatchMode=yes -o ConnectTimeout=5"
    words = ""
    for _ in range(2):
        fetch = subprocess.Popen(["git", "-c", f"core.filesRefLockTimeout={LOCK_WAIT_MS}", "-c", f"core.packedRefsTimeout={LOCK_WAIT_MS}",
                                  "fetch", "--quiet", "origin"], cwd=cwd, env=env, text=True,
                                 stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        try:
            words = fetch.communicate(timeout=timeout)[1].strip()
        except subprocess.TimeoutExpired:
            fetch.terminate()
            fetch.stderr.close()
            try:
                fetch.wait(2)
            except subprocess.TimeoutExpired:
                fetch.kill()
                fetch.wait()
            return f"no answer in {timeout} s"
        if fetch.returncode == 0:
            return None
        if "cannot lock ref" not in words and not HELD.search(words):
            break
    return held_named(words, cwd) or "git fetch failed"


def held_named(words, cwd):
    """git's words, naming the lock newer git leaves out while `<ref>.lock` is still there."""
    refs = HELD.findall(words)
    common = common_dir(cwd) if refs else None
    locks = [f"{ref}.lock" for ref in refs if (common / f"{ref}.lock").exists()]
    return words + (f" ({', '.join(locks)} held: a fetch that runs, or one killed that left it)" if locks else "")


def exclude(primary):
    file = Path(git("rev-parse", "--path-format=absolute", "--git-path", "info/exclude", cwd=primary))
    file.parent.mkdir(parents=True, exist_ok=True)
    present = file.read_text() if file.exists() else ""
    missing = [line for line in EXCLUDES if line not in present.splitlines()]
    if missing:
        glue = "" if not present or present.endswith("\n") else "\n"
        file.write_text(present + glue + "\n".join(missing) + "\n")
    return f"excluded {' '.join(missing)}" if missing else "excludes present"


CLONE = ["cp", "-R", "-c"] if sys.platform == "darwin" else ["cp", "-R", "--reflink=always"]


def clone(source, target):
    """`cp -c` (APFS clonefile; it copies where the disk cannot clone), a reflink elsewhere;
    False, with nothing left at `target`, where neither is made."""
    run = subprocess.run([*CLONE, str(source), str(target)], capture_output=True, text=True)
    if run.returncode != 0:
        shutil.rmtree(target, ignore_errors=True)
    return run.returncode == 0


OWN_BUILDS = ("terminumd", "libterminumd", "terminusd")   # the crate's own: the tree's code rebuilds them


def clone_builds(source, target):
    """A cargo profile's folder with its dependencies' builds only: the crate's own are most of a debug
    folder's files (tens of thousands) and the tree rebuilds them anyway."""
    target.mkdir(parents=True, exist_ok=True)
    if not all(clone(source / sub, target / sub) for sub in ("build", ".fingerprint") if (source / sub).is_dir()):
        return False
    deps = [str(p) for p in (source / "deps").iterdir() if not p.name.startswith(OWN_BUILDS)] if (source / "deps").is_dir() else []
    (target / "deps").mkdir()
    return all(subprocess.run([*CLONE, *deps[i:i + 500], str(target / "deps")], capture_output=True).returncode == 0
               for i in range(0, len(deps), 500))


def guard(primary):
    """An invalid .git above the trees: a removed tree's folder that a stray write makes again finds
    this, and git there fails, instead of finding the primary checkout's and working on its main."""
    file = primary / ".worktrees" / ".git"
    if not file.exists():
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text("not a repository: scripts/worktree.py makes the trees here\n")


def link(tree, primary):
    tree, lines = Path(tree).resolve(), []
    if tree == primary:
        raise Refused("link: this is the primary checkout; give a worktree's path")
    guard(primary)
    for name in SHARED:
        source, target = primary / name, tree / name
        if not source.exists():
            continue
        if target.is_symlink():
            target.unlink()
        elif target.exists():
            lines.append(f"kept own {name}")
            continue
        target.parent.mkdir(parents=True, exist_ok=True)
        target.symlink_to(source)
        lines.append(f"linked {name}")
    lines.append(link_modules(tree, primary))
    lines.append(link_target(tree, primary))
    lines.append(exclude(primary))
    return lines


def link_modules(tree, primary):
    source, target = primary / "ui/node_modules", tree / "ui/node_modules"
    if target.exists():
        return "kept own ui/node_modules"
    lock_a, lock_b = primary / "ui/package-lock.json", tree / "ui/package-lock.json"
    if not (source.is_dir() and lock_a.exists() and lock_b.exists() and lock_a.read_bytes() == lock_b.read_bytes()):
        return "ui/node_modules: make installs it (npm ci: the lockfile differs or the primary has none)"
    if not clone(source, target):
        return "ui/node_modules: no clone on this disk; make installs it (npm ci)"
    os.utime(target)  # newer than the checkout's package files: make's rule takes it as installed
    return "cloned ui/node_modules"


def clone_profile(source, target):
    """`clone_builds` under the source profile's locks: "cloned", "busy" (a build holds them) or "no clone"."""
    with cargo_profile.try_lock(source) as held:
        if not held:
            return "busy"
        return "cloned" if clone_builds(source, target) else "no clone"


def link_target(tree, primary):
    source, target = primary / "terminumd/target", tree / "terminumd/target"
    if target.exists():
        return "kept own terminumd/target"
    cloned, notes = [], []
    for profile in ("release", "debug"):
        folder = source / profile
        if not folder.is_dir():
            continue
        copied = clone_profile(folder, target / profile)
        if copied == "busy":
            notes.append(f"cargo builds {profile} in this tree (the primary's {profile} profile is busy)")
            continue
        if copied == "no clone":
            shutil.rmtree(target, ignore_errors=True)
            notes.append("terminumd/target: no clone on this disk; cargo builds it")
            return "; ".join(notes)
        cloned.append(profile)
    if cloned:
        notes.insert(0, f"cloned terminumd/target/{{{','.join(cloned)}}} (their dependencies' builds; terminumd itself rebuilds)")
        if failed := cargo_profile.mark_cache(target):
            notes.append(f"terminumd/target: not excluded from Time Machine: {failed}")
    return "; ".join(notes) or "terminumd/target: cargo builds it (the primary has no build)"


def add(slug, kind="feat", base="origin/main", cwd="."):
    if not SLUG.match(slug):
        raise Refused(f"invalid slug {slug!r}: lowercase letters, digits and '-', at most 41")
    if kind not in KINDS:
        raise Refused(f"invalid kind {kind!r}: one of {', '.join(KINDS)}")
    primary = primary_of(cwd)
    path, branch = primary / ".worktrees" / slug, f"{kind}/{slug}"
    if path.exists():
        raise Refused(f"{path} exists")
    if has_ref(f"refs/heads/{branch}", primary):
        raise Refused(f"branch {branch} exists: another slug, or remove its tree first")
    if base.startswith("origin/") and (failed := fetched(primary, 120)):
        raise Refused(f"git fetch origin: {failed}")
    path.parent.mkdir(parents=True, exist_ok=True)
    git("worktree", "add", "--quiet", "--no-track", "-b", branch, str(path), base, cwd=primary)
    lines = [f"{branch} at {path} from {base} ({git('log', '--oneline', '-1', cwd=path)})"]
    unpushed = count(f"{base}..main", primary) if base != "main" and has_ref("main", primary) else 0
    if unpushed:
        lines.append(f"warning: main has {unpushed} commits not in {base}, so this tree lacks them "
                     f"(their rules and tools too); --from main starts from them")
    try:
        lines += link(path, primary)
        lines += sweep(primary)
    except (Refused, OSError) as failed:  # the tree is there: what it lacks is said, it stays usable
        lines.append(f"warning: {failed}")
    return path, lines


def working_in(tree, snapshot=None):
    """{pid: command} of the processes whose current folder is in `tree`, this one excepted."""
    tree = str(Path(tree).resolve())
    snapshot = directories() if snapshot is None else snapshot
    return {pid: command for pid, (command, folder) in snapshot.items() if pid != os.getpid() and within(folder, tree)}


def merged(rev, cwd):
    """Whether `rev` is in origin/main or main (absent refs count as not)."""
    return any(git("merge-base", "--is-ancestor", rev, ref, cwd=cwd, check=False).returncode == 0
               for ref in ("origin/main", "main") if has_ref(ref, cwd))


def own_work(branch, cwd):
    """Whether the branch's moves end in its own work, a commit or a real merge, looking through the
    fast-forwards and rebases after it: its creation or a reset there mean it may never have held any,
    though it is in main."""
    for move in git("log", "-g", "--format=%gs", f"refs/heads/{branch}", cwd=cwd, check=False).stdout.splitlines():
        if not ("Fast-forward" in move or move.startswith("rebase (finish)")):
            return move.startswith("commit") or "Merge made by" in move
    return False


def finished(primary):
    """{tree: branch} of the trees in .worktrees whose own work is all in origin/main or main."""
    return {path: branch for path, branch in trees(primary).items()
            if path.parent == primary / ".worktrees" and path.exists() and branch
            and merged(branch, primary) and own_work(branch, primary)}


def idle_for(path, branch):
    """Seconds since the tree's index or its branch's reflog was written."""
    names = git("rev-parse", "--path-format=absolute", "--git-path", "index", "--git-path", f"logs/refs/heads/{branch}",
                cwd=path).splitlines()
    return time.time() - max(Path(name).stat().st_mtime for name in names if Path(name).exists())


def said_name(path):
    """A tree's name for an agent's context: a slug, or nothing a folder's name could smuggle in."""
    return path.name if SLUG.match(path.name) else "(unusual name)"


def sweep(cwd="."):
    primary, lines = primary_of(cwd), []
    for path, branch in finished(primary).items():
        try:
            if idle_for(path, branch) >= IDLE:
                lines += remove(str(path), cwd=primary)
        except (Refused, OSError, ValueError):
            if path.exists():  # else a parallel sweep took it
                lines.append(f"kept {said_name(path)}: in use or holding changes (worktree.py list)")
    import target_bound   # it imports this module: here, not at the top
    return lines + target_bound.free_idle(primary)


def kept_files(path):
    """The tree's ignored files that make and cargo do not rebuild (the shared links aside)."""
    out = git("status", "--porcelain", "--ignored=matching", cwd=path)
    names = [line[3:] for line in out.splitlines() if line.startswith("!! ")]
    return [name for name in names
            if not name.startswith(REBUILT) and not (path / name.rstrip("/")).is_symlink()
            and not any(part in REBUILT_NAMES for part in Path(name).parts)]


def remove(target, discard=False, cwd="."):
    primary = primary_of(cwd)
    known = trees(primary)
    slug_path = primary / ".worktrees" / target
    path = slug_path if slug_path in known else Path(target).resolve()
    if path == primary:
        raise Refused("remove: that is the primary checkout")
    if path not in known:
        raise Refused(f"{target} is no worktree of this repository (list shows them)")
    busy = working_in(path)
    if busy:
        names = ", ".join(f"{pid} {command}" for pid, command in sorted(busy.items()))
        raise Refused(f"processes work in {path}: {names}; end them yourself (exit that shell, session or "
                      "server; run this from the primary checkout), then remove again")
    branch = known[path]
    if not discard:
        problems = []
        if dirty := git("status", "--porcelain", cwd=path):
            problems.append(f"uncommitted changes:\n{dirty}")
        if kept := kept_files(path):
            problems.append("ignored files that are not build output:\n" + "\n".join(kept))
        if branch is None and not merged("HEAD", path):
            problems.append(f"a detached HEAD ({git('log', '--oneline', '-1', cwd=path)}) not in origin/main "
                            "or main: give it a branch (git switch -c <name>)")
        if problems:
            raise Refused(f"{path} holds " + "; ".join(problems) + "\n(commit or move them, or --discard)")
    guard(primary)  # a tree made by hand got none from link
    for name in SHARED:  # the links only, never what they point to; link restores them
        if (path / name).is_symlink():
            (path / name).unlink()
    git("worktree", "remove", "--force", str(path), cwd=primary)
    git("worktree", "prune", cwd=primary)
    lines = [f"removed {path}"]
    if branch and branch != "main":
        if merged(branch, primary):
            git("branch", "-D", branch, cwd=primary)
            lines.append(f"deleted branch {branch} (in origin/main or main)")
        else:
            ahead = count(f"origin/main..{branch}", primary)
            lines.append(f"kept branch {branch}: {'?' if ahead is None else ahead} commits not in origin/main or main")
    return lines


def listing(cwd="."):
    lines = []
    entries = list(trees(cwd).items())[1:]
    snapshot, failure = None, None
    if any(path.exists() for path, _ in entries):
        try:
            snapshot = directories()
        except InspectionError as error:
            failure = str(error)
    for path, branch in entries:
        if not path.exists():
            lines.append(f"{path}\tmissing (git worktree prune clears it)")
            continue
        dirty = len(git("status", "--porcelain", cwd=path).splitlines())
        ahead, own = count("origin/main..HEAD", path), count("main..HEAD", path)
        in_main = merged("HEAD", path)
        state = ("merged: sweep takes it once clean and idle for an hour" if branch and in_main and own_work(branch, path)
                 else "no commits of its own" if not ahead and not own
                 else "merged into origin/main or main: remove by hand" if in_main
                 else f"{'?' if ahead is None else ahead} commits not in origin/main")
        processes = f"process count unknown: {failure}" if failure else f"{len(working_in(path, snapshot))} processes in it"
        lines.append(f"{path}\t{branch or '(detached)'}\t{dirty} uncommitted\t{len(kept_files(path))} ignored to keep\t"
                     f"{state}\t{processes}")
    return lines or ["no worktrees besides the primary checkout"]


def main(argv):
    parser = argparse.ArgumentParser(prog="worktree.py", description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    made = commands.add_parser("add")
    made.add_argument("slug")
    made.add_argument("--kind", choices=KINDS, default="feat")
    made.add_argument("--from", dest="base", default="origin/main")
    commands.add_parser("link").add_argument("path", nargs="?", default=".")
    commands.add_parser("list")
    gone = commands.add_parser("remove")
    gone.add_argument("target")
    gone.add_argument("--discard", action="store_true")
    commands.add_parser("sweep")
    args = parser.parse_args(argv)
    if args.command == "add":
        path, lines = add(args.slug, args.kind, args.base)
        lines.append(f"next: cd {path}")
    elif args.command == "link":
        lines = link(args.path, primary_of(args.path))
    elif args.command == "list":
        lines = listing()
    elif args.command == "sweep":
        lines = sweep() if ours(".") else []
    else:
        lines = remove(args.target, args.discard)
    if lines:
        print("\n".join(lines))
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except (Refused, InspectionError) as refused:
        print(f"worktree: {refused}", file=sys.stderr)
        sys.exit(1)
