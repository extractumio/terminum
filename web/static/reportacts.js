// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A report's footer under its body (terminum-reports.md AC-269, AC-270): Ask, Create task and Archive. Ask opens a
// message and an agent to send it to: the conversation the report was made in when it can go on (a reply, AC-270),
// else, or by choice, a new session on one of its project's agents with the message as its first prompt (+ Session's,
// terminum-dispatcher.md AC-204), the report named by its ID. Create task opens the new-task window filled from the
// report, room above for the human's words. Archive takes it out of the Inbox, undone from its toast or the
// Archived view. The footer stands while what it is built from does, so a redraw keeps a draft's focus and caret.
import { el } from "./listparts.js";
import { api, button, onSend } from "./kanbanutil.js";
import { sessionUrl } from "./tasklink.js";
import { NEW_TASK_EVENT } from "./reportlink.js";
import { askWords, taskOf } from "./reportbody.js";

const REPLY = "reply";                             // the agent choice that goes on in the report's own conversation
const drafts = new Map(), chosen = new Map(), asked = new Map();   // per report while the page lives: its draft, its agent, its last Ask's line
let agents = null;                                 // the board's agents and the last one used per project, read when Ask opens

/** The words that make a footer: every field it reads but the answer's line, which `answerLine` writes in place. */
export const footKey = (r) => JSON.stringify([r.id, r.project, r.replyable, r.why_not, r.author_name, r.source.task, r.source.incident, r.session, !!r.deleted_at]);

/** "<agent> is answering", or why no answer came (AC-270). */
export function answerLine(f, r) {
  const line = f.querySelector(".rpanswer");
  line.className = `rpanswer ${r.answering ? "rpanswering" : "rpnoanswer"}`;
  line.textContent = r.answering ? `${r.answering} is answering` : r.no_answer ?? "";
  line.hidden = !line.textContent;
}

/** Report `r`'s footer. `link(text, go)`: a link-like key; `reopen()`: the pane reads its report again; `archive()`:
 *  the Inbox's delete with its Undo; `now()`: the report as last read, whose body a kept footer did not see. */
export function foot(r, { link, reopen, archive, now }) {
  const f = el("footer", "rpfoot"), id = r.id;     // its handlers hold the ID, never the report they outlive
  f.dataset.keyrow = "";
  f.dataset.of = footKey(r);
  f.append(el("p", "rpanswer"));
  answerLine(f, r);
  if (r.deleted_at) return f;                      // Restore stands in its body
  if (!r.replyable && r.why_not) {
    const why = el("p", "rpwhy", r.why_not), { incident } = r.source, session = r.session;
    if (incident) why.append(" ", link("Open the incident", () => { location.href = `/supervisor/?incident=${incident}`; }));
    else if (session) why.append(" ", link("Open its session", () => { location.href = sessionUrl(session); }));
    f.append(why);
  }
  const show = (on, focus = true) => { box.hidden = !on; askKey.setAttribute("aria-expanded", String(on)); if (on) box.open(focus); };
  const done = el("p", "rpasked"), tell = () => done.replaceChildren(...(asked.get(id)?.() ?? []));
  const box = askBox(r, { link, reopen, tell, hide: () => show(false) });
  tell();
  const askKey = button("textkey", "Ask", () => show(box.hidden));
  askKey.title = "Ask an agent about this report";
  askKey.setAttribute("aria-expanded", "false");
  const make = button("textkey", "Create task", () => {
    // the focus comes back here when the window closes, so the pane's keys (Esc, Backspace, U) work again
    document.getElementById("newbox")?.addEventListener("close", () => setTimeout(() => {   // after the browser's own focus restoring
      if (make.isConnected && !document.querySelector("dialog[open]")) make.focus();
    }), { once: true });
    dispatchEvent(new CustomEvent(NEW_TASK_EVENT, { detail: { project: r.project, ...taskOf(now() ?? r), textFirst: true } }));
  });
  make.title = "A new task from this report's title and message, your words above them";
  const shelve = button("textkey", "Archive", archive);
  shelve.title = "Archive (Backspace): it leaves the Inbox; Undo, or restore it from Archived reports within 30 days";
  const keys = el("div", "rpkeys");
  keys.append(askKey, make, shelve);
  f.append(done, box, keys);
  if (drafts.get(id)) show(true, false);          // a draft written before the redraw stands open
  return f;
}

/** Ask's message, its agent and Send; a refusal said under it, the message kept. */
function askBox(r, { link, reopen, tell, hide }) {
  const id = r.id, box = el("div", "rpask"), area = el("textarea", "field rpreply"), pick = el("select", "field rpagent"), said = el("p", "rpsaid");
  box.hidden = true;
  area.placeholder = "Your message about this report. Markdown.";
  area.value = drafts.get(id) ?? "";
  area.addEventListener("input", () => drafts.set(id, area.value));
  pick.setAttribute("aria-label", "The agent to ask");
  pick.addEventListener("change", () => chosen.set(id, pick.value));
  const send = button("textkey primary", "Send", async () => {
    const text = area.value.trim(), to = pick.value;
    if (!text) { said.textContent = "Write a message first."; return; }
    if (!to) { said.textContent = "Choose an agent."; return; }
    send.disabled = true;
    said.textContent = "";
    try {
      if (to === REPLY) await api(`/api/reports/${encodeURIComponent(id)}/reply`, { method: "POST", body: { text } });
      else {
        const a = agents.list.find((x) => x.id === to);
        const got = await api(`/api/task-projects/${encodeURIComponent(r.project)}/session`, { method: "POST", body: { agent: to, prompt: askWords(id, text) } });
        if (got.typed === false) {                 // the session stands: the message stays here to paste there
          said.replaceChildren(`The session started, but the message was not typed: ${got.why}. Paste it there yourself. `, link("Open the session", () => { location.href = sessionUrl(got.key); }));
          return;
        }
        agents.last[r.project] = to;
        asked.set(id, () => [`Asked ${a?.name ?? "the agent"} in a new session · `, link("Open the session", () => { location.href = sessionUrl(got.key); })]);
        tell();
      }
      drafts.delete(id);
      area.value = "";
      hide();
      reopen();
    } catch (e) { said.textContent = e.message; }  // the message stays in its field
    finally { send.disabled = false; }
  });
  send.title = "Send (⌘Enter)";
  onSend(area, () => send.click());
  const cancel = button("textkey", "Cancel", hide);   // the draft stays for the next Ask
  const row = el("div", "rpaskrow");
  row.append(el("span", "rpto", "To"), pick, cancel, send);
  box.append(area, row, said);
  /** Fills the agents (the conversation first when it can go on, else the project's last used) and takes the focus. */
  box.open = async (focus = true) => {
    fill(pick, r, null);
    if (focus) area.focus();
    try {
      const meta = await api("/api/tasks/meta");
      agents = { list: meta.agents.filter((a) => a.project === r.project), last: meta.last_agents ?? {} };
    } catch (e) { said.textContent = `The agents could not be read: ${e.message}`; return; }
    fill(pick, r, agents);
  };
  return box;
}

/** The choices: the report's conversation (AC-270) when it can go on, then each agent of its project, a new
 *  session; chosen: the user's pick for it, else the conversation, else the project's last used agent, else the first. */
function fill(pick, r, got) {
  const opts = [];
  if (r.replyable) opts.push([REPLY, `${r.author_name}: goes on in ${r.source.task}'s conversation`]);
  for (const a of got?.list ?? []) opts.push([a.id, `${a.name}: a new session`]);
  if (!opts.length) opts.push(["", got ? "No agents in this project" : "Reading the agents…"]);
  const ids = opts.map(([v]) => v), want = [chosen.get(r.id), r.replyable ? REPLY : null, got?.last[r.project], ids[0]].find((v) => v != null && ids.includes(v));
  pick.replaceChildren(...opts.map(([value, label]) => Object.assign(el("option", null, label), { value })));
  pick.value = want ?? "";
}
