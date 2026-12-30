-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- The Boss's looks (terminum-boss.md AC-324); times in unix seconds.

-- When the seat last took a digest, by a look or with a wake, or was turned on (0: never on); how often `Look.` was typed
-- since, and when last; `missed`: what terminumd did as none was taken for two intervals (it restarted the seat, then
-- reported it), NULL again with the next digest or the owner's press.
ALTER TABLE boss_seats ADD COLUMN digest_at INTEGER NOT NULL DEFAULT 0;
ALTER TABLE boss_seats ADD COLUMN look_tries INTEGER NOT NULL DEFAULT 0;
ALTER TABLE boss_seats ADD COLUMN look_typed_at INTEGER NOT NULL DEFAULT 0;
ALTER TABLE boss_seats ADD COLUMN missed TEXT CHECK (missed IN ('restarted', 'reported'));
UPDATE boss_seats SET digest_at = unixepoch() WHERE state <> 'off' OR started_at IS NOT NULL;

-- A look by its row of the journal, kept as long: the conversation and the turn it was asked in; how that turn ended (`cut`:
-- another began first), and when, NULL until a hook says it; and the tokens its model calls took, NULL until its
-- transcript is read.
CREATE TABLE boss_looks (
  row INTEGER PRIMARY KEY REFERENCES boss_journal,
  conversation TEXT NOT NULL,
  turn TEXT NOT NULL,
  how TEXT,
  over_at INTEGER,
  input INTEGER,
  cache_read INTEGER,
  cache_write INTEGER,
  output INTEGER
);
CREATE INDEX boss_looks_going ON boss_looks (conversation) WHERE over_at IS NULL;

-- The look in whose turn an act was made: its row, which may go a moment before the act's does.
ALTER TABLE boss_journal ADD COLUMN look INTEGER;

-- The project whose Boss is still to be told that this run failed.
ALTER TABLE schedule_fires ADD COLUMN boss_due TEXT;
CREATE INDEX schedule_fires_boss_due ON schedule_fires (boss_due) WHERE boss_due IS NOT NULL;
