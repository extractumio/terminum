// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Folds of the history (AC-56): parts the bridge found (fold.py: an edit's diff, a long command
// or output of a coding agent's tools, rows of encoded data, its nearly equal lines) are one line,
// "⋯ 26 lines of diff", with Show and Copy. Lines the bridge has not sent (opening a pane,
// older lines) are empty rows until the user shows them: then it is asked for them. The fold's
// first row holds the line in its shadow root (widgetui.js); its other rows are hidden. The
// rows on the screen fold too, by the same rules (terminumd sends them with each screen that
// changes them): a fold opened there stays open while its first row reads the same.
import { hostOf } from "./widgetui.js";
import { Requests } from "./requests.js";

const MARKS = /[︎️]/g;          // the text-style marks render.js adds

export class Folds {
  /** view: the TermView; click: the shadow roots' click handler; send(msg) to the bridge;
   *  copy(text); notify(text): a short message. */
  constructor({ view, click, send, copy, notify, keepPlace = (fn) => fn() }) {
    Object.assign(this, { view, click, send, copy, notify, keepPlace });
    this.reads = new Requests(send);
    this.reset();
  }

  cancel() {
    for (const pending of this.waiting?.values() ?? []) pending.finish(Object.assign(new Error("The fold request was cancelled."), { name: "AbortError" }));
    this.reads.cancel();
  }

  /** Another pane, or its scrollback cleared (its line numbers mean other lines now). */
  reset() {
    this.cancel();
    for (const [anchor, b] of this.hosts ?? []) this.drop(anchor, b);
    this.items = new Map();      // first line -> {n, to, label}, as the bridge told
    this.open = new Set();       // first lines of folds the user opened
    this.hosts = new Map();      // first row -> {f, rows, open}: as drawn
    this.rows = new WeakSet();   // rows of a fold (no widget there)
    this.waiting = new Map();    // range -> the shared promise and the intents waiting for its lines
    this.onScreen = [];          // the screen's: [from row, to row, label]
    this.yielded = new Set();    // folds given way to rendered output over their lines (giveWay)
  }

  /** The screen's folds, as the last screen message told. */
  screen(list) { this.onScreen = Array.isArray(list) ? list : []; }

  /** Folds told by the bridge. Back-to-back folds of nearly equal lines (an agent's long list comes
   *  in pages of 1000 lines, each folded by itself) are one. */
  add(items) {
    for (const f of items ?? []) {
      const similar = (g) => /similar lines$/.test(g.label);
      let merged = { ...f };
      for (const g of [...this.items.values()]) {
        if (!similar(g) || !similar(merged) || (g.to + 1 !== merged.n && merged.to + 1 !== g.n)) continue;
        this.items.delete(g.n);
        const n = Math.min(g.n, merged.n), to = Math.max(g.to, merged.to);
        merged = { n, to, label: `⋯ ${(to - n + 1).toLocaleString("en-US")} similar lines` };
      }
      this.items.set(merged.n, merged);
    }
  }
  has(el) { return this.hosts.has(el) || this.rows.has(el); }

  /** Every fold drawn on the rows the history has; quick when nothing changed. A fold whose
   *  oldest rows are not loaded is drawn on those that are; one whose rows all went is forgotten. */
  apply() {
    const hist = this.view.hist, base = hist.length ? hist[0].n : 0, drawn = new Map();
    for (const f of this.items.values()) {
      if (hist.length && f.to < base) { this.items.delete(f.n); this.open.delete(f.n); continue; }
      if (this.yielded.has(f.n)) continue;
      const a = Math.max(0, f.n - base), b = Math.min(hist.length - 1, f.to - base);
      if (a > b) continue;
      const open = this.open.has(f.n), was = this.hosts.get(hist[a].el);
      if (was?.f === f && was.open === open && was.rows.length === b - a + 1 && was.rows.at(-1) === hist[b].el) {
        drawn.set(hist[a].el, was);               // as drawn: its rows are not looked at again
        continue;
      }
      const rows = hist.slice(a, b + 1).map((r) => r.el);
      drawn.set(rows[0], { f, rows, open });
      this.draw(rows[0], f, rows, open);
    }
    // a screen fold is known by its kind and first row (its counts grow while its output does),
    // the same one twice by its place among them
    const scr = this.view.screen, seen = new Map();
    for (const [a, b, label] of this.onScreen) {
      const rows = scr.slice(a, b + 1).map((r) => r?.el);
      if (rows.length !== b - a + 1 || !rows.every(Boolean) || drawn.has(rows[0])) continue;
      const kind = `screen|${label.replace(/[\d.,]+/g, "#")}|${rows[0].textContent}`, k = (seen.get(kind) ?? 0) + 1;
      seen.set(kind, k);
      const n = `${kind}|${k}`, open = this.open.has(n), was = this.hosts.get(rows[0]);
      if (this.yielded.has(n)) continue;
      if (was?.f.n === n && was.open === open && was.rows.at(-1) === rows.at(-1)) { drawn.set(rows[0], was); continue; }
      const f = { n, label, screen: rows };
      drawn.set(rows[0], { f, rows, open });
      this.draw(rows[0], f, rows, open);
    }
    for (const [anchor, b] of this.hosts) if (!drawn.has(anchor)) this.drop(anchor, b);
    this.hosts = drawn;
  }

  /** Rendered output (a table, a diff, a diagram: widgets.js) is never folded: a fold over the
   *  rows `els` of one gives way when its lines are all here (one of lines not sent stays, as
   *  there is no text to draw). True when one did: apply() again. */
  giveWay(els) {
    let gave = false;
    for (const { f, rows } of this.hosts.values()) {
      if (this.yielded.has(f.n) || !rows.some((el) => els.has(el)) || this.records(f).some((r) => r.gone)) continue;
      this.yielded.add(f.n);
      gave = true;
    }
    return gave;
  }
  draw(anchor, f, rows, open) {
    for (const el of rows) this.rows.add(el);
    const root = hostOf(anchor, this.click);
    let line = root.querySelector(".fold");
    if (!line) {
      line = document.createElement("span");
      line.className = "fold";
      line.dataset.wg = "";
      for (const act of ["fold", "foldcopy"]) {
        const b = document.createElement("button");
        b.type = "button";
        b.dataset.act = act;
        if (act === "foldcopy") { b.textContent = "Copy"; b.title = "Copy these lines"; }
        line.append(b);
      }
      root.replaceChildren(line, document.createElement("slot"));
    }
    const toggle = line.querySelector('[data-act="fold"]');
    toggle.textContent = open ? `Hide ${f.label.replace(/^⋯\s*/, "")}` : f.label;
    toggle.title = open ? "Hide these lines" : "Show these lines";
    anchor.classList.toggle("wg-fold", !open);
    for (const el of rows.slice(1)) el.classList.toggle("wg-hid", !open);
  }

  drop(anchor, b) {
    for (const el of b.rows) { el.classList.remove("wg-hid"); this.rows.delete(el); }
    if (!anchor.isConnected) return;
    anchor.classList.remove("wg-fold");
    anchor.shadowRoot?.querySelector(".fold")?.remove();
  }

  // the history's records of a fold (its top may have been dropped)
  records(f) {
    if (f.screen) return f.screen.map((el) => ({ el }));
    const hist = this.view.hist, base = hist.length ? hist[0].n : 0;
    return hist.slice(Math.max(0, f.n - base), Math.max(0, f.to - base + 1));
  }

  textOf(f) {
    return this.records(f).map((r) => r.el.textContent.replace(MARKS, "").replace(/\s+$/, "")).join("\n");
  }

  /** Show or Hide pressed on the fold of row `anchor`; lines not sent yet are asked for first. */
  toggle(anchor) {
    const f = this.hosts.get(anchor)?.f;
    if (!f) return;
    if (this.open.delete(f.n)) return this.apply();
    if (this.records(f).some((r) => r.gone)) return this.ask(f, "show");
    this.open.add(f.n);
    this.apply();
  }

  /** Copy pressed: the fold's lines, as they are. Lines not here yet are asked for: with the
   *  clipboard's own promise where the browser has one (the copy stays in the click), else the
   *  user presses Copy again once they are here. */
  copyOf(anchor) {
    const f = this.hosts.get(anchor)?.f;
    if (!f) return;
    if (!this.records(f).some((r) => r.gone)) return this.copy(this.textOf(f));
    if (window.isSecureContext && navigator.clipboard?.write && typeof ClipboardItem !== "undefined") {
      const text = this.ask(f, "copy");
      navigator.clipboard.write([new ClipboardItem({ "text/plain": text.then((t) => new Blob([t], { type: "text/plain" })) })])
        .then(() => this.notify("Copied."), (e) => { if (e?.name !== "AbortError") this.notify("Copy failed: press Copy again."); });
      return;
    }
    this.ask(f, "again");
  }

  // Multiple readers share one capture and settle only after its rows have been placed.
  ask(f, then) {
    const key = `${f.n}:${f.to}`;
    let pending = this.waiting.get(key);
    if (pending) { pending.intents.add(then); return pending.promise; }
    let resolve, reject;
    const promise = new Promise((yes, no) => { resolve = yes; reject = no; });
    pending = { intents: new Set([then]), promise, finish: (error) => {
      if (this.waiting.get(key) !== pending) return;
      this.waiting.delete(key);
      clearTimeout(pending.timer);
      if (error) {
        if (error.name !== "AbortError") this.notify(error.message);
        reject(error);
      } else {
        if (pending.intents.has("again")) this.notify("The lines are here: press Copy again to copy them.");
        resolve(this.textOf(f));
      }
    } };
    this.waiting.set(key, pending);
    pending.timer = setTimeout(() => pending.finish(new Error("The fold did not finish within 15 s. Try again.")), 15000);
    this.reads.ask({ t: "unfold", n: Math.max(f.n, this.records(f)[0]?.n ?? f.n), to: f.to }).then((m) => {
      this.keepPlace(() => {
        if (this.waiting.get(key) !== pending) return;             // reset, timed out or replaced while frozen
        try {
          this.view.refill(m.first, m.lines);
          if (pending.intents.has("show")) this.open.add(f.n);
          this.apply();
          pending.finish(null);
        } catch (e) { pending.finish(e); }
      });
    }).catch((e) => pending.finish(e));
    // Open/Copy starts this without awaiting; a jump may await the same failure.
    promise.catch(() => {});
    return promise;
  }
}
