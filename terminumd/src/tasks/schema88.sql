-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- The Boss's looks (terminum-boss.md AC-324); times in unix seconds.

-- When the seat last took a digest, by a look or with a wake, or was turned on; `missed`: what terminumd did as none was
-- taken for two intervals (it restarted the seat, then reported it), NULL again with the next digest or the owner's press;
-- `look`: the row of the look whose answer is not read yet.
ALTER TABLE boss_seats ADD COLUMN digest_at INTEGER NOT NULL DEFAULT 0;
ALTER TABLE boss_seats ADD COLUMN missed TEXT CHECK (missed IN ('restarted', 'reported'));
ALTER TABLE boss_seats ADD COLUMN look INTEGER;
UPDATE boss_seats SET digest_at = unixepoch();

-- A look by its row of the journal, kept as long: the conversation and the turn it was asked in, and the tokens that turn's
-- model calls took, NULL until its transcript is read. Its project may be deleted before it, as its row's.
CREATE TABLE boss_looks (
  row INTEGER PRIMARY KEY,
  project TEXT NOT NULL,
  conversation TEXT NOT NULL,
  turn TEXT NOT NULL,
  input INTEGER,
  cache_read INTEGER,
  cache_write INTEGER,
  output INTEGER
);

-- A digest told of this run's failure.
ALTER TABLE schedule_fires ADD COLUMN boss_told INTEGER NOT NULL DEFAULT 0;
UPDATE schedule_fires SET boss_told = 1 WHERE state = 'failed' OR task IN (SELECT id FROM tasks WHERE status = 'FAILED');
