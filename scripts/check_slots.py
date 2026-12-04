# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""Shared check pools (spec AC-104): kernel-held slots in the repository's common git folder."""
from contextlib import contextmanager
from pathlib import Path
import time

from worktree import common_dir, Turn

LOOK_S = 2


@contextmanager
def slot(root, step, pool, amount, waiting_for, landing=False, say=print, sleep=time.sleep, defer=lambda: None):
    """Hold a free worker slot, or the landing's reserved slot, until the caller leaves the context; none is taken
    while defer() says why not."""
    names = [f"terminum-{pool}.land.slot"] if landing else [f"terminum-{pool}.{n}.slot" for n in range(amount)]
    turns, told = [Turn(root, name) for name in names], set()
    while True:
        deferred = defer()
        for turn in [] if deferred else turns:
            with turn:
                if turn.take():
                    turn.hold_as(f"{Path(root).name} {step}")
                    yield
                    return
        why = f"while {deferred}" if deferred else f"for {waiting_for}: {', '.join(t.holder() for t in turns)}"
        if bool(deferred) not in told:   # each kind of wait said once
            say(f"slot: {step} waits {why}")
            told.add(bool(deferred))
        sleep(LOOK_S)


def holders(root, pool):
    """Who holds a slot of `pool` now, the landing's too, by looks that leave each free."""
    names = []
    for path in sorted(common_dir(root).glob(f"terminum-{pool}.*.slot")):
        with Turn(root, path.name) as turn:
            if not turn.take():
                names.append(turn.holder())
    return names
