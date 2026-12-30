-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- What a project's Boss is judged by (terminum-boss.md AC-329). A row of its spending is what its conversation's total grew
-- by, as its hooks report it; the seat says when its Boss was first turned on, and since when its tokens are counted.
CREATE TABLE boss_usage (
  id INTEGER PRIMARY KEY,
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  conversation TEXT NOT NULL,
  at INTEGER NOT NULL,
  input INTEGER NOT NULL,
  output INTEGER NOT NULL,
  cache_write INTEGER NOT NULL,
  cache_write_1h INTEGER NOT NULL,
  cache_read INTEGER NOT NULL
);
CREATE INDEX boss_usage_project ON boss_usage (project, at);
CREATE INDEX boss_usage_conversation ON boss_usage (conversation);

-- The Boss's own texts, of the many rows of the input log.
CREATE INDEX inputs_boss ON inputs (project, at) WHERE sender = 'boss';

ALTER TABLE boss_seats ADD COLUMN first_on INTEGER;
ALTER TABLE boss_seats ADD COLUMN spent_from INTEGER;
UPDATE boss_seats SET first_on = coalesce(
  (SELECT min(j.at) FROM boss_journal j WHERE j.project = boss_seats.project AND j.kind = 'seat' AND j.what = 'Turned on'),
  (SELECT min(c.began_at) FROM boss_chapters c WHERE c.project = boss_seats.project), started_at);
UPDATE boss_seats SET spent_from = unixepoch() WHERE first_on IS NOT NULL;
