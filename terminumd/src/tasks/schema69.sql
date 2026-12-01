-- terminum-supervisor.md AC-233, AC-237, AC-238: the Supervisor starts no agent run by itself. Its weekly review
-- and quarterly audit schedules go, as do the tables only its own rounds, budgets and reviews' runs wrote.

UPDATE schedules SET paused = 1, deleted_at = unixepoch()
WHERE deleted_at IS NULL AND id IN (SELECT schedule FROM supervisor_reviews
    UNION SELECT schedule FROM supervisor_audits WHERE schedule IS NOT NULL
    UNION SELECT schedule FROM supervisor_audit_schedules);

DROP VIEW supervisor_scheduled_reviews;
DROP VIEW supervisor_blocked_fixes;
DROP TABLE supervisor_reviews;
DROP TABLE supervisor_review_runs;
DROP TABLE supervisor_audits;
DROP TABLE supervisor_audit_schedules;
DROP TABLE supervisor_audit_reports;
DROP TABLE supervisor_reflections;
DROP TABLE supervisor_decision_bands;
DROP TABLE supervisor_budget_overruns;
DROP TABLE supervisor_budget_cards;
DROP TABLE supervisor_fix_runs;

-- Only the owner's presses wait for a round.
DELETE FROM supervisor_round_requests WHERE owner_requested = 0;

-- No budget is left to raise a self.budget signal: those still raised are resolved.
UPDATE supervisor_signals SET state = 'resolved' WHERE detector = 'self.budget' AND state <> 'resolved';

-- A hold an ended verification round left stays in force as an ordinary hold, saying why, for a key to release.
UPDATE supervisor_holds SET until = NULL,
    end_failed = 'Its verification round no longer exists. Keep or release the hold.'
WHERE until IS NOT NULL AND released_at IS NULL;

-- The Supervisor's fix tasks never start by themselves: Auto-Dispatcher passes them over (AC-238).
DROP VIEW supervisor_auto_marks;
CREATE VIEW supervisor_auto_marks AS
SELECT m.task, NOT EXISTS (SELECT 1 FROM supervisor_problem_tasks f WHERE f.task = m.task)
    AND (m.outside = 0 OR EXISTS (SELECT 1 FROM events e JOIN users u ON u.id = e.author
        WHERE e.task = m.task AND e.kind = 'move' AND u.kind = 'human')) AS eligible
FROM supervisor_task_marks m;

-- Removed settings leave the stored packs.
UPDATE supervisor_settings SET pack = json_remove(pack, '$.budgets', '$.tiers.independent',
    '$.guardrails.decisions_minimum', '$.guardrails.decisions_standard_errors');
