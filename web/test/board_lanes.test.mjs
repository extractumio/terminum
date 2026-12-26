// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
import test from "node:test";
import assert from "node:assert/strict";
import { BY_NAME } from "./e2e_liveboards.mjs";
import { lanes, verdict } from "./e2e_live_lanes.mjs";

test("AC-201: include every board suite once, including Notes, and split slow cases", () => {
  const names = Object.keys(BY_NAME);
  const split = lanes(names);
  assert.deepEqual(split.flat().sort(), names.sort());
  assert(split.flat().includes("liveNotes"));
  assert(split.every((lane) => lane.includes("liveDispatcher") !== lane.includes("liveBoardAgents")));
});

test("AC-201: retries cover failures in both lanes, an incomplete result never qualifies", () => {
  const part = (name) => ({ names: [name], seen: [name], summary: "FAIL (1 of 5)", code: 1, failures: [name] });
  const a = part("a"), b = part("b");
  assert.deepEqual(verdict([a,b]), { count: 10, failed: 2, red: ["a","b"] });
  for (const bad of [{ seen: [] }, { code: null }, { summary: "FAIL (0 checks ran)" }, { failures: [] }])
    assert.equal(verdict([a, { ...b, ...bad }]), null);
  const green = { ...a, code: 0, summary: "PASS (5 checks)", failures: [] };
  assert.deepEqual(verdict([green]), { count: 5, failed: 0, red: [] });
});
