// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The shown pane's quick shell (AC-88): a tmux window of its own (terminumd marks it with the
// pane), shown below the terminal, on its right or on its left by the page itself in embed mode
// (`/?embed=<key>`: its own connection, stream, size and keys). It shows whenever the shown
// pane has one, on a computer; its share of the view is dragged at its edge and remembered per
// side in this browser; ⇄ moves it, × closes it (asked first when a program runs in it). ⌘D
// splits the view as iTerm2 does, a terminal on the right; ⌘⇧D and the button under the
// magnifier, one below.
import { Requests } from "./requests.js";
import { frameTo } from "./listparts.js";
import { splitter } from "./splitter.js";

const $ = (id) => document.getElementById(id);
const DEFAULT = 1 / 3, LEAST = 0.12, MOST = 0.8;

/** current(): the shown pane's {group, item}; item(id) finds a row; pick(id) shows a pane; gridIn(w, h): the grid of a
 *  terminal in a box that size, the view's own with none (sizing.js). */
export function quickShell({ send, store, current, item, pick, askConfirm, narrow, gridIn, notify = () => {} }) {
  const reads = new Requests(send);
  let key = null, side = "bottom";
  let asked = null, focusKey = null;     // the pane whose quick shell was asked for; the one to focus once loaded
  let loaded = false;                    // the frame shows `key`
  const row = $("termrow"), frame = $("quickframe");

  function setShare(f, save) {
    const v = Math.min(MOST, Math.max(LEAST, f));
    row.style.setProperty("--quick", `${(v * 100).toFixed(1)}%`);
    $("quickgrip").setAttribute("aria-valuenow", String(Math.round(v * 100)));
    if (save) store.set(`quickShare.${side}`, v);
  }

  /** The row laid out with a quick shell at `where`, at the share kept for that side, or without one. */
  function lay(shown, where) {
    side = where;
    row.classList.toggle("left", shown && side === "left");
    row.classList.toggle("right", shown && side === "right");
    $("quick").hidden = $("quickgrip").hidden = !shown;
    $("quickgrip").setAttribute("aria-orientation", side === "bottom" ? "horizontal" : "vertical");
    if (shown) setShare(store.get(`quickShare.${side}`, DEFAULT), false);
  }

  /** The grid a quick shell made at `where` will hold, for terminumd to make its window at (AC-13: its shell prints
   *  its prompt once): its frame laid out as it will stand, measured and put back before any paint; a phone shows
   *  it alone, in the view's own box. */
  function gridAt(where) {
    if (narrow.matches) return gridIn();
    const was = side;
    lay(true, where);
    const { width, height } = frame.getBoundingClientRect();
    lay(false, was);
    return gridIn(width, height);
  }

  /** The shown pane or the layout changed: its quick shell shows, or none. */
  function sync() {
    const it = current()?.item;
    const want = (!narrow.matches && it?.quick) || null;
    $("quickbtn").setAttribute("aria-pressed", String(!!it?.quick));
    // the button under the magnifier: a split on a computer; on a phone the quick shell alone, and back from it
    const label = !narrow.matches ? "Split: a terminal below (⌘⇧D; on the right: ⌘D)" : it?.quickOf ? "Back to its pane" : "Quick shell, in this pane's folder";
    $("splitfab").title = label;
    $("splitfab").setAttribute("aria-label", label);
    lay(!!want, ["left", "right"].includes(it?.quickSide) ? it.quickSide : "bottom");
    if (want) {
      const q = item(want);
      $("quick").querySelector(".qtitle").textContent = ["Quick shell", ...(q?.sub ?? []).filter((s) => s !== "quick shell")].join(" · ");
    }
    if (it?.id !== asked?.id) { asked = null; reads.cancel(); }    // another pane shown: an answer for that one moves no keys
    if (want !== focusKey) focusKey = null;
    if (want !== key) {
      key = want;
      loaded = false;
      frameTo(frame, key ? `/?embed=${encodeURIComponent(key)}` : "about:blank");
    }
  }

  function focus() {
    if (!key) return;
    frame.contentWindow?.focus();
    frame.contentWindow?.postMessage({ type: "tm-focus" }, location.origin);
  }
  frame.addEventListener("load", () => {
    loaded = true;
    if (focusKey && focusKey === key) { focusKey = null; focus(); }
  });

  /** The header's button, the menu's items: the pane's quick shell, made when it has none. */
  function open(where = "bottom") {
    const it = current()?.item;
    if (!it) return;
    if (narrow.matches && it.quickOf) return pick(it.quickOf);      // a phone shows a quick shell alone: back to its pane
    if (it.quick && !narrow.matches) {
      if (where !== (it.quickSide ?? "bottom")) send({ t: "quickside", id: it.quick, side: where });
      return focus();
    }
    reads.cancel();
    const op = asked = { id: it.id };
    reads.ask({ t: "quick", id: it.id, side: where, ...gridAt(where) }).then((m) => {
      if (asked === op && current()?.item.id === op.id) made(m);
    }).catch((e) => { if (asked === op) { asked = null; if (e.name !== "AbortError") notify(e.message); } });
  }

  /** terminumd made (or found) it: a computer shows it with its pane, a phone shows it alone. */
  function made(m) {
    const mine = asked !== null && asked.id === (current()?.item.id ?? null) && m.for === asked.id;
    if (narrow.matches) { asked = null; if (mine) pick(m.id); return; }
    asked = null;
    sync();
    if (!mine || key !== m.id) return;
    if (loaded) focus();
    else focusKey = m.id;
  }

  $("quickbtn").onclick = () => open("bottom");
  $("splitfab").onclick = () => open("bottom");
  $("splitfab").addEventListener("mousedown", (e) => e.preventDefault());   // the terminal keeps the keys until the split has them
  // ⌘D: a terminal on the right, ⌘⇧D: one below (iTerm2's splits); before the browser's bookmark
  if (!embedded) document.addEventListener("keydown", (e) => {
    if (!e.metaKey || e.ctrlKey || e.altKey || e.code !== "KeyD" || narrow.matches || !current()) return;
    e.preventDefault();
    e.stopPropagation();
    if (!e.repeat) open(e.shiftKey ? "bottom" : "right");
  }, true);
  $("quickflip").onclick = () => key && send({ t: "quickside", id: key, side: side === "left" ? "bottom" : "left" });
  $("quickclose").onclick = async () => {
    const q = key && item(key);
    if (!q) return;
    const prog = q.sub.find((s) => s !== "quick shell" && !/^[~/]/.test(s));
    if (!q.shell && !(await askConfirm(`Close the quick shell? The program running in it (${prog || "a program"}) ends.`, "Close"))) return;
    send({ t: "kill", id: q.id });
  };

  // its edge: dragged (the terminals resize once a second at most, terminumd waits for the end)
  const dimension = () => side === "bottom" ? "height" : "width";
  const grip = $("quickgrip");
  grip.setAttribute("aria-valuemin", String(LEAST * 100));
  grip.setAttribute("aria-valuemax", String(MOST * 100));
  splitter(grip, {
    size: () => $("quick").getBoundingClientRect()[dimension()],
    reverse: () => side !== "left",
    set: (px, save) => setShare(px / row.getBoundingClientRect()[dimension()], save),
    reset: () => setShare(DEFAULT, true),
  });

  /** Whether this page is looked at (the embedded page streams while its pane's page does). */
  function active(on) { if (key) frame.contentWindow?.postMessage({ type: "tm-active", on }, location.origin); }

  return { sync, open, made, focus, active };
}

/** The page in embed mode: the pane key it shows, or null for the page itself. */
export const embedded = new URLSearchParams(location.search).get("embed");
