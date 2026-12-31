// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-02. At tmux's history-limit, the last frame may overlap only a redrawn spinner.
import fs from "node:fs";
import path from "node:path";
import { check, shownPane, slack, until } from "./check.mjs";

// At 50 rows the first trim happens during the burst. The page sees the spinner
// first, then all but one row scroll off and the spinner itself is overwritten.
const output = String.raw`set -e
printf 'limit ready'
read -rsn 1
read height width < <(stty size)
clear
seq 1 1010 | sed 's/^/row /'
printf 'spin 1010'
read -rsn 1
for i in $(seq 1011 1150); do
  printf '\r\033[Krow %d\nspin %d' "$i" "$i"
  if ((i == 1009 + height)); then
    printf ' burst complete'
    read -rsn 1
  elif ((i > 1009 + height)); then
    sleep 0.02
  fi
done
printf '\r\033[Kspun\n'
read -rsn 1
`;

function summary(lines, last) {
  const counts = new Map();
  for (const line of lines) {
    const row = /^row (\d+)$/.exec(line.trim());
    if (row) counts.set(+row[1], (counts.get(+row[1]) ?? 0) + 1);
  }
  const twice = [...counts.keys()].filter((r) => counts.get(r) > 1);
  const missing = Array.from({ length: last - 1000 }, (_, i) => i + 1001).filter((r) => !counts.has(r));
  return { rows: counts.size, duplicates: twice.length, twice: twice.slice(0, 8),
    missing: missing.slice(0, 8), spun: lines.some((s) => s.trim() === "spun") };
}

export async function liveLimit(page, { tmux, work }) {
  const shown = await shownPane(page, { tmux, work });
  const limit = tmux("show", "-gv", "history-limit");
  const file = path.join(work, "spin.sh");
  const select = (id) => page.click(`#sessions .item[data-id$=":${id}"]`);
  let pane;
  try {
    fs.writeFileSync(file, output);
    // Keep the limit through the last capture. Some tmux versions apply a
    // restored global value even to the window just created.
    tmux("set", "-g", "history-limit", "1000");
    pane = tmux("new-window", "-d", "-P", "-F", "#{pane_id}", "-n", "limit", "-c", work, "bash spin.sh");
    if (!/^%\d+$/.test(pane)) throw Error("AC-02 could not start the history-limit pane");
    await select(pane);
    const read = async (last = 1150) => {
      const { history, screen, shown } = await page.evaluate(() => {
        const rows = (sel) => [...document.querySelectorAll(sel)].map((r) => r.textContent.trim());
        return { history: rows("#hist .ln"), screen: rows("#screen .ln"),
          shown: document.querySelector('#sessions .item[aria-current="true"]')?.dataset.id.split(":").pop() };
      });
      return { shown, last, page: summary([...history, ...screen], last), spins: history.filter((t) => t.startsWith("spin")).length };
    };
    let stage;
    const diagnostic = (state) => JSON.stringify({ stage, pane, ...state,
      tmux: summary(tmux("capture-pane", "-p", "-t", pane, "-S", "-").split("\n"), state.last),
      size: tmux("display", "-p", "-t", pane, "#{history_size}/#{history_limit} height=#{pane_height}") });
    try {
      for (stage of ["limit ready", "spin 1010", "burst complete", "spun"]) {
        await page.waitForFunction((marker) => document.getElementById("screen").innerText.includes(marker),
          stage, { timeout: slack(15000) });
        if (stage === "burst complete") {
          const state = await read(1009 + Number(tmux("display", "-p", "-t", pane, "#{pane_height}")));
          const complete = !state.page.duplicates && !state.page.missing.length && !state.spins;
          check("AC-02 the burst that replaces the spinner keeps each row once", complete, complete ? "" : diagnostic(state));
        }
        if (stage !== "spun") tmux("send-keys", "-t", pane, "x");
      }
    } catch (e) {
      check("AC-02 the rows scrolled off at the history's limit reach the page", false, diagnostic(await read()) + " " + e.message);
      return;
    }
    const state = await read();
    const reached = state.shown === pane && state.page.spun && !state.page.missing.length
      && tmux("display", "-p", "-t", pane, "#{history_limit}") === "1000";
    const once = !state.page.duplicates && !state.spins;
    const detail = reached && once ? "" : diagnostic(state);
    check("AC-02 the rows scrolled off at the history's limit reach the page", reached, reached ? "" : detail);
    check("AC-02 at tmux's history-limit each row that scrolled off under a redrawn row is drawn once", once, once ? "" : detail);
    const { width, height } = page.viewportSize();
    if (width < 1000) return;                      // a phone's pane keeps its rows as the view gets shorter
    // the window shorter, then as it was: the rows tmux takes back from its history are no trim of it
    const [rows, held] = ["#{pane_height}", "#{history_size}"].map((f) => () => Number(tmux("display", "-p", "-t", pane, f)));
    const full = rows(), sizes = [];
    try {
      for (const h of [height - 40, height]) {
        await page.setViewportSize({ width, height: h });
        if (!await until(async () => (h === height ? rows() === full : rows() < full) && await page.locator("#screen .ln").count() === rows())) throw Error("AC-02 the page did not take the pane's new height");
        sizes.push(held());
      }
    } finally { await page.setViewportSize({ width, height }); }
    // it proves something only where the smaller count could be a trimmed tenth: over 90% of the limit
    const taller = await read(), kept = sizes[1] < sizes[0] && sizes[1] > 900 && !taller.page.duplicates && !taller.page.missing.length;
    check("AC-02 near tmux's history-limit a pane made taller draws each row once", kept, kept ? "" : `${sizes} ${diagnostic(taller)}`);
  } finally {
    if (/^%\d+$/.test(pane)) tmux("kill-window", "-t", pane);
    tmux("set", "-g", "history-limit", limit);
    fs.rmSync(file, { force: true });
    await select(shown);
  }
}
