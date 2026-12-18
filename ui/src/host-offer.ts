// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-83, AC-84. Installing the agent is optional. Only installed agents can auto-update.

import { apiOrToast, esc, toast, type TermState } from "./api";
import { ask, type MenuEntry } from "./dialogs";

type Remote = NonNullable<TermState["remote"]>;

const act = (action: "enable" | "dismiss" | "remove", r: Remote) =>
  apiOrToast("POST", `/api/remote/${action}`, { body: { key: r.key, target: r.target }, host: null });

const setup = "Install the agent in ~/.terminum/bin for Files? This also sets up hooks and MCP for Claude Code and Codex where available.";

let told = "";  // the last helper update announced: the state repeats it for a minute

/** Shown while the host's files are being set up ("enabling"), or were not ("ask": the setup failed, or the host is not connected). */
export function renderOffer(el: HTMLElement, r?: Remote) {
  if (r?.updated && told !== `${r.key}\n${r.updated}`) {
    told = `${r.key}\n${r.updated}`;
    toast(`Helper on ${r.name} updated to ${r.updated}`);
  }
  const show = r && ["ask", "enabling", "missing", "outdated", "updating"].includes(r.state);
  el.classList.toggle("on", !!show);
  if (!show) { el.innerHTML = ""; delete el.dataset.at; return; }
  const at = `${r.target}\n${r.key}\n${r.state}\n${r.why ?? ""}`;
  if (el.dataset.at === at) return; // states repeat every heartbeat: keep the buttons
  el.dataset.at = at;
  if (["missing", "outdated", "updating"].includes(r.state)) {
    el.textContent = r.state === "updating" ? "Updating the agent…" :
      `Open the host menu to ${r.state === "missing" ? "install" : "update"} the agent on ${r.name}.`;
    el.onclick = null;
    return;
  }
  const busy = r.state === "enabling";
  el.innerHTML = `<b>${esc(r.name)} is a remote host.</b>` +
    (busy ? "Setting up the agent…" : setup) +
    (r.why && !busy ? `<div class="why">${esc(r.why)}</div>` : "") +
    `<div class="actions"><button class="btn sm primary" data-a="enable"${busy ? " disabled" : ""}>${busy ? "Setting up…" : r.why ? "Try again" : "Install agent"}</button>` +
    `<button class="btn sm" data-a="dismiss"${busy ? " disabled" : ""}>No thanks</button></div>`;
  el.onclick = (e) => {
    const a = (e.target as HTMLElement).closest<HTMLButtonElement>("button[data-a]")?.dataset.a;
    if (a === "enable" || a === "dismiss") void act(a, r);
  };
}

/** Context menu entries for the shown pane's host. */
export function hostEntries(r?: Remote): MenuEntry[] {
  if (!r) return [];
  return ["-", r.state === "ask" || r.state === "dismissed"
    ? { id: "host-enable", label: `Browse Files of ${r.name}…` }
    : { id: "host-remove", label: `Remove Helper from ${r.name}…` }];
}

export async function hostMenu(id: string, r: Remote) {
  if (id === "host-enable") {
    const answer = await ask(`Install the agent on ${r.name}?`, setup,
      [{ id: "enable", label: "Install agent" }, { id: "cancel", label: "Cancel", primary: true }]);
    if (answer === "enable") void act("enable", r);
    return;
  }
  const choice = await ask(`Remove the helper from ${r.name}?`,
    `This closes the connection and deletes the helper in ~/.terminum/bin on ${r.name}. Browse its files again any time from this menu.`,
    [{ id: "remove", label: "Remove", danger: true }, { id: "cancel", label: "Cancel", primary: true }]);
  if (choice === "remove") void act("remove", r);
}
