// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-61. Run before any Files panel opens so no workspace can supply these watches.
import assert from "node:assert/strict";
import fs from "node:fs";
import { fileURLToPath } from "node:url";
import { base, check, cleanup, results, SB, signIn, restartServer } from "./e2e_harness.mjs";
import { playwright, until } from "../../web/test/check.mjs";
import { NO_SIGNALS } from "./process-stop.mjs";

export async function viewWatches() {
  const pw = await playwright();
  for (const name of ["chromium", "webkit"]) {
    const browser = await pw[name].launch(NO_SIGNALS);
    try {
      const root = fs.mkdtempSync(SB + "/isolated-"), file = root + "/one.txt", other = root + "/sub/two.txt";
      fs.mkdirSync(root + "/sub");
      fs.writeFileSync(file, "first");
      fs.writeFileSync(other, "second");
      const page = await browser.newPage();
      const session = await signIn(page);
      const note = (title, ok, extra) => check(`AC-61 ${name} View ${title}`, ok, extra);
      const watches = async (count, label) => {
        let state;
        const ok = await until(async () => {
          const r = await page.request.get(base + "/fb/api/health", { headers: { "X-TM-Session": session } });
          const { watched_dirs, workspaces } = await r.json();
          state = { watched_dirs, workspaces };
          return watched_dirs === count && workspaces === 0;
        }, 4000);
        note(label, ok, JSON.stringify(state));
      };
      const url = base + "/fb/?view=" + encodeURIComponent(file);
      const text = (frame, value) => until(async () => (await frame.locator(".cm-content").allTextContents()).join("").includes(value), 4000);
      await page.goto(url);
      await page.waitForSelector(".cm-content");
      fs.writeFileSync(file, "externally edited");
      note("refreshes without a workspace", await text(page, "externally edited"));
      await watches(1, "watches one folder");
      await page.click(".cm-content");
      await page.keyboard.type("keep this");
      fs.writeFileSync(file, "another change");
      const banner = (value) => until(() => page.locator(".banner").filter({ hasText: value }).isVisible(), 4000);
      note("warns without losing edits", await banner("Changed on disk") && await text(page, "keep this"));
      fs.unlinkSync(file);
      note("retains dirty text after deletion", await banner("Deleted on disk") && await text(page, "keep this"));
      fs.writeFileSync(file, "recreated");
      note("recognizes recreation without losing edits", await banner("Changed on disk") && await text(page, "keep this"));
      await page.goto(base + "/custom.css");
      await watches(0, "drops the standalone socket");

      fs.writeFileSync(file, "back");
      // Deliver another tab's stale first read after its change arrives on the open socket.
      let announced;
      page.on("websocket", ws => ws.on("framereceived", ({ payload }) => {
        if (typeof payload !== "string" || !payload.includes("fs-change")) return;
        const stamp = JSON.parse(payload).data.files.find(f => f.path === other);
        if (stamp) announced = stamp.etag;
      }));
      await page.setContent('<iframe style="width:700px;height:500px"></iframe>');
      await page.locator("iframe").evaluate((el, url) => { el.src = url; }, url);
      const frame = page.frameLocator("iframe");
      await frame.locator(".cm-content").waitFor();
      const tell = (msg) => page.locator("iframe").evaluate((el, m) => el.contentWindow.postMessage(m, location.origin), msg);
      await watches(1, "subscribes before the second tab");
      await page.route(/\/fb\/api\/file\?.*two\.txt/, async route => {
        const response = await route.fetch();
        const { etag } = await response.json();
        fs.writeFileSync(other, "changed while loading");
        await until(() => announced && announced !== etag, 4000);
        await route.fulfill({ response });
      }, { times: 1 });
      await tell({ type: "fb-open", path: other });
      note("rechecks a change during the second tab's first read", await text(frame, "changed while loading") && !!announced);
      await watches(2, "keeps both tab folders");
      await frame.locator(".tab.active .close").click();
      await watches(1, "releases the closed tab");
      await tell({ type: "fb-park", park: true });
      await watches(0, "releases the parked frame");
      fs.writeFileSync(file, "edited while parked");
      await tell({ type: "fb-park", park: false });
      note("rechecks on resume", await text(frame, "edited while parked"));
      await watches(1, "subscribes on resume");
      await restartServer(0, () => fs.writeFileSync(file, "edited during restart"));
      note("rechecks on reconnect", await text(frame, "edited during restart"));
      await watches(1, "subscribes on reconnect");
      fs.writeFileSync(file, "updated after restart");
      note("still receives changes", await text(frame, "updated after restart"));
      await frame.locator(".tab.active .close").click();
      await watches(0, "releases the last tab");
      fs.rmSync(root, { recursive: true });
    } finally { await browser.close(); }
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  try { await viewWatches(); assert.ok(results.length && results.every(Boolean)); }
  finally { await cleanup(); }
}
