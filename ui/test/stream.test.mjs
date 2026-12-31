// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-61: events arrive over one WebSocket; a close brings it back after a new proof, and a
// proof that returns late never opens a second socket nor one that was closed meanwhile.
import assert from "node:assert/strict";
import { test } from "node:test";
import { load, stubs } from "./bundle.mjs";

// the proof, resolved by the test (pending proofs in globalThis.proofs); api.ts needs a browser
const API = `
  export class ApiError extends Error {}
  export const proveServer = () => new Promise((resolve) => globalThis.proofs.push(resolve));
  export const forgetProof = () => {};
  export const socketUrl = () => "ws://127.0.0.1:48080/fb/api/ws";
  export const socketProtocols = () => ["tm", "secret"];
`;

globalThis.proofs = [];
const timers = [];
const sockets = [];
globalThis.window = { setTimeout: (fn, ms) => timers.push({ fn, ms }) };
globalThis.clearTimeout = () => {};
// a browser fires onclose later than close(); firing it at once is enough for these checks
globalThis.WebSocket = class {
  static OPEN = 1;
  constructor(url, protocols) { this.url = url; this.protocols = protocols; this.closed = false; sockets.push(this); }
  close() { this.closed = true; this.onclose?.(); }
};
const { Stream } = await load("src/stream.ts", { plugins: [stubs({ "./api": API })] });

const open = () => sockets.filter((s) => !s.closed).length;
const flush = () => new Promise((r) => setImmediate(r));
const prove = async () => { globalThis.proofs.shift()(); await flush(); };

function fresh() {
  sockets.length = timers.length = globalThis.proofs.length = 0;
  const seen = { open: 0, lost: 0, events: [] };
  const s = new Stream({ on: { state: (d) => seen.events.push(d) }, open: () => seen.open++, lost: () => seen.lost++ });
  return { s, seen };
}

test("events arrive by name with their data", async () => {
  const { s, seen } = fresh();
  void s.connect(); await prove();
  sockets[0].onopen();
  sockets[0].onmessage({ data: JSON.stringify({ event: "state", data: { cwd: "/Users/alex" } }) });
  sockets[0].onmessage({ data: JSON.stringify({ event: "unknown", data: 1 }) });
  assert.equal(seen.open, 1);
  assert.deepEqual(seen.events, [{ cwd: "/Users/alex" }]);
  assert.match(sockets[0].url, /^ws:/);
  assert.deepEqual(sockets[0].protocols, ["tm", "secret"]);  // the sign-in rides in the subprotocols
});

test("closed by terminumd (a restart, or the panel fell behind): opened again after a new proof", async () => {
  const { s, seen } = fresh();
  void s.connect(); await prove();
  sockets[0].closed = true; sockets[0].onclose();
  assert.equal(seen.lost, 1);
  timers.at(-1).fn(); await prove();
  assert.equal(sockets.length, 2);
  assert.equal(open(), 1);
});

test("a second connect while the first proof is pending: one socket, not two", async () => {
  const { s } = fresh();
  void s.connect();
  void s.connect();
  for (const resolve of globalThis.proofs.splice(0)) resolve();
  await flush();
  assert.equal(sockets.length, 1);
});

test("closed while the proof is pending: nothing opens", async () => {
  const { s } = fresh();
  void s.connect();
  s.close();
  await prove();
  assert.equal(sockets.length, 0);
});

test("closed by the panel: no reconnect", async () => {
  const { s, seen } = fresh();
  void s.connect(); await prove();
  s.close();
  assert.equal(open(), 0);
  assert.equal(seen.lost, 0);
  assert.equal(timers.length, 0);
});

test("AC-61 a View replaces its host and file list once per change and per socket", async () => {
  const { s, seen } = fresh();
  const tabs = [{ path: "/a" }, { path: "/b" }];
  const sent = [];
  const start = async () => {
    void s.connect(); await prove();
    const ws = sockets.at(-1);
    ws.readyState = 1;
    ws.send = data => sent.push(JSON.parse(data));
    ws.onopen();
    return ws;
  };
  const old = await start();
  s.watch(null, tabs, 0);
  s.watch(null, tabs, 1);
  s.watch("devbox.example", tabs, 1);
  s.close();
  s.watch(null, [], null);
  await start();
  old.onopen();
  old.onmessage({ data: JSON.stringify({ event: "state", data: {} }) });
  assert.equal(seen.open, 2);
  assert.deepEqual(seen.events, []);
  s.watch("devbox.example", tabs, 1);
  s.watch(null, [], null);
  assert.deepEqual(sent, [
    { host: "", files: ["/a", "/b"] },
    { host: "devbox.example", files: ["/a", "/b"] },
    { host: "devbox.example", files: ["/a", "/b"] },
    { host: "", files: [] },
  ]);
});

test("AC-61 bounds both tab count and UTF-8 bytes, announces overflow and prioritizes the active tab", async () => {
  const warnings = [], sent = [];
  fresh();
  const s = new Stream({ on: { "view-error": why => warnings.push(why) }, open() {} });
  void s.connect(); await prove();
  Object.assign(sockets[0], { readyState: 1, send: data => sent.push(data) });
  sockets[0].onopen();
  for (const prefix of ["", "行".repeat(300)]) {
    const tabs = Array.from({ length: 68 }, (_, i) => ({ path: "/" + prefix + i }));
    s.watch(null, tabs, 67);
    const data = sent.at(-1);
    assert.ok(Buffer.byteLength(data) <= 16 * 1024);
    const { files } = JSON.parse(data);
    assert.ok(files.includes(tabs[67].path));
    assert.ok(prefix ? files.length < 64 : files.length === 64);
  }
  assert.equal(warnings.length, 2);
  const tabs = Array.from({ length: 64 }, (_, i) => ({ path: "/" + i }));
  s.watch(null, tabs, 0);
  s.watch(null, [...tabs, { path: "/extra" }], 0);
  assert.equal(sent.length, 3);
  assert.equal(warnings.length, 3);
});
