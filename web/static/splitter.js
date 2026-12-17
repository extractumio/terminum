// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A Page pane's edge. Sizes and deltas are in pixels. Each pane owns its limits and saved preference.
export function splitter(grip, { size, set, reset, reverse = () => false, cancel }) {
  const endEvents = ["pointerup", "pointercancel", "lostpointercapture"];
  grip.classList.add("splitter");
  grip.title = "Drag or use arrow keys to resize. Double-click to reset.";
  const horizontal = () => grip.getAttribute("aria-orientation") === "horizontal";
  const sign = () => reverse() ? -1 : 1;

  grip.addEventListener("pointerdown", (e) => {
    if (e.button !== 0 || !e.isPrimary || document.body.dataset.resizing) return;
    e.preventDefault();
    grip.setPointerCapture(e.pointerId);
    const axis = horizontal() ? "clientY" : "clientX";
    const start = size(), direction = sign();
    const at = (ev) => start + direction * (ev[axis] - e[axis]);
    document.body.dataset.resizing = horizontal() ? "row" : "col";
    grip.classList.add("resizing");
    let frame = 0, last;
    function move(ev) {
      if (ev.pointerId !== e.pointerId) return;
      last = ev;
      if (!frame) frame = requestAnimationFrame(() => { frame = 0; set(at(last), false); });
    }
    function end(ev) {
      if (ev.pointerId !== e.pointerId) return;
      cancelAnimationFrame(frame);
      delete document.body.dataset.resizing;
      grip.classList.remove("resizing");
      for (const type of endEvents) grip.removeEventListener(type, end);
      grip.removeEventListener("pointermove", move);
      if (ev.type === "pointerup" && ev[axis] !== e[axis]) set(at(ev), true);
      else if (last) {
        if (cancel) cancel();
        else set(start, false);
      }
    }
    grip.addEventListener("pointermove", move);
    for (const type of endEvents) grip.addEventListener(type, end);
  });
  grip.addEventListener("keydown", (e) => {
    const keys = horizontal() ? ["ArrowUp", "ArrowDown"] : ["ArrowLeft", "ArrowRight"];
    if (!keys.includes(e.key)) return;
    e.preventDefault();
    e.stopPropagation();
    set(size() + sign() * (e.key === keys[0] ? -16 : 16), true);
  });
  grip.addEventListener("dblclick", reset);
}
