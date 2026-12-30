-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- A session's expected process (terminum-boss.md AC-332).

-- When each turn of a conversation ran, as its hooks said it, in unix ms: `ended_at` NULL: it runs, or nobody heard it end.
CREATE TABLE turn_times (
  conversation INTEGER NOT NULL REFERENCES conversations ON DELETE CASCADE,
  turn TEXT NOT NULL,
  began_at INTEGER NOT NULL,
  ended_at INTEGER,
  PRIMARY KEY (conversation, turn)
) WITHOUT ROWID;
INSERT INTO turn_times (conversation, turn, began_at) SELECT conversation, turn, at FROM last_turns WHERE how IS NULL;

-- What a session of `project` leaves running until a time: `title`, the session's as it was marked; `until` and `past_at`,
-- when that time was seen to have come, in unix seconds; `procs`: the processes it holds (JSON: pid, start, name), none:
-- its time alone; `made_at` in unix ms; `conversation`, `turn`: the turn that left them, which wakes nobody; `over_at`
-- (unix ms): the last of them was seen to have ended.
CREATE TABLE expected (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  life INTEGER NOT NULL REFERENCES session_lives ON DELETE CASCADE,
  title TEXT NOT NULL,
  what TEXT NOT NULL,
  until INTEGER NOT NULL,
  by TEXT NOT NULL CHECK (by IN ('session', 'boss')),
  procs TEXT NOT NULL,
  made_at INTEGER NOT NULL,
  conversation INTEGER REFERENCES conversations ON DELETE SET NULL,
  turn TEXT,
  past_at INTEGER,
  over_at INTEGER
);
CREATE INDEX expected_project ON expected (project);
CREATE INDEX expected_life ON expected (life);
CREATE INDEX expected_turn ON expected (conversation, turn);
