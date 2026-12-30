// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Pointer and keyboard input of the virtual tree: click, context menu, selection (single,
// toggle, paged ⇧-range) and the cursor keys. It acts on the Tree's state through the
// members the Tree marks as shared with it.

import { dirname, rebase } from "./api";
import { PAGE, cachedRows, holds, rowAt, rowsOf, type DirNode } from "./tree-rows";
import { selectRange } from "./tree-select";
import type { Tree } from "./tree";

const TRIES = 10;    // times a paged range is read while its rows move under it

/** Keyboard positions survive changes to the rows above them. */
export abstract class TreeCursor {
  cursor = -1;               // row index of the keyboard cursor
  anchor = -1;               // row index where a ⇧-range starts
  private cursorName?: string;
  private anchorName?: string;
  protected refreshing?: Map<string, Promise<void>>;
  abstract indexNow(p: string, hint?: number): number;

  protected rebaseEnds(from: string, to: string) {
    if (this.cursorName) this.cursorName = rebase(this.cursorName, from, to);
    if (this.anchorName) this.anchorName = rebase(this.anchorName, from, to);
  }

  /** A number alone is provisional while a keyboard move reads its page. */
  point(i: number, path?: string, range = false) {
    this.cursor = i;
    this.cursorName = path;
    if (!range) { this.anchor = i; this.anchorName = path; }
  }

  pendingMove(range: boolean) {
    if (this.cursor < 0 && this.cursorName) {
      const read = this.refreshing?.get(dirname(this.cursorName));
      if (read) return read;
    }
    if (range && this.anchor < 0 && this.anchorName) return this.refreshing?.get(dirname(this.anchorName));
  }

  protected missing() {
    return new Set([this.cursor < 0 && this.cursorName, this.anchor < 0 && this.anchorName]);
  }

  protected filled(n: DirNode, page: number) {
    if (holds(n, page, this.missing())) this.align();
  }

  protected align() {
    if (this.cursorName) this.cursor = this.indexNow(this.cursorName, this.cursor);
    if (this.anchorName) this.anchor = this.anchorName === this.cursorName ? this.cursor : this.indexNow(this.anchorName, this.anchor);
  }
}

export class TreeInput {
  constructor(private t: Tree) {}

  rowEl(e: Event) { return (e.target as HTMLElement).closest<HTMLElement>(".row[data-p]"); }

  select(p: string, i: number, mode: "one" | "toggle" | "range" = "one") {
    if (mode === "range" && this.defer(true, () => {
      const now = this.t.indexNow(p);
      this.select(p, now < 0 && this.t.anchor >= 0 ? i : now, mode);
    })) return;
    if (mode === "range" && this.t.anchor >= 0) {
      void this.rangeTo(i, true, p);
      return;
    }
    this.t.pick();
    if (mode === "toggle") {
      if (!this.t.selected.delete(p)) this.t.selected.add(p);
    } else {
      this.t.selected = new Set([p]);
    }
    this.t.point(i, p);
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
    const rows = cachedRows(this.t.rows); // selection controls page concurrency
    const pathAt = (index: number) => this.t.descAt(index, rows)?.p ?? null, last = () => rowsOf(root, rows) - 1;
    // where row `index` stands now: by its name; on a page not read yet it has none: the last row stays the
    // last one, another keeps its number. -1: it is gone
    const follow = (index: number, p = pathAt(index)) => {
      const tail = index === last();
      return async () => (p ? this.t.rowOf(p) : tail ? last() : Math.min(index, last()));
    };
    const anchor = range ? this.t.anchor : i;
    let backwards = i < anchor;
    let [a, b] = backwards ? [i, anchor] : [anchor, i];
    const target = follow(i, name), other = range ? follow(anchor) : target;
    const here = pathAt(i), displaced = name && here !== name;
    this.t.point(displaced ? -1 : i, name ?? here ?? undefined, range);
    this.t.selected.clear();
    const unread = new Set([...rows.nodes.values()].filter((n) => n.error));   // shown so to the user, who ranges over them
    let version = displaced ? -1 : rows.version, done = false;
    for (let left = TRIES, failed = false; left && !done && !failed; left--) {
      if (range) await this.t.pager.still();
      if (version !== rows.version) {
        version = rows.version;
        const from = await other(), to = range ? await target() : from;
        // The drawn target and the relocated anchor can share an index.
        if (displaced && i === anchor) backwards = to < from;
        [a, b] = backwards ? [to, from] : [from, to];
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
      if (done) {
        this.t.selected = selected;
        const at = backwards ? a : b;
        if (range) {
          const from = backwards ? b : a;
          this.t.point(from, pathAt(from) ?? undefined);
        }
        this.t.point(at, pathAt(at) ?? undefined, range);
      }
    }
    if (!newest()) return;
    if (!done) this.t.cb.notify("Nothing selected: the folder changed or could not be read");
    this.t.cb.changed(); this.t.queue();
  }

  onClick(e: MouseEvent) {
    if ((e.target as HTMLElement).closest(".inline-edit")) return;
    const row = this.rowEl(e);
    if (!row) return;
    const p = row.dataset.p!, i = this.t.indexNow(p), isDir = row.dataset.d === "1";
    if (e.shiftKey) return this.select(p, i < 0 && this.t.anchor >= 0 ? Number(row.dataset.i) : i, "range");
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
    if (!this.t.selected.has(p)) this.select(p, this.t.indexNow(p));
    this.t.cb.context(p, row.dataset.d === "1", e);
  }

  private defer(range: boolean, resume: () => void) {
    const read = this.t.pendingMove(range);
    if (!read) return false;
    const { epoch, picks, el } = this.t;
    void read.then(() => {
      if (el.ownerDocument && el.ownerDocument.activeElement !== el) return;
      if (epoch === this.t.epoch && picks === this.t.picks) resume();
    });
    return true;
  }

  onKey(e: KeyboardEvent) {
    if (!this.t.root || e.metaKey || e.ctrlKey) return;
    if (/^(Arrow(Up|Down|Left|Right)|Page(Up|Down)|F2|Enter|Home|End)$/.test(e.key)
        && this.defer(e.shiftKey, () => this.onKey(e))) return e.preventDefault();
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
