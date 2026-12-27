# terminum — build and install from a checkout (users install the package:
# curl … install.sh | sh, then the terminum command; README).
#   make install    build the package from this checkout and install it (first install or
#                   upgrade; a build that does not come up healthy is rolled back); from the primary
#                   checkout only: a worktree's is refused (CONTRIBUTING.md "Worktrees"); a clean main behind
#                   origin/main is fast-forwarded first, one with uncommitted changes refused (CLAUDE.md §9)
#   make upgrade    the same
#   make rollback   back to the previous build
#   make uninstall  stop terminumd, remove the launchd agent, builds and command (keeps state, logs)
#   make toolchain  the pinned cross toolchain (zig, cargo-zigbuild) for the Linux builds
#   make agents     terminumd for the four platforms (AC-86)
#   make package    the release package in dist/package (tarball, install.sh, SHA256SUMS)
#   make release TAG=vX.Y.Z [PIN=<commit>]   in .worktrees/release, detached at the pinned commit (default: the newest
#                   that passed the full run, or differs from it in docs only): its full run, build, sign (key via
#                   ssh-agent and the Keychain), tag and publish; only when the maintainer asks for it (CLAUDE.md §10)
#   make rehearse TAG=vX.Y.Z [PIN=<commit>]  the same in .worktrees/rehearse (default pin: origin/main) up to the
#                   built package: no release key, nothing public; the nightly full run
#   make land SLUG=x  a worktree merged, its smoke set (and its targeted checks if not passed), pushed, the checkout updated, the tree deleted
#   make leftovers  what old test runs left (AC-102); END=1 removes it, as make release does first
#   make signing-key PUB=<file>  the release key's public half (the Mac signer's new-key prints it)
#   make test       unit tests (Rust, scripts, UI, page)
#   make check      the full run, the release's gate, a pass per step and content, on a quiet machine
#                   (scripts/check_all.py; CHECK_ARGS=--force runs every step, CHECK_ARGS=--timing judges the budgets)
#   make test-mac   the macOS checks on the LAN's Mac test runner over ssh (scripts/ci_mac.sh)
#   make installed  whether the running terminumd is this tree's build (exit 1 if another)
#   make hooks      the git hooks of scripts/hooks (security_check before a commit and on its message)

ifeq ($(shell id -u),0)
$(error Run make as your user, not root: terminum lives in your home folder)
endif

# the maintainer's own settings, never committed: TM_MAC_RUNNER (make test-mac), TM_CODESIGN_IDENTITY, the Developer ID
# that signs the macOS terminumd (scripts/package.py; without it, ad hoc); on Linux TM_MAC_RUNNER also builds a
# package's macOS pair and TM_MAC_SIGNER signs it (scripts/mac_build.py)
-include local.mk
export TM_CODESIGN_IDENTITY
export TM_MAC_RUNNER
export TM_MAC_SIGNER
export TM_MAC_NODE_BIN
export TM_LAND_INSTALL

# one id per set of sources, compiled into terminumd (option_env!("TM_BUILD")) and the UI
BUILD := $(shell python3 scripts/package.py id)
export TM_BUILD := $(BUILD)
# the day it was built, shown under the session list
export TM_BUILD_DATE := $(shell date +%Y-%m-%d)
# which terminumd sources: an agent on a remote host works with this terminumd when the ids match
export TM_AGENT_ID := $(shell python3 scripts/agents.py id)

.PHONY: all build ui terminumd test check test-mac primary-checkout install install-stage installed hooks upgrade rollback uninstall package agents toolchain land leftovers release rehearse release-here rehearse-here signing-key $(addprefix land-,$(LAND_STAGES))

# this machine's platform (a Mac's own architecture, right under Rosetta too; or Linux's), the
# package's terminumd for it
PLATFORM := $(shell python3 scripts/agents.py platform)
# the installed command: the newest build's terminumd
TERMINUM := $${TM_HOME:-$$HOME/.terminum}/bin/terminum

all: terminumd
build: terminumd

# exactly the lockfile, no install scripts
ui/node_modules: ui/package.json ui/package-lock.json
	cd ui && npm ci --ignore-scripts --no-fund --no-audit
	touch $@

ui: ui/node_modules
	cd ui && npm run -s build

# the build cache under its bound first, here as in every checkout (spec AC-206)
terminumd: ui
	python3 scripts/target_bound.py
	cd terminumd && cargo build --locked --release

# AC-201. The gate can overlap Rust with the remaining suites using make -j2.
.PHONY: test-prepare test-rust test-other
test: test-rust test-other

test-prepare: ui
	-python3 scripts/check_docs.py

test-rust: test-prepare
	cd terminumd && cargo test --locked

test-other: test-prepare
	# the release tooling (developer scripts); the command's own tests are in cargo test
	python3 scripts/test_scripts.py
	cd ui && npx tsc -p . && npm test
	node --test web/test/*.test.mjs

check:
	python3 scripts/check_all.py $(CHECK_ARGS)

test-mac:
	bash scripts/ci_mac.sh

# the machine has one install, so a worktree's build never replaces it: install from the primary
# checkout after the merge (TM_INSTALL_FROM_WORKTREE=1: the maintainer's own try of a branch)
primary-checkout:
	@gd=$$(git rev-parse --absolute-git-dir 2>/dev/null); cd=$$(git rev-parse --path-format=absolute --git-common-dir 2>/dev/null); \
	if [ -n "$$gd" ] && [ "$$gd" != "$$cd" ] && [ -z "$$TM_INSTALL_FROM_WORKTREE" ]; then \
	echo "make install: refused in a worktree ($$(git rev-parse --show-toplevel)): the machine has one install;"; \
	echo "  here make build and the checks; after the merge, make install from the primary checkout"; exit 2; fi

# one install at a time, in the install turn landings and the queue's After hold too (scripts/install_turn.py);
# freshen first and the rest in a make of its own: this one's TM_BUILD was read before main moved
# its make named apart: make runs a line that says $(MAKE) even under make -n, and this one takes the turn and fetches
INSTALL_MAKE = $(MAKE)
install: primary-checkout
	python3 scripts/install_turn.py sh -c 'python3 scripts/worktree_fresh.py freshen && $(INSTALL_MAKE) --no-print-directory install-stage'

install-stage: primary-checkout ui
	python3 scripts/package.py --stage
	dist/package/terminum/agents/$(PLATFORM)/terminumd install

# several checkouts (worktrees, sessions) share one install: say whose build runs
installed:
	@got=$$($(TERMINUM) status 2>/dev/null | sed -n 's/.*running, build \([^,]*\),.*/\1/p'); \
	behind=$$(git rev-list --count HEAD..origin/main 2>/dev/null || echo 0); \
	if [ "$$got" = "$(BUILD)" ]; then echo "installed: this tree ($(BUILD))$$([ "$$behind" -gt 0 ] && echo ", $$behind commits behind origin/main as last fetched")"; \
	else echo "installed: ANOTHER build ($${got:-none running}), this tree is $(BUILD)"; exit 1; fi

hooks:
	git config core.hooksPath "$$(cd "$$(git rev-parse --path-format=absolute --git-common-dir)/.." && pwd -P)/scripts/hooks"
	@echo "hooks: the primary checkout's scripts/hooks for every checkout of this repository, never a branch's own (git config --unset core.hooksPath removes them)"

upgrade: install

rollback:
	$(TERMINUM) rollback

uninstall:
	$(TERMINUM) uninstall

package: ui
	python3 scripts/package.py

# Remote hosts (AC-86): the pinned cross toolchain once, then terminumd for macOS
# arm64/x86_64 and Linux x86_64/arm64
toolchain:
	python3 scripts/agents.py toolchain

agents: ui
	python3 scripts/agents.py build

land:
	@test -n "$(SLUG)" || { echo "usage: make land SLUG=<worktree> [TASK=<ID> RESULT=<file>]"; exit 2; }
	TASK="$(TASK)" RESULT="$(RESULT)" python3 scripts/land.py "$(SLUG)"

# the seven stages of a landing, each alone (scripts/land_stages.py, terminum-integration.md AC-198)
LAND_STAGES := prepare verify queue check publish after cleanup
.PHONY: $(addprefix land-,$(LAND_STAGES)) land-clean
$(addprefix land-,$(LAND_STAGES)):
	TASK="$(TASK)" RESULT="$(RESULT)" python3 scripts/land.py $(@:land-%=%) $(SLUG)

# Cleanup's short name, as terminum's Integration tab calls it
land-clean: land-cleanup

leftovers:
	python3 scripts/leftovers.py $(if $(END),--end)

# from any checkout: a commit pinned and a tree of its own at it, where the pinned code runs the rest (release-here)
release:
	@test -n "$(TAG)" || { echo "usage: make release TAG=v0.3.0 [PIN=<commit>]"; exit 2; }
	python3 scripts/release_turn.py $(if $(PIN),--pin "$(PIN)") "$(TAG)"

# its own target, no variable of release's: a mistyped variable would publish
rehearse:
	@test -n "$(TAG)" || { echo "usage: make rehearse TAG=v0.3.0 [PIN=<commit>]"; exit 2; }
	python3 scripts/release_turn.py --rehearse $(if $(PIN),--pin "$(PIN)") "$(TAG)"

# in the pinned tree only (release_turn.py refuses elsewhere): this tree's local.mk gives the signing identity
release-here:
	python3 scripts/release_turn.py --here "$(TAG)"

rehearse-here:
	python3 scripts/release_turn.py --here --rehearse "$(TAG)"

# the release key's public half into release-signers and install.sh (the key: the Mac signer's new-key)
signing-key:
	python3 scripts/signing_key.py "$(PUB)"
