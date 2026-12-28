#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""Compilers of terminumd take turns on the machine's memory (spec AC-104): cargo runs every rustc through this
(.cargo/config.toml), whoever started it. One of terminumd itself, up to 5 GB each and two in a test build, runs
holding one of a few slots (heavy_slots.builds()) shared by the repository's trees; a dependency's, small, runs at
once. rustc takes this process's place and keeps the slot's file open, so the kernel frees it as rustc and its
linker end. cargo keeps a compiler's output and prints it again, so a wait is not said there but here:

  rustc_slots.py    who holds the slots now"""
import os
from pathlib import Path
import sys
import time

POOL = "rustc"
LOOK_S = 0.5


def compile_in_turn(command, tree):
    """In this process's place, once a slot is free; it ends with the cargo that waits for it."""
    from check_slots import slot
    from heavy_slots import builds
    amount, cargo = builds(), os.getppid()

    def look_again(_):
        time.sleep(LOOK_S)
        if os.getppid() != cargo:
            sys.exit("rustc_slots: its cargo is gone")
    with slot(tree, POOL, POOL, amount, f"one of {amount} compiler slots", say=lambda _: None, sleep=look_again) as turn:
        os.set_inheritable(turn.file.fileno(), True)
        os.execvp(command[0], command)


def main(argv):
    # what the slots need is loaded for terminumd's compilers alone: cargo runs this for each dependency too
    if not argv:
        from check_slots import holders
        from heavy_slots import builds
        print(f"{builds()} compiler slots; held by: {', '.join(holders(Path(__file__).parent, POOL)) or 'none'}")
        return
    tree = Path.cwd().parent   # cargo runs a compiler of terminumd in <tree>/terminumd
    # cargo sets it for the crates of the package it was asked for, its small build script among them
    own = "CARGO_PRIMARY_PACKAGE" in os.environ and os.environ.get("CARGO_CRATE_NAME") != "build_script_build"
    if own and (tree / ".git").exists():   # none in the Mac runners' copies of the source: no slots to share
        from worktree import Refused
        try:
            compile_in_turn(argv, tree)
        except BlockingIOError:   # no process to be had: the machine is full, the last moment to compile out of turn
            raise
        except (Refused, OSError) as e:   # git refuses the folder, or it is read-only here
            print(f"rustc_slots: compiles without a slot: {e}", file=sys.stderr)
    os.execvp(argv[0], argv)


if __name__ == "__main__":
    main(sys.argv[1:])
