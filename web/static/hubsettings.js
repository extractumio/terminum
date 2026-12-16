// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-307, AC-309, AC-310. A one-time secret stays in the dialog until closed.
import { el, part, iconButton } from "./listparts.js";
import { oneAtATime } from "./dialogs.js";
import { button, fillSelect, row as actions } from "./kanbanutil.js";
import { $, api } from "./msgpage.js";

export const hub = (op, args = {}) => api("/api/hub", { method: "POST", body: { op, ...args } });
const box = $("hubbox");
export const closeBox = () => box.close();
box.addEventListener("close", () => { if (!box.open) box.replaceChildren(); });

function dialog(title, ...children) {
  const heading = el("h2", "", title);
  heading.id = "boxlabel";
  const error = el("div");
  error.setAttribute("role", "alert");
  box.replaceChildren(part("div", "dhead", heading, iconButton("icon", "x", "Close", "Close dialog", closeBox)),
    part("div", "hgroup", ...children), error);
  for (const footer of box.querySelectorAll(".actions")) footer.dataset.keyrow = "";
  if (!box.open) box.showModal();
}

function command(label, fn, cls = "textkey") {
  return button(cls, label, oneAtATime(box, async () => {
    const alert = box.querySelector('[role="alert"]');
    try { await fn(); }
    catch (e) { alert.textContent = e.message; }
  }));
}

export function confirmChoice(source, event, choice, send) {
  dialog("Confirm decision", el("strong", "", source.label), el("p", "", event.title),
    el("pre", "field", event.text), el("p", "", event.target || source.kind),
    el("strong", "", choice.label + " (" + choice.id + ")"),
    actions(button("", "Cancel", closeBox), command("Send decision", async () => {
      await send(choice.id);
      closeBox();
    }, "primary")));
}

export function dismiss(source, m, refresh) {
  dialog("Close without replying?", el("strong", "", source.label), el("p", "", m.event.title),
    el("pre", "field", m.event.text), el("p", "", "The sender will see cancelled. No reply will be sent."),
    actions(button("", "Cancel", closeBox), command("Close request", async () => {
      await hub("dismiss", { id: m.id });
      closeBox();
      refresh();
    }, "primary")));
}

function select(values, chosen, title) {
  const s = el("select", "field");
  s.setAttribute("aria-label", title);
  fillSelect(s, values, chosen);
  return s;
}

const levels = ["P0", "P1", "P2", "P3"].map((p, i) => [String(i), p]);
export function why(row, source, refresh) {
  const field = select([["", "Automatic"], ...levels], String(row.manual ?? ""), "Message priority");
  dialog("Why P" + row.priority + "?", el("strong", "", row.title),
    el("div", "", "Impact " + row.impact + " · Severity " + row.severity + " · Urgency " + row.urgency),
    el("div", "", source.label + " · maximum P" + source.ceiling + (row.critical ? " · critical signal" : "")),
    el("div", "", row.manual !== null ? "Manually assigned" : row.reason),
    part("label", "", "Priority for this message", field),
    command("Save priority", async () => {
      await hub("priority", { id: row.message, priority: field.value === "" ? null : Number(field.value) });
      closeBox();
      refresh();
    }, "textkey primary"));
}

export function settings(sources, refresh) {
  const cards = sources.map((source) => {
    const { id, label, kind, active } = source;
    const card = part("div", "hgroup hsetting", el("strong", "", label + " · " + kind + (active ? "" : " · revoked")));
    if (active) {
      const field = select(levels, String(source.ceiling), "Highest allowed priority");
      card.append(part("div", "hrow", "Maximum priority", field, command("Save", async () => {
        await hub("limit", { id, ceiling: Number(field.value) });
        closeBox();
        refresh();
      })));
    }
    const verb = active ? "Revoke" : "Delete";
    card.append(button("textkey", verb, () => dialog(verb + " " + label + "?",
      el("p", "", active ? "Stop access and cancel pending questions. Previously collected answers cannot be recalled."
        : "Delete this connection and all Hub history. Stop its adapter and separately remove its local state file hub-" + id + ".sqlite if present."),
      actions(button("", "Cancel", closeBox), command(verb, async () => {
        await hub(active ? "revoke" : "delete", { id });
        closeBox();
        refresh();
      }, "danger")))));
    return card;
  });
  const kinds = ["API", "Slack", "Jira", "Gmail", "Webhook"];
  const type = select(kinds.map((k) => [k, k]), "API", "Connector");
  const name = el("input", "field");
  Object.assign(name, { placeholder: "Connection name", maxLength: 64, autocomplete: "off", autocapitalize: "off", spellcheck: false });
  name.setAttribute("autocorrect", "off");
  dialog("Hub settings", ...cards, el("strong", "", "New connection"), type, name,
    el("div", "msum", "One credential per account. Run the adapter on this server. Only connect data trusted by every signed-in browser."),
    command("Add connection", async () => {
      const label = name.value.trim();
      const connection = await hub("add", { label, kind: type.value });
      const value = el("textarea", "field");
      value.readOnly = true;
      value.value = connection.token;
      value.setAttribute("aria-label", "One-time credential");
      dialog("Connection created", el("strong", "", label),
        el("p", "", "Save this credential privately. It is shown only once."), value,
        el("div", "msum", "Use the bearer with hub.sock or supply TM_HUB_TOKEN to terminum hub mcp. For providers, see Message Hub in USAGE.md."),
        button("textkey", "Close", closeBox));
      refresh();
    }, "textkey primary"));
}
