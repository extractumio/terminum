#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""Compilers of terminumd take turns on the machine's memory (spec AC-104): cargo runs every rustc through this
(terminumd/.cargo/config.toml), whoever started it. One of terminumd itself, 4 to 5 GB each and two in a test build,
runs holding one of a few slots (heavy_slots.builds()) shared by the repository's trees; a dependency's, small, runs
at once. rustc takes this process's place and keeps the slot's file open, so the kernel frees it as rustc ends.
cargo keeps a compiler's output and prints it again, so a wait is not said there but here:

  rustc_slots.py    who holds the slots now"""
import os
from pathlib import Path
import sys
import time

SCRIPTS = Path(__file__).resolve().parent
ROOT = SCRIPTS.parent
POOL = "rustc"
LOOK_S = 0.5


def own_crate(env=os.environ):
    """Whether cargo compiles a crate of the package it was asked for: terminumd's, never a dependency."""
    return "CARGO_PRIMARY_PACKAGE" in env


def compile_in_turn(command, root):
    """Returns only where there are no slots to share: a copy of the source with no git folder, the Mac runners'."""
    from check_slots import slot
    from heavy_slots import builds
    from worktree import common_dir, Refused
    try:
        common_dir(root)
    except (Refused, OSError):
        return
    amount = builds()
    with slot(root, POOL, POOL, amount, f"one of {amount} compiler slots", say=lambda _: None, sleep=lambda _: time.sleep(LOOK_S)) as turn:
        os.set_inheritable(turn.file.fileno(), True)
        os.execvp(command[0], command)


def who(root):
    from check_slots import holders
    from heavy_slots import builds
    return f"{builds()} compiler slots; held by: {', '.join(holders(root, POOL)) or 'none'}"


def main(argv, root=ROOT):
    sys.path.insert(0, str(SCRIPTS))   # what the slots need is loaded for terminumd's compilers alone
    if not argv:
        return print(who(root))
    if own_crate():
        compile_in_turn(argv, root)
    os.execvp(argv[0], argv)


if __name__ == "__main__":
    main(sys.argv[1:])
