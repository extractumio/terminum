// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Pointer and keyboard input of the virtual tree: click, context menu, selection (single,
// toggle, paged ⇧-range) and the cursor keys. It acts on the Tree's state through the
// members the Tree marks as shared with it.

import { PAGE, rowAt, rowsOf, type RowsHost } from "./tree-rows";
import { selectRange } from "./tree-select";
import type { Tree } from "./tree";

const TRIES = 10;    // times a paged range is read while its rows move under it

export class TreeInput {
  constructor(private t: Tree) {}

  /** The row's index in the tree as it is now, not as it was when the row was drawn. */
  private indexOf(row: HTMLElement) {
    const now = this.t.indexNow(row.dataset.p!);
    return now < 0 ? Number(row.dataset.i) : now;
  }

  rowEl(e: Event) { return (e.target as HTMLElement).closest<HTMLElement>(".row[data-p]"); }

  select(p: string, i: number, mode: "one" | "toggle" | "range" = "one") {
    if (mode === "range" && this.t.anchor >= 0) {
      void this.rangeTo(i, true, p);
      return;
    }
    this.t.pick();
    if (mode === "toggle") {
      if (!this.t.selected.delete(p)) this.t.selected.add(p);
      this.t.anchor = i;
    } else {
      this.t.selected = new Set([p]);
      this.t.anchor = i;
    }
    this.t.cursor = i;
    this.t.cb.changed();
    this.t.queue();
  }

  /** Selects row `i`, or with `range` the rows from the anchor to it, reading the pages it lacks; `name` is the row
   *  the user pressed, which may stand elsewhere already. When rows move meanwhile (a file made or gone, a folder
   *  opened) both ends are found again by name and the range is read anew. An end that is gone or now stands past
   *  the other, a folder that cannot be read, rows that never stand still: nothing, never a part or other rows. */
  async rangeTo(i: number, range = true, name?: string) {
    if (!this.t.root) return;
    const picks = this.t.pick(), root = this.t.root, epoch = this.t.epoch;
    const newest = () => epoch === this.t.epoch && picks === this.t.picks;
    const rows = Object.create(this.t.rows) as RowsHost;
    rows.load = () => {}; // selection controls page concurrency; rendering still loads its viewport
    const pathAt = (index: number) => this.t.descAt(index, rows)?.p ?? null, last = () => rowsOf(root, rows) - 1;
    // where row `index` stands now: by its name; on a page not read yet it has none: the last row stays the
    // last one, another keeps its number. -1: it is gone
    const follow = (index: number) => {
      const p = (index === i && name) || pathAt(index), tail = index === last();
      return async () => (p ? this.t.rowOf(p) : tail ? last() : Math.min(index, last()));
    };
    let [a, b] = !range ? [i, i] : this.t.anchor < i ? [this.t.anchor, i] : [i, this.t.anchor];
    const start = follow(a), end = follow(b);
    if (!range) this.t.anchor = i;
    this.t.cursor = i;
    this.t.selected.clear();
    const unread = new Set([...rows.nodes.values()].filter((n) => n.error));   // shown so to the user, who ranges over them
    let version = name && pathAt(i) !== name ? -1 : rows.version, done = false;
    for (let left = TRIES, failed = false; left && !done && !failed; left--) {
      if (range) await this.t.pager.still();
      if (version !== rows.version) {
        version = rows.version;
        a = await start(); b = await end();
        if (version === rows.version && (a < 0 || b < a)) break;
      }
      const selected = new Set<string>();
      done = await selectRange(a, b, async (index) => {
        const d = rowAt(root, index, 0, rows);
        if (d.kind !== "entry") { failed ||= !!d.dir.error && !unread.has(d.dir); return null; }
        if (!d.row) await this.t.load(d.dir, Math.floor(d.idx / PAGE));
        const p = pathAt(index);
        if (!p) version = -1;       // a newer read of the folder dropped the page's answer: read anew
        return p;
      }, () => newest() && !failed && version === rows.version, (p) => selected.add(p));
      if (!newest()) return;
      if (done) this.t.selected = selected;
    }
    if (!newest()) return;
    if (!done) this.t.cb.notify("Nothing selected: the folder changed or could not be read");
    this.t.cb.changed(); this.t.queue();
  }

  onClick(e: MouseEvent) {
    if ((e.target as HTMLElement).closest(".inline-edit")) return;
    const row = this.rowEl(e);
    if (!row) return;
    const p = row.dataset.p!, i = this.indexOf(row), isDir = row.dataset.d === "1";
    if (e.shiftKey) return this.select(p, i, "range");
    if (e.altKey && isDir && (e.target as HTMLElement).closest(".chev")) { // macOS: ⌥-click the disclosure arrow
      this.select(p, i);
      return this.t.expanded.has(p) ? this.t.collapse(p) : this.t.expandAllFrom(p);
    }
    if (e.metaKey && !isDir) { this.select(p, i); return this.t.cb.openWindow(p); }
    if (e.metaKey || e.altKey) return this.select(p, i, "toggle");
    this.select(p, i);
    if (isDir) this.t.toggle(p); else this.t.cb.open(p);
  }

  onContext(e: MouseEvent) {
    e.preventDefault();
    const row = this.rowEl(e);
    if (!row) return this.t.cb.context(null, true, e);
    const p = row.dataset.p!;
    if (!this.t.selected.has(p)) this.select(p, this.indexOf(row));
    this.t.cb.context(p, row.dataset.d === "1", e);
  }

  onKey(e: KeyboardEvent) {
    if (!this.t.root || e.metaKey || e.ctrlKey) return;
    if (e.altKey) {                                       // macOS: ⌥→ / ⌥← on a folder, recursively
      const cur = this.t.descAt(this.t.cursor);
      if (!cur?.isDir || (e.key !== "ArrowRight" && e.key !== "ArrowLeft")) return;
      e.preventDefault();
      return e.key === "ArrowRight" ? this.t.expandAllFrom(cur.p) : this.t.collapse(cur.p);
    }
    const total = rowsOf(this.t.root, this.t.rows);
    const move = (to: number) => {
      to = Math.max(0, Math.min(total - 1, to));
      void this.rangeTo(to, e.shiftKey && this.t.anchor >= 0);
      this.t.cursor = to;
      this.t.scrollIntoView(to);
      this.t.queue();
    };
    const page = Math.max(1, Math.floor(this.t.el.clientHeight / this.t.rowH) - 1);
    const cur = this.t.descAt(this.t.cursor);
    switch (e.key) {
      case "ArrowDown": move(this.t.cursor + 1); break;
      case "ArrowUp": move(this.t.cursor < 0 ? 0 : this.t.cursor - 1); break;
      case "PageDown": move(this.t.cursor + page); break;
      case "PageUp": move(this.t.cursor - page); break;
      case "Home": move(0); break;
      case "End": move(total - 1); break;
      case "ArrowRight":
        if (cur?.isDir && !this.t.expanded.has(cur.p)) void this.t.expand(cur.p);
        else if (cur?.isDir) move(this.t.cursor + 1);
        break;
      case "ArrowLeft":
        if (cur?.isDir && this.t.expanded.has(cur.p)) this.t.collapse(cur.p);
        else if (cur && cur.d.dir !== this.t.root) {
          // the parent is selected only if it was found under the same root and no other
          // selection came meanwhile (reveal says so)
          const parent = cur.d.dir.path;
          void this.t.reveal(parent, false, this.t.pick()).then((found) => {
            if (!found) return;
            this.t.selected = new Set([parent]); this.t.cb.changed(); this.t.queue();
          });
        }
        break;
      case "Enter": if (cur) cur.isDir ? this.t.toggle(cur.p) : this.t.cb.open(cur.p); break;
      case "F2": if (cur) this.t.startRename(cur.p); break;
      default: return;
    }
    e.preventDefault();
  }
}
