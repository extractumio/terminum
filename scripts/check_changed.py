#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A worktree's targeted checks (spec AC-104): the tests of what changed, the tests that cite the
acceptance cases it touches, and the critical functions; a pass is kept per content
(.checks/changed-<id>.ok, and in git's common folder for every tree of the repository), so the same content runs once, and a
tree that merged origin/main into a commit whose content passed keeps that pass while origin/main changed none of
the checks: only the files the merge changed with it are checked again, as a change of their own (AC-198). Before its first timed step it waits for a
quiet machine (scripts/load_gate.py, AC-146); still busy after 15 minutes, the timed steps are skipped and
said in red last, here and by make land (.checks/skipped). A step that runs real programs (a timed one,
the smoke step) and fails runs once more, unchanged; passing then, it counts and is said in red last the same
way (.checks/retried, AC-197); the release's full run (`make check`) has no retry. A cargo step holds a heavy-build slot (scripts/heavy_slots.py); a real-program step holds a live-check slot
(scripts/live_slots.py), including its retry and its first quiet-machine gate. --land: a landing's smoke set on its merged result, the
basics on one platform, no timed check. The full run is the release's gate, not this (`make check`). A red run
names its failed steps in .checks/failed, one a line; --rerun runs those of a commit's plan again on this tree's
content, the target, so terminum tells a task that broke them from a red target (AC-198).

  check_changed.py [--print] [--force] [--base <ref>]   default origin/main; --print only says the plan
  check_changed.py --land | --passed | --tree-id        the smoke set; 0 if this content passed; its id
  check_changed.py --rerun "<steps>" --of <commit>      those steps of <commit>'s plan, here; 1 naming the red ones
Each step's output goes to .checks/changed.<step>.log, one line here, as scripts/check_all.py does."""
import argparse
from contextlib import nullcontext
import os
from pathlib import Path
import platform
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_docs import AC  # noqa: E402
from check_tests import citing, is_rust_test, new_cases, page_checks, runnable_e2e, runners_of, rust_readers, uncited  # noqa: E402
import heavy_slots  # noqa: E402
import live_slots  # noqa: E402
from check_logs import bounded_log, preserve_attempt, tail as log_tail
from check_cancel import run_guard  # noqa: E402
from check_step import LEFT  # noqa: E402
import checks_tidy  # noqa: E402
from load_gate import for_task, full_run_held  # noqa: E402
from worktree import common_dir, Refused  # noqa: E402
from worktree_fresh import PIPELINE  # noqa: E402

REPO = Path(__file__).resolve().parent.parent
HEAD_LINES = 6  # a source file names its cases at its top
# what breaks everything when it breaks: signing in, the tmux client, a pane's page
CRITICAL_CARGO = ["auth::", "tmux::", "page::client"]
# pages terminumd's tests read by include_str!: a change to one runs those tests, as a change to their module would
EMBEDDED_PAGES = re.compile(r"web/static/[^/]+\.html|ui/public/index\.html")
PAGE_TESTS = "http::page_tests"
DOCKER = re.compile(r"e2e_remote_sshd")  # needs Docker and built binaries as arguments: by hand, never here
SCAN = "env -u TM_PORT -u TM_APP_DIR bash scripts/security_check.sh"
NICE = "nice -n 10"   # several trees build at once: their builds leave room for the rest
DEBUG_BUILD = f"cd terminumd && {NICE} cargo build --locked"   # what the e2e checks run; no release build


MAC = platform.system() == "Darwin"


def cargo_test(modules):
    return f"cd terminumd && {NICE} cargo test --locked -- " + " ".join(shlex.quote(m) for m in sorted(modules))


def git(*args, cwd=REPO, env=None, input=None, check=True):
    return subprocess.run(["git", *args], cwd=cwd, env=env, input=input, capture_output=True, text=True, check=check).stdout


def changed_files(base, cwd=REPO, head=None):
    """The files changed since the merge base with `base`: in the work tree, untracked ones too, or in commit `head`."""
    merge_base = git("merge-base", base, head or "HEAD", cwd=cwd).strip()
    named = set(git("diff", "--name-only", merge_base, *([head] if head else []), cwd=cwd).splitlines())
    if not head:
        named |= set(git("ls-files", "-o", "--exclude-standard", cwd=cwd).splitlines())
    return sorted(named), merge_base


def tree_id(root=None, full=False):
    """The content of every tracked and new file, not the commit: git's tree of it, written from a copy of the index
    so the tree's own stays as it is. Committing a checked tree keeps its pass, and a clean commit's id is its tree's
    (own_pass). `root`: REPO as it is at the call, so a test's REPO holds; `full`: git's whole tree hash (step_keys.py)."""
    root = root or REPO
    index = Path(root) / git("rev-parse", "--git-path", "index", cwd=root).strip()
    with tempfile.TemporaryDirectory() as tmp:
        env = {**os.environ, "GIT_INDEX_FILE": str(Path(tmp) / "index")}
        if index.exists():
            shutil.copy2(index, env["GIT_INDEX_FILE"])   # its stat cache, and its time, which git judges racy entries by
        hidden = [e[2:] for e in git("ls-files", "-v", "-z", cwd=root, env=env).split("\0") if e[:1].islower()]
        if hidden:   # marked assume-unchanged: read all the same, an edit there is content too
            git("update-index", "--no-assume-unchanged", "-z", "--stdin", cwd=root, env=env, input="\0".join(hidden) + "\0")
        # a nested repository without a commit cannot be added: left out, the rest still counted
        git("add", "-A", "--ignore-errors", cwd=root, env=env, check=False)
        tree = git("write-tree", cwd=root, env=env).strip()
        return tree if full else content_id(tree)


def content_id(tree):
    """A pass's id: the start of git's tree hash of the content it checked."""
    return tree[:16]


def shared_mark(ident, root=None, kind="ok"):
    """Where a clean pass on content `ident` is kept for every tree of the repository: git's common folder (terminumd's
    Verify tree finds it, AC-198); kind "warned": what a pass with a warning, its tree's own, warned of; none outside
    a git checkout."""
    try:
        return common_dir(root or REPO) / "terminum-checks" / f"changed-{ident}.{kind}"
    except Refused:
        return None


MERGES_MOST = 8   # merges of the base looked under for a commit that passed: an agent's own, then Prepare's


def under_merges(base, root):
    """(commit, its content id) of each commit under HEAD's merges of `base`, newest first, MERGES_MOST at most: a
    merge's first parent while its second is in `base`; none outside git, or when HEAD is no such merge."""
    lines = [line.split() for line in git("log", "--first-parent", "-n", str(MERGES_MOST + 1), "--format=%H %T %P", "HEAD",
                                          cwd=root, check=False).splitlines()]
    for (_, _, *parents), (under, tree, *_) in zip(lines, lines[1:]):
        if len(parents) != 2 or subprocess.run(["git", "merge-base", "--is-ancestor", parents[1], base], cwd=root).returncode:
            return
        yield under, content_id(tree)


def own_pass(base, root=None):
    """(what the checks say, the files to check again) when they keep the pass of the newest commit under the
    tree's merges of `base` whose content passed (in this tree, or clean in any), else (why not, None). Kept
    unless `base` changed the checks and the landing themselves (PIPELINE). Checked again: every file but its own
    that is still as it had it and the merged target's that is as the target has it, so one both changed, however
    it merged, one edited in a merge, and one whose change, its own or the target's, a merge dropped. None such:
    nothing runs (AC-198)."""
    root = root or REPO
    under = [] if git("status", "--porcelain", cwd=root, check=False).strip() else list(under_merges(base, root))
    if not under:
        return f"no pass on this content, and HEAD is no clean merge of {base}", None
    own = next((commit for commit, ident in under if has_passed(ident, root)), None)
    if not own:   # a pass with a warning, a tree's own, is said with its commit; else the commit merged into last
        marks = ((commit, shared_mark(ident, root, "warned")) for commit, ident in under)
        warned = next((f"its pass on {commit[:9]} {mark.read_text().strip()}: that tree's own" for commit, mark in marks if mark and mark.exists()), None)
        return warned or f"no pass recorded on {under[0][0][:9]}", None
    names = lambda *between: set(git("diff", "--name-only", "--no-renames", *between, cwd=root).splitlines())  # noqa: E731
    if hit := names(f"{own}...{base}") & PIPELINE:
        return f"{base} changed the checks since {own[:9]}: {listed(hit)}", None
    ours, theirs = names(f"HEAD^2...{own}"), names(f"{own}...HEAD^2")   # HEAD^2: the target as merged last
    again = sorted((theirs | names(own, "HEAD")) & (ours | names("HEAD^2", "HEAD")))
    said = f"kept: checked again, what the merge of {base} changed with it: {listed(again)}" if again else f"reused: {base} changed none of its files"
    return f"targeted: own pass on {own[:9]} {said}", again


def listed(files):
    """Three files named and the rest counted."""
    files = sorted(files)
    return " ".join(files[:3]) + (f" and {len(files) - 3} more" if len(files) > 3 else "")


def has_passed(ident, root=None):
    """A pass on this content: the tree's own, or a clean one of any tree of the repository."""
    root = root or REPO
    shared = shared_mark(ident, root)
    return (root / ".checks" / f"changed-{ident}.ok").exists() or bool(shared and shared.exists())


def keep_pass(ident, root=None):
    """The pass kept in the tree, beside its notes; shared only when clean: one that skipped timed steps (AC-146) or
    passed only on a retry (AC-197) carries its warning, which another tree would never say."""
    root = root or REPO
    stamp = time.strftime("%Y-%m-%d %H:%M\n")
    warned = " and ".join(w for w, kind in (("skipped timed checks", "skipped"), ("passed only on a retry", "retried"))
                          if note(root, kind))
    kind, text = ("warned", f"{warned}\n") if warned else ("ok", stamp)   # shared: what it warned of, never a pass
    for mark, words in ((root / ".checks" / f"changed-{ident}.ok", stamp), (shared_mark(ident, root, kind), text)):
        if mark:
            mark.parent.mkdir(parents=True, exist_ok=True)
            mark.write_text(words)
            checks_tidy.passes(mark.parent)   # older passes go


def is_doc(path):
    return path.endswith(".md") or path.startswith("docs/")


def touched_cases(files, merge_base, cwd=REPO, head=None, only=()):
    """Cases named on the changed lines (against the work tree, or commit `head`; of the files `only`, when given), or
    at the top of a changed source file."""
    cases = set(AC.findall("\n".join(line for line in git("diff", "-U0", merge_base, *([head] if head else []), "--", *only, cwd=cwd).splitlines()
                                     if line[:1] in "+-" and line[:3] not in ("+++", "---"))))
    for name in files:
        if not is_doc(name):
            cases |= head_cases(cwd / name)
    return cases


def head_cases(path):
    if not path.is_file():
        return set()
    with path.open(errors="replace") as f:
        return set(AC.findall("".join(f.readline() for _ in range(HEAD_LINES))))


def caseless(files, cwd=REPO):
    """Changed Rust sources that name no case at their top: no test is known to cite their area's cases,
    so the e2e scripts of that area do not run (their module's cargo tests do)."""
    return [f for f in files if f.startswith("terminumd/src/") and f.endswith(".rs") and not is_rust_test(f)
            and (cwd / f).is_file() and not head_cases(cwd / f)]


def module_of(path):
    """The cargo test filter of a Rust file: terminumd/src/cli/install_tests.rs -> cli::install."""
    rel = path.removeprefix("terminumd/src/").removesuffix(".rs")
    rel = re.sub(r"(_tests?|/mod)$", "", rel)
    return None if rel in ("main", "lib") else rel.replace("/", "::")


def plan(files, cases, root=REPO, tests_of_cases=None):
    """[(step's name, shell command)] for these changed files and touched cases."""
    code = [f for f in files if not is_doc(f)]
    # the repository is public, and a landing pushes by itself: always scanned first
    steps = [("security", SCAN)]
    if any(is_doc(f) for f in files):
        steps.append(("docs", "-python3 scripts/check_docs.py"))
    if not code:
        return steps
    cited = citing(cases, root) if tests_of_cases is None else tests_of_cases
    tests = set(code) | set(cited) | set(runners_of(code, root)) | set(rust_readers(code, root))
    rust = [f for f in code if f.startswith(("terminumd/", ".cargo/"))]
    modules = {module_of(f) for f in tests if f.startswith("terminumd/src/") and f.endswith(".rs")} - {None}
    if any(EMBEDDED_PAGES.fullmatch(f) for f in code):
        modules.add(PAGE_TESTS)
    web = [f for f in tests if f.startswith("web/")]
    ui = [f for f in tests if f.startswith("ui/")]
    pages = page_checks(root)
    named_pages = sorted({pages[f] for f in web if f in pages})
    # every e2e_live*.mjs is a part of e2e_live.mjs, so it runs with the critical step
    shows = bool(rust) or any(f.startswith(("web/static/", "ui/src/")) for f in code) or any(f.startswith("web/test/e2e_live") for f in tests)
    e2e = [f for f in sorted(tests) if re.fullmatch(r"scripts/e2e_\w+\.py", f) and not DOCKER.search(f)
           and runnable_e2e(root / f)]
    if rust or modules or ui or web or e2e or shows:  # the Panel's files: the browsers load them, terminumd embeds them
        steps.append(("ui", "make ui"))
    if e2e or shows:
        steps.append(("debug-build", DEBUG_BUILD))
    if rust:
        steps.append(("clippy", f"cd terminumd && {NICE} cargo clippy --locked --all-targets -- -D warnings"))
    if rust or modules:
        steps.append(("cargo", cargo_test(modules | set(CRITICAL_CARGO))))
    if any(f.startswith("scripts/") or f == "Makefile" or f.startswith(".claude/") for f in tests):
        steps.append(("scripts", "python3 scripts/test_scripts.py"))
    if ui:
        steps.append(("ui-unit", "cd ui && npx tsc -p . && npm test"))
        steps.append(("panel", "cd ui && node test/e2e_panel.mjs"))
    if web:
        steps.append(("page-unit", "node --test web/test/*.test.mjs"))
    if not MAC and {"web/static/index.html", "web/static/agentnotices.js", "web/test/e2e_look.mjs", "web/test/e2e_notices.mjs"}.intersection(code):
        steps.append(("notice", "node web/test/e2e_all.mjs chromium webLook webNotices"))
    if named_pages:
        steps.append(("page", "node web/test/e2e_all.mjs " + " ".join(named_pages)))
    for f in e2e:
        steps.append((Path(f).stem, f"python3 {f}"))
    if shows:  # a real terminumd, tmux and browser: open a pane, type, see it
        steps.append(("critical", "node web/test/e2e_live.mjs chromium"))
    return steps


def land_plan(files):
    """A landing's smoke set on its merged result (AC-104): the basics on one platform, no timed check."""
    steps = [("security", SCAN)]
    if any(not is_doc(f) for f in files):
        steps += [("ui", "make ui"), ("debug-build", DEBUG_BUILD),
                  ("cargo", cargo_test(CRITICAL_CARGO)),
                  ("e2e_core", "python3 scripts/e2e_core.py"), ("e2e_attach", "python3 scripts/e2e_attach.py"),
                  ("smoke", "node web/test/e2e_live.mjs chromium smoke")]
    return steps


BUILDS = ("ui", "debug-build")   # what the other steps run on
UNBUILT = ("security", "docs", "scripts", "ui-unit", "page-unit")   # steps that need neither


def rerun_plan(names, commit, root=REPO):
    """The steps `names` of `commit`'s plan, made on this tree's content from the files it changed that are here,
    with the builds they run on; a step the plan here lacks (a test the commit added) is not run."""
    files, base = changed_files("HEAD", root, head=commit)
    files = [f for f in files if (root / f).exists()]
    planned = plan(files, touched_cases(files, base, root, head=commit), root)
    keep = {name for name, _ in planned if name in names} - set(BUILDS)
    if keep - set(UNBUILT) or names & set(BUILDS):
        keep |= set(BUILDS)
    return [s for s in planned if s[0] in keep]


def say_failed(root, failed):
    """The failed steps' names, a line each, for terminum to run on the target (AC-198); none: no note."""
    note = root / ".checks" / "failed"
    if failed:
        note.write_text("".join(f"{name}\n" for name in failed))
    else:
        note.unlink(missing_ok=True)


def rerun(names, commit, root=REPO):
    """0: the steps pass here; 1 naming the red ones in .checks/failed, or 1 naming none: a step skipped for a busy
    machine (AC-146), or none of them in the plan here, did not run, so nothing is known of it. No pass is kept:
    this is the target's run."""
    steps = rerun_plan(names, commit, root)
    if not steps:   # none of them is in the plan here: nothing known of them, never a pass
        print(f"rerun: none of {' '.join(sorted(names))} is in {commit[:9]}'s plan here: not known")
        say_failed(root, [])
        return 1
    print(f"rerun: {' '.join(s[0] for s in steps if s[0] not in BUILDS) or 'none'} of {commit[:9]} on {git('rev-parse', '--short=9', 'HEAD', cwd=root).strip()}")
    failed = run(steps, root)
    skipped = bool(note(root, "skipped"))
    say_failed(root, [] if skipped else failed)
    print(f"rerun: FAIL {' '.join(failed)}" if failed else "rerun: SKIPPED, not known" if skipped else "rerun: PASS")
    return 1 if failed or skipped else 0


def timed(name):
    """A step whose checks measure time, which a busy machine fails (AC-146)."""
    return name in ("panel", "page", "critical") or name.startswith("e2e_")


def red(text):
    return f"\033[31m{text}\033[0m" if sys.stdout.isatty() else text


def retried(name):
    """A step that runs real programs, which fail now and then: one unchanged retry (AC-197)."""
    return timed(name) or name == "smoke"


def note(root, kind):
    """The note a run left in root's .checks: "skipped" timed steps (AC-146), "retried" ones (AC-197), "unmeasured"
    pages off a Mac (AC-104), or None."""
    try:
        return (root / ".checks" / kind).read_text().strip() or None
    except FileNotFoundError:
        return None


def late_notes(root):
    """What is said last, red, here and by make land: the report names skipped checks under Not verified
    (AC-146) and each retried one with its open task (AC-197)."""
    return "\n".join(n for n in (note(root, "skipped"), note(root, "retried"), note(root, "unmeasured")) if n) or None


def say_late(root):
    said = late_notes(root)
    if said:
        print(red(said), flush=True)


def tail(log):
    return "".join(f"     {line}\n" for line in log_tail(log))


def attempt(root, name, command, log, nice, landing):
    """One run of a step, its output in log: its exit code and seconds."""
    heavy = nullcontext()
    if "cargo " in command:   # no new build while a task's gate waits for a quiet machine (AC-146)
        heavy = heavy_slots.slot(root, name, landing, lambda words: print(words, flush=True), yields=True)
    with heavy, bounded_log(root, log) as out:
        started = time.monotonic()
        # under make check's guard (AC-102): a step that leaves a process or a file fails here too
        guarded = (NICE.split() if nice else []) + [sys.executable, "-I", str(root / "scripts" / "check_step.py")]
        code = run_guard(guarded, ["sh", "-c", command.lstrip("-")], cwd=root, stdout=out)
    return code, round(time.monotonic() - started)


def run(steps, root=REPO, gate=True, nice=False, landing=False):
    """Returns the steps failed. gate: a quiet machine is waited for before the first timed step, and the timed
    steps are skipped when it stays busy (AC-146); nice: every step yields (a full run holds its turn); a cargo step holds
    a heavy-build slot, and each real-program step a live-check slot through its retry; the landing has its own
    slot in each pool when `landing`."""
    logs = root / ".checks"
    logs.mkdir(exist_ok=True)
    failed, skipped, again, busy, asked = [], [], [], None, False
    if gate:   # what needs no quiet machine runs before the wait
        steps = sorted(steps, key=lambda step: timed(step[0]))
    # e2e_all.mjs measures a Mac's browsers: as in the full run (check_all.py), it runs only on a Mac, said last
    unmeasured = [] if MAC else [command.split()[2:] for name, command in steps if name == "page"]
    steps = [step for step in steps if MAC or step[0] != "page"]
    for name, command in steps:
        live = nullcontext()
        if retried(name) and not (busy and timed(name)):
            live = live_slots.slot(root, name, landing, lambda words: print(words, flush=True))
        with live:
            if gate and timed(name):
                busy, asked, gate = for_task(root), True, False   # (on each step, in the note), or None
            if busy and timed(name):
                print(red(f"SKIP {name}: {busy[0]}"), flush=True)
                skipped.append(name)
                continue
            optional = command.startswith("-")
            log = logs / f"changed.{name}.log"
            code, seconds = attempt(root, name, command, log, nice, landing)
            # one unchanged retry (AC-197): not when the run is red already, nor for a leftover (AC-102)
            if code not in (0, LEFT) and not optional and not failed and retried(name):
                first = log.with_name(f"changed.{name}.first.log")
                preserve_attempt(log, first)
                print(f"note {name} ({seconds} s) failed, run once more unchanged; the first run's last lines:", flush=True)
                first_tail = tail(first)
                print(first_tail, end="", flush=True)   # said here: make land deletes the tree and its logs
                code, seconds = attempt(root, name, command, log, nice, landing)
                if code == 0:
                    again.append((name, first_tail))
            if code == 0 or optional:
                print(f"{'ok  ' if code == 0 else 'note'} {name} ({seconds} s)" + ("" if code == 0 else f": {log}"), flush=True)
            else:
                print(f"FAIL {name} ({seconds} s): {log}", flush=True)
                print(tail(log), end="", flush=True)
                failed.append(name)
    said = logs / "retried"
    if again:   # a landing's smoke set adds to its targeted run's, so make land says both
        with said.open("a" if landing else "w") as out:
            out.write(f"PASSED ONLY ON RETRY, the first run red: {' '.join(name for name, _ in again)}: name each with its open task\n")
            for name, lines in again:
                out.write(f"{name}: the first run's last lines:\n{lines}")
    elif not landing:
        said.unlink(missing_ok=True)   # a targeted run says only its own retries
    said = logs / "unmeasured"
    if unmeasured:
        said.write_text(f"targeted: NOT RUN off a Mac, e2e_all.mjs measures a Mac's browsers: {' '.join(unmeasured[0])}\n")
    elif not landing:
        said.unlink(missing_ok=True)
    note = logs / "skipped"
    if skipped:
        note.write_text(f"targeted: SKIPPED timed checks, {busy[1]}: {' '.join(skipped)}\n")
    elif asked:
        note.unlink(missing_ok=True)   # this run's timed checks ran on a quiet machine
    return failed


def main(argv):
    parser = argparse.ArgumentParser()
    parser.add_argument("--print", action="store_true", dest="only_print")
    parser.add_argument("--force", action="store_true")
    parser.add_argument("--land", action="store_true")
    parser.add_argument("--passed", action="store_true")
    parser.add_argument("--tree-id", action="store_true")
    parser.add_argument("--base", default="origin/main")
    parser.add_argument("--rerun", default=None)
    parser.add_argument("--of", default=None)
    args = parser.parse_args(argv)
    if args.rerun is not None:
        if not args.of:
            parser.error("--rerun needs --of <commit>")
        return rerun(set(args.rerun.split()), args.of)
    if args.tree_id or args.passed:
        ident = tree_id()
        if args.tree_id:
            print(ident)
            return 0
        return 0 if has_passed(ident) else 1
    files, merge_base = changed_files(args.base)
    if args.land:
        failed = run(land_plan(files), gate=False, nice=full_run_held(REPO), landing=True)
        print(f"smoke: FAIL {' '.join(failed)}" if failed else "smoke: PASS")
        return 1 if failed else 0
    steps = plan(files, touched_cases(files, merge_base))
    print(f"changed: {len(files)} files against {merge_base[:9]}")
    for name in caseless(files):
        print(f"note: {name} names no case at its top: the e2e scripts of its area are not known")
    # a new case in a change with no code may be what is not built yet; with code it has tests
    untested = uncited(new_cases(git("diff", merge_base)), REPO) if any(not is_doc(f) for f in files) else []
    if untested and not args.only_print:
        print("targeted: FAIL new cases no test cites: " + " ".join(f"AC-{c}" for c in untested))
        return 1
    if args.only_print:
        for name, command in steps:
            print(f"  {name}: {command}")
        return 0
    ident = tree_id()
    # this content passed, or the commit under its merges of the base: only what a merge changed with it runs (AC-198)
    if not args.force:
        said, again = (f"targeted: passed already on {ident}", []) if has_passed(ident) else own_pass(args.base)
        print(f"targeted: no pass reused: {said}" if again is None else said)
        if again == []:
            say_late(REPO)
            if note(REPO, "skipped"):
                print("note: --force runs them")
            return 0
        if again:   # the rest passed under the merge: these alone, a doc by the docs step, code with its own cases
            code = [f for f in again if not is_doc(f)]
            steps = plan(again, touched_cases(code, merge_base, only=code) if code else set())
    failed = run(steps)
    say_failed(REPO, failed)
    print(f"targeted: FAIL {' '.join(failed)}" if failed else "targeted: PASS")
    say_late(REPO)
    if not failed and tree_id() == ident:   # changed during the run: no pass recorded
        keep_pass(ident)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
