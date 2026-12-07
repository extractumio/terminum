// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A host's folder and project (terminum-remote.md AC-290): an item of its group's menu and its dialog. The folder is
// where the host's [+] opens a window; the project is the board its sessions reach, which a window of its [+] joins.

import { request } from "./requests.js";
import { oneAtATime } from "./dialogs.js";
import { fillSelect } from "./kanbanutil.js";
import { el } from "./listparts.js";

const $ = (id) => document.getElementById(id);

const MARKUP = `<form method="dialog">
  <div class="dhead"><h2 id="hostplacetitle"></h2><button class="icon x" type="button" title="Close (Esc)" aria-label="Close"><svg class="lu" viewBox="0 0 24 24" aria-hidden="true" style="--s:16px"><path d="M18 6 6 18"/><path d="m6 6 12 12"/></svg></button></div>
  <p>Its [+] opens a window in the folder. With a project, that window joins it, and every session on the host reaches the project's tasks.</p>
  <label class="fieldrow">Folder <input id="hostplacedir" class="field" type="text" maxlength="1000" placeholder="~/work/api" autocomplete="off" autocapitalize="off" autocorrect="off" spellcheck="false"></label>
  <label class="fieldrow">Project <select id="hostplaceproject" class="field"></select></label>
  <p id="hostplaceerr" role="alert"></p>
  <div class="actions">
    <button id="hostplacecancel" type="button">Cancel</button>
    <button id="hostplaceok" value="ok" type="submit" class="primary">Save</button>
  </div>
</form>`;

/** Wires the dialog; `projects()`: the session list's projects [{id, name}]. */
export function hostPlace({ send, projects }) {
  let host = null;

  /** Its menu item, for an attached host's own group. */
  function item(g, hide) {
    if (g.state !== "attached" || g.attached) return [];
    const b = document.createElement("button");
    b.type = "button"; b.dataset.action = "place"; b.textContent = "Folder and project…";
    b.onclick = () => { hide(); open(g); };
    return [b];
  }

  /** The dialog, put in the page on its first open. */
  function dialog() {
    let box = $("hostplacebox");
    if (box) return box;
    box = el("dialog", "box dlg");
    box.id = "hostplacebox";
    box.dataset.size = "ask";
    box.setAttribute("aria-labelledby", "hostplacetitle");
    box.innerHTML = MARKUP;
    document.body.append(box);
    $("hostplacecancel").onclick = () => box.close();
    // terminumd's refusal shows in the dialog; kept, the dialog closes and the list's next layout carries it
    const save = oneAtATime(box, async (name) => {
      try {
        await request(send, { t: "hostplace", name, dir: $("hostplacedir").value.trim(), project: $("hostplaceproject").value });
        if (host === name) box.close();
      } catch (err) {
        $("hostplaceerr").textContent = err.message;
      }
    });
    $("hostplaceok").onclick = (e) => { e.preventDefault(); if (host) save(host); };
    return box;
  }

  function open(g) {
    const box = dialog();
    host = g.host;
    const place = g.place || {};
    $("hostplacetitle").textContent = `${g.host}: folder and project`;
    $("hostplacedir").value = place.dir || "";
    fillSelect($("hostplaceproject"), [["", "None"], ...projects().map((p) => [p.id, p.name])], place.project ?? "");
    $("hostplaceerr").textContent = "";
    box.showModal();
    $("hostplacedir").focus();
  }

  return { item };
}
