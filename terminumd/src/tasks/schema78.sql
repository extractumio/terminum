-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- AC-303, AC-315. Reviews of intent and of a particular protected patch are separate decisions.
ALTER TABLE supervisor_experiments ADD COLUMN revised_workload TEXT;
ALTER TABLE supervisor_experiments ADD COLUMN resumed_at INTEGER;
CREATE TABLE supervisor_reviews (
    source TEXT NOT NULL REFERENCES supervisor_experiments(task) ON DELETE CASCADE,
    task TEXT NOT NULL UNIQUE REFERENCES tasks(id) ON DELETE CASCADE,
    patch TEXT NOT NULL,
    creation_event INTEGER NOT NULL,
    decision TEXT CHECK(decision IN ('approve','reject')),
    PRIMARY KEY (source,patch)
);
CREATE VIEW supervisor_approved_reviews AS
  SELECT v.source,v.patch FROM supervisor_reviews v JOIN tasks t ON t.id=v.task
  WHERE v.decision='approve' AND t.status='DONE' AND t.archived_at IS NULL;
DROP VIEW supervisor_experiment_runs;
CREATE VIEW supervisor_experiment_runs AS
  SELECT x.task,r.id,r.budget_used FROM supervisor_experiments x
  JOIN runs r ON r.project=x.project AND r.id IN
    (SELECT run FROM run_tasks WHERE task IN (x.task,x.published_task)
       OR task IN (SELECT task FROM supervisor_reviews WHERE source=x.task));
