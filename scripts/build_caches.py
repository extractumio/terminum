# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""Build caches on a disk of their own (spec AC-206). `git config terminum.caches <folder>` names a folder for what is
rebuilt: a terminumd/target the primary checkout or a tree in its .worktrees does not have yet is then made as a link to
<folder>/<its own path in the primary>, while the trees, with their work, stay where they are. None named: nothing here
does anything. A repository's setting, not a variable: every script reads the same one, from a hook, make or a shell."""
import os
from pathlib import Path
import shutil
import subprocess

KEY = "terminum.caches"
TREES = ".worktrees"
OWNER = "TERMINUM-CACHES"   # names the checkout whose caches the folder holds: only its trees' are made and removed there


def caches_of(primary):
    """The folder the repository names for its caches, or None; refused (an OSError) unless it is `primary`'s alone: one
    this module claimed while it was empty, so nothing else is ever removed from it."""
    primary = Path(primary).resolve()
    run = subprocess.run(["git", "config", "--type=path", "--get", KEY], cwd=primary, capture_output=True, text=True)
    if run.returncode or not (said := run.stdout.strip()):
        return None
    folder = Path(said)
    if not folder.is_absolute() or folder.resolve().is_relative_to(primary) or primary.is_relative_to(folder.resolve()):
        raise OSError(f"git config {KEY}: {said!r} is no absolute path outside this checkout")
    folder.mkdir(parents=True, exist_ok=True)
    owner = folder / OWNER
    if not owner.exists():
        if any(folder.iterdir()):
            raise OSError(f"git config {KEY}: {folder} holds other files; name an empty folder")
        owner.write_text(f"{primary}\n")
    elif (other := owner.read_text().strip()) != str(primary):
        raise OSError(f"git config {KEY}: {folder} holds {other}'s caches; name another")
    return folder


def place(tree, primary):
    """Makes the terminumd/target `tree` does not have yet a link into the caches' folder; what it did, in words, or
    None. One it has stays: a build may run there. A failure is said, and cargo builds in the tree."""
    tree, primary = Path(tree).resolve(), Path(primary).resolve()
    here = tree / "terminumd" / "target"
    if not tree.is_relative_to(primary) or (here.is_symlink() and here.exists()):
        return None
    try:
        if not (caches := caches_of(primary)):
            return None
        if here.exists():
            return f"stays on this disk; delete it while nothing builds or runs there, and the next is made in {caches}"
        there = caches / tree.relative_to(primary) / "terminumd" / "target"
        shutil.rmtree(there, ignore_errors=True)   # an earlier tree's of this name
        there.mkdir(parents=True)
        here.unlink(missing_ok=True)   # a link to a cache that is gone
        here.symlink_to(there)
    except OSError as failed:
        return f"not on the build caches' disk: {failed}"
    return f"kept in {there}"


def sweep(primary):
    """Removes each tree's cache whose tree is gone, whoever removed the tree, and makes again each cache that is gone
    under its link (cargo fails on such a link); a line each. A cache goes out of its name first, so a new tree of that
    name never shares one half removed, and what a stopped sweep left goes at the next."""
    lines = []
    try:
        if not (caches := caches_of(primary)):
            return lines
        for tree in (Path(primary), *(Path(primary) / TREES).glob("*/")):
            here = tree / "terminumd" / "target"
            if here.is_symlink() and not here.exists():
                lines.append(f"{here}: {place(tree, primary)}")
        for cache in sorted((caches / TREES).iterdir()) if (caches / TREES).is_dir() else []:
            if not (Path(primary) / TREES / cache.name).exists():
                aside = cache.with_name(f".gone-{os.getpid()}-{len(lines)}")
                cache.rename(aside)
                shutil.rmtree(aside)
                lines.append(f"removed the build cache {cache}: its tree is gone")
    except OSError as failed:
        lines.append(f"build caches not swept: {failed}")
    return lines
