#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Claude Code as a Boss's seat sees it, for scripts/e2e_boss.py, which copies it as `claude` into a folder of its own
// first on the seat's PATH; no model. It runs its command line's own hooks and MCP server, draws the measured empty
// input box (terminum-dispatcher.md AS-125), clears its box on Ctrl+C, begins a new conversation on /clear and ends on
// /exit; asked to read its brief (terminum-boss.md AC-320) it reads it. In its folder: `mode` how it starts (ok, fail:
// ends at once with 1, mute: reports no session, draft: with words in its box), `deaf`: it reads no brief, `asleep`: a look
// (AC-324) reaches it and its hooks say nothing of it, `env.json` its test's variables, `starts` a line a start, `prompts` a line a prompt it took, with the brief it read and the context its
// prompt hook gave, `ask-<n>.json` what the test asks of it (a turn begun that only another ask ends among it), answered in
// `said-<n>.json`.
const { spawnSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");

const args = process.argv.slice(2), dir = path.dirname(process.argv[1]);
const opt = (name) => args[args.indexOf(name) + 1];
const mode = fs.readFileSync(path.join(dir, "mode"), "utf8").trim();
const env = { ...process.env, ...JSON.parse(fs.readFileSync(path.join(dir, "env.json"), "utf8")) };
fs.appendFileSync(path.join(dir, "starts"), JSON.stringify({ args, cwd: process.cwd(), pane: process.env.TMUX_PANE }) + "\n");
if (mode === "fail") {
  console.log("You have hit your weekly limit");
  process.exit(1);
}

const settings = JSON.parse(opt("--settings")), server = JSON.parse(opt("--mcp-config")).mcpServers.terminum;
let clears = 0, turns = 0;
function hook(event, fields) {
  const input = JSON.stringify({ session_id: `seat-${process.pid}${clears ? `-${clears}` : ""}`, cwd: process.cwd(), hook_event_name: event, ...fields });
  return spawnSync("sh", ["-c", settings.hooks[event][0].hooks[0].command], { env, input, encoding: "utf8", timeout: 8000 }).stdout;
}
/** Requests to terminum's MCP server, each run from its first line on: their answers in order. */
function mcp(requests) {
  const lines = [{ method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "fake", version: "1" } } }, ...requests]
    .map((r, i) => JSON.stringify({ jsonrpc: "2.0", id: i + 1, ...r }));
  const done = spawnSync(server.command, server.args, { env, input: lines.join("\n") + "\n", encoding: "utf8", timeout: 20000 });
  return done.stdout.trim().split("\n").map((l) => JSON.parse(l)).sort((a, b) => a.id - b.id).map((r) => r.result ?? r.error);
}

const RULE = `\x1b[37m${"─".repeat(60)}\x1b[0m`;
let typed = mode === "draft" ? "hold on" : "";
// its title at rest, by which terminumd knows it once it started anew and has heard none of its hooks
const draw = () => process.stdout.write(`\x1b]0;✳ Claude Code\x07\x1b[2J\x1b[H${["  Claude Code", "", RULE, `\x1b[39m❯ ${typed}\x1b[7m \x1b[0m`, RULE, "  ? for shortcuts"].join("\r\n")}\r\n`);
function entered(text) {
  if (text === "/exit") process.exit(0);
  if (text === "/clear") {
    clears++;
    return hook("SessionStart", { source: "clear" });
  }
  if (text === "Look." && fs.existsSync(path.join(dir, "asleep"))) return;
  const id = /^Your brief is (brief_\d+)\./.exec(text)?.[1], turn = { prompt_id: `p${++turns}` };
  const said = hook("UserPromptSubmit", { ...turn, prompt: text }), context = said ? JSON.parse(said).hookSpecificOutput?.additionalContext ?? null : null;
  const read = id && !fs.existsSync(path.join(dir, "deaf")) ? mcp([{ method: "tools/call", params: { name: "execute_tool", arguments: { name: "get_brief", arguments: { id } } } }])[1].content[0].text : null;
  hook("Stop", { ...turn, last_assistant_message: "Nothing is open." });
  fs.appendFileSync(path.join(dir, "prompts"), JSON.stringify({ text, read, context }) + "\n");
}

process.stdin.setRawMode(true);
process.stdin.on("data", (data) => {
  for (const c of data.toString()) {
    if (c === "\x03") typed = "";
    else if (c === "\r") { const text = typed; typed = ""; if (text) entered(text); }
    else typed += c;
  }
  draw();
});
draw();
if (mode === "ok" || mode === "draft") hook("SessionStart", { source: "startup" });

setInterval(() => {
  for (const name of fs.readdirSync(dir)) {
    const n = /^ask-(\d+)\.json$/.exec(name)?.[1];
    if (!n) continue;
    const ask = JSON.parse(fs.readFileSync(path.join(dir, name), "utf8"));
    fs.rmSync(path.join(dir, name));
    let said = {};
    if (ask.mcp) said = mcp(ask.mcp);
    if (ask.turn === "begin") hook("UserPromptSubmit", { prompt_id: `p${++turns}`, prompt: "Think it over" });
    if (ask.turn === "end") hook("Stop", { prompt_id: `p${turns}`, last_assistant_message: "Nothing is open." });
    const out = path.join(dir, `said-${n}.json`);
    fs.writeFileSync(`${out}.part`, JSON.stringify(said));
    fs.renameSync(`${out}.part`, out);
    if (ask.exit !== undefined) process.exit(ask.exit);
  }
}, 50);
