// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The way back to a bookmark (AC-57). The bridge finds its text nearest the line it was on
// (iTerm2 numbers lines anew when it wraps them again); the page then loads older lines down to
// it, opens a fold it is in, finds the text in the rows or in a widget's rendered text, puts it
// a third from the terminal's top and marks it with a wavy line on its left. The widgets keep it there while they are drawn
// around it (widgets.js pin) until the user scrolls, taps, clicks or types.
import { loose, part, rangeOf, rangeOfText, renderedBody, textNodes } from "./marktext.js";

const WAIT = 15000;            // ms for the bridge's answer
const CONTEXT = 40;            // lines loaded above the bookmark
const STEPS = 30;              // older pages and folds opened, at most
const SPAN = 400;              // rows its text is looked for in, from its line

export class Jumper {
  static all = new Set();      // the page's jumpers (bookmarks, search): one jump at a time

  /** view: the TermView; widgets: the Widgets (its pin and folds); send(msg) to the bridge;
   *  sid(): the pane shown. exact: text is found as typed (a search, AC-58), not by its letters
   *  and digits; marker(at): marks what was found (a Range, an element, or null: nothing), in
   *  place of a bookmark's wavy line. */
  constructor({ view, widgets, term, send, sid, exact = false, marker = null }) {
    Object.assign(this, { view, widgets, term, send, sid, exact, marker });
    Jumper.all.add(this);
    this.waiters = new Set();
    this.token = 0;
    this.at = null;              // what is marked: a Range, or an element when no text range was found
    // the line goes with the text when the page moves under it (a widget drawn, the view scrolled)
    // (it lies in the scrolled content: only content changing size above it, or a sideways
    // scroll, moves the text from under it; the text is looked up again only once its range went)
    let frame = 0, left = 0;
    this.follow = () => {
      if (frame || !this.find) return;
      frame = requestAnimationFrame(() => { frame = 0; this.track(); });
    };
    term.addEventListener("scroll", () => { if (term.scrollLeft !== left) { left = term.scrollLeft; this.follow(); } }, { passive: true });
    const sizes = new ResizeObserver(this.follow);
    for (const el of [term, ...term.querySelectorAll("#hist, #screen")]) sizes.observe(el);
    // the user moves the view: scrolls, taps, clicks, types (also by the on-screen keyboard), or
    // goes to the end
    const release = () => { this.widgets.pin = null; };
    for (const e of ["wheel", "touchstart", "pointerdown"]) term.addEventListener(e, release, { passive: true });
    document.addEventListener("keydown", release);
    document.getElementById("kbd")?.addEventListener("input", release);
    document.getElementById("bottom")?.addEventListener("click", release);
  }

  /** A screen frame drawn (app.js): rows drawn anew under a mark (a cleared screen) take its text away. */
  static drawn() { for (const j of Jumper.all) j.track(true); }

  /** A range is live while it holds the text it was put on: rows drawn anew under it leave it
   *  over whatever rows stand there now. */
  live(at) { return at instanceof Range ? at.startContainer.isConnected && at.toString() === this.said : !!at?.isConnected; }

  /** The mark kept on its text: drawn again where it stands, looked up anew once it went (none
   *  while it is gone). frame: a screen frame, which moves no text in the history. */
  track(frame = false) {
    if (!this.find) return;
    const at = this.at;
    if (!this.live(at)) return this.mark(this.find());
    // a highlight on a live range repaints itself
    if (!this.marker && !(frame && !this.view.screenEl.contains(at.startContainer ?? at))) this.mark(at);
  }

  /** The lookup of line n's needle: once its text was found, only its text, never its row. */
  seek(n, needle, skip) { return () => this.target(n, needle, skip, this.said == null); }

  /** Every message from the bridge (app.js): answers someone may wait for. */
  seen(m) { for (const w of [...this.waiters]) if (w.test(m)) { this.waiters.delete(w); w.resolve(m); } }

  /** The next message that passes test; rejects after ms. */
  wait(test, ms = WAIT) {
    return new Promise((resolve, reject) => {
      const w = { test, resolve: (m) => { clearTimeout(timer); resolve(m); } };
      const timer = setTimeout(() => { this.waiters.delete(w); reject(new Error("The Mac did not answer within 15 s.")); }, ms);
      this.waiters.add(w);
    });
  }

  // the page's updates wait while a finger is down or text is selected: until they are in
  settled() { return new Promise((r) => this.view.whenThawed(r)); }

  /** Brings item's text into view. {ok}, or {why, gone}, or {cancelled} (another jump, another pane). */
  async go(item) {
    const token = ++this.token, gone = () => token !== this.token || this.sid() !== item.sid;
    getSelection()?.removeAllRanges();             // a selection would hold the lines back
    this.clear();
    this.remind = !!item.remind;                   // its line pink, as the reminders' marks
    this.ask = !!item.ask;                         // or Ask's blue: a quote asked about (AC-37)
    try {
      // a sent message (AC-90) is looked for by its text, nearest the line it was sent on
      this.send(item.find ? { t: "locate", id: item.id, text: item.text, n: item.n, prompt: !!item.prompt } : { t: "locate", id: item.id });
      const at = await this.wait((m) => m.t === "located" && m.id === item.id);
      if (gone()) return { cancelled: true };
      if (at.n === null || at.n === undefined) return { why: at.why, gone: true };
      // the bridge finds it by its first letters (bookmarks.py PRINT): the line covers its whole
      // text from there, or else the part found
      const found = at.size ? part(item.text, at.start, at.size) : "", whole = loose(item.text);
      return await this.bring(at.n, !at.start && found && whole.length > found.length && whole.startsWith(found) ? [whole, found] : found, 0, gone);
    } catch (e) {
      return gone() ? { cancelled: true } : { why: e.message };
    }
  }

  /** Marks line n's needle where it stands, the view not moved (a bookmark or, with `remind`, a
   *  reminder just made, AC-33). */
  markAt(n, needle, remind = false) {
    for (const o of Jumper.all) if (o !== this) o.token++;
    this.token++;
    this.clear();
    this.remind = remind;
    this.find = this.seek(n, needle, 0);
    this.mark(this.find());
  }

  /** Brings line n into view, its needle marked (the skip+1-th on the row when exact). */
  async goTo(n, needle, skip) {
    const token = ++this.token, sid = this.sid(), gone = () => token !== this.token || this.sid() !== sid;
    getSelection()?.removeAllRanges();
    this.clear();
    try {
      return await this.bring(n, needle, skip, gone);
    } catch (e) {
      return gone() ? { cancelled: true } : { why: e.message };
    }
  }

  async bring(n, needle, skip, gone) {
    const at = { n };
    for (const o of Jumper.all) if (o !== this) o.token++;            // one jump at a time: another one's stops
    try {
      this.view.end.unpin();                                              // a session just opened for it lets its end go
      this.view.holding = (this.view.holding || 0) + 1;              // a phone following the output trims no line it loads
      for (let step = 0; ; step++) {
        await this.settled();
        if (gone()) return { cancelled: true };
        if (step > STEPS) return { why: "The lines did not come: try again." };
        const v = this.view, first = v.hist.length ? v.hist[0].n : v.top;
        if (at.n < first && first > v.oldest) {          // older lines first, in one page
          await v.older(first, at.n - CONTEXT);
          continue;
        }
        if (!v.recordAt(at.n)) return { why: "These lines are no longer in this session's history.", gone: true };
        const f = this.foldAt(at.n);
        if (!f) break;
        const folds = this.widgets.folds;
        if (folds.records(f).some((r) => r.gone)) {     // its lines were never sent: asked for
          await folds.ask(f, "show");
        } else {
          folds.open.add(f.n);
          this.widgets.keepPlace(() => folds.apply());
        }
      }
      if (gone()) return { cancelled: true };
      const shown = this.reveal(at.n, needle, skip);
      if (!shown) return { why: "The line could not be shown." };
      return shown instanceof Range || !needle ? { ok: true } : { ok: true, note: "Its text was not found there: this is the line it was on." };
    } finally {
      this.view.holding = Math.max(0, (this.view.holding || 0) - 1);
    }
  }

  // a fold the line is in that is not open
  foldAt(n) {
    const folds = this.widgets.folds;
    for (const f of folds.items.values()) if (f.n <= n && n <= f.to && !folds.open.has(f.n)) return f;
    return null;
  }

  /** Where line n's text is now: a Range over it (in the rows, or in a rendered widget), else
   *  the element that shows the line. Looked up anew each time: a widget may have been drawn.
   *  needle: the text, or [texts] tried in turn, the longest first (a bookmark's). row: else the
   *  line's row (false: null; a widget over it stays its place). */
  target(n, needle, skip = 0, row = true) {
    const rec = this.view.recordAt(n);
    if (!rec) return null;
    // the element that shows the line: its row, else the widget drawn over it, else the nearest
    // row above that is laid out (a row hidden under a widget or a fold measures 0: the view would jump anywhere)
    const shown = (el) => {
      if (el.getClientRects().length) return el;
      for (const [anchor, h] of this.widgets.hosts) if (h.rows.includes(el) && anchor.getClientRects().length) return anchor;
      for (let k = n - 1; k > n - 200; k--) { const r = this.view.recordAt(k); if (!r) break; if (r.el.getClientRects().length) return r.el; }
      return el;
    };
    const first = (nodes) => [needle].flat().reduce((r, nd) => r || rangeOf(nodes, nd), null);
    const longest = [needle].flat()[0] ?? "";
    const count = (text) => { let c = 0, i = -1; while ((i = text.toLowerCase().indexOf(needle.toLowerCase(), i + 1)) >= 0) c++; return c; };
    for (const [anchor, h] of this.widgets.hosts) {
      if (h.raw || !h.rows.includes(rec.el)) continue;
      const body = renderedBody(anchor);
      if (!needle || !body) return anchor;                         // its widget, its text drawn there (not yet)
      if (!this.exact) return first(textNodes(body)) || anchor;
      // the rendered text holds the region's matches in order: those on its rows before this one first
      const before = h.rows.slice(0, h.rows.indexOf(rec.el)).reduce((s, el) => s + count(this.view.recs.get(el)?.txt ?? ""), 0);
      return rangeOfText(textNodes(body), needle, before + skip) || anchor;
    }
    const nodes = [];
    let letters = 0;
    for (let k = n; k < n + SPAN && (this.exact || letters < longest.length + 200); k++) {
      const r = this.view.recordAt(k);
      if (!r) break;
      if (!r.el.classList.contains("wg-hid")) nodes.push(...textNodes(r.el));
      letters += this.exact ? r.txt.length : loose(r.txt).length;
      if (this.exact && r.data.e) break;                            // a search's match lies within its line
    }
    if (!needle) return row ? shown(rec.el) : null;
    return (this.exact ? rangeOfText(nodes, needle, skip) : first(nodes)) || (row ? shown(rec.el) : null);
  }

  reveal(n, needle, skip = 0) {
    const w = this.widgets, term = this.term;
    w.pin = null;
    const first = this.target(n, needle, skip);
    if (!first) return false;
    w.following = false;                           // set now: the scroll event comes later
    const t = term.getBoundingClientRect();
    term.scrollTop += first.getBoundingClientRect().top - t.top - term.clientHeight / 3;
    this.find = this.seek(n, needle, skip);
    this.pinFn = w.pin = () => { const at = this.find(); this.mark(at); return at; };
    w.keepPlace(() => w.update(false, true));     // the regions near it drawn, its place kept
    this.mark(this.find());
    this.view.updateBottom();
    return first;
  }

  /** The bookmark's text (a Range, or the element shown when it was not found) marked by a
   *  wavy line on its left, from its first row to its last; the text keeps its own look. The
   *  line lies in the terminal's scrolled content, so it scrolls with the text. */
  mark(at) {
    if (at instanceof Range && at !== this.at) this.said = at.toString();   // what makes it live (live)
    if (this.marker) { this.at = at ?? null; return this.marker(this.at); }
    const line = (this.line ??= Object.assign(document.createElement("div"), { id: "markline" }));
    if (!line.isConnected) this.term.append(line);
    line.classList.toggle("remind", !!this.remind);
    line.classList.toggle("ask", !!this.ask);
    this.at = line.range = at ?? null;               // for the page's own checks
    const rects = !this.live(at) ? [] : at instanceof Range ? [...at.getClientRects()].filter((r) => r.height) : [at.getBoundingClientRect()];
    if (!rects.length) { line.hidden = true; return; }
    const t = this.term.getBoundingClientRect(), top = Math.min(...rects.map((r) => r.top)), bottom = Math.max(...rects.map((r) => r.bottom));
    const css = `top:${Math.round(top - t.top + this.term.scrollTop)}px;height:${Math.round(bottom - top)}px;left:${this.term.scrollLeft + 5}px`;   // in the middle of the terminal's 16 px gutter, apart from its edge and the text
    if (css !== this.css) line.style.cssText = this.css = css;
    line.hidden = false;
  }

  /** No bookmark shown: its mark goes, the view is the user's again. */
  clear() {
    if (this.widgets.pin === this.pinFn) this.widgets.pin = null;   // another jump's (a search, a bookmark) stays
    this.find = null;
    this.remind = this.ask = false;
    this.at = null;
    this.said = null;
    this.marker?.(null);
    if (this.line) { this.line.hidden = true; this.line.range = null; }
  }
}
