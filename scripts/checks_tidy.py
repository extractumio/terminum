#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""AC-201: what the checks keep stays bounded. A pass (`<id>.ok`, `<id>.<step>.ok`, `changed-<id>.ok` or `.warned`,
in a tree's .checks or as `full-…` in git's common folder) is kept PASS_DAYS; scripts/test_scripts.py's reports
(`tm-scripts-*`) keep the RUNS_KEPT newest. Other files of these folders are never touched."""
import re
import shutil
import time

PASS_DAYS = 7
RUNS_KEPT = 3
BUSY_S = 3600   # a report folder this recent may be a run still writing it: kept
PASS = re.compile(r"^(?:full-|changed-)?[0-9a-f]{16}(?:\.[A-Za-z0-9_-]+)?\.(?:ok|warned)$")


def passes(folder, days=PASS_DAYS, now=None):
    """Remove the passes kept in `folder` longer than `days`; the names removed."""
    cutoff, gone = (now or time.time()) - days * 86400, []
    try:
        entries = list(folder.iterdir())
    except OSError:
        return gone
    for entry in entries:
        try:
            if PASS.match(entry.name) and entry.is_file() and entry.stat().st_mtime < cutoff:
                entry.unlink()
                gone.append(entry.name)
        except OSError:
            pass
    return sorted(gone)


def runs(folder, kept=RUNS_KEPT, now=None):
    """Remove all but the `kept` newest `tm-scripts-*` report folders, never one written in the last BUSY_S."""
    now = now or time.time()
    found = []
    for entry in folder.glob("tm-scripts-*"):
        try:
            if entry.is_dir() and not entry.is_symlink():
                found.append((entry.stat().st_mtime, entry))
        except OSError:
            pass
    gone = []
    for mtime, entry in sorted(found, reverse=True)[kept:]:
        if mtime < now - BUSY_S:
            shutil.rmtree(entry, ignore_errors=True)
            gone.append(entry.name)
    return sorted(gone)
