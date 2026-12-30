#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A full run on a quiet machine (spec AC-146). Before a release's full run, and before a task's first
timed check, the machine is looked at (gauge): over the limit it waits, a look each minute, and once it is
quiet it starts 3 minutes later, those minutes looked at too. After 15 minutes a release gives up;
a task skips its timed checks, saying so at the end in red. While a full run (a release's, a rehearsal's or `make check`'s, about
70 minutes) holds its turn, a task skips them at once: a 15-minute wait would seldom see it end.
A look on Linux does a second of CPU work, over ten seconds, and judges how long it took: in a workspace on a shared host the load average
is the whole host's, and the cgroup's cpu.pressure stays low while an idle workspace is given no CPU. On a Mac it judges
the load average, at most the cores' count (above a working day's load, below a build's); TM_GATE_LOAD sets a limit
of the load average anywhere.
While a task's gate waits, no tree's cargo step starts a build (holds_back): the builds running end, so the load the
heavy-build slots make falls; a cargo step waits so 15 minutes at most.

  load_gate.py    make check by hand: exit 0 to go, 75 when still busy after 15 minutes"""
from contextlib import contextmanager
import os
from pathlib import Path
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_slots import holders  # noqa: E402
from worktree import Turn as TreeTurn  # noqa: E402

LOOK_S = 60
HOLD_S = 180
LIMIT_S = 900
MINUTES = f"for {LIMIT_S // 60} minutes"   # how long a gate that gave up waited
BUSY = 75
WORK_S = 1.3   # above an ordinary build's 1.0-1.3, below 1.5, where the CPUs run short: spec §9, the gate's figure
GATES = "terminum-gate.waits"   # held shared by each task's gate while it waits


def second_of_work():
    """How long a second of CPU work takes now, in seconds, to the tenth a look says: 1 on a free CPU, more by all that
    keeps CPUs from this process: its workspace's own work past the CPUs it may use, or a busy host. Done in tenths a
    second apart: a pause of a few seconds in another's work is not taken for quiet."""
    took = worked = 0
    for part in range(10):
        if part:
            time.sleep(1)
        began, spent = time.perf_counter(), time.thread_time()
        while (done := time.thread_time() - spent) < 0.1:
            pass
        took, worked = took + time.perf_counter() - began, worked + done
    return round(took / worked, 1)


def gauge():
    """What a look judges, as (words, unit, the figure now, the most on a quiet machine)."""
    try:
        top = float(os.environ["TM_GATE_LOAD"])
    except (KeyError, ValueError):
        if sys.platform == "linux":   # a workspace's or a container's load average may be its whole host's
            return "1 s of CPU work takes", " s", second_of_work(), WORK_S
        top = os.cpu_count() or 2
    return "load", "", os.getloadavg()[0], top


def fmt(number):
    return f"{number:.1f}".removesuffix(".0")


def wait(busy=lambda: None, gauge=gauge, say=print, clock=time.monotonic, sleep=time.sleep):
    """None once the machine is quiet, else why it was still busy after LIMIT_S (MINUTES). busy(): why the machine
    is busy besides what gauge() tells (a release, another full run), or None."""
    def look():
        words, unit, now, top = gauge()
        seen = f"{words} {fmt(now)}{unit}"
        return f"{seen}, at most {fmt(top)}{unit}", busy() or (f"{seen} over {fmt(top)}{unit}" if now > top else None)

    began = looked = clock()
    seen, why = look()
    if why is None:
        say(f"gate: {seen}: starting")
        return None
    say(f"gate: {why}: waiting, a look each minute, {LIMIT_S // 60} minutes at most")
    quiet = None
    while True:
        if quiet is None and clock() - began >= LIMIT_S:   # once quiet, its 3 minutes may end past the 15
            return why
        sleep(max(0, looked + LOOK_S - clock()))   # a look takes time of its own
        looked = clock()
        seen, why = look()
        if why:
            quiet = None
            say(f"gate: {why}: still waiting")
            continue
        if quiet is None:
            quiet = looked
        if looked - quiet >= HOLD_S:
            say(f"gate: {seen} for {HOLD_S // 60} minutes: starting")
            return None
        say(f"gate: {seen}: starting once it stays so for {HOLD_S // 60} minutes")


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
    """Held while a task's gate waits: trees' cargo steps start no build meanwhile (holds_back)."""
    with TreeTurn(cwd, GATES) as held:
        held.take(wait=True, shared=True)
        yield


def holds_back(cwd, step, say=print, clock=time.monotonic):
    """A tree's cargo step's defer (heavy_slots.slot): why it takes no slot now, while a task's gate waits (waiting),
    LIMIT_S at most, then None."""
    gates, began, said = TreeTurn(cwd, GATES), None, False

    def why():
        nonlocal began, said
        with gates:
            if gates.take():   # no gate waits
                return None
        if began is None:
            began = clock()
        if clock() - began < LIMIT_S:
            return "a task's timed checks wait for a quiet machine"
        if not said:
            say(f"slot: {step} waited {MINUTES} for quiet-machine gates: going on")
            said = True
        return None
    return why


def slots_held(cwd):
    """The slots' holders, said on each look of a task's gate: what loads the machine besides others' programs."""
    held = "; ".join(f"{pool}: {', '.join(names)}" for pool in ("heavy", "live") if (names := holders(cwd, pool)))
    return f"; slots held: {held}" if held else ""


def for_task(cwd=".", say=print, **kw):
    """A task's timed checks: skipped at once while a full run holds its turn, else waited for as a release's full
    run waits for a quiet machine, no tree's cargo step starting meanwhile. None to run them, else why they are
    skipped: (on each skipped step, in the note)."""
    if not full_run_held(cwd):
        with waiting(cwd):
            why = wait(say=lambda words: say(words + slots_held(cwd)), **kw)
        if why:
            say(f"gate: {why} {MINUTES}: the timed checks are skipped")
            return f"{why} {MINUTES}", f"the machine busy {MINUTES}"
        if not full_run_held(cwd):   # one may have taken its turn meanwhile
            return None
    why = "a full run holds the machine"
    say(f"gate: {why}: the timed checks are skipped")
    return why, "a full run held the machine"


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
