// A report's words as its pane shows and passes them on (terminum-reports.md AC-268, AC-270): its Outcome's type word
// only as the label beside the title, Create task's text, Ask's first prompt.
import { test } from "node:test";
import assert from "node:assert/strict";
import { askWords, taskOf, withoutOutcome } from "../static/reportbody.js";

const ROUTINE = "No new results came in.\n\n## Outcome\nattention\n\n## Summary\nThe GPU stays idle.\n\n## Details\n- one\n";

test("AC-268: an Outcome that only names the type goes; the rest stays in order", () => {
  assert.equal(withoutOutcome(ROUTINE, "attention"), "No new results came in.\n\n## Summary\nThe GPU stays idle.\n\n## Details\n- one\n");
  assert.equal(withoutOutcome("## Outcome\n**OK.**\n\n## Summary\nfine", "ok"), "## Summary\nfine");
  assert.equal(withoutOutcome("# Run\n### Outcome\nfailed\n### Why\nno disk", "failed"), "# Run\n### Why\nno disk");
  assert.equal(withoutOutcome("## Outcome\nattention", "attention"), "");
});

test("AC-268 edge: an Outcome with more words keeps them, without its heading and type word", () => {
  assert.equal(withoutOutcome("## Outcome\nattention: the queue is paused.\n\n## Summary\nx", "attention"), "the queue is paused.\n\n## Summary\nx");
});

test("AC-268 edge: anything else stays whole", () => {
  const done = "## Outcome\nDone, merged as abc123.\n\n## Done\n- x";
  assert.equal(withoutOutcome(done, "report"), done, "a report's type is not its Outcome's");
  assert.equal(withoutOutcome("## Outcome\nok\n", "attention"), "## Outcome\nok\n", "an Outcome naming another type");
  const fenced = "```md\n## Outcome\nattention\n```\n";
  assert.equal(withoutOutcome(fenced, "attention"), fenced, "a heading inside a fence is code");
  const html = "<!doctype html><h2>Outcome</h2><p>attention</p>";
  assert.equal(withoutOutcome(html, "attention"), html, "an HTML document");
  assert.equal(withoutOutcome("## Outcomes\nattention", "attention"), "## Outcomes\nattention");
});

test("AC-268: Create task's text leaves room above, then names the report by its ID", () => {
  const t = taskOf({ id: "R_API-7", title: "GPU idle", kind: "attention", body: ROUTINE });
  assert.equal(t.title, "GPU idle");
  assert.ok(t.text.startsWith("\n\n---\n\nFrom report R_API-7: GPU idle\n\nNo new results came in."), t.text);
  assert.ok(!t.text.includes("## Outcome"));
  assert.equal(taskOf({ id: "R_API-8", title: "x", kind: "report", body: null }).text, "\n\n---\n\nFrom report R_API-8: x\n\n\n");
});

test("AC-270: Ask's first prompt is the human's words and fixed words naming the report by its ID only", () => {
  const w = askWords("R_API-7", "  Why is the GPU idle?\n");
  assert.ok(w.startsWith("Why is the GPU idle?\n\nThis is about report R_API-7: read it by execute_tool(\"get_report\", {\"id\": \"R_API-7\"})"), w);
  assert.ok(w.endsWith("execute_tool(\"append_to_report\", {\"id\": \"R_API-7\", \"text\": ...})."), w);
});
