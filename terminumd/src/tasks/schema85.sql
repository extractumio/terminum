-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- What the Supervisor decided without the owner, because no answer would change nothing (terminum-supervisor.md
-- AC-240): its words and keys as shown, and what the owner chose since. One row for a kind's source.

CREATE TABLE supervisor_taken (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  kind TEXT NOT NULL,
  source TEXT NOT NULL,
  at INTEGER NOT NULL,
  card TEXT,             -- NULL only until the start that brings this table writes it (supervisor/taken/old.rs)
  chosen TEXT,
  chosen_at INTEGER,
  pressed INTEGER NOT NULL DEFAULT 0 CHECK (pressed IN (0, 1)),  -- by its key on the Supervisor screen, not on a card of before
  came TEXT,
  task TEXT,             -- its card on the board, dropped below
  UNIQUE (project, kind, source)
);
CREATE INDEX supervisor_taken_by_project ON supervisor_taken (project, id);

-- The questions kept so far, each with its card on the board where it had one, oldest first. Of a problem's choices
-- on one card the newest alone: it had replaced the others there. The start that follows drops
-- supervisor_breaker_cards, supervisor_charter_questions and supervisor_drift_questions, once each has its words.
INSERT INTO supervisor_taken (project, kind, source, at, task)
SELECT project, kind, source, at, task FROM (
  SELECT c.project AS project, 'change' AS kind, CAST(c.id AS TEXT) AS source, c.at AS at, c.task AS task
    FROM supervisor_config_changes c WHERE c.task IS NOT NULL AND c.decision IS NOT 'queued'
  UNION ALL SELECT b.project, 'paused', k.breaker || ':' || k.kind || ':' || k.fingerprint || ':' || k.target, t.created_at, k.task
    FROM supervisor_breaker_cards k JOIN supervisor_breakers b ON b.id = k.breaker JOIN tasks t ON t.id = k.task
  UNION ALL SELECT q.project, 'charter', q.field || ':' || q.due, t.created_at, q.task
    FROM supervisor_charter_questions q JOIN tasks t ON t.id = q.task
  UNION ALL SELECT project, 'drift', subjects, at, task FROM supervisor_drift_questions
  UNION ALL SELECT d.project, 'choice', d.id || ':' || d.source_run, coalesce(t.created_at, q.found_at, q.deadline), d.task
    FROM supervisor_decisions d JOIN supervisor_rounds q ON q.run = d.source_run LEFT JOIN tasks t ON t.id = d.task
    WHERE d.published AND NOT EXISTS (SELECT 1 FROM supervisor_decisions n WHERE n.problem = d.problem AND n.kind = d.kind
      AND n.published AND n.id > d.id AND (d.task IS NULL OR n.task IS d.task))
) ORDER BY at;

-- The cards they stood on, each with the newest question it asked: an earlier one on the same card was replaced there.
-- The start that follows leaves here those that were only ever a question: no work, neither made nor finished.
CREATE TABLE supervisor_question_cards (
  task TEXT PRIMARY KEY REFERENCES tasks ON DELETE CASCADE,
  entry INTEGER NOT NULL  -- in supervisor_taken, for that start alone
);
INSERT INTO supervisor_question_cards SELECT task, max(id) FROM supervisor_taken WHERE task IS NOT NULL GROUP BY task;
ALTER TABLE supervisor_taken DROP COLUMN task;

-- An action no longer judged, its card a question that waits no more: in no rate, never due.
ALTER TABLE supervisor_actions ADD COLUMN retired INTEGER NOT NULL DEFAULT 0 CHECK (retired IN (0, 1));
UPDATE supervisor_actions SET retired = 1, next_days = NULL
  WHERE kind = 'card' AND target IN (SELECT task FROM supervisor_question_cards);
-- What every rate reads; a verdict given before stays evidence that the rule was looked at or useful.
CREATE VIEW supervisor_judged AS SELECT * FROM supervisor_actions WHERE NOT retired;

-- A choice's cost of waiting is said in words; its number ordered a list that is gone.
DROP INDEX supervisor_decisions_project;
ALTER TABLE supervisor_decisions DROP COLUMN cost;
CREATE INDEX supervisor_decisions_project ON supervisor_decisions (project, published, id);
