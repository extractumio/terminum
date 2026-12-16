// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Any folder in the tree (AC-275): "Open folder…" takes a typed path and the tree shows that
// folder in the pane's place, kept in the pane's workspace (`browse`) through a cd, a pane
// switch or a reload, until Back shows the pane's folder again. The folders opened so are kept
// (this browser's, per host, the newest first) and listed under the field: a press, or ↓ ↑ and
// Enter, shows one again; typed words narrow the list; × forgets one.

import { api, isPage, type Page } from "./api";
import { PIN_HOME, PIN_HOST } from "./embed";
import { basename, matchFolders, rememberFolder, tildePath, typedFolder } from "./paths";

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;

export interface BrowseHost {
  /** the folder the tree shows now, and the pane's own */
  shown(): string;
  pane(): string;
  /** show `path` (null: the pane's folder again) */
  go(path: string | null): Promise<void>;
  focusTree(): void;
}

const KEPT = `tm.folders:${PIN_HOST ?? ""}`;
/** The folders opened before on this host, the newest first; a store that cannot be read holds none. */
function kept(): string[] {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(KEPT) ?? "[]");
    return Array.isArray(v) ? v.filter((p): p is string => typeof p === "string" && p.startsWith("/")) : [];
  } catch { return []; }
}
const keep = (list: string[]) => { try { localStorage.setItem(KEPT, JSON.stringify(list)); } catch { /* a private window: this visit only */ } };

/** The header's Open folder button, its path field with the folders opened before, and the Back button. */
export class Browse {
  private field = $<HTMLInputElement>("goto");
  private why = $("goto-why");
  private list = $("goto-list");
  private asked = 0;   // the newest Enter: an older check's answer is dropped
  private known: string[] = [];   // the folders opened before, as the list was read
  private shownRows: string[] = [];
  private on = -1;                // the row ↓ ↑ stand on, -1: the field's own text

  constructor(private host: BrowseHost) {
    $("browse").onclick = () => this.setOpen(!$("browse").classList.contains("on"));
    $("back").onclick = () => void host.go(null);
    this.field.addEventListener("input", () => { this.say(""); this.draw(); });
    this.field.addEventListener("keydown", (e) => {
      if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); this.setOpen(false); host.focusTree(); }
      if (e.key === "Enter") { e.preventDefault(); void this.submit(this.shownRows[this.on]); }
      if ((e.key === "ArrowDown" || e.key === "ArrowUp") && this.shownRows.length) {
        e.preventDefault();
        const n = this.shownRows.length + 1, at = (this.on + 1 + (e.key === "ArrowDown" ? 1 : n - 1)) % n - 1;   // past the ends: the field's own text
        this.stand(at);
      }
    });
    // a press on a row keeps the field's focus; × forgets its folder
    this.list.addEventListener("mousedown", (e) => e.preventDefault());
    this.list.addEventListener("click", (e) => {
      const row = (e.target as HTMLElement).closest<HTMLElement>(".opt"), path = row?.dataset.p;
      if (!path) return;
      if ((e.target as HTMLElement).closest(".forget")) {
        this.known = kept().filter((p) => p !== path);
        keep(this.known);
        return this.draw();
      }
      void this.submit(path);
    });
  }

  /** Back is offered while a chosen folder is shown, and names the pane's folder it goes to. */
  render(browsing: boolean) {
    $("back").hidden = !browsing;
    $("back").title = `Back to the session's folder: ${this.host.pane()}`;
  }

  /** The path field opens holding the shown folder; closing it drops a pending check. */
  private setOpen(on: boolean) {
    this.asked++;
    this.field.hidden = !on;
    $("browse").classList.toggle("on", on);
    this.say("");
    this.list.hidden = true;
    if (!on) return;
    this.known = kept();
    const shown = this.host.shown();
    this.field.value = shown === "/" ? "/" : shown + "/";
    this.field.focus();
    this.field.setSelectionRange(this.field.value.length, this.field.value.length);
    this.draw();
  }

  /** The folders opened before that the field's text may mean, each by its name and where it is. */
  private draw() {
    this.shownRows = matchFolders(this.known, this.field.value, this.host.shown(), PIN_HOME);
    this.on = -1;
    const hint = document.createElement("div");
    hint.className = "hint";
    hint.textContent = "Opened before";
    this.list.replaceChildren(hint, ...this.shownRows.map((path, i) => {
      const row = document.createElement("div"), p = document.createElement("bdi"), name = document.createElement("b"), x = document.createElement("button");
      row.className = "opt"; row.id = `goto-opt-${i}`; row.dataset.p = path; row.title = path;
      row.setAttribute("role", "option");
      const said = tildePath(path, PIN_HOME), cut = said === "/" || said === "~" ? 0 : said.length - basename(path).length;
      name.textContent = said.slice(cut);
      p.append(said.slice(0, cut), name);
      const where = document.createElement("span");
      where.className = "p";
      where.append(p);
      x.type = "button"; x.className = "forget"; x.textContent = "×"; x.tabIndex = -1;
      x.title = "Forget this folder"; x.setAttribute("aria-label", `Forget ${path}`);
      row.append(where, x);
      return row;
    }));
    this.list.hidden = !this.shownRows.length;
    this.field.removeAttribute("aria-activedescendant");
  }

  private stand(at: number) {
    this.list.querySelector(".opt.on")?.classList.remove("on");
    this.on = at;
    const row = at < 0 ? null : this.list.querySelector<HTMLElement>(`#goto-opt-${at}`);
    row?.classList.add("on");
    row?.scrollIntoView({ block: "nearest" });
    if (row) this.field.setAttribute("aria-activedescendant", row.id); else this.field.removeAttribute("aria-activedescendant");
  }

  private say(text: string) {
    this.why.textContent = text;
    this.field.toggleAttribute("aria-invalid", !!text);
  }

  /** The typed folder, or `picked` of the list, is read once first: what cannot be listed says why
   *  here, the field kept; one shown is remembered as opened. */
  private async submit(picked?: string) {
    const run = ++this.asked;
    const typed = picked ? { path: picked } : typedFolder(this.field.value, this.host.shown(), PIN_HOME);
    if ("error" in typed) return this.say(typed.error);
    let why: string | null;
    try {
      const r = await api<Page>("GET", "/api/ls", { query: { path: typed.path, offset: 0, limit: 1 }, is: isPage });
      why = r.status === "error" ? r.error ?? "not readable" : null;
    } catch (e) { why = (e as Error).message; }
    if (run !== this.asked) return;
    if (why) return this.say(`${typed.path}: ${why}`);
    this.setOpen(false);
    keep(rememberFolder(kept(), typed.path));
    await this.host.go(typed.path);
    this.host.focusTree();
  }
}
