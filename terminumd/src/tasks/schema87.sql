-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- What wakes a project's Boss (terminum-boss.md AC-323); times in unix seconds, but `last_turns.at` in milliseconds, as
-- the stays it is compared with (schema83.sql).

-- The last turn of each conversation of a project's session: `how` it ended, NULL while it runs, and since when it is so.
CREATE TABLE last_turns (
  conversation INTEGER PRIMARY KEY REFERENCES conversations ON DELETE CASCADE,
  turn TEXT NOT NULL,
  how TEXT CHECK (how IN ('asks', 'failed', 'ended')),
  at INTEGER NOT NULL
) WITHOUT ROWID;

-- The stays that go on, looked through at each beat of a seat: one that ended is kept 30 days.
CREATE INDEX session_stays_open ON session_stays (project) WHERE ended_at IS NULL;

-- The subagents at work in the sessions of a project with a Boss, each with the seconds it was seen silent and idle since
-- it `began` to be so: only looks count, the last one at `looked`. `told`: its silence woke the Boss.
CREATE TABLE quiet_subs (
  conversation INTEGER NOT NULL REFERENCES conversations ON DELETE CASCADE,
  sub TEXT NOT NULL,
  kind TEXT NOT NULL,
  idle INTEGER NOT NULL DEFAULT 0,
  began INTEGER NOT NULL,
  looked INTEGER NOT NULL,
  told INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (conversation, sub)
) WITHOUT ROWID;

-- An event that wakes the Boss. `about` names the event itself, so that one makes one wake; `stay`: the time its session
-- is in the project, whose end ends the wake; `data`: what its kind needs to tell of it (JSON); `row`: its row of the
-- journal, kept as long; `at`: when it came, not when terminumd found it: the oldest goes first. It waits until the seat's prompt hook printed its facts or a brief gave them ('given'), its cause
-- passed ('gone'), or too many waited behind the owner's draft ('left', and 'counted' once a later wake said so).
-- `tries`, `typed_at`: how often terminumd typed a prompt with its facts, and when last.
CREATE TABLE boss_wakes (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  kind TEXT NOT NULL,
  about TEXT NOT NULL,
  stay INTEGER,
  data TEXT NOT NULL,
  row INTEGER NOT NULL,
  state TEXT NOT NULL DEFAULT 'waiting' CHECK (state IN ('waiting', 'given', 'gone', 'left', 'counted')),
  tries INTEGER NOT NULL DEFAULT 0,
  typed_at INTEGER NOT NULL DEFAULT 0,
  at INTEGER NOT NULL,
  UNIQUE (project, about)
);
CREATE INDEX boss_wakes_state ON boss_wakes (project, state, at, id);

-- What came before this is no wake of the seat's: 15 minutes before it was turned on.
ALTER TABLE boss_seats ADD COLUMN wakes_from INTEGER NOT NULL DEFAULT 0;
UPDATE boss_seats SET wakes_from = unixepoch();
