// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// What the session list's widget holds, on the session page and the board (terminum-kanban.md AC-135):
// its width, "New session", "Add host" and "Attach tmux sessions" (addtmux.js), "New session" also as
// [+] in its head (its form then under the head), a host group's menu (retry, off, on, remove, attach
// its tmux sessions, its folder and project) and an attached session's (detach).
import { el } from "./listparts.js";
import { Requests } from "./requests.js";
import { addTmux } from "./addtmux.js";
import { hostAgents } from "./hostagents.js";
import { hostPlace } from "./hostplace.js";
import { inside, placeModal } from "./fabpane.js";
import { askConfirm } from "./dialogs.js";
import { splitter } from "./splitter.js";

const $ = (id) => document.getElementById(id);

/** Wires them; `groups()`: the layout's; `onResize()` after the width changed. */
export function listTools({ send, store, groups, projects = () => [], onResize = () => {}, onCreated = () => {} }) {
  // The session list's width, dragged at its border (wide screens), remembered per browser.
  const grip = $("navgrip"), NAV_MIN = 200, NAV_MAX = 640;
  function setNavWidth(px, save) {
    const w = Math.round(Math.min(NAV_MAX, Math.max(NAV_MIN, px)));
    if (save) store.set("navWidth", w);
    if (grip.getAttribute("aria-valuenow") === String(w)) return;
    document.documentElement.style.setProperty("--nav-w", `${w}px`);
    grip.setAttribute("aria-valuenow", String(w));
    onResize();
  }
  {
    const def = parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--nav-w"));
    const saved = store.get("navWidth", null);
    if (Number.isFinite(saved)) setNavWidth(saved, false);
    else grip.setAttribute("aria-valuenow", String(def));
    // The board and session list share one width across tabs.
    addEventListener("storage", (e) => {
      if (e.key === "navWidth") setNavWidth(store.get("navWidth", def), false);
    });
    splitter(grip, { size: () => $("nav").getBoundingClientRect().width, set: setNavWidth, reset: () => setNavWidth(def, true) });
  }

  // Inline forms at the list's foot: one open at a time; Esc or a second press closes it. The
  // form waits for terminumd: its error shows in the form, a new session closes it.
  let pending = null;                              // the form whose request is on its way
  const FORMS = ["newsess", "addhost", "addtmux"];
  function openForm(id) {
    for (const [f, b] of FORMS.map((f) => [f, `${f}btn`])) {
      const on = f === id && $(f).hidden;
      $(f).hidden = !on;
      $(b).setAttribute("aria-expanded", String(on));
      if (on) { placeModal($(f), () => closeForm(f)); $(`${f}err`).textContent = ""; $(f).querySelector("input").focus(); }
    }
    if (pending && $(pending.id).hidden) { pending.reads.cancel(); pending = null; }
  }
  const closeForm = (id) => {
    $(id).hidden = true;
    $(`${id}btn`).setAttribute("aria-expanded", "false");
    if (pending?.id === id) { pending.reads.cancel(); pending = null; }
    if (id === "addtmux") tmux.cancel();
  };
  // New session (a tmux session with a shell): the foot's key; the head's [+ Session] is an agent's (navsession.js)
  $("newsessbtn").onclick = () => openForm("newsess");
  $("addhostbtn").onclick = () => openForm("addhost");
  const agents = hostAgents(send);
  const place = hostPlace({ send, projects });
  const tmux = addTmux({ send, groups, openForm, closeForm, submit: (msg) => submit("addtmux", msg, () => tmux.added()) });
  $("addtmuxbtn").onclick = () => { if ($("addtmux").hidden) tmux.open(); else closeForm("addtmux"); };
  for (const f of FORMS) {
    $(f).addEventListener("keydown", (e) => { if (e.key === "Escape") { e.stopPropagation(); closeForm(f); } });
    $(`${f}cancel`).onclick = $(f).querySelector(".dhead .x").onclick = () => closeForm(f);
  }
  $("newsess").addEventListener("submit", (e) => {
    e.preventDefault();
    const name = $("newsessname").value.trim();
    $("newsesserr").textContent = "";
    submit("newsess", { t: "newsession", name }, (m) => { closeForm("newsess"); $("newsessname").value = ""; onCreated(m); });
  });
  $("addhost").addEventListener("submit", (e) => {
    e.preventDefault();
    $("addhosterr").textContent = "";
    submit("addhost", { t: "addhost", name: $("addhostname").value.trim(), recipe: $("addhostssh").value.trim() }, (m) => hostAdded(m.name), 180000);
  });
  async function submit(id, msg, done, ms = 15000) {
    if (pending?.id === id) return;
    pending?.reads.cancel();
    const op = pending = { id, reads: new Requests(send) };
    const button = $(id).querySelector('[type="submit"]');
    if (button) button.disabled = true;
    try {
      const m = await op.reads.ask(msg, { ms });
      if (pending === op && !$(id).hidden) done(m);
    } catch (e) {
      if (pending === op && e.name !== "AbortError") $(`${id}err`).textContent = e.message;
    } finally {
      if (pending === op) pending = null;
      if (!pending || pending.id !== id) { if (button) button.disabled = false; }
    }
  }
  function layoutCame(gs) { tmux.layoutCame(gs); }
  /** terminumd added the host (its group follows in a layout): the form closes; once the host
   *  is attached its other tmux sessions are offered (AC-89). */
  function hostAdded(name) {
    if (pending?.id !== "addhost") return;
    closeForm("addhost");
    $("addhostname").value = $("addhostssh").value = "";
    tmux.hostAdded(name);
  }
  const setup = "This copies the agent to ~/.terminum/bin for Files and configures hooks and MCP for Claude Code and Codex where available.";
  const hostAction = (g, action) => send({ t: "hostaction", name: g.host, action, target: g.deployment?.target });

  /** AC-84. Files needs this build's agent; coding agents' progress goes on with an older one, unless it says it waits. */
  function outdated(g) {
    const off = [g.files === "enabled" && "Files", (g.agents || "").startsWith("waits") && "coding agents' states, plans and order"].filter(Boolean);
    return `Agent update available in the host menu.${off.length ? ` Off until then: ${off.join("; ")}.` : ""}`;
  }

  // AC-83. A decision is optional. The terminal stays usable with the question open.
  function agentNotice(g) {
    const { status, why } = g.deployment;
    const note = el("div", "agentnotice");
    if (status === "ask") {
      note.append(el("strong", "", `Install the Terminum agent on ${g.host}?`), setup);
      const buttons = document.createElement("div");
      for (const [action, label] of [["decline", "No thanks"], ["enable", "Install agent"]]) {
        const b = el("button", "textkey", label);
        b.type = "button";
        b.dataset.action = action;
        b.onclick = () => hostAction(g, action);
        buttons.append(b);
      }
      note.append(buttons);
    } else {
      const message = { busy: "Setting up agent…", outdated: outdated(g),
        failed: why, missing: "Agent missing. Install it from the host menu." }[status];
      if (!message) return null;
      note.textContent = message;
    }
    return note;
  }

  // A host group's menu (AC-81): retry now, off or on, remove (asked first); an attached
  // session's (AC-89): detach, which leaves the session running.
  function hostMenu(g, button) {
    const box = $("hostmenu");
    if (!box.hidden && box.dataset.host === g.wid) return hideHostMenu();
    box.dataset.host = g.wid;
    const item = (label, action, run) => {
      const b = document.createElement("button");
      b.type = "button"; b.textContent = label; b.dataset.action = action;
      b.onclick = () => { hideHostMenu(); run(); };
      return b;
    };
    const act = (label, action, ask) => item(label, action, async () => {
      if (!ask || await askConfirm(ask, label)) hostAction(g, action);
    });
    const agentItems = [];
    if (g.deployment && g.state === "attached") {
      const status = g.deployment.status;
      const add = (label, action, detail) => agentItems.push(act(label, action, `${label} on ${g.host}? ${detail}`));
      if (["ask", "absent", "failed"].includes(status)) add("Install agent", "enable", setup);
      if (status === "missing") add("Install agent", "reinstall", "Restores the missing agent in ~/.terminum/bin.");
      if (status === "outdated") add("Update agent", "update", "Replaces the installed agent with this build.");
      if (["up", "down", "outdated", "connecting"].includes(status)) {
        add("Force reinstall", "reinstall", "Replaces the agent even if the build matches. Your integration settings stay the same.");
      }
    }
    if (g.attached) box.replaceChildren(item("Detach from terminum", "detach", () => send({ t: "detachtmux", server: g.server, session: g.label })));
    else box.replaceChildren(act("Retry now", "retry"), g.state === "off" ? act("On", "on") : act("Off", "off"),
      ...(g.state === "attached" ? [item("Attach tmux sessions…", "import", () => tmux.open(`${g.host}:default`))] : []),
      ...place.item(g, hideHostMenu),
      ...agentItems,
      ...agents.item(g, hideHostMenu),
      act("Remove", "remove", `Remove ${g.host}? Its tmux sessions on the host keep running; terminum stops showing them.`));
    const r = button.getBoundingClientRect();
    box.hidden = false;
    if (!placeModal(box, hideHostMenu)) {   // under its button, above it where the window ends first, always inside the window
      const h = box.offsetHeight;
      box.style.top = `${inside(r.bottom + 4 + h <= innerHeight - 8 ? r.bottom + 4 : r.top - 4 - h, h, innerHeight)}px`;
      box.style.left = `${inside(r.right - 180, box.offsetWidth, innerWidth)}px`;
    }
    button.setAttribute("aria-expanded", "true");
  }
  function hideHostMenu() {
    $("hostmenu").hidden = true;
    for (const b of document.querySelectorAll("#sessions .hostbtn")) b.setAttribute("aria-expanded", "false");
  }
  document.addEventListener("click", (e) => { if (!$("hostmenu").hidden && !e.target.closest("#hostmenu")) hideHostMenu(); });
  document.addEventListener("keydown", (e) => { if (e.key === "Escape" && !$("hostmenu").hidden) hideHostMenu(); });   // Esc closes a popover

  /** terminumd's answers to its forms. */
  function seen(m) {
    if (m.t === "hostagents") agents.answered(m);
  }
  return { agentNotice, reconnect: (g) => send({ t: "hostaction", name: g.host, action: "retry" }), layoutCame, seen, importTmux: (g) => tmux.open(`${g.host}:default`), hostMenu };
}
