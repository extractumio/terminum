// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import { test } from "node:test";

test("AC-102 a run's folder that would not go is said and fails the run, and its others still go", () => {
  const { status, stdout, stderr } = spawnSync(process.execPath, ["--input-type=module", "-e", `import fs from "node:fs";
    import { ownTmp } from ${JSON.stringify(new URL("./testrun.mjs", import.meta.url).href)};
    const stuck = ownTmp("tm-own-"), other = ownTmp("tm-own-"), rmSync = fs.rmSync;
    fs.rmSync = (dir, how) => { if (dir === stuck) throw new Error("busy"); rmSync(dir, how); };
    console.log(stuck + "\\n" + other); process.exit(0);`], { encoding: "utf8" });
  const [stuck, other] = stdout.trim().split("\n");
  try {
    assert.equal(stderr, `${stuck} stays: busy\n`);
    assert.deepEqual([status, fs.existsSync(stuck), fs.existsSync(other)], [1, true, false]);
  } finally { fs.rmSync(stuck, { recursive: true }); }
});
