// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The pinned pane's folder as the page around names it: in the frame's URL at first, then by
// message at each cd (AC-51), so the panel re-roots in place and is never loaded anew. A folder
// goes to terminumd with the next workspace read; those reads go out one at a time, or
// terminumd could take two folders out of order and keep the older. The frame's own address
// follows, so a panel that loads itself anew (an upgrade) starts in the folder heard last.

export class PaneFolder {
  private next: string | null;                              // named, not yet sent with a read
  private reading: Promise<unknown> = Promise.resolve();    // the last read that named a folder
  private shown: Promise<unknown> = Promise.resolve();      // the tree taking the last folder named

  /** `first`: the frame URL's folder; `load` reads the workspace (null: no pane yet, its first read names the folder). */
  constructor(first: string | null, private load: () => Promise<void> | null) { this.next = first; }

  /** The page names the folder the pane is in now. */
  moved(path: string) {
    this.next = path;
    const here = new URL(location.href);
    here.searchParams.set("cwd", path);
    history.replaceState(null, "", here);
    const loading = this.load();
    if (loading) this.shown = loading;
  }

  /** A workspace read: `get` with the folder to name (null: none, or named already), after every
   *  earlier read that named one. A read that failed before terminumd heard its folder leaves it
   *  for the next, unless a newer folder came. */
  async read<T>(get: (cwd: string | null) => Promise<T>): Promise<T> {
    const cwd = this.next;
    this.next = null;
    if (!cwd) return get(null);
    const read = this.reading.then(() => get(cwd));
    this.reading = read.then(() => {}, () => {});
    try { return await read; } catch (e) { this.next ??= cwd; throw e; }
  }

  /** `go` once the tree shows the last folder named (or could not): a reveal is about that tree. */
  settled(go: () => void) { void this.shown.then(go, go); }
}
