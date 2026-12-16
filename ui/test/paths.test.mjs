// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
import assert from "node:assert/strict";
import { test } from "node:test";
import { load } from "./bundle.mjs";
const { isUnder, decodePath, typedFolder, rememberFolder, tildePath, matchFolders } = await load("src/paths.ts");

test("filesystem root includes descendants without confusing sibling prefixes", () => {
  assert.equal(isUnder("/tmp/project", "/"), true);
  assert.equal(isUnder("/", "/"), true);
  assert.equal(isUnder("/tmp/project/file", "/tmp/project"), true);
  assert.equal(isUnder("/tmp/project2", "/tmp/project"), false);
});

test("literal percent filenames remain usable and encoded separators decode", () => {
  assert.equal(decodePath("100%.png"), "100%.png");
  assert.equal(decodePath("a%23b%3Fc.png"), "a#b?c.png");
});

test("AC-275: a typed folder is full, from the home, or relative to the shown one", () => {
  const at = (t, home = "/Users/alex") => typedFolder(t, "/Users/alex/work/api", home);
  assert.deepEqual(at("/var/log/"), { path: "/var/log" });
  assert.deepEqual(at("  ../web "), { path: "/Users/alex/work/web" });
  assert.deepEqual(at("src/./db"), { path: "/Users/alex/work/api/src/db" });
  assert.deepEqual(at("~"), { path: "/Users/alex" });
  assert.deepEqual(at("~/notes/.."), { path: "/Users/alex" });
  assert.deepEqual(at("/../.."), { path: "/" });
  assert.match(at("~/x", null).error, /home is not known/);
  assert.match(at("~bob/x").error, /full path/);
  assert.match(at("   ").error, /Type a folder/);
});

test("AC-275: the folders opened before: the newest first, each once, a bounded list, found by typed words", () => {
  let list = [];
  for (const p of ["/a", "/b", "/a", "/c"]) list = rememberFolder(list, p);
  assert.deepEqual(list, ["/c", "/a", "/b"]);
  assert.equal(rememberFolder(Array.from({ length: 12 }, (_, i) => `/d${i}`), "/new").length, 12);
  assert.equal(tildePath("/Users/alex/work", "/Users/alex"), "~/work");
  assert.equal(tildePath("/Users/alexa/work", "/Users/alex"), "/Users/alexa/work");
  assert.equal(tildePath("/var/log", null), "/var/log");
  const known = ["/Users/alex/work/api", "/Users/alex/work/web", "/var/log"], home = "/Users/alex";
  assert.deepEqual(matchFolders(known, "", "/var/log", home), known.slice(0, 2), "none typed: all but the shown one");
  assert.deepEqual(matchFolders(known, "/var/log/", "/var/log", home), known.slice(0, 2), "the field as it opens: all");
  assert.deepEqual(matchFolders(known, "WORK web", "/tmp", home), ["/Users/alex/work/web"]);
  assert.deepEqual(matchFolders(known, "~/work/a", "/tmp", home), ["/Users/alex/work/api"], "as the list says it");
  assert.deepEqual(matchFolders(known, "nothing", "/tmp", home), []);
});
