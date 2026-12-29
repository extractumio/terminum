// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import { test } from "node:test";

test("AC-102 a run's socket or folder that would not go is said and fails the run, and its others still go", () => {
  const { status, stdout, stderr } = spawnSync(process.execPath, ["--input-type=module", "-e", `import fs from "node:fs";
    import { own, ownTmp } from ${JSON.stringify(new URL("./testrun.mjs", import.meta.url).href)};
    const socket = own("tm-own"), stuck = ownTmp("tm-own-"), other = ownTmp("tm-own-"), rmSync = fs.rmSync;
    fs.rmSync = (file, how) => { if (file === stuck || file.endsWith(socket)) throw new Error("busy"); rmSync(file, how); };
    console.log([socket, stuck, other].join("\\n")); process.exit(0);`], { encoding: "utf8" });
  const [socket, stuck, other] = stdout.trim().split("\n");
  try {
    assert.match(stderr, new RegExp(`^\\S+/${socket} stays: busy\n${stuck} stays: busy\n$`));
    assert.deepEqual([status, fs.existsSync(stuck), fs.existsSync(other)], [1, true, false]);
  } finally { fs.rmSync(stuck, { recursive: true }); }
});
