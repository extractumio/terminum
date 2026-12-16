// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Settings' "Show task sessions" (terminum-dispatcher.md AC-305): whether the session list, the session page's and
// the board's, has the sessions Dispatcher runs tasks in. Off, the default: only the user's own; a task's session
// opens from its card, and its row stands in the list while the page shows it.

let on = false;

/** terminumd's word of it (`settings`' page.taskSessions); true when it changed: the list is drawn again. */
export function showTaskSessions(now) {
  const was = on;
  on = now === true;
  return was !== on;
}

/** `groups` as the list has them: without the sessions of tasks' runs (terminumd's `taskRun`, the key of the run's
 *  pane, on its window's panes and their quick shells too) unless Settings shows them; the run's that holds the shown
 *  session `current` stay while it is shown. A group nothing leaves is the same object. */
export function listed(groups, current) {
  if (on) return groups;
  let open;
  if (current) for (const g of groups) open ??= g.items.find((it) => it.id === current)?.taskRun;
  const stays = (it) => !it.taskRun || it.taskRun === open;
  return groups.map((g) => (g.items.every(stays) ? g : { ...g, items: g.items.filter(stays) }));
}
