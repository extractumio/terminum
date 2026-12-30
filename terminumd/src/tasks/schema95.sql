-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- Whose work it is, kept where it was not (terminum-boss.md AC-326, AC-327).

-- Whether a schedule's words may be the Boss's: a session that took its words, or the Boss, made or changed it, and no
-- human saved it since.
ALTER TABLE schedules ADD COLUMN led INTEGER NOT NULL DEFAULT 0 CHECK (led IN (0, 1));
-- The schedules of before: whether the agent that saved one last had the Boss's words was not kept.
UPDATE schedules SET led = 1 WHERE author GLOB 'boss:*' OR author <> 'human'
  AND EXISTS (SELECT 1 FROM boss_chapters c WHERE c.project = schedules.project AND c.began_at <= schedules.updated_at);
-- Their firings not started yet, their starts that wait for room, and their runs. A row that cannot be read stops no upgrade.
UPDATE events SET data = json_set(coalesce(data, '{}'), '$.led', json('true')) WHERE kind = 'why' AND author = 'dispatcher' AND (data IS NULL OR json_valid(data))
  AND task IN (SELECT f.task FROM schedule_fires f JOIN schedules s ON s.id = f.schedule WHERE s.led = 1 AND f.state = 'made');
UPDATE run_waits SET body = json_set(body, '$.led', json('true')) WHERE json_valid(body)
  AND task IN (SELECT f.task FROM schedule_fires f JOIN schedules s ON s.id = f.schedule WHERE s.led = 1);
UPDATE runs SET led = 1 WHERE led = 0
  AND id IN (SELECT m.run FROM run_tasks m JOIN schedule_fires f ON f.task = m.task JOIN schedules s ON s.id = f.schedule WHERE s.led = 1);
-- What they queued already waits for the owner, but a commit they released.
INSERT OR IGNORE INTO boss_commits (project, commit_sha, task, why)
  SELECT e.project, e.commit_sha, e.task, 'a schedule whose words may be the Boss''s set its run going' FROM integration_entries e
  WHERE e.task IN (SELECT f.task FROM schedule_fires f JOIN schedules s ON s.id = f.schedule WHERE s.led = 1);

-- The file where a queued commit changes the same lines as the commit `carries` names, which its history does not have.
ALTER TABLE integration_entries ADD COLUMN same_in TEXT;

-- What was typed for a text of the Boss's, as the prompt's hook will say it: the digest of its first 8,000 characters, blanks
-- aside; NULL: a run's words, or a mark from before this was kept.
ALTER TABLE boss_told ADD COLUMN words TEXT;

-- When a human last prompted in the session an answer of the Boss's went into: unix seconds.
ALTER TABLE boss_answers ADD COLUMN prompted_at INTEGER;

-- What the Boss was last told in its chapter of whether a landing reaches production; NULL: nothing yet. Of a brief read
-- before this was kept it is not known: its next act is told.
ALTER TABLE boss_chapters ADD COLUMN landing TEXT;
UPDATE boss_chapters SET landing = '' WHERE ended_at IS NULL AND brief = 'read';

-- The owner decided against the run, or took its session over, before its first prompt was typed: it never is.
ALTER TABLE runs ADD COLUMN overruled INTEGER NOT NULL DEFAULT 0 CHECK (overruled IN (0, 1));
UPDATE runs SET overruled = 1 WHERE id IN (SELECT run FROM boss_answers WHERE reversed_at IS NOT NULL);
