// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Files panel: pinned to the pane the page names in its URL (key, cwd, host; AS-51), shows
// its folder as a virtual tree, opens files in tabs, edits and saves them, and keeps a
// workspace per pane in terminumd. `?view=<path>&host=` is the page's View: tabs only.

import "./style.css";
import {
  api, apiOrToast, ApiError, basename, CLIENT, content, copyText, DEFAULT_PREFS, dirname, isPane, isRevision, isUnder,
  proofRefusal, PROXIED, scope, setScope, shownOf, SORTS, toast,
  type FsChange, type Pane, type Prefs, type TermState,
} from "./api";
import { filesAvailable, renderOffer } from "./host-offer";
import { contextMenu } from "./context-menu";
import { acceptFromPage, emptiedOutside, escapedOutside, openOutside, PIN, PIN_CWD, PIN_HOST, pinKey, revealOutside } from "./embed";
import { Browse } from "./browse";
import { applyTheme } from "./theme";
import { redrawDiagrams } from "./mermaid";
import { initSplitter } from "./splitter";
import { Tree, type EditMode } from "./tree";
import { bindDrag, bindHold } from "./tree-drag";
import { bindDrop } from "./tree-drop";
import { Viewer } from "./viewer";
import { PathBar } from "./viewer-path";
import { Stream } from "./stream";
import { Upgrade } from "./upgrade";
import { commitPath, trashPaths } from "./file-actions";
import { refreshScope } from "./panel-refresh";
import { PaneFolder } from "./pane-folder";
import { PrefsSaver } from "./prefs-save";

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;

/** A viewer (the page's View) shows only tabs: `?view=<path>&host=`. */
const params = new URLSearchParams(location.search);
const VIEW = params.get("view");
/** The pane shown: its mode badge and, for a host's pane, the host as the title. */
let term: TermState = { version: -1, bridge: false, mode: PIN_HOST ? "remote" : "tmux", title: PIN_HOST ?? "" };
let updateNote = "";                  // an upgrade waits for unsaved work (AC-16)
let key: string | null = null;        // the panel's workspace key of the pane shown: web:[host, pane key]
let ws: Pane | null = null;           // its workspace as last read or written
let browsing = "";                    // the folder the user chose to show instead of the pane's (AC-275)
let workspaceRun = 0;                // orders reads and accepted write replies, even after a revision reset
let prefs: Prefs = { ...DEFAULT_PREFS };
let saveTimer = 0;
let filterTimer = 0;

/** Say what is wrong instead of an endless "connecting…". */
function notice(title: string, text: string) {
  const el = $("notice");
  el.classList.toggle("on", !!title);
  el.innerHTML = "";
  if (title) el.append(Object.assign(document.createElement("b"), { textContent: title }), text);
  $("title").textContent = title || term.title || "";
}

/** The sign-in was refused, or terminumd did not prove it knows it. `retrying`: the stream
 *  keeps asking for a proof (no secret goes out), so the panel comes back by itself if
 *  terminumd does. */
function authFailed(why: string, retrying = false) {
  if (!retrying) stream.close();
  $("dot").className = "dot off";
  notice("Not signed in", `${why}. Reload the page once terminum is signed in again (run terminum open on the Mac).`);
}

// ── workspace sync ───────────────────────────────────────────────────────────

function snapshot(): Pane | null {
  if (!ws) return null;
  return {
    ...ws,
    root: browsing ? ws.root : tree.root?.path ?? ws.root,
    browse: browsing,
    expanded: tree.open,
    selected: [...tree.selected],
    scroll: Math.round(tree.scroll),
    tabs: viewer.tabs.map((t) => ({ ...t })),
    active_tab: viewer.active,
  };
}

function scheduleSave() {
  clearTimeout(saveTimer);
  saveTimer = window.setTimeout(() => void saveNow(), 300);
}

/** The pane and content of a PUT without a valid answer: it may have landed. */
let ambiguous: { key: string; content: string } | null = null;

/** A failed save says so once until that kind of save works again: saves follow every scroll and
 *  expand, and a stopped terminumd would stack a toast for each over its banner. */
const warned = new Set<string>();
function failed(kind: string, text: string) {
  if (!warned.has(kind)) toast(text);
  warned.add(kind);
}

/** One workspace PUT at a time, each taking the snapshot when it starts: terminumd gets this
 *  panel's writes in order, and `ambiguous` always belongs to the PUT that is current. */
let saving: Promise<void> = Promise.resolve();
function saveNow(): Promise<void> {
  clearTimeout(saveTimer);
  saving = saving.then(saveOnce, saveOnce);
  return saving;
}

/** terminumd has this panel's state (nothing to send, or the last write took it). */
const inSync = (snap = snapshot()) => !snap || !key || content(snap) === content(ws!);

async function saveOnce() {
  const snap = snapshot(), k = key;
  if (!snap || !k || inSync(snap)) return;
  const previous = ws, run = workspaceRun;
  const current = () => key === k && ws === previous && run === workspaceRun;
  try {
    const r = await api<{ rev: number }>("PUT", "/api/workspace", { query: { key: k }, body: snap, is: isRevision });
    ambiguous = null;
    warned.delete("workspace");
    if (current()) { workspaceRun++; ws = { ...snap, rev: r.rev }; }
  } catch (e) {
    if (e instanceof ApiError && e.code === "stale_rev") {
      if (!current()) return;   // a newer read (a cd) already brings terminumd's version: nothing failed
      workspaceRun++;
      const theirs = e.body.current as Pane;
      // our own earlier write landed although its answer was lost: keep what changed since, on its rev
      if (ambiguous?.key === k && content(theirs) === ambiguous.content) { ambiguous = null; ws = theirs; scheduleSave(); return; }
      ambiguous = null;
      // another page showing this pane, or a cd, won the race: take the server's version
      await applyWorkspace(theirs);
      return;
    }
    // fail loud; the snapshot stays unsaved (ws unchanged): the next change or reconnect retries
    if (!(e instanceof ApiError) || e.code === "network" || e.code === "foreign") ambiguous = { key: k, content: content(snap) };
    failed("workspace", `Panel state not saved: ${(e as Error).message}`);
  }
}

async function loadWorkspace(k: string) {
  const run = ++workspaceRun;
  // a pinned panel names its pane's folder once: a later reconnect must not undo a newer cd
  let pane: Pane;
  try {
    pane = await folder.read((cwd) => api<Pane>("GET", "/api/workspace", { query: { key: k, cwd: cwd ?? undefined }, is: isPane }));
  } catch (e) {
    // a terminumd gone or unproven is the stream's notice, and its next open loads it again
    // (a load the stream's last open started met a program on the port: AC 09)
    if (!(e instanceof ApiError) || !["unproven", "signed_out", "network"].includes(e.code)) failed("workspace", `Panel state not read: ${(e as Error).message}`);
    return tree.noRoot();
  }
  if (key !== k || run !== workspaceRun) return;
  // a reconnect, and nobody changed it: what the user picked while it was read stands, and is saved
  if (ws && tree.root?.path === shownOf(pane) && content(pane) === content(ws)) { ws.rev = pane.rev; return scheduleSave(); }
  await applyWorkspace(pane);
}

const folder = new PaneFolder(PIN_CWD, () => (key ? loadWorkspace(key) : null));

async function applyWorkspace(pane: Pane) {
  const sameTree = ws && shownOf(ws) === shownOf(pane) && tree.root?.path === shownOf(pane) &&
    JSON.stringify(tree.open.sort()) === JSON.stringify([...pane.expanded].sort()) &&
    JSON.stringify([...tree.selected]) === JSON.stringify(pane.selected) && Math.round(tree.scroll) === pane.scroll;
  ws = pane; // restoring it below is then a no-op for saveNow
  browsing = pane.browse;
  // before the tree: it scrolls in the height the tabs leave it
  if (JSON.stringify(viewer.tabs) !== JSON.stringify(pane.tabs) || viewer.active !== pane.active_tab) viewer.setTabs(pane.tabs, pane.active_tab);
  if (!sameTree) await tree.setRoot(shownOf(pane), pane.expanded, pane.selected, pane.scroll);
  viewer.refreshTools();
  renderHeader(term);
}

// ── terminal state ───────────────────────────────────────────────────────────

function renderHeader(s: TermState) {
  $("dot").className = "dot" + (!s.bridge ? " off" : s.stale ? " stale" : "");
  $("dot").title = !s.bridge ? "terminumd not connected" : s.stale ? "folder unavailable" : browsing ? "showing a chosen folder, not the pane's" : "following the shown pane";
  $("mode").textContent = s.mode ?? "—";
  $("mode").className = "badge" + (s.mode === "remote" ? " warn" : "");
  $("title").textContent = s.remote?.name ?? s.title ?? "";
  const cwd = ws ? browsing || ws.root : s.cwd ?? "";
  browse.render(!!browsing);
  const home = scope ? undefined : cwd.match(/^\/Users\/[^/]+/)?.[0];
  const head = (scope ? `${s.remote?.name ?? scope}:` : "") + (cwd === "/" ? "" : dirname(cwd).replace(/\/?$/, "/"));
  const b = Object.assign(document.createElement("b"), { textContent: basename(cwd) });
  const bdi = document.createElement("bdi");
  bdi.append(home ? head.replace(home, "~") : head, b);
  $("crumbs").replaceChildren(bdi);
  $("crumbs").title = cwd;
  $("note").textContent = [updateNote, s.stale && "⏸ cwd unavailable — showing last known"].filter(Boolean).join(" · ");
  $("foot").textContent = s.note ?? "";
}

/** terminumd could not write the panels' state to disk (AC-71): said in the banner until a
 *  write works again (it tries again by itself); what was accepted stays while it runs. */
const UNSAVED = "Panel state not saved to disk";
function showUnsaved(error: string | null | undefined) {
  if (error) notice(UNSAVED, ` ${error}. terminum tries again; tabs and folders are kept until it restarts.`);
  else if ($("notice").textContent?.startsWith(UNSAVED)) notice("", "");
}

/** terminumd's state (its build, AC-16) from the socket's first frame. */
function onState(s: TermState) {
  showUnsaved(s.unsaved);
  upgrade.build(s.build);
  term = { ...term, bridge: true };
  if (!VIEW) renderHeader(term);
  // terminumd is back: send what a failed save left behind
  void saveNow();
  if (prefsSaver.unsaved) prefsSaver.save();
}

/** A host's pane: its files offer (AC 83), read when the panel connects and whenever terminumd
 *  says it changed (`host`); a host that came up (enabled, reconnected) is listed again. */
let hostRead = 0;
async function refreshHost() {
  if (!PIN_HOST || VIEW) return;
  const read = ++hostRead;
  const s = await api<TermState>("GET", "/api/state", { query: { host: PIN_HOST }, host: null }).catch(() => null);
  const was = term.remote;
  if (s?.remote && read === hostRead) {
    term = { ...term, remote: s.remote };
    renderOffer($("offer"), s.remote);
    renderHeader(term);
    if (was && !filesAvailable(was) && filesAvailable(s.remote)) refreshScope(scope, scope, tree, viewer);
  }
}

function onFsChange(c: FsChange) {
  if ((c.host ?? null) !== scope) return; // another host's files (AC-37)
  for (const { from, to } of c.moved) { tree.renamed(from, to); viewer.renamed(from, to); }
  void tree.refreshDirs(c.dirs);
  viewer.diskChanged(c.files);
}

let lastUnproven = false;
// a View waiting hidden for its session (the page's fb-park) listens to nothing until shown again
let parked = false;
function connectStream() { if (!parked) void stream.connect(); }
function park(on: boolean) {
  if (on === parked) return;
  parked = on;
  if (on) stream.close();
  else connectStream();
}
/** The event stream's handlers; it opens after terminumd proved itself (stream.ts, AC 09). */
const stream = new Stream({
  on: {
    state: (s) => onState(s),
    // our own writes, and a folder our own read named, echo back with by === CLIENT
    workspace: ({ key: k, rev, by }) => { if (k === key && by !== CLIENT && (!ws || rev > ws.rev)) void loadWorkspace(k); },
    "fs-change": onFsChange,
    "view-error": toast,
    rescan: ({ host }) => refreshScope(host ?? null, scope, tree, viewer),
    host: ({ host }) => { if (host === PIN_HOST) void refreshHost(); },
    unsaved: ({ error }) => showUnsaved(error),
  },
  open() {
    notice("", "");
    const back = upgrade.back();
    if (VIEW) stream.watch(scope, viewer.tabs, viewer.active);
    // A View may already have read its file before the socket opened, including on resume.
    if (back || VIEW) refreshScope(scope, scope, tree, viewer);
    if (VIEW) return;
    void refreshHost();
    if (!PIN) return void ($("empty").textContent = "No pane named: open Files from terminum's page");
    if (!key) { key = pinKey(PIN, PIN_HOST); setScope(PIN_HOST); viewer.setHost(scope); }
    void loadWorkspace(key);
  },
  lost(unproven) {  // say so after the grace period (the latest reason); the stream tries again by itself
    lastUnproven = unproven;
    $("dot").className = "dot wait"; // a restart or an upgrade takes a moment (AC-16)
    upgrade.lost(() => {
      $("dot").className = "dot off";
      if (lastUnproven) authFailed(proofRefusal(), true);
      else notice("terminumd not running", "terminumd is not reachable; retrying. terminum status says why.");
    });
  },
});

// ── file operations ──────────────────────────────────────────────────────────

function commit(mode: EditMode, dir: string, name: string, path?: string): Promise<string | null> {
  const host = scope, paneKey = key;
  return commitPath(mode, dir, name, path, {
    host, current: () => scope === host && key === paneKey, tree, viewer, open: openFile, changed: scheduleSave,
  });
}

/** The pane changed hosts while the user was deciding: the decision was about other files. */
function switchedSince(host: string | null) {
  if (scope === host) return false;
  toast("The panel switched to another pane — nothing changed");
  return true;
}

async function trashSelected() {
  const host = scope, paneKey = key;
  const paths = [...tree.selected];
  if (!paths.length) return;
  if (paths.some((p) => !tree.isWritable(dirname(p)))) return toast("Read-only: outside writable folders");
  const current = () => !switchedSince(host) && key === paneKey;
  const removed = await trashPaths(paths, host, paths.flatMap((p) => viewer.dirtyUnder(p)), current);
  if (!removed || !current()) return;
  viewer.removed(removed);
  for (const p of removed) tree.collapse(p, false);
  tree.selected.clear();
  await tree.refreshDirs([...new Set(paths.map(dirname))]);
  scheduleSave();
}

const copyPaths = (text: string) => copyText(text, text.includes("\n") ? `Copied ${text.split("\n").length} paths` : `Copied ${text}`);

const relative = (p: string) => {
  const root = tree.root?.path ?? "";
  return p === root ? "." : p.startsWith(root + "/") ? p.slice(root.length + 1) : p;
};

/** terminumd quotes paths for the pane's shell and types into the shown pane only (AC-60). */
const terminal = (action: "insert" | "cd", body: object) =>
  key ? apiOrToast("POST", `/api/terminal/${action}`, { body: { ...body, key } }) : toast("No pane shown — nothing typed");

// ── layout ───────────────────────────────────────────────────────────────────

const prefsSaver = new PrefsSaver(() => prefs, (error) => (error ? failed("prefs", error) : warned.delete("prefs")));

function setSplit(r: number) {
  prefs.split = Math.min(0.85, Math.max(0.15, r));
  $("app").style.setProperty("--split", `${prefs.split * 100}%`);
}

// ── wiring ───────────────────────────────────────────────────────────────────

// ⌘-click asks the page for a window of its own (AC-70); without a page around, a tab here
const openWindow = (path: string) => { if (!openOutside(path, scope, true)) viewer.open(path); };
const openFile = (path: string) => { if (!openOutside(path, scope)) viewer.open(path); };

const tree = new Tree($("tree"), {
  open: openFile,
  openWindow,
  changed: scheduleSave,
  context: (p, isDir, ev) => void contextMenu(p, isDir, ev, {
    tree, term: () => term, switchedSince, open: openFile, openWindow, trash: () => void trashSelected(),
    copy: (t) => void copyPaths(t), relative, terminal,
    sort: () => prefs.sort, setSort: (s) => { prefs.sort = s; tree.setSort(s); prefsSaver.save(); },
  }),
  commit,
  notify: toast,
});
// a row dragged onto the page's terminal puts its path at the input; a selected one, the selection's (AC-36)
bindHold($("tree"));
bindDrag($("tree"), (p) => (tree.selected.has(p) ? [p, ...[...tree.selected].filter((q) => q !== p)] : [p]), () => scope);
// files dragged from Finder upload into the folder under the pointer, by the tree's host (AC-95)
bindDrop($("tree"), { root: () => tree.root?.path ?? null, host: () => scope, readOnly: (d) => tree.readOnly(d), mark: (d) => tree.setDrop(d), toast });

/** Open folder… and Back (AC-275): the tree shows the chosen folder from its start, said to
 *  terminumd at once (a cd re-roots the tree, and a debounced save would be refused as stale). */
const browse = new Browse({
  shown: () => tree.root?.path ?? (ws ? shownOf(ws) : ""),
  pane: () => ws?.root ?? "",
  focusTree: () => tree.focus(),
  async go(path) {
    if (!ws) return;
    browsing = path === ws.root ? "" : path ?? "";
    const shown = tree.setRoot(browsing || ws.root, [], [], 0);
    renderHeader(term); void saveNow();
    await shown;
  },
});

const viewer = new Viewer($("tabs"), $("tools"), $("vbody"), {
  changed: () => VIEW ? stream.watch(scope, viewer.tabs, viewer.active) : scheduleSave(),
  layout: (has) => $("app").classList.toggle("has-tabs", has),
  reveal: (p) => { if (!revealOutside(p)) revealInTree(p); },
  canReveal: (p) => { const root = VIEW ? (pageRoot?.host === scope ? pageRoot.path : null) : tree.root?.path; return !!root && isUnder(p, root) && p !== root; },
  active: (p) => pathBar?.show(p),
  emptied: () => { if (VIEW) emptiedOutside(); },
});
let pathBar: PathBar | null = null; // viewer window only
let pageRoot: { path: string; host: string | null } | null = null; // View: the folder the page's Files shows (the page says)
/** Reveal in tree: its folders expand, it is selected, a folder opens; a file outside the tree's folder (the pane's) says so.
 *  A newer selection or root meanwhile wins, silently. */
function revealInTree(p: string) {
  void tree.reveal(p, true, tree.pick()).then((found) => {
    if (found === null) return;
    if (!found) return toast(tree.root && !isUnder(p, tree.root.path) ? `Not in this tree: ${p} is outside ${tree.root.path}` : `Not shown in the tree: ${p} (hidden, filtered out or gone)`);
    tree.selected = new Set([p]);
    tree.queue();
    scheduleSave();
  });
}

// a panel state terminumd lacks (a write pending or refused) holds a reload too: it would be lost
const busy = () => viewer.hasDirty || !inSync() || !!document.querySelector(".modal, .inline-edit.on, dialog[open]");
// The page reloads after an upgrade only while none of its frames is busy (AC-16).
if (PROXIED) (window as unknown as { fbBusy: () => boolean }).fbBusy = busy;
const upgrade = new Upgrade({
  busy,
  beforeReload: () => saveNow(),
  waiting: (text) => {
    if (updateNote) return;
    updateNote = text;
    if (VIEW) toast(text); else renderHeader(term);
  },
});

const filterEl = $<HTMLInputElement>("filter");
filterEl.addEventListener("input", () => {
  clearTimeout(filterTimer);
  filterTimer = window.setTimeout(() => tree.setFilter(filterEl.value), 150);
});
filterEl.addEventListener("keydown", (e) => {
  if (e.key === "Escape") { filterEl.value = ""; tree.setFilter(""); tree.focus(); }
  if (e.key === "ArrowDown" || e.key === "Enter") { e.preventDefault(); tree.focus(); }
});
const newItem = (mode: "file" | "folder") => { const d = tree.targetDir(); if (d) void tree.startCreate(d, mode); };
$("refresh").onclick = () => { tree.reload(); viewer.reloadAll(); };
$("collapse").onclick = () => tree.collapseAll();
$("expand").onclick = () => void tree.expandAll().then((m) => { if (m) toast(m); });
$("new-file").onclick = () => newItem("file");
$("new-folder").onclick = () => newItem("folder");
$("hidden").onclick = () => {
  prefs.hidden = !prefs.hidden;
  $("hidden").classList.toggle("on", !prefs.hidden);
  tree.setShowHidden(prefs.hidden);
  prefsSaver.save();
};
$("maximize").onclick = () => $("app").classList.toggle("max");

// Keyboard. ⌘-shortcuts the browser owns (⌘N, ⌘W, ⌘T) are avoided; ⌥-variants are used
// instead. ⌘S is also bound inside the editor.
document.addEventListener("keydown", (e) => {
  if (document.querySelector("dialog[open]")) return;
  const t = e.target as HTMLElement;
  const inField = t.matches("input, textarea") || !!t.closest(".cm-editor");
  if (e.key === "/" && !inField) { e.preventDefault(); filterEl.focus(); return; }
  // in View an Esc nothing took first (the editor's search panel, a completion list) hides it (AC-70)
  if (e.key === "Escape" && VIEW && !e.defaultPrevented && !t.closest(".cm-panels, .cm-tooltip") && escapedOutside()) { e.preventDefault(); return; }
  // in the tree it hides View too, the keys staying here: the next file is a ↓ and Enter away
  if (e.key === "Escape" && !VIEW && !e.defaultPrevented && t.closest("#tree") && escapedOutside()) return;
  if (e.key === "Escape" && t.closest("#viewer") && !t.closest(".cm-panels")) { tree.focus(); return; }
  if (inField) return;
  const inTree = !!t.closest("#tree");
  if (e.altKey && !e.metaKey && e.code === "KeyN") { e.preventDefault(); newItem(e.shiftKey ? "folder" : "file"); }
  else if (e.metaKey && e.key === "Backspace" && inTree) { e.preventDefault(); void trashSelected(); }
  else if (e.metaKey && e.key === "Enter" && inTree) {
    e.preventDefault();
    const p = tree.cursorPath;
    if (p && tree.targetDir() !== p) openWindow(p); // a file, not a folder
  }
  else if (e.metaKey && e.altKey && e.code === "KeyC" && inTree) {
    e.preventDefault();
    const sel = [...tree.selected];
    void copyPaths((e.shiftKey ? sel.map(relative) : sel).join("\n"));
  }
  else if (e.ctrlKey && e.key === "Tab") { e.preventDefault(); viewer.cycle(e.shiftKey ? -1 : 1); }
  else if (e.altKey && e.code === "KeyW") { e.preventDefault(); viewer.closeActive(); }
  else if (e.metaKey && e.key.toLowerCase() === "s" && viewer.active != null) {
    e.preventDefault();
    void viewer.save(viewer.tabs[viewer.active].path);
  }
});

window.addEventListener("beforeunload", (e) => {
  void saveNow();
  if (viewer.hasDirty) e.preventDefault();
});

function startViewer(path: string) {
  document.documentElement.classList.add("viewer-mode");
  setScope(params.get("host")); // a remote file's viewer (AC 82)
  viewer.setHost(scope);
  pathBar = new PathBar($("pathbar"), copyPaths);
  pathBar.show(path);
  connectStream();
  viewer.open(path, "auto");
}

acceptFromPage({ open: (p) => viewer.open(p), reveal: (p) => folder.settled(() => revealInTree(p)), cwd: (p) => folder.moved(p), root: (path, host) => { pageRoot = path ? { path, host } : null; viewer.refreshTools(); }, theme: (t) => { if (applyTheme(t)) { if (!VIEW) tree.themeChanged(); void redrawDiagrams(); } }, park });
if (!PROXIED) notice("Not served by terminumd", "Open Files from terminum's page.");

(async () => {
  if (VIEW) return startViewer(VIEW);
  initSplitter($("splitter"), () => ({ top: $("tree").getBoundingClientRect().top, bottom: $("app").getBoundingClientRect().bottom }),
    setSplit, () => prefsSaver.save());
  renderHeader(term);
  // this panel starts from the latest layout; changing it later updates the default only
  let denied = "";
  const saved = await api<Partial<Prefs> | null>("GET", "/api/prefs").catch((e: ApiError) => {
    if (e.status === 401) denied = e.code === "bad_session" ? "Signed out: run terminum open" : e.message;
    return null;
  });
  if (denied) return authFailed(denied);
  prefs = { ...DEFAULT_PREFS, ...(saved ?? {}) };
  setSplit(prefs.split);
  tree.showHidden = prefs.hidden;
  if (!SORTS.some((s) => s.id === prefs.sort)) prefs.sort = DEFAULT_PREFS.sort;   // a newer build's, or none
  tree.sort = prefs.sort;
  $("hidden").classList.toggle("on", !prefs.hidden);
  tree.themeChanged();
  connectStream();
})().catch((e) => toast(String(e)));
