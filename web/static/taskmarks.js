// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-113, AC-299. Only the title and task links share this space. Reports, the clock,
// progress and the status column keep their own room.
import { overTasks } from "./closing.js";
import { icon } from "./icons.js";
import { el, plural, pointerKey } from "./listparts.js";
import { taskUrl } from "./tasklink.js";

const LIMIT = 3;

function link(cls, text, run) {
  const b = pointerKey(el("span", cls, text));
  b.tabIndex = 0;
  b.setAttribute("role", "button");
  b.onclick = (e) => { e.stopPropagation(); run(); };
  b.onkeydown = (e) => {
    if (e.key !== "Enter" && e.key !== " ") return;
    e.stopPropagation();
    e.preventDefault();
    b.click();
  };
  return b;
}

export function taskTitle(item, open, { onTask, onMore }) {
  const title = el("span", "t", item.title);
  const done = overTasks(item, open);
  if (!onMore || !(done.length || open.length)) return title;
  const line = el("span", "tasktitle");
  line.append(title);
  const tasks = done.length ? done.concat(open) : open;
  const visit = onTask ?? ((id) => { location.href = taskUrl(id); });
  for (const [i, id] of tasks.slice(0, LIMIT).entries()) {
    const over = i < done.length;
    const mark = link(over ? "taskmark over" : "taskmark", id, () => visit(id));
    if (over) mark.prepend(icon("check", 11));
    mark.title = over ? `${id} is done: open it on the board` : `Open ${id} on the board`;
    line.append(mark);
  }
  const more = link("taskmore", `+${tasks.length}`, () => {
    const first = Number(line.dataset.shown);
    onMore(more, tasks.slice(first).map((id, i) => ({ id, done: first + i < done.length })), visit);
  });
  more.setAttribute("aria-haspopup", "menu");
  more.setAttribute("aria-expanded", "false");
  // A change from +9 to +10 must not change the fit while resizing.
  more.style.setProperty("--digits", String(tasks.length).length);
  line.dataset.total = tasks.length;
  line.append(more);
  return line;
}

// Keep the first IDs that fit, reserving part of the line for the title. Offscreen
// marks keep their natural widths so widening the sidebar needs no trial redraws.
function measure({ target, contentRect }) {
  const [title, ...marks] = target.children, more = marks.pop();
  const total = Number(target.dataset.total);
  const gap = parseFloat(getComputedStyle(target).columnGap);
  const room = contentRect.width - Math.min(110, contentRect.width * .35, title.scrollWidth);
  const widths = marks.map((m) => m.getBoundingClientRect().width + gap);
  let used = widths.reduce((a, b) => a + b, 0), count = marks.length;
  const extra = more.getBoundingClientRect().width + gap;
  while (count && used + (count < total ? extra : 0) > room) used -= widths[--count];
  return () => {
    if (target.dataset.shown === String(count)) return;
    target.dataset.shown = count;
    marks.forEach((m, i) => m.classList.toggle("spare", i >= count));
    more.classList.toggle("spare", count === total);
    more.textContent = `+${total - count}`;
    more.title = `Show ${plural(total - count, "more task")}`;
    more.setAttribute("aria-label", more.title);
  };
}

let sizes;
export function watchTaskTitles(frag) {
  sizes ??= new ResizeObserver((entries) => entries.map(measure).forEach((apply) => apply()));
  sizes.disconnect();
  for (const line of frag.querySelectorAll(".tasktitle")) sizes.observe(line);
}
