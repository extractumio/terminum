// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A host's folder and project (terminum-remote.md AC-290): an item of its group's menu and its dialog. The folder is
// where the host's [+] opens a window; the project is the board its sessions reach, which a window of its [+] joins.

import { request } from "./requests.js";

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
    const pick = $("hostplaceproject");
    const none = new Option("None", "");
    pick.replaceChildren(none, ...projects().map((p) => new Option(p.name, p.id)));
    pick.value = projects().some((p) => p.id === place.project) ? place.project : "";
    $("hostplaceerr").textContent = "";
    $("hostplaceok").disabled = false;
    $("hostplacebox").showModal();
    $("hostplacedir").focus();
  }

  $("hostplacecancel").onclick = () => $("hostplacebox").close();
  // terminumd's refusal shows in the dialog; kept, the dialog closes and the list's next layout carries it
  $("hostplaceok").onclick = async (e) => {
    e.preventDefault();
    if (!host) return;
    const ok = $("hostplaceok");
    ok.disabled = true;
    try {
      await request(send, { t: "hostplace", name: host, dir: $("hostplacedir").value.trim(), project: $("hostplaceproject").value });
      $("hostplacebox").close();
    } catch (err) {
      $("hostplaceerr").textContent = err.message;
    } finally {
      ok.disabled = false;
    }
  };

  return { item };
}
