// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-249: each pool agent's measured rates by task type, on the Supervisor screen.
import { $ } from "./kanbanutil.js";
import { el } from "./listparts.js";
import { part, reading, stack } from "./supervisorfields.js";

const number = new Intl.NumberFormat(undefined, { maximumSignificantDigits: 3 });
const percent = new Intl.NumberFormat(undefined, { style: "percent", maximumFractionDigits: 1 });
const dollars = new Intl.NumberFormat(undefined, { style: "currency", currency: "USD", maximumSignificantDigits: 3 });

function panel(label, content) {
  return part("details", "sv-panel", el("summary", "sv-touch", label), content);
}

function summary(metric, format) {
  const sample = `n = ${metric.sample}`;
  if (metric.value == null) return `${metric.missing} · ${sample}`;
  const [min, max] = metric.interval_95;
  const interval = max == null ? "95% interval needs another price" : `95% interval ${format.format(min)}–${format.format(max)}`;
  return [format.format(metric.value), sample, interval, metric.missing, !metric.can_gate && "Advisory only"]
    .filter(Boolean).join(" · ");
}

export function drawAgentRates(rates) {
  const grouped = new Map();
  for (const row of rates) {
    if (!grouped.has(row.agent)) grouped.set(row.agent, []);
    grouped.get(row.agent).push(row);
  }
  const agents = Array.from(grouped.values(), (rows) => panel(rows[0].agent_name,
    stack(...rows.map((row) => part("section", "sv-stack",
      el("h4", null, row.task_type),
      part("dl", "sv-readings",
        reading("Failed runs", summary(row.failure, percent)),
        reading("Returned runs", summary(row.return, percent)),
        reading("Questions per task", summary(row.questions, number)),
        reading("Cost per run", summary(row.cost, dollars)),
      ))))));
  $("sv-agent-rates").replaceChildren(...(agents.length ? agents : [el("p", "msay", "No pool agents.")]));
}
