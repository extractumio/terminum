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
BUSY_S = 3600   # a report folder with a file this recent may be a run still writing it: kept
PASS = re.compile(r"^(?:full-|changed-)?[0-9a-f]{16}(?:\.[A-Za-z0-9_-]+)?\.(?:ok|warned)$")


def passes(folder, now=None):
    """Remove the passes kept in `folder` (None: none) longer than PASS_DAYS; the names removed."""
    if folder is None or not folder.is_dir():
        return []
    cutoff, gone = (now or time.time()) - PASS_DAYS * 86400, []
    for entry in folder.iterdir():
        try:
            if PASS.match(entry.name) and entry.is_file() and entry.stat().st_mtime < cutoff:
                entry.unlink()
                gone.append(entry.name)
        except OSError:   # gone or changed under us: another run's
            pass
    return sorted(gone)


def written(folder):
    """When anything in a report folder was last written."""
    return max([folder.stat().st_mtime] + [f.stat().st_mtime for f in folder.iterdir()])


def runs(folder, now=None):
    """Remove all but the RUNS_KEPT newest `tm-scripts-*` report folders, never one written in the last BUSY_S."""
    now, found = now or time.time(), []
    for entry in folder.glob("tm-scripts-*"):
        try:
            if entry.is_dir() and not entry.is_symlink():
                found.append((written(entry), entry.name, entry))
        except OSError:
            pass
    gone = []
    for when, name, entry in sorted(found, reverse=True)[RUNS_KEPT:]:
        if when < now - BUSY_S:
            shutil.rmtree(entry, ignore_errors=True)
            gone.append(name)
    return sorted(gone)
