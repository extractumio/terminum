// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The words of a tmux group's header after its name; a host's group whose sessions all stand in
// projects (terminum-remote.md AC-290) is one quiet line saying where they are, instead of an empty
// list under the tmux session's name.
import { el, plural } from "./listparts.js";

/** The one line of host group `g` while it is healthy (attached, `said` nothing, no Reconnect) and
 *  lists no row of its own (`left` empty): how many of its sessions stand in which projects
 *  (`held()`: the project of each), then the project its other sessions reach when not named
 *  already; null while it shows as a group. */
export function hostLine(g, left, said, held) {
  if (!g.host || g.attached || left.length || g.state !== "attached" || said || g.reconnect) return null;
  const projects = held(), names = [...new Set(projects.map((p) => p?.name).filter(Boolean))];
  const where = projects.length ? `${plural(projects.length, "session")} in ${names.join(", ")}` : "no sessions";
  return g.place?.name && !names.includes(g.place.name) ? `${where} · → ${g.place.name}` : where;
}

/** What follows a group's name in its header: its one `line`, or the tmux session's name (a
 *  host's name where it differs from the label), where it is, and the project its sessions reach. */
export function headWords(g, line) {
  const reach = g.place?.name ? `Sessions of this host in no project reach ${g.place.name}'s tasks as workers` : "";
  if (line) return [Object.assign(el("span", "where", line), { title: reach })];
  const words = [];
  if (g.session) words.push(el("span", "tsess", g.session));      // a tmux group: its session's name; the rows name the host
  else if (g.host && g.host !== g.label) words.push(el("span", "host", g.host));
  if (g.where) words.push(el("span", "where", g.where));
  if (reach) words.push(Object.assign(el("span", "where", `→ ${g.place.name}`), { title: reach }));
  return words;
}
