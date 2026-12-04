-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- terminum-supervisor.md AC-233, AC-237, AC-253, AC-256: what the Supervisor's removed rounds, budgets and weekly
-- review left behind goes. Owner verdicts on review reports have no writer; nothing reads these columns.

DROP TABLE supervisor_verdicts;
DROP TABLE supervisor_review_items;
DROP TABLE supervisor_review_reports;

ALTER TABLE supervisor_rounds DROP COLUMN token_cap;
ALTER TABLE supervisor_rounds DROP COLUMN reserved_class;
ALTER TABLE supervisor_rounds DROP COLUMN budget_overrun_at;
ALTER TABLE supervisor_round_requests DROP COLUMN owner_requested;
ALTER TABLE project_supervisor DROP COLUMN review_setup_error;
ALTER TABLE supervisor_task_marks DROP COLUMN estimate;
ALTER TABLE supervisor_task_marks DROP COLUMN exception;
DROP INDEX supervisor_holds_interim;
ALTER TABLE supervisor_holds DROP COLUMN round;
ALTER TABLE supervisor_holds DROP COLUMN until;

-- Unique, referencing columns cannot be dropped in place: the gates' table is rebuilt without its round links.
-- Nothing references this table, so dropping it cascades nowhere.
CREATE TABLE supervisor_design_gates_next (
  task TEXT PRIMARY KEY REFERENCES tasks ON DELETE CASCADE,
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  tier INTEGER NOT NULL CHECK(tier IN (2, 3)),
  evidence TEXT NOT NULL,
  scope TEXT NOT NULL,
  existing_review INTEGER NOT NULL CHECK(existing_review IN (0, 1)),
  opened INTEGER NOT NULL,
  deadline INTEGER NOT NULL,
  brief TEXT,
  owner_question TEXT REFERENCES events ON DELETE SET NULL,
  blocker TEXT REFERENCES tasks ON DELETE SET NULL,
  status TEXT NOT NULL DEFAULT 'waiting' CHECK(status IN ('waiting', 'escalated', 'closed'))
);
INSERT INTO supervisor_design_gates_next (task, project, tier, evidence, scope, existing_review, opened, deadline,
    brief, owner_question, blocker, status)
  SELECT task, project, tier, evidence, scope, existing_review, opened, deadline, brief, owner_question, blocker, status
  FROM supervisor_design_gates;
DROP TABLE supervisor_design_gates;
ALTER TABLE supervisor_design_gates_next RENAME TO supervisor_design_gates;
CREATE INDEX supervisor_design_open ON supervisor_design_gates (project, status, tier DESC, opened) WHERE status <> 'closed';

-- A round's failure is an event of that round: once the round has ended, its signal is resolved, its record kept on
-- the round (failure, refused findings).
UPDATE supervisor_signals SET state = 'resolved'
WHERE detector = 'self.round_failed' AND state <> 'resolved'
  AND subject_id IN (SELECT id FROM supervisor_rounds WHERE ended_at IS NOT NULL);
