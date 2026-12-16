// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-307 AC-308 AC-309 AC-310 AC-311. A real private socket, two accounts and an owner on both layouts.
import http from "node:http";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { rpc, mcpOpening } from "./boardkit.mjs";
import { check } from "./check.mjs";

export async function liveHub(page, { base, app, home, bin, shots }) {
  const title = "Checkout build";
  const post = (body) => page.evaluate(async (data) => {
    const r = await fetch("/api/hub", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(data) });
    if (!r.ok) throw new Error("owner route " + r.status);
    return r.json();
  }, body);
  const service = (token, url, data) => new Promise((resolve, reject) => {
    const req = http.request({ socketPath: path.join(app, "hub.sock"), path: "/v1/" + url,
      method: data ? "POST" : "GET", headers: { "Content-Type": "application/json", Authorization: "Bearer " + token } }, (res) => {
      let text = "";
      res.on("data", (chunk) => { text += chunk; });
      res.on("end", () => resolve({ status: res.statusCode, data: JSON.parse(text) }));
    });
    req.on("error", reject);
    req.end(data && JSON.stringify(data));
  });
  const click = (name) => page.getByRole("button", { name, exact: true }).click({ timeout: 5000 });
  await page.goto(base + "/hub/");
  await page.waitForSelector("#hubviews button");
  await click("Hub settings");
  await page.fill("#hubbox input", title);
  await page.locator("#hubbox .primary").click({ timeout: 5000 });
  const token = await page.locator("#hubbox textarea").inputValue({ timeout: 5000 });
  await page.locator("#hubbox .textkey").click();
  const other = await post({ op: "add", label: title + " other", kind: "API" });
  const binding = { fingerprint: "a".repeat(64) };
  check("AC-313 the server pins adapter settings", (await service(token, "bind", binding)).status === 200 &&
    (await service(token, "bind", { fingerprint: "b".repeat(64) })).status === 409);
  const original = { event_id: "same", title, text: "Confirm the window?", response: { kind: "text" },
    file: { name: "plan.md", text: "<b>Inert text</b>" } };
  const msg = await service(token, "messages", original);
  const url = "messages/" + msg.data.id + "/response";
  check("AC-308 own request, foreign ID hidden", msg.status === 201 && (await service(other.token, url)).status === 404);
  const mcp = (key, method, params) => {
    const input = [...mcpOpening, rpc(2, method, params), ""].join("\n");
    return JSON.parse(execFileSync(bin, ["hub", "mcp"], { input, encoding: "utf8", timeout: 10000,
      env: { TM_HOME: home, TM_APP_DIR: app, TM_HUB_TOKEN: key } }).trim().split("\n").at(-1)).result;
  };
  check("AC-308 MCP and HTTP deduplicate", mcp(token, "tools/call", { name: "hub_post_message", arguments: original })
    .structuredContent?.id === msg.data.id);
  await service(other.token, "messages", { ...original, title: title + " other", response: { kind: "choice",
    choices: [{ id: "go", label: "Proceed" }, { id: "hold", label: "Hold" }] } });
  await click("Refresh");
  const rows = page.locator(".hub-entry").filter({ hasText: title });
  await rows.nth(1).waitFor({ timeout: 5000 });
  check("AC-309 two separate conversations", await rows.count() === 2);
  await rows.filter({ hasNotText: title + " other" }).click({ timeout: 5000 });
  await page.fill("#compose textarea", "Keep this draft");
  await click("plan.md");
  check("AC-311 file is inert", await page.innerText("#preview pre") === "<b>Inert text</b>" && !await page.locator("#preview b").count());
  if (shots) await page.screenshot({ path: path.join(shots, "hub-wide.png") });
  await click("Close file");
  await rows.first().click();
  await click("Hold");
  await click("Send decision");
  await page.locator(".hown").waitFor({ timeout: 5000 });
  await page.setViewportSize({ width: 390, height: 844 });
  await click("Back");
  await rows.filter({ hasNotText: title + " other" }).click({ timeout: 5000 });
  check("AC-311 draft belongs only to its target", await page.inputValue("#compose textarea") === "Keep this draft");
  if (shots) await page.screenshot({ path: path.join(shots, "hub-phone.png") });
  await click("Send");
  await page.locator(".hown").waitFor({ timeout: 5000 });
  check("AC-310 service reads the answer", (await service(token, url)).data.answer?.value === "Keep this draft");
  const followup = await service(token, "messages", { ...original, event_id: "followup", title: "Retry checkout?" });
  await click("Back");
  await click("Refresh");
  await page.locator(".hub-entry").filter({ hasText: "Retry checkout?" }).click({ timeout: 5000 });
  await click("No reply");
  await click("Close request");
  // Dismiss closes the dialog only after the owner POST commits. A click alone can race the service read.
  await page.locator("#hubbox").waitFor({ state: "hidden", timeout: 5000 });
  const result = await service(token, "messages/" + followup.data.id + "/response");
  check("AC-310 dismissal sends no reply", result.status === 200 && result.data.state === "cancelled" && result.data.answer === null);
  await click("Back");
  await page.fill("#query", "Unrelated");
  await page.getByText("No matching conversations.").waitFor({ timeout: 5000 });
  check("AC-311 filter clears selection", !await page.locator("#compose").count());
  await post({ op: "revoke", id: other.id });
  check("AC-307 revoked client loses discovery and access", mcp(other.token, "tools/list", {}).tools.length === 0 &&
    (await service(other.token, "messages", original)).status === 401);
  await page.setViewportSize({ width: 1400, height: 900 });
}
