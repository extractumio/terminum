// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The ways between the session page and the board.
import { el, read, write } from "./listparts.js";
import { foundBy } from "./marktext.js";

const SELECTION = "tm.taskselection";

export const taskUrl = (id) => `/kanban/${id}`;
/** The board, on `project` when one is named. */
export const boardUrl = (project) => (project ? `/kanban/?project=${encodeURIComponent(project)}` : "/kanban/");

/** The board's new-task window, for a session and its project (AC-106), a subtask of `parent` (AC-112). */
export const newTaskUrl = (session, project, parent) => `/kanban/?new=1&session=${encodeURIComponent(session)}${project ? `&for=${encodeURIComponent(project)}` : ""}${parent ? `&parent=${encodeURIComponent(parent)}` : ""}`;

/** The board with the window of agent `id`, or of the routine `key` ("SCH-1"), open (AC-150). */
export const agentUrl = (id) => `/kanban/?agent=${encodeURIComponent(id)}`;
export const routineUrl = (key) => `/kanban/?routine=${encodeURIComponent(key)}`;

/** A part of an address, as readable as it can stay: its colons kept (AC-134). */
const readable = (part) => encodeURIComponent(part).replaceAll("%3A", ":");

/** A session's own address on its page: `#/<key>/` (AC-134). */
export const sessionHash = (key) => `#/${readable(key)}/`;

/** A link to session `key`'s page. */
export const sessionLink = (key, words = "Open the session") => Object.assign(el("a", "linklike", words), { href: sessionUrl(key) });
/** The session page showing session `key`; `then` "plan": with its Plan pane open; "msg:<id>": that sent
 *  message in view (terminum.md AC-151); "line:<n>:<text>": that text in view, looked for nearest line n (AC-116). */
export const sessionUrl = (key, then) => `/sessions/${then ? `?then=${readable(then).replaceAll("(", "%28").replaceAll(")", "%29")}` : ""}${sessionHash(key)}`;   // a Markdown link holds it whole

/** The words a record's line is found by again: its first line, as a link can carry them. */
export const lineWords = (record) => (foundBy(record) ?? "").split("\n").map((l) => l.trim()).find(Boolean)?.slice(0, 80) ?? "";

/** The session this page's address names, if any. */
export function addressedSession() {
  const said = /^#\/(.+?)\/?$/.exec(location.hash)?.[1];
  try { return said ? decodeURIComponent(said) : null; } catch { return null; }
}

/** What that window takes, once; in private mode it opens empty. */
export const leaveSelection = (text) => write(SELECTION, text);

export function takeSelection() {
  const text = read(SELECTION) ?? "";
  write(SELECTION, null);
  return text;
}

/** The Boss panel of a project (bosspanel.js). */
export const panelUrl = (project) => `/boss/?project=${encodeURIComponent(project)}`;
/** Its questions to the owner, on it (bosscards.js). */
export const forYouUrl = (project) => `${panelUrl(project)}#foryou`;
