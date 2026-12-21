// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The pinned pane's folder as the page around names it: in the frame's URL at first, then by
// message at each cd (AC-51), so the panel re-roots in place and is never loaded anew. A folder
// goes to terminumd with the next workspace read; those reads go out one at a time, or
// terminumd could take two folders out of order and keep the older. terminumd announces the
// change such a read makes: a read on its way covers the announcement, and is not made twice
// (the second would end a reveal the first tree was asked for).

export class PaneFolder {
  private next: string | null;                              // named, not yet sent with a read
  private reading: Promise<unknown> = Promise.resolve();    // the last read that named a folder
  private shown: Promise<unknown> = Promise.resolve();      // the tree taking the last folder named
  private reads = 0;                                        // workspace reads on their way
  private said = 0;                                         // the newest revision announced during them

  /** `first`: the frame URL's folder; `load` reads the workspace (null: no pane yet, its first read names the folder). */
  constructor(first: string | null, private load: () => Promise<void> | null) { this.next = first; }

  /** The page names the folder the pane is in now. */
  moved(path: string) {
    this.next = path;
    const loading = this.load();
    if (loading) this.shown = loading;
  }

  /** The folder to send with a workspace read, once. */
  take(): string | null { const cwd = this.next; this.next = null; return cwd; }

  /** A read failed before terminumd heard `cwd`: the next one names it, unless a newer folder came. */
  back(cwd: string | null) { this.next ??= cwd; }

  /** A workspace read: `get`, after every earlier read that named a folder when this one names `cwd`. */
  async read<T>(cwd: string | null, get: () => Promise<T>): Promise<T> {
    this.reads++;
    try {
      if (!cwd) return await get();
      const read = this.reading.then(get);
      this.reading = read.catch(() => null);
      return await read;
    } finally { this.reads--; }
  }

  /** terminumd announced revision `rev`: false while a read is on its way, which is then asked whether it brought it (behind). */
  announced(rev: number): boolean {
    if (!this.reads) return true;
    this.said = Math.max(this.said, rev);
    return false;
  }

  /** A read brought revision `rev`: true when a newer one was announced meanwhile (asked once: revisions can start over). */
  behind(rev: number): boolean {
    const behind = rev < this.said;
    this.said = 0;
    return behind;
  }

  /** `go` once the tree shows the last folder named (or could not): a reveal is about that tree. */
  settled(go: () => void) { void this.shown.then(go, go); }
}
