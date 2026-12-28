-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- `taken`: work on the firing's task began (terminum-schedules.md AC-162), by the firing's own start or later: that task
-- ran, whoever owns it now. Of those made before, in doubt it ran: an agent owns it, it went to IN PROGRESS again, or it
-- has a run though its firing's press was refused.
ALTER TABLE schedule_fires ADD COLUMN taken INTEGER NOT NULL DEFAULT 0;
UPDATE schedule_fires SET taken = 1 WHERE EXISTS (SELECT 1 FROM tasks t JOIN users u ON u.id = t.owner WHERE t.id = schedule_fires.task AND u.kind = 'agent')
    OR EXISTS (SELECT 1 FROM events e WHERE e.task = schedule_fires.task AND e.kind = 'move' AND json_extract(e.data, '$.to') = 'IN PROGRESS')
    OR (state = 'failed' AND EXISTS (SELECT 1 FROM run_tasks m WHERE m.task = schedule_fires.task));
-- a session that did not start left its firing written as started: the first line of why its task failed so
UPDATE schedule_fires SET state = 'failed', why = (SELECT substr(e.text, 1, instr(e.text || char(10), char(10)) - 1) FROM events e
        WHERE e.task = schedule_fires.task AND e.kind = 'why' AND e.text LIKE 'Session did not start: %' ORDER BY e.at DESC, e.rowid DESC LIMIT 1)
    WHERE state = 'started' AND NOT taken AND EXISTS (SELECT 1 FROM tasks t JOIN events e ON e.task = t.id
        WHERE t.id = schedule_fires.task AND t.status = 'FAILED' AND e.kind = 'why' AND e.text LIKE 'Session did not start: %');
