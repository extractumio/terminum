// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-243, AC-253, AC-257: the project's decisions (supervisortaken.js), detectors in shadow, configuration changes and code digest.
import { oneAtATime } from "./dialogs.js";
import { alertLine, api, button, showError, stamp } from "./kanbanutil.js";
import { el, plural } from "./listparts.js";
import { taskUrl } from "./tasklink.js";
import { actions, part, stack } from "./supervisorfields.js";
import { decisionCards } from "./supervisortaken.js";

const number = new Intl.NumberFormat(undefined, { maximumSignificantDigits: 6 });

function taskLink(task, words) {
  const link = el("a", "textkey", words);
  link.href = taskUrl(task);
  return link;
}

function exceptionDigest(digest) {
  if (!digest) return null;
  const items = digest.entries.map(({ fingerprint, metric, measure, action }) => {
    const link = el("a", "textkey", "Findings");
    const query = new URLSearchParams(location.search);
    query.set("signal", fingerprint);
    link.href = `/supervisor/?${query}#signal-${fingerprint}`;
    return part("li", null, `${metric}: ${number.format(measure.value)} vs ${number.format(measure.baseline)} baseline. ${action}. `, link);
  });
  return part("details", "sv-panel", el("summary", "sv-touch", `Exception digest · ${stamp(digest.at)}`),
    stack(part("ul", "sv-evidence", ...items),
      el("p", "msay", digest.last_ok == null ? "Collector has no successful run recorded." : `Collector last ran ${stamp(digest.last_ok)}.`)));
}

/** An owner key's row: its keys, its error line and `press(url)`, which posts, then refreshes or shows the error. */
function ownerKeys(refresh) {
  const error = alertLine(), keys = actions();
  const press = oneAtATime(keys, async (url) => {
    showError(error, "");
    try {
      await api(url, { method: "POST", body: {} });
      await refresh();
    } catch (e) { showError(error, e.message); }
  });
  return { error, keys, press };
}

/** `panel` with its id, open as the one it replaces was. */
function keptOpen(panel, id) {
  panel.id = id;
  panel.open = document.getElementById(id)?.open ?? false;
  return panel;
}

function configuration(data, path, refresh) {
  const changes = data.config_changes ?? [], sunset = data.sunset ?? [];
  if (!changes.length && !sunset.length) return null;
  const items = changes.map((change) => {
    const status = change.reverted ? "Reverted" : change.applied ? "Applied" : change.decision === "closed" ? "Asked for, its task closed" : "Asked for";
    const { error, keys, press } = ownerKeys(refresh);
    if (change.task) keys.append(taskLink(change.task, `Open ${change.task}`));
    if (change.applied && !change.reverted) keys.append(button("textkey", "Revert change", () => press(`${path}/config/${change.id}/revert`)));
    return part("li", "sv-stack", el("h3", null, `Change ${change.id} · ${change.check}`),
      el("p", "msay", `${status} · ${change.by_owner ? "by your key" : "by an investigation"} · ${stamp(change.at)}`),
      ...change.changed.map((line) => el("p", "wrap", line)), el("p", "wrap", change.tried), keys, error);
  });
  for (const { detector, removal } of sunset) {
    items.push(el("li", null, `${detector} · ${removal ? "Proposed for removal" : "Quiet: listed here only"}`));
  }
  return keptOpen(part("details", "sv-panel", el("summary", "sv-touch", "Configuration changes"),
    part("ul", "sv-stack sv-evidence", ...items)), "sv-config-changes");
}

/** AC-253: each detector delivering in shadow, with the owner's key that makes it live. */
function shadowList(shadowed, path, refresh) {
  if (!shadowed.length) return null;
  const items = shadowed.map(({ detector, watches, open }) => {
    const { error, keys, press } = ownerKeys(refresh);
    keys.append(button("textkey", "Make live", () => press(`${path}/detectors/${encodeURIComponent(detector)}/live`)));
    const found = open ? `${plural(open, "finding")} in shadow: those it finds again are raised once live`
      : "No finding in shadow";
    return part("li", "sv-stack", el("h3", null, `${detector} · ${watches}`), el("p", "msay", found), keys, error);
  });
  return keptOpen(part("details", "sv-panel",
    el("summary", "sv-touch", `${plural(items.length, "detector")} in shadow: their findings raise no incident`),
    el("p", "msay", "A live finding acts by its level: only Incident level opens an incident. Configuration changes reverts a key."),
    part("ul", "sv-stack sv-evidence", ...items)), "sv-shadowed");
}

export function reportCards(data, path, refresh) {
  return [...decisionCards(data, path, refresh), shadowList(data.shadowed ?? [], path, refresh), configuration(data, path, refresh),
    exceptionDigest(data.digest)].filter(Boolean);
}
