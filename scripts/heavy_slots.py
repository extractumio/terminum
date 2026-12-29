#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""Heavy builds of all this repository's trees take turns (spec AC-104): a cargo step of a tree's checks, and
a landing's install, runs holding one of a few slots; the landing in the landing turn has one of its own, so
it never waits behind trees at work. A slot is a file in git's common folder that the kernel frees with its
holder; TM_HEAVY_SLOTS sets how many (default: the cores' count / 8, as each cargo run takes every core, and with
the landing's no more than the memory holds, builds(); at least 1). scripts/rustc_slots.py bounds the compilers
themselves by builds(), a cargo run outside these steps too."""
import os
from pathlib import Path
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_slots import slot as pool_slot  # noqa: E402
from load_gate import holds_back  # noqa: E402


GIB_A_BUILD = 8   # a compiler of terminumd takes up to 5; the rest is for the agents, browsers and tests beside it
CGROUPS = Path("/sys/fs/cgroup")


def memory(own="/proc/self/cgroup", cgroups=CGROUPS):
    """Bytes this process may use: the smallest limit of its cgroup and those above it (a container's), at most
    the machine's memory."""
    limits = [os.sysconf("SC_PAGE_SIZE") * os.sysconf("SC_PHYS_PAGES")]
    try:
        inside = Path(own).read_text().strip().rpartition("::")[2].strip("/")
    except OSError:   # a Mac
        return limits[0]
    group = cgroups / inside
    for folder in (group, *group.parents):
        if not folder.is_relative_to(cgroups):
            break
        try:
            limits.append(int((folder / "memory.max").read_text()))
        except (OSError, ValueError):   # none here, or "max"
            pass
    return min(limits)


def builds():
    """How many builds of terminumd the memory holds at once, the landing's among them."""
    return max(1, memory() // (GIB_A_BUILD * 1024 ** 3))


def count():
    try:
        return max(1, int(os.environ["TM_HEAVY_SLOTS"]))
    except (KeyError, ValueError):
        return max(1, min((os.cpu_count() or 2) // 8, builds() - 1))


def slot(root, step, landing=False, say=print, sleep=time.sleep, yields=False):
    """Holds a slot while `step` runs: the landing's own when `landing`, else the first of the others free; `yields`:
    a tree's check takes none while a task's gate waits for a quiet machine (AC-146), the landing's never waits."""
    amount = 1 if landing else count()
    defer = holds_back(root, step, say) if yields and not landing else (lambda: None)
    return pool_slot(root, step, "heavy", amount, f"one of {amount} heavy-build slots", landing, say, sleep, defer)
