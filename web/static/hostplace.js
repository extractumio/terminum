// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A host's folder and project (terminum-remote.md AC-290): an item of its group's menu and its dialog. The folder is
// where the host's [+] opens a window; the project is the board its sessions reach, which a window of its [+] joins.

import { request } from "./requests.js";
import { oneAtATime } from "./dialogs.js";
import { fillSelect } from "./kanbanutil.js";

const $ = (id) => document.getElementById(id);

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

  function open(g) {
    host = g.host;
    const place = g.place || {};
    $("hostplacetitle").textContent = `${g.host}: folder and project`;
    $("hostplacedir").value = place.dir || "";
    fillSelect($("hostplaceproject"), [["", "None"], ...projects().map((p) => [p.id, p.name])], place.project ?? "");
    $("hostplaceerr").textContent = "";
    $("hostplacebox").showModal();
    $("hostplacedir").focus();
  }

  $("hostplacecancel").onclick = () => $("hostplacebox").close();
  // terminumd's refusal shows in the dialog; kept, the dialog closes and the list's next layout carries it
  const save = oneAtATime($("hostplacebox"), async (name) => {
    try {
      await request(send, { t: "hostplace", name, dir: $("hostplacedir").value.trim(), project: $("hostplaceproject").value });
      if (host === name) $("hostplacebox").close();
    } catch (err) {
      $("hostplaceerr").textContent = err.message;
    }
  });
  $("hostplaceok").onclick = (e) => { e.preventDefault(); if (host) save(host); };

  return { item };
}
