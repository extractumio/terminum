// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-307 … AC-311. Thread selection belongs to the reader. A composer always captures a specific message.
import { pageColors } from "./contrast.js";
import { withScheme } from "./schemes.js";
import { $, api } from "./msgpage.js";
import { splitter } from "./splitter.js";
import { el, part, iconButton, read, write } from "./listparts.js";
import { icon } from "./icons.js";
import { button, fillSelect, shortStamp, stamp } from "./kanbanutil.js";
import { settings, why, hub, confirmChoice, dismiss } from "./hubsettings.js";

const rows = $("threads"), reader = $("reader"), preview = $("preview"), field = $("query");
let sources = [], items = [], view = "", offset = 0, target = "", filterTimer;
let listing = 0, reading = 0, observer, currentRow;
const drafts = new Map(), pending = new Set(), intents = new Map();
const sourceOf = (row) => sources.find((s) => s.id === row.source);
const rank = (r) => el("span", "hrank hp" + r.priority, "P" + r.priority);
const key = (name, fn) => button("textkey", name, fn);
const small = (text) => el("span", "msum", text);

// Keep a share of the space left after a file opens. A narrower viewport never overwrites it.
function readerWidth() {
  const grip = $("hubgrip"), panes = $("hubpanes");
  const min = 300, listMin = 280, saved = read("hubReaderShare");
  grip.setAttribute("aria-valuemin", String(min));
  let share = Number.isFinite(saved) && saved > 0 && saved < 1 ? saved : 0.5;
  function set(px, save) {
    const total = panes.clientWidth;
    if (!grip.offsetWidth || !total) return;
    const max = total - listMin, width = Math.max(min, Math.min(max, px));
    panes.style.setProperty("--reader-w", width + "px");
    grip.setAttribute("aria-valuenow", String(Math.round(width)));
    if (save) write("hubReaderShare", share = width / total);
  }
  splitter(grip, { size: () => reader.getBoundingClientRect().width, set, reverse: () => true,
    reset: () => set(panes.clientWidth / 2, true) });
  new ResizeObserver(() => {
    if (!grip.offsetWidth) return;
    grip.setAttribute("aria-valuemax", String(panes.clientWidth - listMin));
    set(panes.clientWidth * share, false);
  }).observe(panes);
}

function report(e) {
  $("huberror").textContent = e?.message ?? "";
  $("huberror").hidden = !e;
}

function closeFile() {
  preview.hidden = true;
  preview.replaceChildren();
}

function clear() {
  ++reading;
  observer?.disconnect();
  target = "";
  currentRow = null;
  closeFile();
  $("hub").classList.remove("open");
  reader.replaceChildren(el("p", "mempty", "Select a conversation to read it here."));
  for (const b of rows.children) b.removeAttribute("aria-current");
}

function entry(row) {
  const s = sourceOf(row);
  const b = button("hub-entry" + (row.unread ? " unread" : ""), "", () => openThread(row));
  b.setAttribute("aria-current", String(row.id === currentRow?.id));
  const status = row.uncertain ? "Unconfirmed" : row.pending ? row.pending + " open" : "";
  b.append(part("span", "hrow msum", rank(row), el("span", "mgrow", s.kind + " · " + s.label),
    small(status), small(shortStamp(row.at))),
    el("span", "hsubject", row.title), el("span", "msum hpreview", row.summary));
  return b;
}

function changeFilter() {
  clearTimeout(filterTimer);
  ++listing;
  offset = 0;
  clear();
  rows.replaceChildren();
  $("paging").replaceChildren();
  filterTimer = setTimeout(refresh, 180);
}

function draw(total, source) {
  $("total").textContent = total;
  $("hubstatus").textContent = sources.filter((s) => s.active).length + " enabled";
  fillSelect($("source"), [["", "All connections"], ...sources.map((s) => [s.id, s.kind + " · " + s.label])], source);
  $("hubviews").replaceChildren(...[["", "Inbox"], ["pending", "Needs reply"], ["archive", "Archive"]].map(([id, name]) => {
    const b = button("", name, () => { view = id; changeFilter(); });
    b.setAttribute("aria-pressed", String(view === id));
    return b;
  }));
  rows.replaceChildren(...items.map(entry));
  if (!items.length) rows.append(sources.length ? el("p", "mempty", "No matching conversations.")
    : key("Add connection", () => settings(sources, refresh)));
  const move = (delta) => { offset += delta; clear(); rows.scrollTop = 0; refresh(); };
  $("paging").replaceChildren();
  if (offset > 0) $("paging").append(key("Previous", () => move(-50)));
  if (total > offset + 50) $("paging").append(key("Next", () => move(50)));
}

async function refresh() {
  const mine = ++listing, source = $("source").value;
  try {
    const page = await hub("list", { query: field.value, source, view, offset });
    if (mine !== listing) return;
    if (source && !page.sources.some((s) => s.id === source)) { $("source").value = ""; changeFilter(); return; }
    if (!page.items.length && offset) { offset = 0; return refresh(); }
    const changed = JSON.stringify([items, sources]) !== JSON.stringify([page.items, page.sources]);
    sources = page.sources;
    items = page.items;
    if (changed || !rows.childElementCount || !items.length || $("total").textContent !== String(page.total)) draw(page.total, source);
    const row = items.find((r) => r.id === currentRow?.id);
    if (row && currentRow && (row.latest !== currentRow.latest || row.pending !== currentRow.pending ||
        row.claims !== currentRow.claims || row.receipts !== currentRow.receipts || row.urgency !== currentRow.urgency ||
        row.priority !== currentRow.priority || row.manual !== currentRow.manual || row.message !== currentRow.message)) {
      openThread(row, true);
    } else if (currentRow?.id && !row && (!sourceOf(currentRow ?? {}) || view !== "" || field.value)) clear();
    else if (!currentRow?.id && items.length && !field.value && matchMedia("(min-width:861px)").matches) openThread(items[0]);
    if ($("hubstatus").dataset.stale) { delete $("hubstatus").dataset.stale; report(); }
  } catch (e) {
    if (mine === listing) { $("hubstatus").dataset.stale = "1"; report(e); }
  }
}

function fileViewer(file) {
  const close = iconButton("icon", "x", "Close file", "Close preview", closeFile);
  preview.replaceChildren(part("div", "hrow", icon("folder"), el("h2", "mgrow", file.name), close),
    el("pre", "hscroll", file.text), small("Text · read only"));
  preview.hidden = false;
  close.focus();
}

async function archive(row) {
  try {
    await hub("archive", { id: row.id, on: view !== "archive" });
    if (currentRow?.id === row.id) clear();
    report();
    refresh();
  } catch (e) { report(e); }
}

function message(m, source) {
  const e = m.event;
  const node = el("article", "hub-msg");
  node.dataset.message = m.id;
  node.append(part("h3", "hrow", el("span", "mgrow", e.author || source.label), small(stamp(m.at))),
    el("strong", "", e.title), el("p", "", e.text));
  if (e.file) node.append(button("textkey hwrap", e.file.name, () => fileViewer(e.file)));
  if (m.answer) {
    const label = m.delivery || "Answer saved";
    node.append(part("div", "hown", part("h3", "hrow", "You", small(stamp(m.answer.at) + " · " + label)),
      el("p", "", m.answer.value)));
  } else if (m.state === "pending") {
    node.append(key(drafts.has(m.id) ? "Resume draft" : "Reply here", () => compose(m, source)));
    node.append(key("No reply", () => dismiss(source, m, refresh)));
    if (e.expires_at) node.append(small("Expires " + stamp(e.expires_at)));
  } else if (m.state !== "none") node.append(small(m.state));
  if (m.state !== "pending" && drafts.has(m.id)) {
    node.append(el("pre", "hown", "Unsent draft — " + drafts.get(m.id)));
  }
  if (!m.seen) observer.observe(node);
  return node;
}

function markVisible(feed) {
  observer?.disconnect();
  observer = new IntersectionObserver((entries, io) => {
    const ids = [];
    for (const { target: node, isIntersecting } of entries) {
      if (!isIntersecting || document.hidden || !node.isConnected || io !== observer) continue;
      io.unobserve(node);
      ids.push(node.dataset.message);
    }
    while (ids.length) hub("seen", { ids: ids.splice(0, 100) }).catch(report);
  }, { root: feed });
}

function compose(m, source) {
  const footer = $("compose"), e = m.event, id = m.id, threadId = currentRow?.id;
  target = id;
  const to = source.label + " · " + (e.target || e.author || source.kind);
  footer.hidden = false;
  footer.replaceChildren(part("div", "hrow", icon("corner-left-up"), el("strong", "mgrow", to)), small(e.title));
  if (e.due_at) footer.append(small("Due " + stamp(e.due_at)));
  const buttons = el("div", "hrow");
  const input = el("textarea", "field");
  async function send(value) {
    if (!value.trim() || pending.has(id)) return;
    const saved = intents.get(id);
    const intent = saved?.value === value ? saved.intent : crypto.randomUUID();
    intents.set(id, { intent, value });
    pending.add(id);
    input.disabled = true;
    buttons.inert = true;
    try {
      await hub("answer", { id, intent, value });
      if (drafts.get(id) === value) drafts.delete(id);
      intents.delete(id);
      report();
      if (target === id) { target = ""; footer.hidden = true; }
      await refresh();
      if (currentRow?.id === threadId && currentRow && !items.some((r) => r.id === currentRow?.id)) openThread(currentRow, true);
    } catch (e) { report(e); }
    finally { pending.delete(id); input.disabled = false; buttons.inert = false; }
  }
  if (e.response.kind === "choice") {
    for (const c of e.response.choices) buttons.append(button("textkey hwrap", c.label, () => confirmChoice(source, e, c, send)));
  } else {
    input.placeholder = "Write a reply…";
    input.setAttribute("aria-label", "Reply");
    input.rows = 3;
    input.value = drafts.get(id) ?? "";
    const submit = button("textkey primary", "Send", () => send(input.value));
    submit.disabled = !input.value.trim();
    input.oninput = () => {
      if (input.value) drafts.set(id, input.value); else drafts.delete(id);
      submit.disabled = !input.value.trim();
    };
    input.onkeydown = (ev) => {
      if ((ev.metaKey || ev.ctrlKey) && ev.key === "Enter" && !ev.isComposing) { ev.preventDefault(); submit.click(); }
    };
    buttons.append(el("span", "msum mgrow", "⌘ / Ctrl + Enter"), submit);
    footer.append(input);
  }
  footer.append(buttons);
}

async function openThread(row, keep = false) {
  const source = sourceOf(row);
  if (currentRow?.id !== row.id) clear();
  const ticket = ++reading;
  currentRow = row;
  $("hub").classList.add("open");
  for (const [i, b] of [...rows.children].entries()) b.setAttribute("aria-current", String(items[i]?.id === row.id));

  try {
    const page = await hub("thread", { id: row.id, focus: (keep && target) || row.message });
    if (ticket !== reading) return;
    const scroll = reader.querySelector(".hub-feed")?.scrollTop, focused = document.activeElement;
    const caret = focused instanceof HTMLTextAreaElement ? [focused.selectionStart, focused.selectionEnd] : null;
    const head = part("div", "hrow hub-title", iconButton("icon hback", "chevron-left", "Back", "Back to Inbox", clear),
      el("h2", "mgrow", row.title), key("Why P" + row.priority + "?", () => why(row, source, refresh)),
      key(view === "archive" ? "Restore" : "Archive", () => archive(row)));
    const feed = el("div", "hub-feed hscroll");
    markVisible(feed);
    const footer = el("div", "hcompose");
    footer.id = "compose";
    footer.hidden = true;
    reader.replaceChildren(head, feed, footer);
    let before = page.items[0]?.seq;
    const pinned = page.pinned && message(page.pinned, source);

    const earlier = key("Earlier messages", async () => {
      try {
        earlier.disabled = true;
        const previous = await hub("thread", { id: row.id, before });
        if (reading !== ticket) return;
        const height = feed.scrollHeight;
        before = previous.items[0]?.seq;
        if (pinned && previous.items.some((m) => m.id === page.pinned.id)) pinned.remove();
        earlier.after(...previous.items.map((m) => message(m, source)));
        earlier.hidden = !previous.more;
        feed.scrollTop += feed.scrollHeight - height;
      } catch (e) { report(e); }
      finally { earlier.disabled = false; }
    });
    earlier.hidden = !page.more;
    if (pinned) feed.append(pinned);
    feed.append(earlier, ...page.items.map((m) => message(m, source)));
    const chosen = [...page.items, ...(page.pinned ? [page.pinned] : [])].find((m) => m.id === (keep && target || row.message) && m.state === "pending");
    if (chosen) compose(chosen, source);
    else target = "";
    feed.scrollTop = keep ? scroll ?? 0 : feed.scrollHeight;
    if (!keep) feed.querySelector('[data-message="' + row.message + '"]')?.scrollIntoView({ block: "nearest" });
    if (caret && keep && $("compose").querySelector("textarea")) {
      const area = $("compose").querySelector("textarea");
      area.focus({ preventScroll: true });
      area.setSelectionRange(...caret);
    }
  } catch (e) { if (ticket === reading) report(e); }
}

readerWidth();
$("hubsettings").onclick = () => settings(sources, refresh);
$("reload").append(icon("history"));
$("reload").onclick = () => { report(); refresh(); };
field.oninput = changeFilter;
$("source").onchange = changeFilter;
document.addEventListener("keydown", (e) => {
  if ($("hubbox").open) return;
  if (e.key === "Escape") { if (!preview.hidden) closeFile(); else clear(); }
  if (e.key === "/" && !e.target.matches("input,textarea,select")) { e.preventDefault(); field.focus(); }
});
document.addEventListener("visibilitychange", () => { if (!document.hidden) refresh(); });
clear();
api("/api/hub/theme").then(({ theme, scheme }) => pageColors(withScheme(theme, scheme))).catch(report);
refresh();
setInterval(() => { if (!document.hidden && !$("hubbox").open) refresh(); }, 10000);
