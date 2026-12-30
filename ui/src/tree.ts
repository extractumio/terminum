// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Virtual file tree. Folders are paged from the backend (500 rows per page), so a
// folder with 500,000 entries costs one scrollbar and ~40 DOM rows. Expanded folders
// are spliced into their parent by index (row arithmetic in tree-rows.ts, row HTML in
// tree-render.ts, "expand all" in tree-expand.ts, paging in tree-load.ts, clicks and keys
// in tree-input.ts, which use the members not marked private here).

import { basename, dirname, isDirKind, isUnder, join, rebase, type Sort } from "./api";
import { rowHtml, type RowView } from "./tree-render";
import { PAGE, cachedRows, indexOf, rowAt, rowsOf, type DirNode, type RowDesc, type RowsHost } from "./tree-rows";
import { expandAll, summary } from "./tree-expand";
import { InlineEdit, type EditMode } from "./tree-edit";
import { folderAt, Pager } from "./tree-load";
import { TreeCursor, TreeInput } from "./tree-input";

export type { EditMode } from "./tree-edit";

const OVERSCAN = 12;
const HOLD = 200;   // ms the last tree stays drawn for one being read

export interface TreeCallbacks {
  open(path: string): void;                              // file activated
  openWindow(path: string): void;                        // ⌘-click: file in the viewer window
  changed(): void;                                       // expanded/selected changed → persist
  context(path: string | null, isDir: boolean, ev: MouseEvent): void;
  commit(mode: EditMode, dir: string, name: string, path?: string): Promise<string | null>;
  notify(message: string): void;                         // e.g. what "expand all" did
}

/** The members without `private` that are not the Panel's API (cursor, anchor, epoch,
 *  picks, pick, rows, pager, el, cb, load, expand, collapse, descAt, scrollIntoView,
 *  expandAllFrom) are @internal: shared with TreeInput (tree-input.ts) and Pager (tree-load.ts)
 *  only. Moving the selection state into TreeInput would close them again (Noticed, not fixed). */
export class Tree extends TreeCursor {
  root: DirNode | null = null;
  private nodes = new Map<string, DirNode>();
  expanded = new Set<string>();
  selected = new Set<string>();
  showHidden = true;
  sort: Sort = "name";
  private filter = "";
  rowH = 22;
  private version = 0;               // bumps whenever rows moved; invalidates memos, and a paged range finds its rows again
  private renderQueued = false;
  epoch = 0;                 // bumps on re-root; stale async results are dropped
  private expandRun = 0;             // bumps on expand all and any collapse; cancels a running one
  private rooting: Promise<void> | null = null;   // the newest setRoot still restoring
  /** Open folders that cannot yet be placed in their parent's listing. */
  private pendingOpen = new Set<string>();
  private restoringScroll?: number;
  private rooted: (() => void)[] = [];           // reveals waiting for it
  picks = 0;                 // bumps on each newer selection (pick); an older reveal or paged range yields to it
  private held = 0;                  // a timer while the last tree's rows stay drawn for the one being read (hold)
  private spacer = document.createElement("div");
  private layer = document.createElement("div");
  private edit: InlineEdit;
  pager: Pager;
  /** The tree's state as the row arithmetic reads it. */
  rows: RowsHost = ((t: Tree) => ({
    get version() { return t.version; },
    get filter() { return t.filter; },
    get root() { return t.root; },
    nodes: t.nodes,
    creatingIn: (p: string) => t.edit.creatingIn(p),
    load: (n: DirNode, page: number) => void t.load(n, page),
  }))(this);

  constructor(readonly el: HTMLElement, readonly cb: TreeCallbacks) {
    super();
    this.spacer.className = "spacer";
    this.layer.className = "rows";
    const t = this;
    this.pager = new Pager({
      get epoch() { return t.epoch; },
      query: (extra) => this.query(extra),
      collapse: (p) => this.collapse(p, false, false),
      defer: (p) => this.detach(p, true),
      resume: (n) => { if (this.pendingOpen.size) void this.reopener()(n.path); },
      moved: () => this.moved(),
      filled: (n, page) => this.filled(n, page),
      queue: () => this.queue(),
    });
    this.edit = new InlineEdit({ commit: cb.commit, rerender: () => this.touch(), done: () => el.focus() });
    el.append(this.spacer, this.layer, this.edit.el);
    el.addEventListener("scroll", () => this.queue());
    new ResizeObserver(() => this.themeChanged()).observe(el);
    const input = new TreeInput(this);
    el.addEventListener("click", (e) => input.onClick(e));
    el.addEventListener("contextmenu", (e) => input.onContext(e));
    el.addEventListener("keydown", (e) => input.onKey(e));
  }

  // ── public API ──────────────────────────────────────────────────────────────

  /** Show `root`, restoring `expanded`, `selected` and the scroll position. */
  async setRoot(root: string, expanded: string[], selected: string[], scroll = 0) {
    this.pendingOpen = new Set(expanded.filter((p) => p !== root && isUnder(p, root)));
    this.restoringScroll = scroll;
    const run = this.rooting = this.restore(root, selected, scroll);
    try { await run; } finally {
      if (this.rooting === run) {
        this.rooting = null;
        if (!this.root?.error) this.restoringScroll = undefined;
        for (const go of this.rooted.splice(0)) go();
      }
    }
  }

  /** The root could not be read: reveals waiting for one end, never shown by a later load. */
  noRoot() { if (!this.rooting) for (const go of this.rooted.splice(0)) go(); }

  private async restore(root: string, selected: string[], scroll: number) {
    this.epoch++;
    this.refreshing?.clear();
    this.edit.cancel();
    this.nodes.clear();
    this.expanded = new Set();
    this.selected = new Set(selected);
    this.point(-1);
    this.root = this.node(root);
    const epoch = this.epoch, picks = this.picks, show = this.hold();
    await this.readFolders([this.root], false);
    if (epoch !== this.epoch) return;
    show();
    this.render();
    if (scroll > 0) this.el.scrollTop = scroll;
    if (selected[0]) await this.reveal(selected[0], false, picks, scroll > 0);
    this.queue();
  }

  /** Retry only the branches whose parent we read. A lookup failing during this read
   *  waits for the next one, even if a different folder keeps changing. */
  private reopener() {
    const epoch = this.epoch, children = new Map<string, string[]>();
    for (const p of this.pendingOpen) {
      const parent = dirname(p);
      if (!children.has(parent)) children.set(parent, []);
      children.get(parent)!.push(p);
    }
    const reopen = async (parent: string): Promise<void> => {
      if (epoch !== this.epoch || !children.has(parent) || this.nodes.get(parent)?.error) return;
      await Promise.all(children.get(parent)!.map(async (p) => {
        if (!this.pendingOpen.has(p)) return;
        await this.expand(p, false);
        if (this.expanded.has(p)) await reopen(p);
      }));
    };
    return reopen;
  }

  private async readFolders(dirs: DirNode[], force: boolean) {
    const reopen = this.reopener();
    await Promise.all(dirs.map(async (n) => {
      if (force) n.gen = -1;
      await this.load(n, 0, force);
      await reopen(n.path);
    }));
  }

  /** The rows drawn stay while another tree is read, and are swapped for it whole: no empty tree
   *  or "reading…" in between. A slow read shows as it comes after HOLD; with no rows drawn there
   *  is nothing to keep, and it shows as it comes from the start. Returns the swap. */
  private hold() {
    if (!this.held && !this.layer.innerHTML) { this.el.scrollTop = 0; return () => {}; }
    clearTimeout(this.held);
    const show = () => {
      if (this.held !== timer) return;      // a newer tree holds the rows, or this one showed already
      clearTimeout(timer);
      this.held = 0;
      this.layer.style.pointerEvents = "";
      this.el.scrollTop = 0;
      this.queue();                         // the timer's path: restore draws by itself at its end
    };
    this.layer.style.pointerEvents = "none";   // the rows left are not the tree's: a click on one would pick a path of the folder left
    const timer = this.held = setTimeout(show, HOLD);
    return show;
  }

  setFilter(filter: string) { this.filter = filter.trim(); this.reload(); }

  setShowHidden(show: boolean) {
    this.showHidden = show;
    if (!show) for (const p of this.selected) if (this.isHiddenPath(p)) this.selected.delete(p);
    this.reload();
  }

  setSort(sort: Sort) { this.sort = sort; this.reload(); }

  /** Re-read everything (keeps expanded, selection and scroll). */
  reload() {
    if (this.root) void this.setRoot(this.root.path, this.open, [...this.selected], this.scroll);
  }

  /** Folders changed on disk or through a panel: re-read the ones we show. The next
   *  response replaces their pages (gen -1) and re-locates expanded children. */
  async refreshDirs(dirs: string[]) {
    const read = this.refresh(dirs);
    const pending = this.refreshing ??= new Map();
    for (const dir of dirs) pending.set(dir, read);
    try { await read; } finally {
      for (const dir of dirs) if (pending.get(dir) === read) pending.delete(dir);
    }
  }

  private async refresh(dirs: string[]) {
    if (this.root?.error && dirs.includes(this.root.path)) {
      return this.setRoot(this.root.path, this.open, [...this.selected], this.scroll);
    }
    const shown = dirs.map((d) => this.nodes.get(d)).filter((n): n is DirNode => !!n?.loaded);
    const selected = this.cursor < 0 ? this.selected.values().next().value : undefined;
    const retry = selected && shown.some((n) => isUnder(selected, n.path) && (n.error || this.pendingOpen.size));
    const epoch = this.epoch, picks = this.picks;
    const alive = () => epoch === this.epoch && picks === this.picks;
    await this.readFolders(shown, true);
    if (!alive()) return;
    // A replacement drops every cached page. A named end beyond page zero
    // needs just its own page, even when the user scrolled away from it.
    for (const p of this.missing()) {
      if (!p) continue;
      const n = this.nodes.get(dirname(p));
      if (!n || !shown.includes(n) || n.paused || n.total <= PAGE) continue;
      await this.rowOf(p);
      if (!alive()) return;
    }
    if (retry && this.cursor < 0) await this.reveal(selected, false, picks, true);
  }

  /** After a rename, carry expanded folders, selection and cached nodes to the new path. */
  renamed(from: string, to: string) {
    const renamed = (paths: Set<string>) => new Set([...paths].map((p) => rebase(p, from, to)));
    this.pendingOpen = renamed(this.pendingOpen);
    this.expanded = renamed(this.expanded);
    this.selected = renamed(this.selected);
    this.rebaseEnds(from, to);
    const parent = this.nodes.get(dirname(from));
    const c = parent?.children.get(basename(from));
    if (parent && c) {
      parent.children.delete(basename(from));
      for (const k of [...this.nodes.keys()]) if (isUnder(k, from)) this.nodes.delete(k); // reloads lazily
      const node = this.node(to);
      parent.children.set(basename(to), { idx: c.idx, node });
      void this.load(node, 0);
    }
    this.touch();
  }

  /** Expand every folder below `start` (the root by default), bounded (AC-31). Returns
   *  what was done, or null when cancelled by a re-root, a collapse or another expand. */
  async expandAll(start = this.root?.path): Promise<string | null> {
    if (!this.root || !start) return null;
    const run = ++this.expandRun, epoch = this.epoch, root = this.root.path;
    const alive = () => run === this.expandRun && epoch === this.epoch;
    const wasOpen = new Set(this.expanded);           // the user's open folders stay open
    const r = await expandAll(start, root, {
      alive,
      expand: async (p) => {
        if (p !== root && !this.expanded.has(p)) await this.expand(p, false);
        const n = this.nodes.get(p);
        return alive() && n?.loaded && !n.error && (p === root || this.expanded.has(p)) ? { total: n.total, rows: n.pages.get(0) ?? [] } : null;
      },
      collapse: (p) => { if (!wasOpen.has(p)) this.collapse(p, false, false); },
    });
    if (r.cancelled) return null;
    this.cb.changed();
    return summary(r);
  }

  expandAllFrom(p: string) { void this.expandAll(p).then((m) => { if (m) this.cb.notify(m); }); }

  collapseAll() {
    this.expandRun++;
    this.expanded.clear();
    this.pendingOpen.clear();
    // every cached folder forgets its open children, or re-opening one shows them again
    for (const n of this.nodes.values()) { n.children.clear(); n.sorted = undefined; }
    if (this.edit.edit) this.edit.cancel();
    this.cb.changed();
    this.touch();
  }

  focus() { this.el.focus(); }
  /** The open folders and the scroll as the pane keeps them: whole, also while they are being brought back. */
  get open(): string[] { return [...this.pendingOpen, ...this.expanded]; }
  get scroll() { return this.restoringScroll ?? this.el.scrollTop; }
  get cursorPath(): string | null { return this.descAt(this.cursor)?.p ?? [...this.selected][0] ?? null; }
  /** May the panel write in folder `dir` (as last reported by the backend). */
  isWritable(dir: string) { return this.nodes.get(dir)?.writable ?? false; }
  /** Folder `dir` was read and is not writable (a folder not read yet: terminumd decides). */
  readOnly(dir: string) { const n = this.nodes.get(dir); return !!n?.loaded && !n.writable; }

  /** The folder files dragged over the tree would upload to (AC-95), its rows marked; null: none. */
  dropAt: string | null = null;
  setDrop(dir: string | null) { if (dir !== this.dropAt) { this.dropAt = dir; this.queue(); } }

  /** Row height follows the theme's font size; read it only when layout may have changed. */
  themeChanged() {
    this.rowH = parseFloat(getComputedStyle(this.el).getPropertyValue("--row")) || 22;
    this.queue();
  }

  /** Target folder for "new file": the selected folder, or the folder of the selected file. */
  targetDir(): string | null {
    if (!this.root) return null;
    const p = this.cursorPath;
    if (!p) return this.root.path;
    const d = this.descAt(this.cursor);
    return (d ? d.isDir : this.nodes.has(p)) ? p : dirname(p);
  }

  async startCreate(dir: string, mode: "file" | "folder") {
    if (!this.root) return;
    if (dir !== this.root.path && !this.expanded.has(dir)) await this.expand(dir);
    // a folder that did not open here (a selection kept from another folder, or under a closed one) has no
    // row for the name's field: it goes in the root, never nowhere
    if (!this.root) return;
    if (dir !== this.root.path && !this.expanded.has(dir)) dir = this.root.path;
    this.edit.start({ mode, dir });
  }

  startRename(path: string) { this.edit.start({ mode: "rename", dir: dirname(path), path }); }

  private moved() { this.version++; this.align(); }
  private touch() { this.moved(); this.queue(); }

  private node(path: string): DirNode {
    let n = this.nodes.get(path);
    if (!n) {
      n = { path, loaded: false, writable: false, total: 0, gen: 0, pages: new Map(), pending: new Set(), children: new Map() };
      this.nodes.set(path, n);
    }
    return n;
  }

  private query(extra: Record<string, string | number | boolean | undefined>) {
    return { hidden: this.showHidden, filter: this.filter || undefined, sort: this.sort === "name" ? undefined : this.sort, limit: PAGE, ...extra };
  }

  load(n: DirNode, page: number, force = false) { return this.pager.load(n, page, force); }
  private locate(n: DirNode, name: string) { return this.pager.locate(n, name); }

  async expand(path: string, persist = true) {
    if (!this.root || !path.startsWith(this.root.path)) return;
    const parent = this.nodes.get(dirname(path));
    if (!parent || (!this.expanded.has(parent.path) && parent !== this.root)) return;
    const epoch = this.epoch, run = this.expandRun;
    const idx = await this.locate(parent, basename(path));
    if (epoch !== this.epoch || run !== this.expandRun || (parent !== this.root && !this.expanded.has(parent.path))) return;
    if (idx === undefined) return;
    if (idx === null || !folderAt(parent, idx)) {
      if (this.pendingOpen.has(path)) this.collapse(path, false, false);
      return;
    }
    this.pendingOpen.delete(path);
    const node = this.node(path);
    parent.children.set(basename(path), { idx, node });
    parent.sorted = undefined;
    this.expanded.add(path);
    this.touch();
    await this.load(node, 0);
    if (persist) this.cb.changed();
  }

  collapse(path: string, persist = true, cancelExpand = true) {
    if (cancelExpand) this.expandRun++;
    for (const p of this.pendingOpen) if (isUnder(p, path)) this.pendingOpen.delete(p);
    this.detach(path, false);
    if (persist) this.cb.changed();
  }

  private detach(path: string, keep: boolean) {
    for (const p of this.expanded) {
      if (!isUnder(p, path)) continue;
      this.expanded.delete(p);
      if (keep) this.pendingOpen.add(p);
      const parent = this.nodes.get(dirname(p));
      if (parent) { parent.children.delete(basename(p)); parent.sorted = undefined; }
    }
    if (this.edit.edit && isUnder(this.edit.edit.dir, path)) this.edit.cancel();
    this.touch();
  }

  toggle(path: string) {
    if (this.expanded.has(path)) this.collapse(path); else void this.expand(path);
  }

  /** A newer selection (a click or key, Reveal in tree, a new or renamed item, a pane's selection):
   *  a paged range and an older reveal yield to it. Returns its token for reveal. */
  pick() { return ++this.picks; }

  /** The cursor onto `path`, scrolled into sight; `open`: its folders expand first, and it when a folder (Reveal in tree).
   *  False when it is not under the root or not found; null, the cursor untouched, when the tree was
   *  re-rooted or the user picked a newer selection than `picks` meanwhile (expanding and refreshing
   *  folders do not count). With `open` it first waits for a root being shown or restored: the page
   *  may ask as soon as the panel has loaded. */
  async reveal(path: string, open = false, picks = this.picks, keepScroll = false): Promise<boolean | null> {
    if (open && (!this.root || this.rooting)) await new Promise<void>((go) => this.rooted.push(go));
    // no root came (noRoot): whoever failed to read it said so; the root itself has no row: it shows as it is
    if (open && (!this.root || path === this.root.path)) return null;
    const epoch = this.epoch, root = this.root?.path;
    const alive = () => epoch === this.epoch && picks === this.picks;
    if (open && root && isUnder(path, root) && path !== root) {
      const chain: string[] = [];
      for (let d = dirname(path); d !== root && isUnder(d, root); d = dirname(d)) chain.unshift(d);
      for (const d of chain) if (!this.expanded.has(d) && alive()) await this.expand(d);
    }
    const at = alive() ? await this.rowOf(path) : -1;
    if (!alive()) return null;
    if (at < 0) return false;
    this.point(at, path);
    if (open && this.descAt(at)?.isDir && !this.expanded.has(path)) void this.expand(path);   // a folder: what is in it shows
    if (!keepScroll) this.scrollIntoView(at);
    this.queue();
    return true;
  }

  /** Row `p`'s index once the reads under way are in (its page read when none holds it); -1 when it is not shown,
   *  also when a folder it is in, at any depth, cannot be read. */
  async rowOf(p: string): Promise<number> {
    const parent = this.nodes.get(dirname(p)), idx = parent ? await this.locate(parent, basename(p)) : null;
    const at = parent && idx != null ? indexOf(parent, idx, this.rows) : -1;
    return this.descAt(at)?.p === p ? at : -1;
  }

  /** Row `p`'s index now, -1 when no page read holds it: the rows drawn can be behind (a name's field just
   *  closed, a folder re-read, their next draw still to come), and so the index a drawn row carries. */
  indexNow(p: string, hint = -1): number {
    const rows = cachedRows(this.rows);
    if (this.descAt(hint, rows)?.p === p) return hint;
    const parent = this.nodes.get(dirname(p)), idx = parent ? this.pager.cached(parent, basename(p)) : null;
    const at = parent && idx != null ? indexOf(parent, idx, this.rows) : -1;
    return this.descAt(at, rows)?.p === p ? at : -1;
  }

  scrollIntoView(i: number) {
    const top = i * this.rowH, h = this.el.clientHeight;
    if (top < this.el.scrollTop) this.el.scrollTop = top;
    else if (top + this.rowH > this.el.scrollTop + h) this.el.scrollTop = top + this.rowH - h;
  }

  // ── rendering ───────────────────────────────────────────────────────────────

  queue() {
    if (this.renderQueued) return;
    this.renderQueued = true;
    requestAnimationFrame(() => { this.renderQueued = false; this.render(); });
  }

  private render() {
    if (!this.root) { this.layer.innerHTML = ""; return; }
    if (this.held) return;
    const total = rowsOf(this.root, this.rows);
    this.spacer.style.height = `${total * this.rowH}px`;
    const first = Math.max(0, Math.floor(this.el.scrollTop / this.rowH) - OVERSCAN);
    const last = Math.min(total, Math.ceil((this.el.scrollTop + this.el.clientHeight) / this.rowH) + OVERSCAN);
    const html: string[] = [];
    let editRow = -1, editDepth = 0;
    for (let i = first; i < last; i++) {
      const d = rowAt(this.root, i, 0, this.rows);
      if (d.kind === "edit" || (d.kind === "entry" && d.row && this.edit.renaming(join(d.dir.path, d.row.n)))) {
        editRow = i; editDepth = d.depth;
      }
      html.push(this.rowHtml(d, i));
    }
    this.layer.style.transform = `translateY(${first * this.rowH}px)`;
    this.layer.innerHTML = html.join("");
    this.edit.place(editRow, editDepth, this.rowH);
  }

  private rowHtml(d: RowDesc, i: number): string {
    const view: RowView = d.kind === "entry" ? { kind: "entry", dir: d.dir.path, depth: d.depth, row: d.row }
      : d.kind === "note" ? d
      : { kind: "edit", depth: d.depth, folder: this.edit.edit?.mode === "folder", name: this.edit.value };
    return rowHtml(view, i, { expanded: this.expanded, selected: this.selected, cursor: this.cursor, filter: this.filter, renaming: (p) => this.edit.renaming(p), drop: this.dropAt });
  }

  private isHiddenPath(p: string) {
    return this.root ? p.slice(this.root.path.length).split("/").some((s) => s.startsWith(".")) : false;
  }

  descAt(i: number, rows = this.rows) {
    if (!this.root || i < 0) return null;
    const d = rowAt(this.root, i, 0, rows);
    return d.kind === "entry" && d.row ? { d, p: join(d.dir.path, d.row.n), isDir: isDirKind(d.row.k) } : null;
  }

}
