// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Every name the Page's scripts use is one they declare, import or take from the browser: one they do not is an
// error only once its line runs, which a browser check may never reach.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readdirSync, writeFileSync } from "node:fs";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { ownTmp } from "./testrun.mjs";

const here = (path) => fileURLToPath(new URL(path, import.meta.url));
// TypeScript's "Cannot find name", with and without a guess, and a shorthand property of no value
const UNKNOWN = /error TS(2304|2552|18004):/;

function unknownNames(folder) {
  const files = readdirSync(folder).filter((f) => f.endsWith(".js"));
  const { stdout, error } = spawnSync(here("../../ui/node_modules/.bin/tsc"), ["--allowJs", "--checkJs", "--noEmit", "--strict", "false",
    "--skipLibCheck", "--target", "es2022", "--module", "esnext", "--moduleResolution", "bundler", "--lib", "es2023,dom,dom.iterable", ...files],
  { cwd: folder, encoding: "utf8", maxBuffer: 64 << 20 });
  assert.ifError(error);
  return { files, found: stdout.split("\n").filter((line) => UNKNOWN.test(line)) };
}

test("the Page's scripts use no undefined name", () => {
  const { files, found } = unknownNames(here("../static"));
  assert.ok(files.length > 100, `${files.length} scripts read`);
  assert.deepEqual(found, []);
});

test("a name out of its scope is found", () => {
  const folder = ownTmp("tm-names-");
  writeFileSync(`${folder}/a.js`, "export const live = (rules) => rules.filter(([name]) => name && rule.on).map(([name, rule]) => [name, rule]);\n");
  assert.match(unknownNames(folder).found.join("\n"), /^a\.js\(1,\d+\): error TS\d+: Cannot find name 'rule'/);
});
