// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The new-task window (AC-106): a title, Markdown with Preview, files dropped or pasted into the
// text, in TODO unless said. A draft survives closing and a reload on this browser.
import { askConfirm, oneAtATime } from "./dialogs.js";
import { read, write } from "./listparts.js";
import { detailsPane, LISTS, typeSelect } from "./taskattrs.js";
import { NEW_TASK_EVENT } from "./reportlink.js";
import { $, agentsOf, api, AT_LIMIT, fileChips, fileMarkdown, fillAgents, fillSelect, goneFiles, goneSaid, onFiles, onlyProject, onSend, projectOptions, sayRefused, sessionOptions, showError, upload, withFileLink, withoutFileLinks, writePreview } from "./kanbanutil.js";

const DRAFT = "tm.taskdraft";

/** `onRun(task, agent)`: a task made by Run starts at once on the agent chosen (terminum-dispatcher.md AC-138);
 *  `slots()`: who is at a limit, as terminumd counts it. */
export function taskForm({ getMeta, getFilter, onMade, onRun, slots }) {
  const box = $("newbox");
  let files = [], offered = "", parent = null, from = null, chose = "";   // from: the report a Create task fills it from   // chose: the agent the user picked in this window, "" for none
  /** Its Details (AC-199): kept with the draft; folded until opened, open once opened in this window. Its type is
   *  not among them: Type stands beside Severity, none chosen until picked. */
  let attrs = {}, attrsOpen = false;
  /** Each its own draft: a subtask's or a report's never takes a new task's. */
  const draftKey = () => (parent ? `${DRAFT}.${parent}` : from ? `${DRAFT}.${from}` : DRAFT);
  /** Each draft's files on their way, and its generation: one sent or discarded is another draft from then on, so an
   *  upload that ends late never lands in it (AC-133). */
  const uploads = new Map(), ended = new Map();
  const pending = (key = draftKey()) => uploads.get(key) ?? 0;
  const end = () => { ended.set(draftKey(), (ended.get(draftKey()) ?? 0) + 1); uploads.delete(draftKey()); files = []; attrs = {}; write(draftKey(), null); };
  /** Create waits for the files on their way: pressed earlier, they would not be on the task (AC-133). */
  const canCreate = () => { if (!box.dataset.busy) $("newcreate").disabled = $("newrun").disabled = pending() > 0; };

  const error = (text) => showError($("newerror"), text);
  /** Said as the window opens with no project chosen, terminumd's words for it (tasks/ops.rs TASK_NEEDS_PROJECT). */
  let unchosen = false;
  const draft = () => ({ title: $("newtitle").value, text: $("newtext").value, project: $("newproj").value, severity: $("newsev").value, type: $("newtype").value, owner: $("newowner").value, session: $("newsession").value, files, attrs });
  const keep = () => write(draftKey(), draft());

  const showFiles = () => fileChips($("newfiles"), files, (f) => { forget([f]); keep(); });

  /** Files out of the draft, their links too. */
  function forget(gone) {
    files = files.filter((o) => !gone.includes(o));
    $("newtext").value = withoutFileLinks($("newtext").value, gone.map((f) => f.id)).text;
    showFiles();
  }

  /** Its files terminumd let go leave the draft shown, and the window names them; Create keeps the rest (AC-106).
   *  Whether any went. */
  async function prune() {
    const key = draftKey(), gone = await goneFiles(files.map((f) => f.id));
    const lost = files.filter((f) => gone.includes(f.id));
    if (!lost.length || key !== draftKey() || !box.open) return false;
    forget(lost);
    keep();
    error(goneSaid(lost.map((f) => f.name)));
    return true;
  }

  function insert(text) {
    const t = $("newtext"), at = t.selectionStart ?? t.value.length;
    t.value = `${t.value.slice(0, at)}${text}${t.value.slice(t.selectionEnd ?? at)}`;
    t.selectionStart = t.selectionEnd = at + text.length;
    keep();
  }

  /** A file kept for a draft that is not shown: it goes into that draft as stored, linked at its end. */
  function intoStored(key, kept) {
    const d = read(key);
    if (d) write(key, { ...d, files: [...(d.files ?? []), kept], text: withFileLink(d.text ?? "", kept) });
  }

  /** Kept by terminumd at once, linked at the cursor of the draft it was added to; a refusal keeps the window and
   *  says why. None while the task is being made: what is sent is what was shown. */
  async function add(list) {
    if (box.dataset.busy) return error("Wait until the task is made, then add the files.");
    error(null);
    const key = draftKey(), gen = ended.get(key) ?? 0;
    const mine = () => (ended.get(key) ?? 0) === gen;
    uploads.set(key, pending(key) + list.length);
    canCreate();
    for (const f of list) {
      let kept = null;
      try { kept = await upload(f, getMeta().most_bytes); } catch (e) { if (mine() && key === draftKey()) error(e.message); }
      if (!mine()) continue;                         // its draft was sent or discarded meanwhile: the store's sweep takes the file
      uploads.set(key, pending(key) - 1);
      if (kept && key !== draftKey()) intoStored(key, kept);
      else if (kept) { files.push(kept); insert(`${fileMarkdown(kept)}\n`); }
      if (key === draftKey()) { showFiles(); keep(); }
    }
    canCreate();
  }

  const view = writePreview($("newtabs"), $("newtext"), $("newshown"));

  /** Its Details as chosen so far: each change is the draft's, sent with Create. */
  function showAttrs() {
    attrsOpen = $("newattrs").firstElementChild?.open ?? attrsOpen;   // as it shows now, whatever toggle is still on its way
    const change = (next) => { attrs = next; keep(); showAttrs(); return true; };
    const without = (list, id) => (attrs[list] ?? []).filter((x) => x.id !== id);
    $("newattrs").replaceChildren(detailsPane({
      v: attrs, project: () => $("newproj").value, open: attrsOpen, onToggle: (o) => { attrsOpen = o; }, typed: false,
      set: async (field, value) => change({ ...attrs, [field]: value }),
      link: async (list, id, reason, t) => {
        const was = (attrs[list] ?? []).find((x) => x.id === id);
        return change({ ...attrs, [list]: was ? attrs[list].map((x) => (x.id === id ? { ...x, reason } : x)) : [...(attrs[list] ?? []), { id, reason, title: t?.title, status: t?.status }] });
      },
      unlink: async (list, id) => change({ ...attrs, [list]: without(list, id) }),
    }));
  }

  /** The chosen project's pool: only an explicit choice picks an agent (AC-106); otherwise assignment chooses later.
   *  One at a limit is said so: Run offers its queue (terminum-dispatcher.md AC-169). */
  function showAgents() {
    const meta = getMeta(), project = $("newproj").value, all = agentsOf(meta, project), now = slots();
    const busy = (a) => (now.full.includes(a.id) ? AT_LIMIT : now.full_projects.includes(project) ? `the project is ${AT_LIMIT}` : "");
    fillAgents($("newagent"), all, busy, [chose, ""], !all.length ? "No agents yet" : "Choose when it runs");
  }

  /** `given.parent`: a subtask of that task, in its project (AC-112); `given.textFirst`: the caret at the text's
   *  start, for the human's words above what it was filled with; `given.from`: the report it is filled from (Create
   *  task, terminum-reports.md AC-268), its own draft, which once kept stands as it was instead. */
  function open(given = {}) {
    parent = given.parent ?? null;
    from = given.from ?? null;
    const meta = getMeta(), saved = read(draftKey()) ?? {};
    if (from && (saved.title || saved.text)) given = { ...given, title: undefined, text: undefined };
    $("newhead").textContent = parent ? `New subtask of ${parent}` : "New task";
    $("newproj").disabled = !!parent;
    const filter = getFilter().project;   // a draft with nothing typed says nothing of where it goes
    const project = given.project ?? (saved.title || saved.text ? saved.project : null) ?? onlyProject(filter, meta);
    fillSelect($("newproj"), projectOptions(meta, project), project);
    chose = "";
    showAgents();
    fillSelect($("newsession"), sessionOptions(meta), given.session ?? saved.session ?? "");
    $("newsev").value = saved.severity ?? "P2";
    fillSelect($("newowner"), meta.users.map((u) => [u.id, u.name]), saved.owner ?? "human");
    $("newtitle").value = given.title ?? saved.title ?? "";
    $("newtext").value = given.text ? `${saved.text ? `${saved.text}\n\n` : ""}${given.text}` : saved.text ?? "";
    const { type, ...kept } = saved.attrs ?? {};   // a draft kept before Type stood beside Severity held it here
    attrs = kept;
    $("newtype").value = saved.type ?? type ?? "";
    $("newattrs").replaceChildren();
    attrsOpen = false;
    showAttrs();
    files = saved.files ?? [];
    showFiles();
    canCreate();
    view(false);
    unchosen = !project;
    error(unchosen ? "Choose the project to make it in." : null);
    box.showModal();
    const text = $("newtext");
    if (given.textFirst) { text.focus(); text.setSelectionRange(0, 0); text.scrollTop = 0; } else $("newtitle").focus();
    prune();
  }

  /** Made once: while terminumd answers, a second press, Enter or ⌘Enter sends nothing, Esc waits and the text
   *  stands still (AC-165); kept, that draft ends; refused, it stays as it was, saying why. */
  const send = oneAtATime(box, async (run) => {
    const d = draft(), agent = $("newagent").value;
    try {
      const lists = Object.fromEntries(LISTS.map(([l]) => [l, (d.attrs[l] ?? []).map(({ id, reason }) => ({ id, reason }))]));
      const made = await api("/api/tasks", { method: "POST", body: { title: d.title, text: d.text, project: d.project, severity: d.severity, owner: d.owner || undefined, agent: agent || undefined, session: d.session || undefined, parent: parent ?? undefined, files: d.files.map((f) => f.id),
        type: d.type || undefined, external_link: d.attrs.external_link || undefined, target: d.attrs.target || undefined, ...lists } });
      end();
      box.close();
      if (run) onRun(made, agent); else onMade(made);
    } catch (e) { await sayRefused(e, prune, error); $("newtitle").focus(); }   // a file let go meanwhile: named
  });
  function create(run = false) {
    if ($("newcreate").disabled) return;           // a file on its way, or the task being made
    error(null);
    return send(run);
  }

  typeSelect($("newtype"));
  $("newcreate").addEventListener("click", () => create());
  $("newrun").addEventListener("click", () => create(true));
  // Enter in the title is Create; what is typed never goes by a slip: Discard asks
  box.querySelector("form").addEventListener("submit", (e) => { e.preventDefault(); create(); });
  // Details' fields make the form one of several fields: a browser then submits nothing on Enter, so the title says it
  $("newtitle").addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); create(); } });
  onSend($("newtext"), () => create());
  $("newdiscard").addEventListener("click", async () => {
    const typed = $("newtitle").value.trim() || $("newtext").value.trim() || files.length;
    if (typed && !await askConfirm("Discard this task? What you typed and its files go.", "Discard")) return;
    end();
    box.close();
  });
  $("newclose").addEventListener("click", () => { keep(); box.close(); });
  box.addEventListener("cancel", keep);
  box.querySelector("form").addEventListener("input", keep);
  $("newproj").addEventListener("change", () => { if (unchosen && $("newproj").value) { unchosen = false; error(null); } showAgents(); });
  $("newagent").addEventListener("change", () => { chose = $("newagent").value; });
  $("newadd").addEventListener("click", () => $("newpick").click());
  $("newpick").addEventListener("change", (e) => { add([...e.target.files]); e.target.value = ""; });
  onFiles($("newtext"), box, add, (on) => $("newtext").classList.toggle("dropping", on));

  /** The pickers follow the projects and sessions while the window is open; a chosen one gone is said. */
  function refresh() {
    if (!box.open) return;
    const meta = getMeta(), projects = projectOptions(meta, $("newproj").value), sessions = sessionOptions(meta), now = JSON.stringify([projects, sessions]);
    showAgents();
    if (now === offered) return;
    offered = now;
    const project = $("newproj").value, session = $("newsession").value;
    fillSelect($("newproj"), projects, project);
    fillSelect($("newsession"), sessions, session);
    if ($("newproj").value !== project) error("The project you chose is gone: choose another.");
    else if ($("newsession").value !== session) error("The session you chose is gone: choose another.");
    keep();
  }

  addEventListener(NEW_TASK_EVENT, (e) => open(e.detail));
  return { open, refresh, add };
}
