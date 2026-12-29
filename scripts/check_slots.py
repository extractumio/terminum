# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""Shared check pools (spec AC-104): kernel-held slots in the repository's common git folder, taken by their waiters
in the order they began waiting."""
from contextlib import contextmanager
import fcntl
import os
from pathlib import Path
import tempfile
import time

from worktree import common_dir, Turn

LOOK_S = 2
RETELL_S = 300   # a wait whose holders do not change is said again this often, with its length


class Line:
    """A pool's waiters in arrival order: a ticket each, a file named by its arrival time in git's common folder,
    locked by its waiter, so the kernel frees it with them however they end."""
    def __init__(self, root, name):
        self.folder, self.ticket = common_dir(root) / name, None

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.leave()

    def tickets(self):
        """The tickets in the line, live or not: a name with a leading dot is one being made."""
        return [p for p in self.folder.iterdir() if not p.name.startswith(".")] if self.folder.exists() else []

    def join(self):
        """Take a ticket at the line's end, unless holding one."""
        if self.ticket is None:
            self.folder.mkdir(exist_ok=True)
            self.fd, new = tempfile.mkstemp(dir=self.folder, prefix=".")   # locked before others see it as a ticket
            fcntl.flock(self.fd, fcntl.LOCK_EX)
            # the monotonic clock is the machine's, and a wall clock's step back would put a newcomer first
            self.ticket = self.folder / f"{time.monotonic_ns():020d}{Path(new).name}"
            os.rename(new, self.ticket)

    def leave(self):
        if self.ticket is not None:
            self.ticket.unlink(missing_ok=True)
            os.close(self.fd)
            self.ticket = None

    def ahead(self):
        """How many live waiters came before this one; a ticket whose waiter is gone is removed."""
        count = 0
        for path in self.tickets():
            if path.name >= self.ticket.name:
                continue
            try:
                with path.open("rb") as other:   # never "a": it would make a ticket another just removed again
                    fcntl.flock(other, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    path.unlink(missing_ok=True)
            except BlockingIOError:
                count += 1
            except FileNotFoundError:
                pass
        return count


def waited(seconds):
    return f"{int(seconds // 60)} min" if seconds >= 60 else f"{int(seconds)} s"


@contextmanager
def slot(root, step, pool, amount, waiting_for, landing=False, say=print, sleep=time.sleep, defer=lambda: None,
         clock=time.monotonic):
    """Hold a free worker slot, or the landing's reserved slot, until the caller leaves the context: the first in
    line takes the next one freed; none is taken while defer() says why not. The wait is said again when what it
    waits for changes, and every RETELL_S, with its length."""
    names = [f"terminum-{pool}.land.slot"] if landing else [f"terminum-{pool}.{n}.slot" for n in range(amount)]
    turns, said, said_at, began = [Turn(root, name) for name in names], None, None, clock()
    with Line(root, f"terminum-{pool}.{'land.' if landing else ''}line") as line:
        while True:
            deferred = defer()
            if deferred:   # held back, it keeps no place: those behind it, the install among them, go on
                line.leave()
                ahead = None
            else:
                line.join()
                ahead = line.ahead()
            for turn in turns if ahead == 0 else []:
                with turn:
                    if turn.take():
                        line.leave()   # the next in line may take a slot now
                        turn.hold_as(f"{Path(root).name} {step}")
                        yield turn
                        return
            why = f"while {deferred}" if deferred else (f"for {waiting_for}: {', '.join(t.holder() for t in turns)}"
                                                        + (f"; {ahead} waiting before it" if ahead else ""))
            if why != said or clock() - said_at >= RETELL_S:
                after = f" {waited(clock() - began)} so far" if said else ""
                say(f"slot: {step} waits{after} {why}")
                said, said_at = why, clock()
            sleep(LOOK_S)


def holders(root, pool):
    """Who holds a slot of `pool` now, the landing's too, by looks that leave each free."""
    names = []
    for path in sorted(common_dir(root).glob(f"terminum-{pool}.*.slot")):
        with Turn(root, path.name) as turn:
            if not turn.take():
                names.append(turn.holder())
    return names
