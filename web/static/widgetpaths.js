// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// File references in a terminal Markdown widget (AC-31). Store the printed path so a
// cached widget resolves it on the pane that is showing it, including on a remote host.
import { tokens } from "./links.js";

/** A Markdown file destination. Schemes, network paths and same-document references are
 *  handled separately. Split before decoding so escaped filename characters survive. */
function localPath(href) {
  if (!href || /^(?:[a-z][a-z\d+.-]*:|\/\/|[?#])/i.test(href)) return null;
  try {
    const path = decodeURIComponent(href.split(/[?#]/)[0]);
    return path && !/[\x00-\x1f\x7f\\]/.test(path) ? path : null;
  } catch { return null; }
}

export function preparePaths(body) {
  for (const a of body.querySelectorAll("a[href]")) {
    const path = localPath(a.getAttribute("href"));
    if (path) {
      a.classList.remove("remote-img");
      a.dataset.path = path;
      a.setAttribute("href", "#");
    }
  }

  const walker = document.createTreeWalker(body, NodeFilter.SHOW_TEXT);
  const prose = [];
  while (walker.nextNode()) {
    if (!walker.currentNode.parentElement.closest("a, pre")) prose.push(walker.currentNode);
  }
  for (const node of prose) {
    for (const tok of tokens(node.data).reverse()) {
      if (tok.kind !== "path") continue;
      const word = node.splitText(tok.start);
      word.splitText(tok.end - tok.start);
      const a = document.createElement("a");
      a.dataset.bare = "";
      a.dataset.path = tok.value;
      word.replaceWith(a);
      a.append(word);
    }
  }
}

/** Only an existing bare path becomes a link. Explicit Markdown links always open. */
export function refreshPaths(widget, files) {
  for (const a of widget.querySelectorAll("a[data-path]")) {
    const there = files.there(a.dataset.path);
    if (!a.hasAttribute("data-bare") || a.hasAttribute("href") === there) continue;
    if (there) a.setAttribute("href", "#");
    else a.removeAttribute("href");
  }
}
