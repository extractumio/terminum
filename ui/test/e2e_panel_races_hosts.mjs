// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The races of e2e_panel_races.mjs on a host's files: renamed or changed on disk while a save or a read of
// them is under way. The hosts are the browser's stand-ins: no ssh, no Agent. A host's pane is shown by
// loading the panel at its URL (`host=`), as the page does.
import assert from "node:assert/strict";

export async function hostRaces({ page, test, focus, text, edit, saved, toasted, hear, dir }) {
  const A = "dev-a.example", B = "dev-b.example", path = `${dir}/shared.txt`, readme = `${dir}/remote.md`;
  const body = (host, p) => ({ path: p, size: 20, etag: `${host}-etag`, binary: false, mime: "text/plain", truncated: false, utf8: true, writable: true, text: p === readme ? "# Remote\n\n[shared](shared.txt)" : `${host} original` });
  const answer = (route, more) => route.fulfill({ json: { ...body(A, path), ...more } });
  const conflict = (route, message) => route.fulfill({ status: 409, json: { error: "conflict", message } });
  /** Case `name` on host `host`, `open` shown: `on(method, answer)` answers its file requests from then on. */
  const onHost = (name, host, open, fn) => test(name, async (hold) => {
    const answers = {};
    await page.route("**/fb/api/ls?*", (r) => r.request().headers()["x-tm-host"]
      ? r.fulfill({ json: { status: "ready", gen: 1, total: 2, writable: true, entries: [{ n: "remote.md", k: "f", s: 20 }, { n: "shared.txt", k: "f", s: 20 }] } }) : r.continue());
    await page.route("**/fb/api/file?*", async (r) => {
      const on = r.request().headers()["x-tm-host"], method = r.request().method(), p = new URL(r.request().url()).searchParams.get("path");
      if (!on) return r.continue();
      if (on === host && answers[method]) return answers[method](r, p);
      await r.fulfill({ json: method === "PUT" ? { etag: `${on}-saved` } : body(on, p) });
    });
    await focus(`race-${host}`, dir, [open], host);
    await fn({ hold, on: (method, answer) => { answers[method] = answer; } });
  });
  /** Another program renames the open file to `name`; its tab says so. */
  const renamed = async (name) => {
    await hear("fs-change", { dirs: [dir], files: [], moved: [{ from: path, to: `${dir}/${name}` }], host: A });
    await page.locator(`.tab.active .tname:text("${name}")`).waitFor();
  };
  const save = () => page.keyboard.press("ControlOrMeta+s");
  const shown = () => page.textContent(".cm-content");
  const dirty = () => page.locator(".tab.active.dirty").count();

  await onHost("AC-56 Overwrite goes to the name a file got while its first save was under way", A, path, async ({ hold, on }) => {
    await text(A); await edit(" pending rename save");
    const put = hold(), targets = [];
    on("PUT", async (r, p) => {
      targets.push(p);
      if (targets.length > 1) return r.fulfill({ json: { etag: "renamed-saved" } });
      await put.hold(); await conflict(r, "File moved during save");
    });
    await save(); await put.reached(); await renamed("renamed-during-save.txt");
    put.release(); await page.click('.modal button[data-id="overwrite"]'); await saved();
    assert.deepEqual(targets, [path, `${dir}/renamed-during-save.txt`]);
    assert.ok((await shown()).includes("pending rename save"));
  });
  await onHost("AC-56 a save answered for the old name does not mark the renamed file saved", A, path, async ({ hold, on }) => {
    await text(A); await edit(" unconfirmed renamed save");
    const put = hold();
    on("PUT", async (r) => { await put.hold(); await r.fulfill({ json: { etag: "old-path-saved" } }); });
    await save(); await put.reached(); await renamed("success-renamed.txt"); put.release();
    await toasted("file was renamed");
    assert.equal(await dirty(), 1);
    assert.ok((await shown()).includes("unconfirmed renamed save"));
  });
  await onHost("AC-56 Reload on a conflict shows the renamed file anew", A, path, async ({ hold, on }) => {
    await text(A); await edit(" discard renamed edits");
    const put = hold();
    on("GET", (r, p) => r.fulfill({ json: { ...body(A, p), etag: "on-disk", text: p === `${dir}/reload-renamed.txt` ? "The renamed file on disk" : "The old name's text" } }));
    on("PUT", async (r) => { await put.hold(); await conflict(r, "File moved before save"); });
    await save(); await put.reached(); await renamed("reload-renamed.txt"); put.release();
    await page.click('.modal button[data-id="reload"]');
    await text("The renamed file on disk");
    assert.ok(!(await shown()).includes("discard renamed edits"));
    assert.equal(await dirty(), 0);
  });
  await onHost("AC-61 a read of the old name does not replace the renamed file", A, path, async ({ hold, on }) => {
    await text(A);
    const get = hold(), targets = [];
    on("GET", async (r, p) => {
      if (p !== path) return r.fulfill({ json: body(A, p) });
      await get.hold(); await answer(r, { etag: "stale-old-name", text: "Stale old pathname" });
    });
    on("PUT", (r, p) => { targets.push(p); return r.fulfill({ json: { etag: "saved" } }); });
    await hear("rescan", { host: A }); await get.reached(); await renamed("read-renamed.txt");
    get.release(); await page.waitForTimeout(150);
    await edit(" current renamed edit"); await save(); await saved();
    assert.deepEqual(targets, [`${dir}/read-renamed.txt`]);
    assert.ok(!(await shown()).includes("Stale"));
  });
  await onHost("AC-61 a rescan marks an edited file that changed on disk and keeps its edits", B, path, async ({ on }) => {
    await text(B); await edit(" B unsaved");
    let reads = 0;
    on("GET", (r) => { reads++; return answer(r, { etag: "changed", text: "B changed on disk" }); });
    await hear("rescan", { host: A }); await page.waitForTimeout(100);
    assert.equal(reads, 0, "another host's rescan reads nothing");
    await hear("rescan", { host: B }); await page.locator('.banner:has-text("Changed on disk")').waitFor();
    assert.ok((await shown()).includes("B unsaved"));
    assert.equal(await dirty(), 1);
  });
  await onHost("AC-61 a rescan reads an unedited file again; a host's lost Agent does not say it deleted", A, readme, async ({ on }) => {
    await page.locator(".md-body h1").waitFor();
    on("GET", (r) => answer(r, { path: readme, etag: "new-readme", text: "# Rescanned clean tab" }));
    await hear("rescan", { host: A }); await page.locator('.md-body h1:text("Rescanned clean tab")').waitFor();
    on("GET", (r) => r.fulfill({ status: 404, json: { error: "no_agent", message: "Agent disconnected" } }));
    const gone = page.waitForResponse((r) => r.status() === 404 && r.url().includes("/fb/api/file"));
    await hear("rescan", { host: A }); await (await gone).finished(); await page.waitForTimeout(150);
    assert.equal(await page.locator('.banner:has-text("Deleted on disk")').count(), 0);
  });
}
