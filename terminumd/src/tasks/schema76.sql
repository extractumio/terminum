-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- AC-303. Preserve the previous explicit combination only.
ALTER TABLE projects ADD COLUMN auto_optimize INTEGER NOT NULL DEFAULT 0 CHECK(auto_optimize IN (0,1));
UPDATE projects SET auto_optimize=1 WHERE auto_improve AND 'P2' IN (SELECT value FROM json_each(auto_severities));

ALTER TABLE supervisor_experiments ADD COLUMN submitted_sha TEXT;
ALTER TABLE supervisor_experiments ADD COLUMN published_task TEXT;
ALTER TABLE supervisor_experiments ADD COLUMN published_at INTEGER;
CREATE INDEX supervisor_submission ON supervisor_experiments(project,submitted_sha) WHERE submitted_sha IS NOT NULL;

UPDATE supervisor_experiments AS x SET submitted_sha=(
  SELECT commit_sha FROM integration_entries WHERE task=x.task AND project=x.project
    AND length(commit_sha) IN (40,64) AND commit_sha NOT GLOB '*[^0-9a-fA-F]*');

-- A run that touches both tasks counts once.
CREATE VIEW supervisor_experiment_runs AS
  SELECT x.task,r.id,r.budget_used FROM supervisor_experiments x
  JOIN runs r ON r.project=x.project AND r.id IN
    (SELECT run FROM run_tasks WHERE task IN (x.task,x.published_task));

-- Only the Dispatcher's typed landing carries both the source and published identities.
CREATE VIEW supervisor_landings AS
  SELECT e.rowid AS seq,e.task,t.project,e.at,b.candidate_sha AS candidate
  FROM events e JOIN tasks t ON t.id=e.task
  JOIN integration_batches b ON b.project=t.project AND b.id=json_extract(e.data,'$.batch')
  WHERE e.author='dispatcher' AND e.kind='comment' AND json_valid(e.data)
    AND json_extract(e.data,'$.left')='landed' AND b.candidate_sha IS NOT NULL;

UPDATE supervisor_experiments AS x SET (published_task,published_at,candidate)=(
  SELECT task,at,candidate FROM supervisor_landings WHERE task=x.task AND project=x.project ORDER BY seq DESC LIMIT 1)
WHERE EXISTS (SELECT 1 FROM supervisor_landings WHERE task=x.task AND project=x.project);

CREATE TRIGGER supervisor_publication AFTER INSERT ON events
WHEN NEW.author='dispatcher' AND NEW.kind='comment' AND json_valid(NEW.data)
  AND json_extract(NEW.data,'$.left')='landed'
BEGIN
  UPDATE supervisor_experiments SET published_task=NEW.task,published_at=NEW.at,
    candidate=(SELECT candidate FROM supervisor_landings WHERE seq=NEW.rowid),
    verdict=CASE WHEN workload='' THEN 'unversioned' ELSE 'insufficient_data' END
  WHERE candidate IS NULL AND verdict IN ('queued','running','unpublished')
    AND project=(SELECT project FROM supervisor_landings WHERE seq=NEW.rowid)
    AND (task=NEW.task OR submitted_sha=json_extract(NEW.data,'$.commit'));
END;

UPDATE supervisor_experiments SET verdict=CASE WHEN candidate IS NULL THEN 'unpublished'
  WHEN workload='' THEN 'unversioned' ELSE 'insufficient_data' END
WHERE verdict IN ('queued','running') AND task IN
  (SELECT id FROM tasks WHERE status IN ('DONE','FAILED') OR archived_at IS NOT NULL);

-- Raw readings, reports, policy breaches and historical evidence keep their own lifetimes.
CREATE VIEW supervisor_operational_rules(detector,retire_failed) AS VALUES
  ('drift.diff_outlier',1),('drift.verify_red',0),('flow.cost_outlier',0),('flow.failed_repeat',0),
  ('flow.rerun_after_done',0),('flow.starved',0),('flow.returned',0),('flow.stuck',0),
  ('flow.limit_near',0),('flow.wait_human_age',0),('product.user_bug_age',0);

DROP TRIGGER supervisor_close_diff;
UPDATE supervisor_signals SET state='resolved'
WHERE subject_kind='task' AND state IN ('new','shadow','raised','recurred')
  AND EXISTS (SELECT 1 FROM tasks t JOIN supervisor_operational_rules op ON op.detector=supervisor_signals.detector
    WHERE t.project=supervisor_signals.project AND (t.id=subject_id OR t.slug=subject_id)
      AND (t.status='DONE' OR t.archived_at IS NOT NULL OR (t.status='FAILED' AND op.retire_failed)));

CREATE TRIGGER supervisor_close_task AFTER UPDATE OF status, archived_at ON tasks
WHEN NEW.status IN ('DONE','FAILED') OR NEW.archived_at IS NOT NULL
BEGIN
  UPDATE supervisor_experiments SET verdict='unpublished' WHERE task=NEW.id
    AND candidate IS NULL AND verdict IN ('queued','running');
  UPDATE supervisor_signals SET state='resolved'
    WHERE project=NEW.project AND subject_kind='task' AND subject_id IN (NEW.id,NEW.slug)
      AND state IN ('new','shadow','raised','recurred')
      AND detector IN (SELECT detector FROM supervisor_operational_rules
        WHERE NEW.status='DONE' OR NEW.archived_at IS NOT NULL OR retire_failed);
END;
