-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- The owner's purge of a project's journal (terminum-boss.md AC-321). A purge is itself a row, of kind 'purge': while it
-- has no end, which is in its own transaction alone, the project's rows made before it may go with their remarks
-- (boss/purge.rs says which stay). It goes with its 180 days, like any row, and no purge takes it.
DROP TRIGGER boss_journal_kept;
CREATE TRIGGER boss_journal_kept BEFORE DELETE ON boss_journal
WHEN OLD.at > unixepoch() - 180 * 86400 AND (OLD.kind = 'purge'
  OR NOT EXISTS (SELECT 1 FROM boss_journal p WHERE p.project = OLD.project AND p.kind = 'purge' AND p.outcome IS NULL AND p.id > OLD.id))
BEGIN SELECT RAISE(ABORT, 'A row of the Boss''s journal is kept 180 days.'); END;

DROP TRIGGER boss_remarks_kept;
CREATE TRIGGER boss_remarks_kept BEFORE DELETE ON boss_remarks
WHEN (SELECT j.at FROM boss_journal j WHERE j.id = OLD.row) > unixepoch() - 180 * 86400
  AND NOT EXISTS (SELECT 1 FROM boss_journal j JOIN boss_journal p ON p.project = j.project WHERE j.id = OLD.row AND j.kind <> 'purge'
    AND p.kind = 'purge' AND p.outcome IS NULL AND p.id > j.id)
BEGIN SELECT RAISE(ABORT, 'A remark is kept as long as its row.'); END;
