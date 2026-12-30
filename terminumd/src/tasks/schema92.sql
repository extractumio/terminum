-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- What a project's Boss is judged by (terminum-boss.md AC-329). A row of its spending is what its conversation's total grew
-- by, as its hooks report it; the seat says when its Boss was first turned on, and since when its
-- tokens, its answers, and its texts beside a human's keys, are counted: the input log's typed rows end at their last key from now on.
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
ALTER TABLE boss_seats ADD COLUMN counted_from INTEGER;
-- the earliest trace of it: the journal keeps its presses 180 days, the chapters stay
UPDATE boss_seats SET first_on = (SELECT min(at) FROM (
  SELECT j.at FROM boss_journal j WHERE j.project = boss_seats.project AND j.kind = 'seat' AND j.what = 'Turned on'
  UNION ALL SELECT c.began_at FROM boss_chapters c WHERE c.project = boss_seats.project
  UNION ALL SELECT boss_seats.started_at));
UPDATE boss_seats SET counted_from = unixepoch() WHERE first_on IS NOT NULL;

-- When the agent took an answer in the owner's place, long after its call where the text was kept; none: not yet, or it is
-- from before this column, when nobody noted it. So these too are counted from counted_from on.
ALTER TABLE boss_answers ADD COLUMN given_at INTEGER;
