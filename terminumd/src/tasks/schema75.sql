-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- AC-302. Legacy timings have no comparable workload.
ALTER TABLE supervisor_experiments ADD COLUMN workload TEXT NOT NULL DEFAULT '';
ALTER TABLE supervisor_experiments ADD COLUMN optimization INTEGER NOT NULL DEFAULT 0;
ALTER TABLE supervisor_experiments ADD COLUMN saved_seconds REAL;
ALTER TABLE integration_batches ADD COLUMN workload TEXT NOT NULL DEFAULT '';
UPDATE supervisor_experiments SET evidence_at=0 WHERE verdict='queued' AND NOT red_target;

UPDATE supervisor_signals SET state='resolved'
WHERE detector='drift.diff_outlier' AND state NOT IN ('muted','rejected','resolved')
  AND subject_id IN (SELECT id FROM tasks WHERE status IN ('DONE','FAILED') OR archived_at IS NOT NULL);

CREATE TRIGGER supervisor_close_diff AFTER UPDATE OF status, archived_at ON tasks
WHEN NEW.status IN ('DONE','FAILED') OR NEW.archived_at IS NOT NULL
BEGIN
  UPDATE supervisor_signals SET state='resolved'
    WHERE project=NEW.project AND detector='drift.diff_outlier' AND subject_id=NEW.id
      AND state NOT IN ('muted','rejected','resolved');
END;

CREATE INDEX supervisor_actions_signal ON supervisor_actions(project,fingerprint);
CREATE INDEX supervisor_ended_batches ON integration_batches(project,id)
  WHERE state='ended' AND round=1 AND json_array_length(tasks)=1;

-- Live prerequisites and Dispatcher's red-target holds share one ordering and display rule.
CREATE VIEW supervisor_blocked_work AS
  SELECT t.project, l.other AS blocker, t.id AS waiting, 0 AS ci FROM task_links l
    JOIN tasks t ON t.id=l.task WHERE l.kind='blocked_by' AND t.status NOT IN ('DONE','FAILED')
    AND t.archived_at IS NULL
  UNION ALL
  SELECT i.project, i.red_bug, e.task, 1 FROM project_integration i JOIN integration_entries e ON e.project=i.project
    WHERE i.is_on AND e.stage='red target';
