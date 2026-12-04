// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// OSC 8 labels are terminal text with an address attached to a particular run.
// Carry that occurrence through Markdown's gutter removal, wrapping and table repair.
import { hrefToken } from "./links.js";

const prefix = "Osc" + Array.from(crypto.getRandomValues(new Uint32Array(4)), n => n.toString(16)).join("") + "x";
const marker = new RegExp(prefix + "(\\d+)x", "g");
const attributeMarker = new RegExp(marker.source, "gi");

/** Substitute opaque words only for the display source. */
export function markRow(row, links) {
  let text = "", end = 0;
  for (const { start, label, href } of row.runs) {
    text += row.text.slice(end, start) + prefix + links.length + "x";
    links.push({ label, href });
    end = start + label.length;
  }
  return text + row.text.slice(end);
}

/** Number links within their widget, independently of other regions in the scan/cache. */
export function widgetSource(source, links) {
  if (!source?.includes(prefix)) return;
  const own = [];
  source = source.replace(marker, (_, index) => {
    own.push(links[index]);
    return prefix + (own.length - 1) + "x";
  });
  return { source, links: own };
}

/** The row's accepted link runs, in the same UTF-16 offsets as its widget text. */
export function linkRuns(row, text) {
  if (!row.data.h?.length) return;
  const runs = [];
  let pos = 0;
  for (const span of row.el.children) {
    const value = span.textContent.replace(/[︎️]/g, "");
    const href = span.dataset.href, label = value.slice(0, Math.max(0, text.length - pos));
    if (label && href) {
      const prev = runs.at(-1);
      if (prev?.href === href && prev.start + prev.label.length === pos) prev.label += label;
      else runs.push({ start: pos, label, href });
    }
    pos += value.length;
  }
  return runs.length ? runs : undefined;
}

export function restoreLabels(text, links) {
  return text.replace(marker, (_, index) => links[index].label);
}

/** Restore labels as DOM text. Inside literal source or a Markdown link keep its own semantics. */
function restoreLinks(body, links) {
  const walker = document.createTreeWalker(body, NodeFilter.SHOW_TEXT);
  const nodes = [];
  while (walker.nextNode()) if (walker.currentNode.data.includes(prefix)) nodes.push(walker.currentNode);
  for (const node of nodes) {
    for (const m of [...node.data.matchAll(marker)].reverse()) {
      const { label, href } = links[m[1]], tok = hrefToken(href);
      const word = node.splitText(m.index);
      word.splitText(m[0].length);
      word.data = label;
      if (word.parentElement.closest("pre, a")) continue;
      const a = document.createElement("a");
      a.title = tok.value;
      if (tok.kind === "path") { a.dataset.path = tok.value; a.href = "#"; }
      else a.href = tok.value;
      word.replaceWith(a);
      a.append(word);
    }
  }
}

/** Render ordinary Markdown syntax with its original text if it consumed a marker (e.g. a
 *  link destination). Only markers in prose become anchors; no marker supplies a DOM attribute. */
export function drawMarkdown(body, region, render) {
  if (!region.links) { body.innerHTML = render(region.text); return; }
  const labels = text => restoreLabels(text, region.links);
  let source = region.source;
  for (let pass = 0; pass < 2; pass++) {
    body.innerHTML = render(source, labels);
    const inSyntax = new Set();
    for (const el of body.querySelectorAll("*")) {
      for (const attr of el.attributes) {
        for (const m of attr.value.matchAll(attributeMarker)) inSyntax.add(m[1]);
      }
    }
    if (!inSyntax.size) { restoreLinks(body, region.links); return; }
    source = source.replace(marker, (word, i) => inSyntax.has(i) ? region.links[i].label : word);
  }
  body.innerHTML = render(region.text);
}
