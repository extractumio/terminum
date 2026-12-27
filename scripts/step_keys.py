#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""Each full-run step's pass key (spec AC-201): the files it may read, and the tools of the machine it runs on, so a
change outside a step keeps its pass and a fixed step runs again alone.
- A step reads every file of the content but docs that change no verdict (is_gate_doc) and the test files nothing of
  it names. A test file (web/test/, ui/test/, scripts/tests/, a Python e2e script, a `*_checks` module, a script's
  test) counts for a step when its entry files name it by its stem, or a file they name does, a script that is no
  test file included: an e2e script's helper, a page check's import, a runner that starts another. Every other file
  (terminumd, the page, the panel, the scripts that run the checks) counts for every step.
- A step's entry files: those its command names (`node web/test/e2e_live.mjs chromium`: web/test/e2e_live.mjs).
- The scan (`security`) reads every file, docs too; `make test` (`test`) every file but docs: its unit tests read the
  test files by glob (check_tests.py's citing); the Mac test runner's checks (`mac`) every file but docs, and their
  tools are the runner's: no fingerprint of this machine's.
- Docs: files under docs/ and Markdown at the top, but those the package carries (an allow-list: a Markdown file
  elsewhere, an agent's skill built into terminumd, is read).
- The fingerprint: the OS, Python, tmux, node, rustc and the browsers Playwright installed here: a pass on other tools
  is no pass (a release still counts only passes younger than 48 hours: check_all.FRESH_H).

  step_keys.py      each step's key and how many files it reads, for a person"""
import ast
import functools
import hashlib
import os
from pathlib import Path
import platform
import re
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_changed import tree_id  # noqa: E402
from check_tests import imported_modules  # noqa: E402
from package import COPY  # noqa: E402
from worktree import git  # noqa: E402

TESTS = re.compile(r"(web/test/|ui/test/|scripts/tests/).*|scripts/(e2e_\w+|\w+_checks|test_\w+)\.py")
# what a step reads beside the rest (every file but docs and test files, by name): (docs, every test file, this machine's tools)
POLICY = {"security": (True, True, False), "test": (False, True, True),
          "mac": (False, True, False)}   # the Mac runner's tools are its own
BY_NAME = (False, False, True)
FILE_NAME = re.compile(r"\b([\w-]+)\.([A-Za-z0-9]+)\b")   # a module, a script, a fixture ("./loose_cases.json")
COMMENT = re.compile(r"/\*[\s\S]*?\*/|^[ \t]*(?://|#).*$", re.M)
TOOLS = (["tmux", "-V"], ["node", "--version"], ["rustc", "--version"])


def code_of(path, text):
    """(the modules a Python file imports, the text of its code): a Python file's string literals but docstrings, an
    other file's text without its comment lines; a Python file that does not parse: its whole text."""
    if not path.endswith(".py"):
        return set(), COMMENT.sub("", text)
    try:
        tree = ast.parse(text)
    except SyntaxError:
        return set(), text
    docs = {id(n.body[0].value) for n in ast.walk(tree) if isinstance(n, (ast.Module, ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef))
            and n.body and isinstance(n.body[0], ast.Expr) and isinstance(n.body[0].value, ast.Constant)}
    strings = [n.value for n in ast.walk(tree) if isinstance(n, ast.Constant) and isinstance(n.value, str) and id(n) not in docs]
    return imported_modules(tree), "\n".join(strings)


def is_gate_doc(path):
    """Docs that change no test's verdict: docs/, Markdown at the top, but a file the package carries."""
    return (path.startswith("docs/") or "/" not in path and path.endswith(".md")) and path not in COPY


def files(root):
    """{path: "mode blob"} of the content check_changed.tree_id names: every tracked and new file."""
    out = git("ls-tree", "-r", "-z", tree_id(root, full=True), cwd=root)
    found = {}
    for entry in filter(None, out.split("\0")):
        meta, path = entry.split("\t", 1)
        mode, _, blob = meta.split()
        found[path] = f"{mode} {blob}"
    return found


def fingerprint(root, env=None):
    """This machine's tools, one line: a tool not there says so."""
    env = env or os.environ
    parts = [platform.platform(), platform.python_version()]
    for command in TOOLS:
        try:
            run = subprocess.run(command, cwd=root / "terminumd", env=env, capture_output=True, text=True, timeout=30)
            parts.append(run.stdout.strip() or f"{command[0]}: none")
        except (OSError, subprocess.TimeoutExpired):
            parts.append(f"{command[0]}: none")
    browsers = Path(env.get("PLAYWRIGHT_BROWSERS_PATH") or Path.home() / (
        "Library/Caches/ms-playwright" if platform.system() == "Darwin" else ".cache/ms-playwright"))
    parts.append(",".join(sorted(p.name for p in browsers.iterdir())) if browsers.is_dir() else "browsers: none")
    return " | ".join(parts)


class Reads:
    """Which test files each step reads, by the names in the files of the content."""
    def __init__(self, root, content):
        self.root, self.content = root, content
        self.by_stem = {}   # what a step's files may name: the tests, and the scripts that are none (a helper may start a test)
        for p in sorted(content):
            if TESTS.fullmatch(p) or p.startswith("scripts/") and p.endswith((".py", ".sh")):
                self.by_stem.setdefault(Path(p).stem, []).append(p)

    @functools.lru_cache(maxsize=None)
    def named(self, path):
        """The files `path`'s code names: by a Python import, or by its name with its extension in code (comments and
        docstrings, which name files as words, aside)."""
        try:
            text = (self.root / path).read_text(errors="replace")
        except OSError:
            return ()
        modules, text = code_of(path, text)
        stems = {m for m in modules if m in self.by_stem} | {stem for stem, _ in FILE_NAME.findall(text) if stem in self.by_stem}
        return tuple(t for stem in stems for t in self.by_stem[stem])

    def closure(self, start, boards=False):
        seen, todo = set(), list(start)
        while todo:
            path = todo.pop()
            if path in seen:
                continue
            seen.add(path)
            for dep in self.named(path):
                # AC-302. A board-only run loads the shared harness and the board registry.
                # Its pass key still covers every import, including unselected suites.
                if (boards and path == "web/test/e2e_live.mjs" and dep.startswith("web/test/e2e_live")
                        and dep != "web/test/e2e_liveboards.mjs"):
                    continue
                if dep not in seen:
                    todo.append(dep)
        return seen

    def entries(self, command):
        words = [w.strip("'\"") for w in (command or "").split()]
        return [p for p in self.content if any(("/" in w or "." in w) and (p == w or p.endswith("/" + w)) for w in words)]

    def tests_of(self, command):
        return {t for t in self.closure(self.entries(command)) if TESTS.fullmatch(t)}


def key(content, paths, extra=""):
    digest = hashlib.sha256(extra.encode())
    for path in sorted(paths):
        digest.update(f"\0{content[path]} {path}".encode())
    return digest.hexdigest()[:16]


def rust_tests(root, content):
    """Include standalone suites and inline test sections independently of product code."""
    for path in sorted(content):
        if not path.startswith("terminumd/") or not path.endswith(".rs"):
            continue
        if path.endswith(("_tests.rs", "/tests.rs")) or Path(path).stem.startswith("tests_") or "/tests/" in path:
            yield path, content[path]
            continue
        code = (root / path).read_text(errors="replace")
        if "#[test]" in code or "#[tokio::test" in code:
            marker = re.search(r"#\[(?:cfg\(test\)|test\]|tokio::test)", code)
            yield path, code[marker.start():]


def suite_paths(content):
    return {p for p in content if TESTS.fullmatch(p) or p == "Makefile" or p.endswith(".test.mjs")}


def mac_workload(root, tools):
    """AC-315. The rehearsal's blocking suite, independent of the product and local tools."""
    content = files(root)
    paths = suite_paths(content) | {p for p in content if p.endswith(("package.json", "package-lock.json", "Cargo.lock"))
                                    or p in ("scripts/ci_mac_checks.sh", "scripts/ci_mac_node.sh")}
    return key(content, paths, f"mac-v1|{tools}|{list(rust_tests(root, content))}")


def workloads(root, steps):
    """AC-302. Identify the exercise independently of the implementation being timed."""
    root = Path(root)
    content = files(root)
    reads = Reads(root, content)
    tools = fingerprint(root)
    found = {}
    for name, command in steps:
        paths = reads.closure(reads.entries(command), boards=name.startswith("live-boards-"))
        version = f"v1|{tools}|{name}|{command}"
        if name == "test":
            version += repr(list(rust_tests(root, content)))
            paths.update(suite_paths(content))
        found[name] = key(content, paths, version)
    return found


def keys(root, steps, env=None):
    """{name: its pass key} for [(name, command)]; a step of POLICY needs no command."""
    root = Path(root)
    content = files(root)
    reads = Reads(root, content)
    tools = functools.cache(lambda: fingerprint(root, env))
    found = {}
    for name, command in steps:
        docs, every_test, tooled = POLICY.get(name, BY_NAME)
        tests = () if every_test else reads.tests_of(command)
        read = [p for p in content if (docs or not is_gate_doc(p)) and (every_test or p in tests or not TESTS.fullmatch(p))]
        flavor = f"|{command}" if name == "test" or name.startswith("live-boards-") else ""
        found[name] = key(content, read, (tools() if tooled else "") + flavor)
    return found


def main():
    import check_all
    root = Path(__file__).resolve().parent.parent
    steps = check_all.steps(root, "x")
    reads, found = Reads(root, files(root)), keys(root, steps)
    for name, command in steps:
        print(f"{found[name]}  {name}" + ("" if name in POLICY else f": {len(reads.tests_of(command))} test files by name"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
