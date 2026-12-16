// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// CI/CD in the project's window (terminum-kanban.md AC-314).
import { askConfirm, oneAtATime } from "./dialogs.js";
import { el, part } from "./listparts.js";
import { $, alertLine, api, button, fillSelect, showError, stamp } from "./kanbanutil.js";

const key = (name, press) => button("textkey", name, press);
const row = (...nodes) => part("div", "cirow", ...nodes);
const note = (text) => el("div", "cimeta", text);
const active = ["running", "in_progress", "pending", "queued", "waiting"];
const failed = ["failed", "failure", "timed_out", "cancelled", "canceled"];
const commit = (item) => item.sha?.slice(0, 10) ?? "Head unavailable";
const locationOf = (repo) => `${repo.provider}.com/${repo.path}`;

function link(url, label) {
  const a = el("a", "cilink", label);
  a.href = url;
  a.target = "_blank";
  a.rel = "noopener noreferrer";
  return a;
}

function status(state) {
  const tone = active.includes(state) ? "busy" : failed.includes(state) ? "bad" : state === "success" ? "good" : "";
  return el("span", `cistate ${tone}`, state.replaceAll("_", " "));
}

export function ciPanel(box) {
  const panel = $("cipanel");
  let stop = () => {};
  function open(id) {
    stop();
    const base = `/api/task-projects/${encodeURIComponent(id)}/ci`;
    const error = alertLine(), message = el("div", "cimeta", "Loading CI/CD…"), content = el("div", "cicontent");
    message.setAttribute("role", "status");
    panel.replaceChildren(error, message, content);
    let timer, controller, jobRead, repo, selected, reviewing = false;
    const valid = () => box.open && !panel.hidden && panel.contains(content);
    function pause() {
      jobRead?.abort();
      controller?.abort();
      clearTimeout(timer);
    }
    stop = () => { pause(); panel.replaceChildren(); };

    const write = oneAtATime(box, async (path, body, notice) => {
      pause();
      showError(error, "");
      message.textContent = "Waiting for the server…";
      try {
        await api(base + path, { method: path ? "POST" : "PUT", body });
        if (valid()) await load(notice);
      } catch (e) {
        message.textContent = "";
        showError(error, e.message);
        error.scrollIntoView({ block: "nearest" });
        if (repo && valid()) schedule();
      }
    });

    function setup() {
      message.textContent = "Connect a repository to see pipelines, jobs and open requests.";
      const provider = el("select", "field"), path = el("input", "field"), help = note("");
      fillSelect(provider, [["github", "GitHub.com"], ["gitlab", "GitLab.com"]], "github");
      path.maxLength = 255;
      for (const [k, v] of Object.entries({ autocomplete: "off", autocapitalize: "off", autocorrect: "off", spellcheck: "false" })) path.setAttribute(k, v);
      function explain() {
        const gh = provider.value === "github";
        path.placeholder = gh ? "owner/repository" : "group/subgroup/project";
        help.textContent = `Run ${gh ? "gh auth login" : "glab auth login"} on the machine running terminumd. Anyone signed in to this Terminum can use that account’s repository permissions.`;
      }
      provider.onchange = explain;
      explain();
      const connect = button("textkey primary", "Connect", () => {
        if (!path.value.trim()) return path.focus();
        write("", { previous: null, repo: { provider: provider.value, path: path.value.trim() } }, "Connected");
      });
      path.onkeydown = (e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); connect.click(); } };
      content.replaceChildren(part("div", "fieldgrid", part("label", "fieldrow", "Provider", provider),
        part("label", "fieldrow", "Repository path", path)), help, row(connect));
    }

    async function disconnect() {
      const previous = repo;
      if (await askConfirm(`Disconnect ${locationOf(previous)}? Pipelines and requests will stay on the provider.`, "Disconnect") && valid()) {
        await write("", { previous, repo: null }, "");
      }
    }

    async function decide(action, item) {
      const current = repo;
      const request = action === "merge" || action === "reject";
      const label = { merge: "Merge", reject: "Reject", retry: "Retry", cancel: "Cancel run" }[action];
      const subject = request ? (repo.provider === "github" ? "PR #" : "MR !") : "run #";
      const effect = { reject: "Close without merging.", merge: "Merge into " + item.target + ".",
        retry: repo.provider === "github" ? "Run the workflow again." : "Retry failed or canceled jobs.", cancel: "Stop this run." }[action];
      const question = `${label} ${subject}${item.id}? ${locationOf(repo)} · ${item.branch} · ${commit(item)}. ${effect}`;
      if (!await askConfirm(question, label) || !valid()) return;
      const { id, sha, target, status, attempt } = item;
      await write("/action", { repo: current, action, id, sha, target, status, attempt }, `${label} confirmed`);
    }

    function draw(data) {
      const { requests, runs, errors } = data;
      const gh = repo.provider === "github", root = "https://" + locationOf(repo);
      const pipelines = root + (gh ? "/actions" : "/-/pipelines"), pulls = root + (gh ? "/pull" : "/-/merge_requests");
      const list = el("div", "cilist");
      const old = content.querySelector(".cilist");
      const oldJobs = old?.querySelector(".cijobs");
      const jobItem = oldJobs?.closest(".ciitem")?.dataset.item;
      const jobHeight = oldJobs?.offsetHeight;
      const focus = document.activeElement;
      const focusedItem = focus?.closest(".ciitem")?.dataset.item;
      const topBefore = old?.scrollTop ?? 0;
      const show = (reviews) => { reviewing = reviews; render(); };
      const tabs = el("div", "seg");
      for (const [name, reviews] of [[`Pipelines · ${runs.length}`, false], [`${gh ? "Pull" : "Merge"} requests · ${requests.length}`, true]]) {
        const b = button(null, name, () => { if (reviewing !== reviews) show(reviews); });
        tabs.append(b);
      }
      const top = row(link(root, locationOf(repo)), key("Refresh", () => load()), key("Disconnect", disconnect));
      showError(error, errors.join(" "));
      content.replaceChildren(top, row(tabs), list);
      const runUrl = (run) => pipelines + (gh ? "/runs/" : "/") + run.id;
      const when = (run) => Number.isFinite(Date.parse(run.created)) ? stamp(Date.parse(run.created) / 1000) : "";
      const summary = (item) => [item.branch, commit(item)].filter(Boolean).join(" · ");

      function requestRow(pr) {
        const title = link(`${pulls}/${pr.id}`, `${gh ? "#" : "!"}${pr.id}  ${pr.title}`);
        const merge = key("Merge", () => decide("merge", pr));
        const reject = key("Reject", () => decide("reject", pr));
        reject.disabled = !pr.sha || !pr.target;
        merge.disabled = reject.disabled || pr.draft;
        const buttons = row(merge, reject);
        const matches = runs.filter((r) => pr.sha && r.sha === pr.sha);
        const info = note([`@${pr.author}`, `${pr.branch} → ${pr.target}`, commit(pr)].join(" · "));
        const card = part("article", "ciitem", row(title, ...(pr.draft ? [status("draft")] : [])), info);
        for (const run of matches) {
          const jobs = key("Jobs", () => { selected = run.id; show(false); list.querySelector('[aria-expanded="true"]')?.scrollIntoView({ block: "nearest" }); });
          card.append(row(status(run.status), link(runUrl(run), run.name || `Pipeline #${run.id}`), jobs));
        }
        if (!matches.length) card.append(note("No matching commit in the runs shown."));
        card.append(buttons);
        card.dataset.item = "pr" + pr.id;
        return card;
      }

      function runRow(run) {
        const title = link(runUrl(run), `${run.name || "Pipeline"} #${run.id}`);
        const jobs = key("Jobs", () => { selected = selected === run.id ? null : run.id; render(); });
        jobs.setAttribute("aria-expanded", String(selected === run.id));
        const actions = row(status(run.status), jobs);
        if (active.includes(run.status)) actions.append(key("Cancel run", () => decide("cancel", run)));
        if (failed.includes(run.status)) actions.append(key("Retry", () => decide("retry", run)));
        const card = part("article", "ciitem", row(title, actions));
        card.dataset.item = "run" + run.id;
        if (run.title && run.title !== run.name) card.append(el("div", null, run.title));
        card.append(note([summary(run), run.event, when(run)].filter(Boolean).join(" · ")));
        if (selected === run.id) {
          const details = el("div", "cijobs", "Loading jobs…");
          if (jobItem === card.dataset.item) {
            details.style.minHeight = jobHeight + "px";
          }
          card.append(details);
          const query = new URLSearchParams(repo);
          jobRead = new AbortController();
          api(`${base}/jobs/${run.id}?${query}`, { signal: jobRead.signal }).then(({ jobs }) => {
            details.replaceChildren();
            if (!jobs.length) details.append(note("No jobs reported yet."));
            for (const job of jobs) {
              const url = gh ? runUrl(run) + "/job/" + job.id : root + "/-/jobs/" + job.id;
              const name = link(url, job.name);
              details.append(row(status(job.status), part("div", "cijob", name, ...(job.detail ? [note(job.detail)] : []))));
            }
            if (jobs.length >= 100) details.append(link(runUrl(run), "First 100 jobs · View all ↗"));
          }).catch((e) => {
            if (e.name !== "AbortError") { details.setAttribute("role", "alert"); details.textContent = e.message; }
          }).finally(() => { details.style.minHeight = ""; });
        }
        return card;
      }

      function render() {
        jobRead?.abort();
        tabs.children[0].setAttribute("aria-pressed", String(!reviewing));
        tabs.children[1].setAttribute("aria-pressed", String(reviewing));
        const items = reviewing ? requests : runs;
        list.replaceChildren(...items.map(reviewing ? requestRow : runRow));
        if (!items.length && !errors.length) list.append(note(reviewing ? "No open requests." : "No pipelines yet."));
        list.append(link(reviewing ? pulls + (gh ? "s" : "") : pipelines, reviewing ? "Latest 30 open requests · View all ↗" : "Up to 30 running and 20 recent · View all ↗"));
      }
      render();
      list.scrollTop = topBefore;
      if (focusedItem) {
        const card = list.querySelector(`[data-item="${focusedItem}"]`);
        [...(card?.querySelectorAll("button") ?? [])].find((b) => b.textContent === focus.textContent)?.focus({ preventScroll: true });
      }
    }

    async function load(notice = "") {
      pause();
      controller = new AbortController();
      const { signal } = controller;
      try {
        const data = await api(base, { signal });
        if (!valid() || signal.aborted) return;
        if (!repo || !data.repo || locationOf(repo) !== locationOf(data.repo)) {
          selected = data.runs?.find((r) => ["running", "in_progress"].includes(r.status))?.id;
          reviewing = false;
        }
        repo = data.repo;
        showError(error, "");
        if (!repo) return setup();
        message.textContent = [notice, `Updated ${new Date().toLocaleTimeString()}`, "Every 30 s"].filter(Boolean).join(" · ");
        draw(data);
      } catch (e) {
        if (!valid() || signal.aborted) return;
        message.textContent = "Could not refresh CI/CD.";
        showError(error, e.message);
        if (!content.childElementCount) content.append(key("Refresh", () => load()));
      }
      schedule();
    }

    function schedule() {
      function tick() {
        if (!valid()) return;
        if (document.hidden || document.querySelector("#confirmbox[open]") || box.dataset.busy) timer = setTimeout(tick, 1000);
        else load();
      }
      timer = setTimeout(tick, 30000);
    }
    load();
  }
  return { open, hide: () => stop() };
}
