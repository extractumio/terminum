#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A full run on a quiet machine (spec AC-146). Before a release's full run, and before a task's first
timed check, the load average is looked at: over the limit it waits, a look each minute, and once the
load is low it starts 3 minutes later, those minutes looked at too. After 15 minutes a release gives up;
a task skips its timed checks, saying so at the end in red. While a full run (a release's, a rehearsal's or `make check`'s, about
70 minutes) holds its turn, a task skips them at once: a 15-minute wait would seldom see it end. TM_GATE_LOAD sets the limit (the cores' count: above a working day's load, below a build's).
While a task's gate waits, no tree's cargo step starts a build (after_gates): the builds running end, so the load the
heavy-build slots make falls; a cargo step waits so 15 minutes at most.

  load_gate.py    make check by hand: exit 0 to go, 75 when still busy after 15 minutes"""
from contextlib import contextmanager
import fcntl
import os
from pathlib import Path
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_slots import holders  # noqa: E402
from worktree import common_dir, Turn as TreeTurn  # noqa: E402

LOOK_S = 60
HOLD_S = 180
LIMIT_S = 900
MINUTES = f"for {LIMIT_S // 60} minutes"   # how long a gate that gave up waited
BUSY = 75
GATES = "terminum-gate.waits"   # held shared by each task's gate while it waits
YIELD_LOOK_S = 5


def limit():
    try:
        return float(os.environ["TM_GATE_LOAD"])
    except (KeyError, ValueError):
        return os.cpu_count() or 2


def fmt(number):
    return f"{number:.1f}".removesuffix(".0")


def wait(busy=lambda: None, load=lambda: os.getloadavg()[0], say=print, clock=time.monotonic, sleep=time.sleep):
    """None once the machine is quiet, else why it was still busy after LIMIT_S (MINUTES). busy(): why the machine
    is busy besides its load (a release, another full run), or None."""
    top = limit()

    def look():
        now = load()
        return now, busy() or (f"load {fmt(now)} over {fmt(top)}" if now > top else None)

    now, why = look()
    if why is None:
        say(f"gate: load {fmt(now)}, at most {fmt(top)}: starting")
        return None
    say(f"gate: {why}: waiting, a look each minute, {LIMIT_S // 60} minutes at most")
    began, quiet = clock(), None
    while True:
        if quiet is None and clock() - began >= LIMIT_S:   # once quiet, its 3 minutes may end past the 15
            return why
        sleep(LOOK_S)
        now, why = look()
        if why:
            quiet = None
            say(f"gate: {why}: still waiting")
            continue
        if quiet is None:
            quiet = clock()
        if clock() - quiet >= HOLD_S:
            say(f"gate: load {fmt(now)}, at most {fmt(top)} for {HOLD_S // 60} minutes: starting")
            return None
        say(f"gate: load {fmt(now)}, at most {fmt(top)}: starting once it stays so for {HOLD_S // 60} minutes")


class Turn(TreeTurn):
    """One full run at a time across trees (a release behind a rehearsal)."""
    def __init__(self, cwd):
        super().__init__(cwd, "terminum-gate.turn")

    def busy(self):
        """None once this run holds the turn, else why it waits: wait()'s busy."""
        return None if self.take() else "another full run holds the turn (a release, a rehearsal or make check in another tree)"


def full_run_held(cwd):
    """Whether a full run holds its turn, by a look that leaves it free."""
    with Turn(cwd) as turn:
        return not turn.take()


@contextmanager
def waiting(cwd):
    """Held while a task's gate waits: tree's cargo steps start no build meanwhile (after_gates)."""
    with (common_dir(cwd) / GATES).open("w") as held:   # not inherited: nothing the gate starts holds it
        fcntl.flock(held, fcntl.LOCK_SH)
        yield


def gate_waits(cwd):
    """Whether a task's gate waits, by a look that leaves it free."""
    with (common_dir(cwd) / GATES).open("w") as look:
        try:
            fcntl.flock(look, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return True
    return False


def after_gates(cwd, step, say=print, clock=time.monotonic, sleep=time.sleep):
    """A tree's cargo step, before its heavy-build slot: waits while a task's gate waits, LIMIT_S at most."""
    began, told = clock(), False
    while gate_waits(cwd):
        if clock() - began >= LIMIT_S:
            say(f"slot: {step} waited {MINUTES} for quiet-machine gates: starting")
            return
        if not told:
            say(f"slot: {step} waits while a task's timed checks wait for a quiet machine")
            told = True
        sleep(YIELD_LOOK_S)


def slots_held(cwd):
    """The slots' holders, said on each look of a task's gate: what loads the machine besides others' programs."""
    held = "; ".join(f"{pool}: {', '.join(names)}" for pool in ("heavy", "live") if (names := holders(cwd, pool)))
    return f"; slots held: {held}" if held else ""


def for_task(cwd=".", say=print, **kw):
    """A task's timed checks: skipped at once while a full run holds its turn, else waited for as a release's full
    run waits for a quiet machine, no tree's cargo step starting meanwhile. None to run them, else why they are
    skipped: (on each skipped step, in the note)."""
    if full_run_held(cwd):
        why = "a full run holds the machine"
        say(f"gate: {why}: the timed checks are skipped")
        return why, "a full run held the machine"
    with waiting(cwd):
        why = wait(say=lambda words: say(words + slots_held(cwd)), **kw)
    if why:
        say(f"gate: {why} {MINUTES}: the timed checks are skipped")
        return f"{why} {MINUTES}", f"the machine busy {MINUTES}"
    return None


def main(argv):
    if argv:
        sys.exit("usage: load_gate.py")
    why = wait()
    if why:
        print(f"check: the machine is busy: {why} {MINUTES}: nothing ran", file=sys.stderr)
        return BUSY
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
