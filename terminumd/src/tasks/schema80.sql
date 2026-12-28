-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- An agent took the firing's task (terminum-schedules.md AC-162), by the firing's own start or a human's RUN after it: that
-- task ran, whoever owns it later. Of those made before, the task's owner tells.
ALTER TABLE schedule_fires ADD COLUMN taken INTEGER NOT NULL DEFAULT 0;
UPDATE schedule_fires SET taken = 1 WHERE EXISTS (SELECT 1 FROM tasks t JOIN users u ON u.id = t.owner WHERE t.id = schedule_fires.task AND u.kind = 'agent');
