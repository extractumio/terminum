// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A list under a press: the sessions' (terminum.md AC-07) and an agent's queue (terminum-dispatcher.md
// AC-169). A redraw puts new rows in place of the old, and a glide (listmove.js) moves them: either,
// between a press and its lift, takes the pressed row from under the pointer, and the browser makes no
// click: the press is lost, and the page stays on the session shown before. So while a press on the list
// lasts it is not drawn and its glides stand still; right after the click it is drawn, once.

const TAP = 400;                                   // ms a finger's click may come after its lift

/** {held()}: whether a press keeps `list` as it is; asked by a redraw, `redraw()` then comes when the press is over.
 *  {settle()}: the press became a drag, which measures the rows: those gliding stand at their places at once.
 *  {free()}: that drag has ended: no click comes. */
export function pressHold(list, redraw) {
  let down = null, owed = false, timer = 0;        // the pointer that presses, by its id
  const glides = () => list.getAnimations({ subtree: true }).filter((a) => a.id === "glide");
  const still = (a) => { const at = a.currentTime; a.pause(); a.currentTime = at; };   // a pause alone takes hold a frame later
  const free = () => { clearTimeout(timer); down = null; for (const a of glides()) a.play(); };
  const freeIn = (ms) => { clearTimeout(timer); timer = setTimeout(() => { free(); if (owed) redraw(); }, ms); };
  const lifted = (e, ms) => { if (e.pointerId === down) freeIn(ms); };
  list.addEventListener("pointerdown", (e) => { clearTimeout(timer); down = e.pointerId; glides().forEach(still); }, true);
  // a mouse's click comes in its lift's own task, a finger's later; the pointer's events are heard wherever it went
  addEventListener("pointerup", (e) => lifted(e, e.pointerType === "mouse" ? 0 : TAP), true);
  addEventListener("pointercancel", (e) => lifted(e, 0), true);
  addEventListener("pointermove", (e) => { if (unpressed(e)) lifted(e, 0); }, true);
  list.addEventListener("click", () => { if (down !== null) { free(); freeIn(0); } }, true);   // what the click itself draws is drawn at once
  return { held: () => (owed = down !== null), settle: () => glides().forEach((a) => a.finish()), free };
}

/** A mouse or a pen that moves with nothing pressed: the lift of its last press never came (a menu of the browser's took it). */
export const unpressed = (e) => e.pointerType !== "touch" && !e.buttons;
