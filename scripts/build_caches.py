# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""Build caches on a disk of their own (spec AC-206). `git config terminum.caches <folder>` names a folder for what is
rebuilt: a terminumd/target the primary checkout or a tree in its .worktrees does not have yet is then made as a link to
<folder>/<its own path in the primary>, while the trees, with their work, stay where they are. None named: nothing here
does anything. A repository's setting, not a variable: every script reads the same one, from a hook, make or a shell."""
from contextlib import contextmanager
import os
from pathlib import Path
import shutil
import subprocess

import cargo_profile

KEY = "terminum.caches"
TREES = ".worktrees"
OWNER = "TERMINUM-CACHES"   # names the checkout whose caches the folder holds: only its trees' are made and removed there


def named(primary):
    """The folder the repository names for its caches, as it says it, or None."""
    run = subprocess.run(["git", "config", "--type=path", "--get", KEY], cwd=primary, capture_output=True, text=True)
    return Path(run.stdout.strip()) if run.returncode == 0 and run.stdout.strip() else None


def caches_of(primary):
    """The folder the repository names for its caches, claim()ed, or None."""
    return claim(folder, primary) if (folder := named(primary)) else None


def claim(folder, primary):
    """`folder`, refused (an OSError) unless it is `primary`'s alone: one this module claimed while it was empty, with no
    link out of it, so nothing else is ever removed."""
    primary = Path(primary).resolve()
    if not folder.is_absolute() or os.path.realpath(folder) != str(folder):
        raise OSError(f"git config {KEY}: {str(folder)!r} is no absolute path free of links")
    if folder.is_relative_to(primary) or primary.is_relative_to(folder):
        raise OSError(f"git config {KEY}: {folder} is not outside this checkout")
    folder.mkdir(parents=True, exist_ok=True)
    owner = folder / OWNER
    if not owner.exists():
        if any(folder.iterdir()):
            raise OSError(f"git config {KEY}: {folder} holds other files; name an empty folder")
        with owner.open("x") as file:   # of two checkouts at once, one
            file.write(f"{primary}\n")
    if (other := owner.read_text(errors="replace").strip()) != str(primary):
        raise OSError(f"git config {KEY}: {folder} holds {other}'s caches; name another")
    if (folder / TREES).is_symlink():
        raise OSError(f"git config {KEY}: {folder / TREES} is a link")
    return folder


@contextmanager
def turn(primary):
    """One session at a time claims the folder, makes or removes caches and links; each judges what is there once it holds
    this. Its file is in git's folder, which is there when the caches' disk is not."""
    import worktree   # it imports this module
    with worktree.Turn(primary, "terminum-caches.turn") as held:
        held.take(wait=True)
        yield


def place(tree, primary):
    """Makes the terminumd/target `tree` does not have yet a link into the caches' folder; what it did, in words, or
    None. One it has stays: a build may run there. A failure is said, and cargo builds in the tree."""
    tree, primary = Path(tree).resolve(), Path(primary).resolve()
    here = tree / "terminumd" / "target"
    if not tree.is_relative_to(primary) or (here.is_symlink() and here.exists()) or not (folder := named(primary)):
        return None
    there = folder / tree.relative_to(primary) / "terminumd" / "target"
    try:
        with turn(primary):
            if here.is_symlink():
                if here.exists():   # another session's, meanwhile
                    return None
                if os.readlink(here) != str(there):
                    raise OSError(f"{here} is a link to {os.readlink(here)}, which is gone")
                here.unlink()   # this module's, its cache gone: cargo makes nothing under one
            claim(folder, primary)
            if here.exists():
                return f"stays on this disk; delete it while nothing builds or runs there, and the next is made in {folder}"
            if os.path.realpath(there) != str(there):
                raise OSError(f"{there} leads out of {folder}")
            shutil.rmtree(there, ignore_errors=True)   # an earlier tree's of this name
            there.mkdir(parents=True)
            cargo_profile.mark_cache(there)   # not marked: the next bound says why
            here.symlink_to(there)
    except OSError as failed:
        return f"not on the build caches' disk: {failed}"
    return f"kept in {there}"


def sweep(primary):
    """Removes each tree's cache whose tree is gone, whoever removed the tree, and makes again each cache that is gone
    under its link; a line each. What a stopped sweep left goes at the next."""
    primary, lines = Path(primary), []
    try:
        for tree in (primary, *(primary / TREES).glob("*")):
            here = tree / "terminumd" / "target"
            if here.is_symlink() and not here.exists() and (placed := place(tree, primary)):
                lines.append(f"{here}: {placed}")
        if not named(primary):
            return lines
        with turn(primary):
            caches = caches_of(primary)
            for cache in sorted((caches / TREES).glob("*")) if caches else []:
                gone = cache.name not in os.listdir(primary / TREES)   # a folder that cannot be read: an error, not "gone"
                if gone and cache.is_dir() and not cache.is_symlink():
                    shutil.rmtree(cache)
                    lines.append(f"removed the build cache {cache}: its tree is gone")
    except OSError as failed:
        lines.append(f"build caches not swept: {failed}")
    return lines
