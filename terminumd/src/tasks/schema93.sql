-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- A Boss's request for a report (terminum-boss.md AC-334); times in unix ms. Of a report's words nothing is here.

-- The open request of a session, one at a time, from terminumd's typing of it until its end: `title`: the session's then;
-- `turn`: the one its prompt began, `began_at`, none until its hook said so; `held_at`: when the plan's question held that
-- turn's end: what was said later is no report; `before`: the background work that ran as it was asked (JSON, the agent's
-- own IDs); `goes_on`: the turn ended and left other such work, its own; `silent`: its Boss was turned off, or the session
-- left the project: that turn is a report's still, and nobody is told of it.
CREATE TABLE boss_asks (
  life INTEGER PRIMARY KEY REFERENCES session_lives ON DELETE CASCADE,
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  conversation INTEGER NOT NULL UNIQUE REFERENCES conversations ON DELETE CASCADE,
  title TEXT NOT NULL,
  asked_at INTEGER NOT NULL,
  before TEXT NOT NULL,
  turn TEXT,
  began_at INTEGER,
  held_at INTEGER,
  goes_on INTEGER NOT NULL DEFAULT 0 CHECK (goes_on IN (0, 1)),
  silent INTEGER NOT NULL DEFAULT 0 CHECK (silent IN (0, 1))
);

-- The background work a conversation's last ended turn left, by the agent's own IDs (JSON).
ALTER TABLE last_turns ADD COLUMN background TEXT NOT NULL DEFAULT '[]';

-- When a conversation's last turn began or ended, as its hooks said it, also once its agent ended.
ALTER TABLE conversations ADD COLUMN turned_at INTEGER;
UPDATE conversations SET turned_at = (SELECT at FROM last_turns WHERE conversation = conversations.id);

-- Of a session, for its project's Boss: where its last report stands in its transcript (JSON: the conversation's number,
-- the turn's ID, when it ended, until when its words count), and how many wakes its answers to the Boss's texts made since
-- the last human's prompt there.
ALTER TABLE boss_sessions ADD COLUMN report TEXT;
ALTER TABLE boss_sessions ADD COLUMN replies INTEGER NOT NULL DEFAULT 0;

-- The last turn of a run's agent only answered such a request, which is no work of the run's; the time (ms) such requests
-- took since its last walk.
ALTER TABLE runs ADD COLUMN report_turn INTEGER NOT NULL DEFAULT 0 CHECK (report_turn IN (0, 1));
ALTER TABLE runs ADD COLUMN report_ms INTEGER NOT NULL DEFAULT 0;
