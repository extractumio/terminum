// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Paging of the virtual tree from the backend: reading one page of a folder (polling while
// the backend still reads a huge one), finding an entry's index, and re-finding the expanded
// children of a folder that was re-read. Stale answers (a re-root, a forced refresh) are dropped.

import { api, isDirKind, isPage, join, type Page } from "./api";
import { PAGE, type DirNode } from "./tree-rows";

const PAUSE = 500; // ms before the next redraw can ask for pages of a changing folder
const ASKS = 10;   // for one page of a folder whose listing other pages keep replacing

/** A name can come back as a file after its folder was removed. */
export function folderAt(n: DirNode, idx: number) {
  const row = n.pages.get(Math.floor(idx / PAGE))?.[idx % PAGE];
  return !!row && isDirKind(row.k);
}

/** What paging reads from, and tells, the tree. */
export interface PagerHost {
  readonly epoch: number;                               // bumps on re-root
  query(extra: Record<string, string | number | boolean | undefined>): Record<string, string | number | boolean | undefined>;
  resume(n: DirNode): void;                             // retry displaced open folders after the pause
  defer(path: string): void;                            // position unknown: keep it open for the next refresh
  collapse(path: string): void;                         // a folder is gone (not the user: expand all goes on)
  moved(): void;                                        // rows stand elsewhere, or are others: a listing replaced or failed
  filled?(n: DirNode, page: number): void;             // another page in the same listing
  queue(): void;                                        // render again
}

export class Pager {
  private reads = new WeakMap<DirNode, Map<number, { promise: Promise<void> }>>();
  private relocating = new Map<DirNode, Promise<void>>();

  constructor(private host: PagerHost) {}

  load(n: DirNode, page: number, force = false): Promise<void> {
    let pages = this.reads.get(n);
    if (!pages || force) { pages = new Map(); this.reads.set(n, pages); }
    const pending = pages.get(page);
    if (pending) return pending.promise;
    const entry = { promise: Promise.resolve() };
    pages.set(page, entry);
    entry.promise = this.read(n, page, force, () => {
      if (pages.get(page) !== entry) return;
      pages.delete(page);
      if (this.reads.get(n) === pages) n.pending.delete(page);
    });
    return entry.promise;
  }

  private pause(n: DirNode) {
    if (n.paused) return;
    n.paused = true;
    const epoch = this.host.epoch;
    setTimeout(() => {
      n.paused = false;
      if (epoch !== this.host.epoch) return;
      this.host.resume(n);
      this.host.queue();   // only pages still in sight are wanted
    }, PAUSE);
  }

  private async read(n: DirNode, page: number, force: boolean, release: () => void): Promise<void> {
    if (force) { n.read = (n.read ?? 0) + 1; n.pending.clear(); }
    n.pending.add(page);
    const epoch = this.host.epoch, read = n.read;
    try {
      let r: Page | null;
      for (let left = ASKS; ;) {
        const had = n.gen;
        r = await api<Page>("GET", "/api/ls", { query: this.host.query({ path: n.path, offset: page * PAGE }), is: isPage })
          .catch((e) => { if (had === n.gen) throw e; return null; });
        const loading = r?.status === "loading";      // backend still reading a huge folder
        if (loading) await new Promise((res) => setTimeout(res, 300));
        if (epoch !== this.host.epoch || read !== n.read) return;
        if (loading) continue;
        if (r && (r.gen === n.gen || had === n.gen)) break;
        // Another page brought another listing while this one was asked for: this answer may be the
        // older (an error has no number to tell by), so it is asked anew.
        if (!--left) { this.pause(n); return; }
      }
      const replaced = r.gen !== n.gen, reread = n.loaded && replaced;
      const error = r.status === "error" ? r.error : undefined, moved = !n.loaded || replaced || n.error !== error;
      if (replaced && !force && n.pages.size) this.pause(n);
      if (replaced) n.pages.clear();                 // folder was re-read: old pages are stale
      Object.assign(n, { loaded: true, error, total: r.total, gen: r.gen, writable: r.writable });
      if (r.status !== "error") n.pages.set(page, r.entries);
      if (moved) this.host.moved();
      else this.host.filled?.(n, page);
      // Relocation can discover another generation on this same page. Its read must not
      // join the promise that is waiting for that relocation, or the two wait forever.
      release();
      if (reread && !n.error && n.children.size) {
        const moving = this.relocate(n);
        this.relocating.set(n, moving);
        try { await moving; } finally {
          if (this.relocating.get(n) === moving) this.relocating.delete(n);
        }
      }
    } catch (e: any) {
      if (epoch === this.host.epoch && read === n.read) { n.error = e.message; n.loaded = true; this.host.moved(); }
    } finally {
      release();
      this.host.queue();
    }
  }

  /** Re-find expanded children after their folder was re-read; drop the ones that are gone.
   *  A newer read of the folder (a refresh, another listing) starts its own and ends this one. */
  private async relocate(n: DirNode) {
    const epoch = this.host.epoch, read = n.read, gen = n.gen;
    for (const [name, c] of [...n.children]) {
      // Looking up the other page could replace this one and start relocation all over again.
      const idx = n.paused ? this.cached(n, name) ?? undefined : await this.find(n, name);
      if (epoch !== this.host.epoch || read !== n.read || gen !== n.gen) return;
      if (n.children.get(name) !== c) continue;     // collapsed or opened again meanwhile
      if (idx === undefined) this.host.defer(join(n.path, name));
      else if (idx === null || idx >= n.total || !folderAt(n, idx)) this.host.collapse(join(n.path, name));
      else c.idx = idx;
    }
    n.sorted = undefined;
    this.host.moved();
  }

  /** Index of `name` inside folder `n` when a page read holds it. */
  cached(n: DirNode, name: string): number | null {
    for (const [p, rows] of n.pages) {
      const i = rows.findIndex((r) => r.n === name);
      if (i >= 0) return p * PAGE + i;
    }
    return null;
  }

  private async settled(n: DirNode) {
    while (this.relocating.has(n)) await this.relocating.get(n);
  }

  /** Every open folder stands where its parent's last listing has it: row numbers mean what they say. */
  async still() { while (this.relocating.size) await Promise.all(this.relocating.values()); }

  /** Index of `name` inside folder `n`, with its rows and expanded children consistent. */
  async locate(n: DirNode, name: string): Promise<number | null | undefined> {
    const epoch = this.host.epoch;
    for (;;) {
      const read = n.read;
      // A watch event can replace the listing while a clicked path is being found.
      // Let its page and expanded siblings settle before using their row indices.
      const refresh = read && this.reads.get(n)?.get(0);
      if (refresh) await refresh.promise;
      if (this.relocating.has(n)) await this.settled(n);
      if (epoch !== this.host.epoch) return null;
      if (read !== n.read) continue;
      const found = await this.find(n, name);
      await this.settled(n);
      if (epoch !== this.host.epoch) return null;
      if (read === n.read) return n.error ? undefined : this.cached(n, name) ?? (found === null ? null : undefined);
    }
  }

  /** Only a successful lookup can say a name is missing (null). An unread folder or
   *  an unconfirmed position (undefined) leaves the pane's open folders intact. */
  private async find(n: DirNode, name: string): Promise<number | null | undefined> {
    if (n.error) return undefined;
    const known = this.cached(n, name);
    if (known !== null) return known;
    const epoch = this.host.epoch, read = n.read;
    const r = await api<Page>("GET", "/api/ls", { query: this.host.query({ path: n.path, offset: 0, limit: 1, locate: name }), is: isPage }).catch(() => null);
    if (epoch !== this.host.epoch || read !== n.read || !r || r.status === "error" || r.status === "loading") return undefined;
    if (r.located == null) return null;
    // A locate can see a new entry before the watcher refreshes this tree. Its index alone
    // cannot be used with cached rows (or expanded siblings) from an older generation.
    const page = Math.floor(r.located / PAGE);
    if (r.gen !== n.gen || !n.pages.has(page)) {
      await this.load(n, page);
      // A read already in flight can predate the locate. Once it settled without the entry, ask afresh.
      if (epoch === this.host.epoch && !n.error && n.gen !== r.gen && this.cached(n, name) === null) await this.load(n, page);
    }
    return epoch === this.host.epoch && !n.error ? this.cached(n, name) ?? undefined : undefined;
  }
}
