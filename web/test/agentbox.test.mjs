// The web app's view of a coding agent's input box (AC-52): the two rules around the cursor and
// the status lines below them.
import { test } from "node:test";
import assert from "node:assert/strict";
import { inputBox, statusKey } from "../static/agentbox.js";

// "-" a rule, "." text (the prompt right below a rule), " " a blank row
const rows = (s) => [...s].map((c, i) => ({ rule: c === "-", blank: c === " ",
  txt: c === "-" ? "─".repeat(20) : c === " " ? "" : s[i - 1] === "-" ? "❯\u00a0hi" : "  text" }));
const first = (rs, i, txt) => { rs[i].txt = txt; return rs; };

test("Claude Code's box: rules around the cursor, the footer below", () => {
  assert.deepEqual(inputBox(rows("....-.-.."), 5), { top: 4, bottom: 6, end: 8 });
  assert.deepEqual(inputBox(rows("..-...-.  "), 4), { top: 2, bottom: 6, end: 7 }, "a few input rows; blank rows end the footer");
  assert.deepEqual(inputBox(rows("..-.-"), 3), { top: 2, bottom: 4, end: 4 }, "no footer");
});

test("Codex's box between rules (no background answered by the terminal): its prompt is an input's", () => {
  // measured (codex 0.178 in a tmux with no client): a rule, "› text", a rule, two status lines
  assert.deepEqual(inputBox(first(rows("....-.-.."), 5, "› hello world"), 5), { top: 4, bottom: 6, end: 8 });
  assert.deepEqual(inputBox(first(rows("..-...-.."), 3, "› two lines"), 4), { top: 2, bottom: 6, end: 8 }, "the cursor on its next row");
});

test("no box: no cursor, no rule below or above, the cursor on a rule, or much more below", () => {
  assert.equal(inputBox(rows("..-.-."), null), null);
  assert.equal(inputBox(rows("..-..."), 3), null);
  assert.equal(inputBox(rows("....-."), 2), null);
  assert.equal(inputBox(rows("..-.-."), 2), null);
  assert.equal(inputBox(rows("-.-" + ".".repeat(13)), 1), null, "more than 12 rows below is output, not a footer");
  assert.equal(inputBox(rows("-.-..-.."), 1), null, "a rule in what would be the footer");
  assert.deepEqual(inputBox(rows("-" + ".".repeat(19) + "-.. "), 18), { top: 0, bottom: 20, end: 22 }, "a long input: its top rule 18 rows above the cursor (the owner's screen)");
  assert.deepEqual(inputBox(rows("-" + ".".repeat(19) + "-"), 1), { top: 0, bottom: 20, end: 20 }, "and its bottom rule 19 rows below");
  assert.equal(inputBox(first(rows("-" + ".".repeat(19) + "-"), 1, "  output"), 18), null, "far rules without the prompt below the top one: not a box");
  // taller than the screen (measured: 40 rows in a 25-row window): the top rule and the prompt are in the history
  const hist = (rs) => (k) => rs.at(-k), up = rows("-.."), screen = rows(".".repeat(19) + "-..  ");
  for (const r of screen) r.txt = r.txt.replace("❯\u00a0hi", "  text");
  assert.deepEqual(inputBox(screen, 18, hist(up)), { top: -3, bottom: 19, end: 21 }, "the top rule 3 rows up in the history");
  assert.deepEqual(inputBox(first(structuredClone(screen), 0, "❯\u00a0hi"), 18, hist(rows("-"))), { top: -1, bottom: 19, end: 21 }, "the history's last row is the rule: the prompt is the screen's first row");
  assert.equal(inputBox(screen, 18, hist(rows("-"))), null, "and without it there: not a box");
  assert.equal(inputBox(screen, 18), null, "no history: no box");
  assert.equal(inputBox(screen, 18, hist(first(rows("-.."), 1, "  output"))), null, "the history's rule without the prompt below it: not a box");
  const sent = [...rows("-.."), ...rows("." .repeat(3000)).map((r) => ({ ...r, txt: "⏺ output" }))];
  assert.equal(inputBox(screen, 18, hist(sent)), null, "an input sent long ago (its rule and prompt far up, output since): not a box");
  assert.equal(inputBox(first(structuredClone(screen), 5, "⏺ output"), 18, hist(up)), null, "a screen row not under the prompt: output, not a box");
  assert.equal(inputBox(rows("-.-..-.."), 6, () => { throw new Error("asked"); }), null, "a rule above the cursor on the screen: the history is not asked");
  assert.equal(inputBox(rows("...-" + ".".repeat(13)), 1, () => { throw new Error("asked"); }), null, "more than a footer below: the history is not asked");
});

test("the input's first row is the prompt, a menu between rules is not an input", () => {
  assert.deepEqual(inputBox(first(rows("-.-"), 1, "❯"), 1), { top: 0, bottom: 2, end: 2 }, "an empty input (its space trimmed)");
  assert.deepEqual(inputBox(first(rows("-.-"), 1, "! ls"), 1), { top: 0, bottom: 2, end: 2 }, "a shell command");
  assert.deepEqual(inputBox(first(rows("-.-"), 1, "> fix"), 1), { top: 0, bottom: 2, end: 2 }, "older Claude Code's prompt");
  assert.deepEqual(inputBox(first(rows("-..-"), 1, "❯\u00a01. first"), 2), { top: 0, bottom: 3, end: 3 }, "a typed list item");
  // Claude Code's questions (measured, 2.1.x): tabs, the question, its items; ↓ on item 2 sent → and opened the next question
  const menu = first(rows("-" + ".".repeat(19) + "-. ."), 1, "←  ☒ Not needed  ☐ Tracking DB  ✔ Submit  →");
  assert.equal(inputBox(menu, 9), null, "questions: tabs first");
  assert.equal(inputBox(first(rows("-...-"), 1, "❯ 1. Yes"), 2), null, "a menu's chosen item right below the rule");
  assert.equal(inputBox(first(rows("-...-"), 1, "Do you want to proceed?"), 2), null, "a permission");
});

test("a status line is known again when only its numbers changed", () => {
  assert.equal(statusKey("  ~/p ctx:55% lim:-/56% · 1 shell"), statusKey("~/p ctx:61% lim:-/57% · 2 shell"));
  assert.notEqual(statusKey("⏵⏵ bypass permissions on"), statusKey("⏵⏵ accept edits on"));
  assert.equal(statusKey("  ⏵⏵ bypass permissions on (shift+tab to cycle)"), statusKey("⏵⏵ bypass permissions on · 1 shell"), "idle and working: the same line");
  assert.notEqual(statusKey("  /help   Get help with using Claude Code"), statusKey("⏵⏵ bypass permissions on"));
});

test("Claude Code's cursor left below its footer: the caret last seen in the box, else the input's end", async () => {
  const { parkedCaret } = await import("../static/agentbox.js");
  // measured in iTerm2 (Claude Code, tmux -CC, 54 rows): the input in rows 46-48, rules 45 and 50, footer 51-52, cursor (0, 53)
  const screen = () => { const rs = rows("....-...-.. "); rs[7].blank = true; rs[7].txt = ""; rs[5].end = 30; rs[7].end = 0; rs[6].end = 12; return rs; };
  assert.deepEqual(parkedCaret(screen(), 11, null), { row: 7, col: 2 }, "the end of the input's last row (an empty row: after its indent)");
  const rs = screen(); rs[7] = { rule: false, blank: false, txt: "  more", end: 6 };
  assert.deepEqual(parkedCaret(rs, 11, null), { row: 7, col: 6 });
  const seen = { top: 4, bottom: 8, row: 5, col: 9, txt: "❯\u00a0hi" };
  assert.deepEqual(parkedCaret(screen(), 11, seen), { row: 5, col: 9 }, "where it was last seen");
  assert.deepEqual(parkedCaret(screen(), 11, { ...seen, top: 3 }), { row: 7, col: 2 }, "a box seen elsewhere is not this one");
  assert.deepEqual(parkedCaret(screen(), 11, { ...seen, txt: "❯\u00a0hi there" }), { row: 7, col: 2 }, "its row's text changed since (a submit)");
  assert.deepEqual(parkedCaret(screen(), 11, { ...seen, col: 0 }), { row: 5, col: 2 }, "never on the prompt");
  assert.deepEqual(parkedCaret(screen(), 1, seen), { row: 5, col: 9 }, "AC-02 a redraw caught half done, the cursor on the spinner's row above the box: the caret");
  assert.equal(parkedCaret(screen(), 1, null), null, "above a box no caret was seen in: where it is");
  assert.equal(parkedCaret(screen(), 1, { ...seen, txt: "❯\u00a0hi there" }), null, "the caret's row changed since");
  assert.equal(parkedCaret(screen(), 3, { ...seen, top: 3, bottom: 8 }), null, "those rules are not around it now");
  assert.equal(parkedCaret(rows("......... "), 1, seen), null, "its rules gone: the box is gone");
  const tall = rows("-" + ".".repeat(16) + "-.. ");
  assert.deepEqual(parkedCaret(tall, 20, null), { row: 16, col: 2 }, "a tall input (16 rows): the end of its last row");
  assert.deepEqual(parkedCaret(tall, 20, { top: 0, bottom: 17, row: 2, col: 4, txt: "  text" }), { row: 2, col: 4 }, "a tall input: where it was seen, 15 rows above its last");
  const above = rows("-."), over = rows("....-.. ");
  for (const r of over) r.txt = r.txt.replace("❯\u00a0hi", "  text");
  assert.deepEqual(parkedCaret(over, 7, null, (k) => above.at(-k)), { row: 3, col: 2 }, "an input taller than the screen: the end of its last row");
  assert.deepEqual(parkedCaret(over, 7, { top: -2, bottom: 4, row: 1, col: 5, txt: "  text" }, (k) => above.at(-k)), { row: 1, col: 5 }, "and where it was seen");
  assert.equal(parkedCaret(screen(), 6, null), null, "the cursor in the box");
  assert.equal(parkedCaret(screen(), 9, null), null, "on a footer row");
  // after the pane was resized (the page's hot keys opened) Claude Code left it on a status line of its footer
  const learnt = (txt) => txt === screen()[9].txt;
  assert.deepEqual(parkedCaret(screen(), 9, seen, undefined, learnt), { row: 5, col: 9 }, "on a status line learnt while idle: the caret");
  assert.equal(parkedCaret(screen(), 10, seen, undefined, learnt), null, "on a footer row that is no learnt status line (a shell's prompt after it quit)");
  assert.equal(parkedCaret(screen(), -1, null), null, "no cursor");
  assert.equal(parkedCaret(rows("....... "), 7, null), null, "no box");
  assert.equal(parkedCaret(first(rows("-...-.. "), 1, "❯ 1. Yes"), 7, null), null, "below a menu");
  assert.equal(parkedCaret(rows("-.-" + ".".repeat(13) + " "), 16, null), null, "far below the box: output");
});

test("Codex's box between two rules (measured: codex 0.178 in tmux): its prompt, not its menu's chosen item", () => {
  const codex = (s, txt = "› Ask Codex to do anything") => rows(s).map((r) => ({ ...r, txt: r.txt === "❯\u00a0hi" ? txt : r.txt }));
  assert.deepEqual(inputBox(codex("..-.-.. "), 3), { top: 2, bottom: 4, end: 6 });
  assert.deepEqual(inputBox(codex("..-..-.. "), 4), { top: 2, bottom: 5, end: 7 }, "a wrapped input");
  assert.equal(inputBox(codex("..-.-..", "› 1. Trust and continue"), 3), null, "a menu");
});

test("Codex's box: its prompt row on a background of its own between two blank rows, its footer below", async () => {
  const { codexBox, codexStatus } = await import("../static/agentbox.js");
  // measured (codex in tmux, its alternate screen): output, a blank row, "› Ask Codex…" on rgb(30,30,30), a blank row, two status lines
  const r = (txt, bg = null) => ({ rule: false, blank: !txt.trim(), txt, bg });
  const screen = () => [r("• Done."), r(""), r(""), r("› Ask Codex to do anything", "#1e1e1e"), r(""),
    r("  GPT-6.1 high · ~/p · main · Ready · Context 61% left"), r("  ← for agents · ? for shortcuts")];
  assert.deepEqual(codexBox(screen(), 3), { top: 2, bottom: 4, end: 6, bare: true });
  const long = screen();
  long.splice(4, 0, r("  and a second line", "#1e1e1e"));
  assert.deepEqual(codexBox(long, 4), { top: 2, bottom: 5, end: 7, bare: true }, "a long input: its rows of the same background");
  assert.equal(codexBox(screen(), 5), null, "the cursor in the footer");
  const plain = screen(); plain[3].bg = null;
  assert.equal(codexBox(plain, 3), null, "no background of its own");
  const other = screen(); other[3].txt = "$ ls";
  assert.equal(codexBox(other, 3), null, "not its prompt");
  // measured (codex 0.177 in tmux): a line ended in the input, the cursor on its empty next row, which comes blank
  const empty = screen(); empty.splice(4, 0, r(""));
  assert.deepEqual(codexBox(empty, 4), { top: 2, bottom: 5, end: 7, bare: true }, "the cursor on an empty line of the input");
  const gap = screen(); gap.splice(4, 0, r(""), r("  third line", "#1e1e1e"));
  assert.deepEqual(codexBox(gap, 3), { top: 2, bottom: 6, end: 8, bare: true }, "an empty line between two typed ones");
  assert.deepEqual(codexBox(gap, 4), { top: 2, bottom: 6, end: 8, bare: true }, "the cursor on that empty line");
  assert.equal(codexBox(screen(), 1), null, "a blank row of the output: no prompt row above it");
  const parked = screen(); parked.push(r(""));
  assert.equal(codexBox(parked, 7), null, "the cursor on a blank row under the footer");
  const tight = screen(); tight[2] = r("text above");
  assert.equal(codexBox(tight, 3), null, "no blank row above it");
  assert.ok(codexStatus(screen()[5].txt) && codexStatus(screen()[6].txt) && !codexStatus("  /model  choose the model"));
});
