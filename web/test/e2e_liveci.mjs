// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-306. Real board and private terminumd. Strict stand-ins for both provider CLIs, no network.
import fs from "node:fs";
import path from "node:path";
import { boardKit } from "./boardkit.mjs";
import { check } from "./check.mjs";

export function ciPrograms(tmp) {
  function program(cli) {
    const file = path.join(tmp, cli);
    if (!fs.existsSync(file)) fs.writeFileSync(file, `#!/usr/bin/env python3
import json, sys

gh = sys.argv[0].endswith('/gh')
host = 'github.com' if gh else 'gitlab.com'
prefix = 'repos/org/service' if gh else 'projects/org%2Fgroup%2Fservice'
assert sys.argv[1:5] == ['api', '--hostname', host, '--method']
method, url, *args = sys.argv[5:]
assert url.startswith(prefix)
p = url[len(prefix):]
sha = 'b' * 40
pr = dict(number=4, head=dict(sha=sha, ref='feature'), base=dict(ref='main'), state='open') if gh else dict(iid=4, sha=sha, source_branch='feature', target_branch='main', state='opened')
pr.update(title='Fix tables', body='Omit the description')
run = dict(id=14, status='in_progress', head_sha=sha, head_branch='feature', run_attempt=1) if gh else dict(id=14, status='running', sha=sha, ref='feature')
job = dict(id=12, name='Browser tests', status='running', stage='browser', steps=[dict(name='WebKit',status='in_progress')] if gh else [])
requests = '/pulls' if gh else '/merge_requests'
runs = '/actions/runs' if gh else '/pipelines'
if method == 'GET':
    if not p:
        answer = dict(full_name='org/service') if gh else dict(path_with_namespace='org/group/service')
    elif p.startswith(requests + '?state=open'):
        answer = [pr, dict(pr,number=5,iid=5,sha=None,head={})]
    elif p == requests + '/4':
        answer = pr
    elif p == runs + '/14':
        answer = run
    elif p == runs + '/15':
        answer = dict(run, id=15, status='failure' if gh else 'failed')
    elif p == runs + '/14/jobs?per_page=100':
        answer = dict(jobs=[job]) if gh else [job]
    elif p == runs + '/15/jobs?per_page=100':
        sys.exit('diagnostic omitted from page')
    elif p.startswith(runs + '?'):
        items = [run]
        if p.endswith('?per_page=20'):
            items.append(dict(run, id=15, status='failure' if gh else 'failed'))
        else:
            assert 'status=in_progress' in p if gh else 'scope=running' in p
            items.append(dict(run, id=13))
        answer = dict(workflow_runs=items) if gh else items
    else:
        sys.exit(1)
elif p == requests + '/4/merge' and method == 'PUT':
    assert args == ['--raw-field', 'sha=' + sha]
    answer = dict(merged=True) if gh else dict(state='merged')
elif p == requests + '/4' and method == ('PATCH' if gh else 'PUT'):
    assert args == ['--raw-field', 'state=closed' if gh else 'state_event=close']
    answer = dict(state='closed')
elif p == runs + ('/15/rerun' if gh else '/15/retry') and method == 'POST':
    answer = {} if gh else dict(run, id=15)
elif p == runs + '/14/cancel' and method == 'POST':
    answer = {} if gh else run
else:
    sys.exit(1)
print(json.dumps(answer))
`, { mode: 0o700 });
    return file;
  }
  return { TM_GH: program("gh"), TM_GLAB: program("glab") };
}

export async function liveCi(page, opts) {
  const { j, open } = boardKit(page, opts);
  const project = (await j("/api/task-projects", "POST", { name: "CI service" })).id;
  const url = `/api/task-projects/${project}/ci`;
  await open(`?project=${project}`);
  let previous = null;
  for (const provider of ["github", "gitlab"]) {
    const gh = provider === "github", repo = { provider, path: gh ? "org/service" : "org/group/service" };
    const saved = await j(url, "PUT", { previous, repo });
    check(`AC-306 ${provider} connects`, saved.ok, saved.error);
    if (!saved.ok) continue;
    const { runs, requests, errors } = await j(url);
    check("AC-306 running and recent jobs are deduplicated and descriptions stay out", !errors.length && runs.map((r) => r.id).join() === "14,13,15" && requests.length === 2 && requests[1].sha === null && !("body" in requests[0]), JSON.stringify(errors));
    await page.click("#projectcog");
    await page.click("#projectci");
    await page.waitForSelector(".cijob", { timeout: 8000 });
    check("AC-306 the board shows the provider's current step or stage", (await page.innerText(".cijob")).includes(gh ? "WebKit" : "browser"));
    await page.keyboard.press("Escape");
    const refused = await j(url + "/jobs/15?" + new URLSearchParams(repo));
    check("AC-306 a provider error is visible without raw diagnostics", refused.code === 400 && !refused.error.includes("diagnostic"));
    const decide = (action, item) => j(url + "/action", "POST", { repo, action, ...item });
    const pr = requests[0];
    check("AC-306 stale decisions refused", (await decide("merge", { ...pr, sha: "c".repeat(40) })).code === 400 &&
      (await decide("reject", { ...pr, target: "other" })).code === 400);
    if (previous) check("AC-306 a relink invalidates the previous decision", (await decide("reject", { ...pr, repo: previous })).code === 400);
    for (const action of ["merge", "reject", "cancel", "retry"]) {
      const result = await decide(action, action === "cancel" ? runs[0] : action === "retry" ? runs[2] : pr);
      check(`AC-306 ${provider} sends ${action} to the right endpoint`, result.ok, result.error);
    }
    previous = repo;
  }
  check("AC-306 disconnect persists", (await j(url, "PUT", { previous, repo: null })).ok && (await j(url)).repo === null);
}
