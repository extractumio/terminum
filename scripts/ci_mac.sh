#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
# The macOS checks on a Mac test runner of the owner's network (TM_MAC_RUNNER: its ssh name,
# in local.mk), over ssh, as the owner's Mac pool runs tests: no GitHub runner on a Mac. The tree
# (no builds, dependencies, local files or state) goes to <runner>:~/ci/terminum; there run
# make test, the launchd test under its own label, the Files panel's and the page's browser
# checks (WebKit on macOS is the iPhone's engine). Nothing is installed there: the runner's own
# terminum, if any, is never touched. `make release` runs it beside the full checks.
# Exit: 0 passed; 1 tests failed; 2 they could not run (no answer, a link that dropped, setup); 3 busy.
#
#   make test-mac            or   TM_MAC_RUNNER=mac-runner make test-mac
set -euo pipefail
host=${TM_MAC_RUNNER:?"set TM_MAC_RUNNER to the ssh name of the Mac test runner (local.mk: TM_MAC_RUNNER = name)"}
repo=$(cd "$(dirname "$0")/.." && pwd)
stage=$(mktemp -d /tmp/tm-ci-src.XXXXXX) || exit 2
trap 'rm -rf "$stage"' EXIT
trap 'exit 2' TERM HUP INT
mkdir "$stage/source"
python3 "$repo/scripts/ci_source.py" "$repo" "$stage/source" || exit 2
COPYFILE_DISABLE=1 tar -czf "$stage/source.tgz" -C "$stage/source" . || exit 2
# Send only the staged source. Its length delimits the archive from the heartbeats on the same SSH stream.
remote=$(python3 - "$repo/scripts/ci_mac_guard.py" "$stage/source.tgz" "${TM_MAC_NODE_BIN:-}" <<'PYTHON'
import os, shlex, sys
from pathlib import Path
guard, archive, node = sys.argv[1:]
print("exec " + shlex.join(["python3", "-c", Path(guard).read_text(), str(os.stat(archive).st_size), node]))
PYTHON
) || exit 2
set +e
{ cat "$stage/source.tgz" && while printf .; do sleep 2; done; } |
    ssh -T -o BatchMode=yes -o ConnectTimeout=10 -o ServerAliveInterval=30 -o ServerAliveCountMax=3 "$host" "$remote"
rc=${PIPESTATUS[1]}
case $rc in
    0|1|3) exit "$rc" ;;
    *) echo "ci_mac: the checks could not run on $host (runner or SSH exit $rc)" >&2; exit 2 ;;
esac
