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
        self.folder, self.fd = common_dir(root) / name, None

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.leave()

    def join(self):
        """Take a ticket at the line's end, unless holding one."""
        if self.fd is None:
            self.folder.mkdir(exist_ok=True)
            fd, new = tempfile.mkstemp(dir=self.folder, prefix=".")   # locked before others see it as a ticket
            fcntl.flock(fd, fcntl.LOCK_EX)
            # the monotonic clock is the machine's, and a wall clock's step back would put a newcomer first
            self.ticket = self.folder / f"{time.monotonic_ns():020d}{Path(new).name}"
            os.rename(new, self.ticket)
            self.fd = fd

    def leave(self):
        if self.fd is not None:
            self.ticket.unlink(missing_ok=True)
            os.close(self.fd)
            self.fd = None

    def ahead(self):
        """How many live waiters came before this one; a ticket whose waiter is gone is removed."""
        count = 0
        for path in sorted(p for p in self.folder.iterdir() if not p.name.startswith(".")):
            if path.name >= self.ticket.name:
                break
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
    line takes the next one freed; none is taken while defer() says why not."""
    names = [f"terminum-{pool}.land.slot"] if landing else [f"terminum-{pool}.{n}.slot" for n in range(amount)]
    turns, deferral_told, told, began = [Turn(root, name) for name in names], False, None, clock()
    with Line(root, f"terminum-{pool}.{'land.' if landing else ''}line") as line:
        while True:
            deferred = defer()
            if deferred:   # held back, it keeps no place: those behind it, the install among them, go on
                line.leave()
            else:
                line.join()
            ahead = 0 if deferred else line.ahead()
            for turn in [] if deferred or ahead else turns:
                with turn:
                    if turn.take():
                        line.leave()   # the next in line may take a slot now
                        turn.hold_as(f"{Path(root).name} {step}")
                        yield
                        return
            if deferred:
                if not deferral_told:
                    say(f"slot: {step} waits while {deferred}")
                    deferral_told = True
            else:
                seen = (", ".join(t.holder() for t in turns), ahead)
                if told is None or seen != told[0] or clock() - told[1] >= RETELL_S:
                    after = f" {waited(clock() - began)} so far" if told else ""
                    queued = f"; {ahead} waiting before it" if ahead else ""
                    say(f"slot: {step} waits{after} for {waiting_for}: {seen[0]}{queued}")
                    told = (seen, clock())
            sleep(LOOK_S)


def holders(root, pool):
    """Who holds a slot of `pool` now, the landing's too, by looks that leave each free."""
    names = []
    for path in sorted(common_dir(root).glob(f"terminum-{pool}.*.slot")):
        with Turn(root, path.name) as turn:
            if not turn.take():
                names.append(turn.holder())
    return names
