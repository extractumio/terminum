#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
# The Mac runner, inside its owned checkout and process group (AC-104).
set -euo pipefail
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH" NO_COLOR=1
source scripts/ci_mac_node.sh "$1" || exit 4
command -v tmux >/dev/null || { echo "ci_mac: no tmux on the runner: its tmux checks would be skipped (brew install tmux)" >&2; exit 4; }
# a runner that cannot compile (e.g. an Xcode license not agreed) is a setup gap, not a failing test
cc_said=$(cc --version 2>&1) || { echo "ci_mac: the runner's compiler does not run: $cc_said" >&2; exit 4; }
# the Rust of the Linux CI, for this run only: the default toolchain of the runner stays as it is
export RUSTUP_TOOLCHAIN=1.98.1
rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal >/dev/null || exit 4
echo "== $(hostname) $(sw_vers -productVersion), load $(sysctl -n vm.loadavg)"
# AC-315. Only a digest of the runner tools enters the measurement.
python3 -c 'from pathlib import Path
from scripts.step_keys import fingerprint, key
print("mac-tools", key({}, [], fingerprint(Path.cwd())))' || echo "Mac workload unavailable"
make test
(cd terminumd && TM_LAUNCHD_TEST=1 cargo test --locked --test launchd)
(cd ui && npx playwright-core install chromium webkit >/dev/null) || exit 4
(cd ui && node test/e2e_panel.mjs)
(cd terminumd && cargo build --locked)
node web/test/e2e_all.mjs
# the real Claude Code needs a login and a region this run cannot promise: the full run on the Mac has it
TM_TEST_NO_CLAUDE=1 node web/test/e2e_live.mjs
