#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A new worktree's builds, shared from the primary checkout (CONTRIBUTING.md "Worktrees"): copy-on-write clones of its
ui/node_modules when the lockfiles match and of its idle release and debug dependency builds in terminumd/target;
scripts/worktree.py link makes them, scripts/target_bound.py refills an emptied profile."""
import os
import shutil
import subprocess
import sys

import build_caches
import cargo_profile

# with the files' times (`-c` keeps them by itself): cargo builds again what is newer than its dependent's record
CLONE = ["cp", "-R", "-c"] if sys.platform == "darwin" else ["cp", "-Rp", "--reflink=always"]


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
    if placed := build_caches.place(tree, primary):
        notes.append(f"terminumd/target: {placed}")
    for profile in ("release", "debug"):
        folder = source / profile
        if not folder.is_dir():
            continue
        copied = clone_profile(folder, target / profile)
        if copied == "busy":
            notes.append(f"cargo builds {profile} in this tree (the primary's {profile} profile is busy)")
            continue
        if copied == "no clone":
            shutil.rmtree(target / profile, ignore_errors=True)
            if not cloned and not target.is_symlink():
                target.rmdir()
            notes.append("terminumd/target: no clone on this disk; cargo builds it")
            break
        cloned.append(profile)
    if cloned:
        notes.insert(0, f"cloned terminumd/target/{{{','.join(cloned)}}} (their dependencies' builds; terminumd itself rebuilds)")
        if failed := cargo_profile.mark_cache(target):
            notes.append(f"terminumd/target: not excluded from Time Machine: {failed}")
    return "; ".join(notes) or "terminumd/target: cargo builds it (the primary has no build)"
