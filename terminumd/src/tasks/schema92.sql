-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- A Boss's request for a report (terminum-boss.md AC-334); times in unix ms. Of a report's words nothing is here.

-- The open request of a session, one at a time, from terminumd's typing of it until its end: `title`: the session's then;
-- `turn`: the one its prompt began, none until its hook said so; `held_at`: when the plan's question held that turn's end:
-- what was said later is no report; `goes_on`: the turn ended and left background work of its own.
CREATE TABLE boss_asks (
  life INTEGER PRIMARY KEY REFERENCES session_lives ON DELETE CASCADE,
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  conversation INTEGER NOT NULL REFERENCES conversations ON DELETE CASCADE,
  title TEXT NOT NULL,
  asked_at INTEGER NOT NULL,
  turn TEXT,
  held_at INTEGER,
  goes_on INTEGER NOT NULL DEFAULT 0 CHECK (goes_on IN (0, 1))
);
CREATE INDEX boss_asks_conversation ON boss_asks (conversation);

-- Of a session, for its project's Boss: where its last report stands in its transcript (JSON: the conversation's number,
-- the turn's ID, when it ended, until when its words count), and how many wakes its answers to the Boss's texts made since
-- the last human's prompt there.
ALTER TABLE boss_sessions ADD COLUMN report TEXT;
ALTER TABLE boss_sessions ADD COLUMN replies INTEGER NOT NULL DEFAULT 0;

-- The last turn of a run's agent only answered such a request: it is no work of the run's.
ALTER TABLE runs ADD COLUMN report_turn INTEGER NOT NULL DEFAULT 0 CHECK (report_turn IN (0, 1));
