// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A host's group in the list (terminum-remote.md AC-81, AC-290): its state, the words after its
// name, and where it stands: at the foot of the project holding all its sessions, as one quiet
// line when its sessions stand in projects, else as a group of its own rows.
import { el, plural } from "./listparts.js";

/** The servers that stall now (navtools.js `showStall`): server id -> [what, since]; each said in its group (AC-132). */
export const stalls = new Map();

/** The shown pane's server is cut off or not read yet: its list says nothing of that pane (AC-81, AC-132). */
export function serverDown(groups, id) {
  const [, host, socket] = id.split(":");
  return groups.some((g) => g.server === `${host}:${socket}` && (g.state === "reconnecting" || g.state === "failed"));
}

/** A host group's state, on a line under its name (AC-81): "" when attached, unless its record
 *  changed and is not used yet (AC-87); terminumd's `why` says "reconnecting (2 s)" or ssh's
 *  last line, which can be long. */
export function hostState(g) {
  if (g.state === "attached") return stalls.has(g.server) ? "not responding" : g.why || "";
  if (g.state === "reconnecting") return g.why || "reconnecting";
  if (g.state === "failed") return g.why || "failed";
  if (g.state === "off") return "off";
  if (g.state === "absent") return g.why || "not running";
  return "";
}

/** Attached and saying nothing: no stall, no record waiting (AC-87), no Reconnect (AC-81). */
const healthy = (g, said) => g.state === "attached" && !said && !g.reconnect;

/** The hosts drawn at a project's foot (AC-290): a host's group listing no row of its own whose
 *  sessions (`held(g)`: the project of each) all stand in one project the list shows:
 *  {inside: project id -> groups, placed: those groups}. */
export function hostsInside(groups, leftOf, held, show) {
  const inside = new Map(), placed = new Set();
  for (const g of groups) {
    if (!g.host || g.attached || leftOf(g).length) continue;
    const [p, ...rest] = held(g);
    if (!p || rest.some((x) => x !== p) || !show(p)) continue;
    inside.set(p.id, [...(inside.get(p.id) ?? []), g]);
    placed.add(g);
  }
  return { inside, placed };
}

/** The words of a host at project `p`'s foot: "connected" while healthy (its state says the rest,
 *  under it), then the project its other sessions reach when not `p`. */
export function innerLine(g, said, p) {
  const ok = healthy(g, said) ? "connected" : "";
  return [ok, g.place?.name && g.place.name !== p.name ? `→ ${g.place.name}` : ""].filter(Boolean).join(" · ");
}

/** The one line of host group `g` while it is healthy (attached, `said` nothing, no Reconnect) and
 *  lists no row of its own (`left` empty): how many of its sessions stand in which projects
 *  (`held()`: the project of each), then the project its other sessions reach when not named
 *  already; null while it shows as a group. */
export function hostLine(g, left, said, held) {
  if (!g.host || g.attached || left.length || !healthy(g, said)) return null;
  const projects = held(), names = [...new Set(projects.map((p) => p?.name).filter(Boolean))];
  const where = projects.length ? `${plural(projects.length, "session")} in ${names.join(", ")}` : "no sessions";
  return g.place?.name && !names.includes(g.place.name) ? `${where} · → ${g.place.name}` : where;
}

/** What follows a group's name in its header: its one `line` ("" at a project's foot: no words),
 *  or with none (null) the tmux session's name (a host's name where it differs from the label),
 *  where it is, and the project its sessions reach. */
export function headWords(g, line) {
  const reach = g.place?.name ? `Sessions of this host in no project reach ${g.place.name}'s tasks as workers` : "";
  if (line != null) return line ? [Object.assign(el("span", "where", line), { title: reach })] : [];
  const words = [];
  if (g.session) words.push(el("span", "tsess", g.session));      // a tmux group: its session's name; the rows name the host
  else if (g.host && g.host !== g.label) words.push(el("span", "host", g.host));
  if (g.where) words.push(el("span", "where", g.where));
  if (reach) words.push(Object.assign(el("span", "where", `→ ${g.place.name}`), { title: reach }));
  return words;
}
