// The web app's links in terminal text (AC-52): which address or path a click is on.
import { test } from "node:test";
import assert from "node:assert/strict";
import { absolutePath, tokenAt, tokens, hrefToken } from "../static/links.js";

const at = (text, word) => tokenAt(text, text.indexOf(word) + 1);

test("a web address, without the sentence's punctuation", () => {
  const line = "I've published it: https://claude.ai/artifact/WhVgpFjvZJFLxSav4uaGrj.";
  assert.deepEqual(at(line, "claude.ai"), { kind: "url", value: "https://claude.ai/artifact/WhVgpFjvZJFLxSav4uaGrj" });
  assert.deepEqual(at("(see http://devbox.example:8080/a?b=1)", "devbox"), { kind: "url", value: "http://devbox.example:8080/a?b=1" });
  assert.equal(at(line, "published"), null);
});

test("file paths and names, with a line number", () => {
  assert.deepEqual(at("Artifact(\"patchstack-connect-vs-rasp.html\")", "patchstack"), { kind: "path", value: "patchstack-connect-vs-rasp.html" });
  assert.deepEqual(at("edit src/db/pool.rs:42:7 now", "pool"), { kind: "path", value: "src/db/pool.rs", line: 42 });
  assert.deepEqual(at("cd ~/nodejs-rasp", "nodejs"), { kind: "path", value: "~/nodejs-rasp" });
  assert.deepEqual(at("see ../README.md,", "README"), { kind: "path", value: "../README.md" });
  assert.deepEqual(at("a Makefile here", "Makefile"), { kind: "path", value: "Makefile" });
  assert.deepEqual(at("/etc/hosts", "etc"), { kind: "path", value: "/etc/hosts" });
});

test("a folder's path: anchored, or ending in a slash (AC-35)", () => {
  assert.deepEqual(at("saved under /Users/alex/p/shots/iPad_13in/", "shots"), { kind: "path", value: "/Users/alex/p/shots/iPad_13in/" });
  assert.deepEqual(at("see docs/specs/.", "specs"), { kind: "path", value: "docs/specs/" });
  assert.deepEqual(at("target/  src/", "src"), { kind: "path", value: "src/" });
  assert.deepEqual(at("in ~/p/shots", "shots"), { kind: "path", value: "~/p/shots" });
  for (const [text, word] of [["on 10/07/ then", "07"], ["a // b", "//"], ["1.2/", "1.2"]]) assert.equal(at(text, word), null, text);
});

test("prose, numbers and versions are not paths", () => {
  for (const [text, word] of [["read and/or write", "and"], ["on 10/07/2026", "07"], ["version 1.2.3", "1.2"],
    ["the end.", "end"], ["e.g. this", "e.g"], ["foo.bar", "foo"], ["just /", "/"]]) {
    assert.equal(at(text, word), null, text);
  }
});

test("a printed path as an absolute one, from the pane's folder and home", () => {
  assert.equal(absolutePath("src/a.rs", "/Users/alex/p", "/Users/alex"), "/Users/alex/p/src/a.rs");
  assert.equal(absolutePath("../b/./c.md", "/Users/alex/p", null), "/Users/alex/b/c.md");
  assert.equal(absolutePath("~/notes.md", "/x", "/home/alex"), "/home/alex/notes.md");
  assert.equal(absolutePath("/etc/../etc/hosts", null, null), "/etc/hosts");
  assert.equal(absolutePath("~/notes.md", "/x", null), null);
  assert.equal(absolutePath("a.md", null, "/h"), null);
});

test("every address and path of a text, where each is named: what is underlined is what opens", () => {
  const text = "Edit src/db/pool.rs:42, then see https://devbox.example/a. Or ~/notes.md and/or 1.2.3";
  const found = tokens(text);
  assert.deepEqual(found.map((t) => text.slice(t.start, t.end)), ["src/db/pool.rs:42", "https://devbox.example/a", "~/notes.md"]);
  for (const t of found) assert.deepEqual(tokenAt(text, t.start), { kind: t.kind, value: t.value, ...(t.line ? { line: t.line } : {}) });
  assert.equal(tokenAt(text, text.indexOf("and/or")), null);
});

test("an OSC 8 link's address: http and https open, a local file:// is its path, anything else is no link (AC-35)", () => {
  assert.deepEqual(hrefToken("https://git.example/a/-/merge_requests/318"), { kind: "url", value: "https://git.example/a/-/merge_requests/318" });
  assert.deepEqual(hrefToken("http://x.example"), { kind: "url", value: "http://x.example/" });
  assert.deepEqual(hrefToken("file:///Users/alex/a%20b.md"), { kind: "path", value: "/Users/alex/a b.md" });
  assert.deepEqual(hrefToken("file://localhost/tmp/x.txt"), { kind: "path", value: "/tmp/x.txt" });
  for (const bad of ["javascript:alert(1)", "data:text/html,x", "ssh://devbox.example", "file://devbox.example/etc/hosts", "not a url", "file:///%E0%A4%A"])
    assert.equal(hrefToken(bad), null, bad);
});

test("Codex's sandbox: link names a file on its host: the path after it is the link (AC-35)", () => {
  const text = "• Посмотреть видео (sandbox:/mnt/data/Terminum.mp4) — и прототип (sandbox:/mnt/data/Terminum.html), file:/tmp/a.txt";
  assert.deepEqual(tokens(text).map((t) => [t.value, text.slice(t.start, t.end)]),
    [["/mnt/data/Terminum.mp4", "/mnt/data/Terminum.mp4"], ["/mnt/data/Terminum.html", "/mnt/data/Terminum.html"], ["/tmp/a.txt", "/tmp/a.txt"]]);
  assert.equal(tokenAt("other:/x/a.md", 0)?.value, "other:/x/a.md", "another word before a colon stays the name's");
});
