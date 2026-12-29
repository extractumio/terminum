-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- A project's Boss (terminum-boss.md AC-318): one seat a project. `production`: whether a landing on the target
-- reaches production, NULL not answered. `mark`: what its pane carries (@terminum-boss); `words`: its last start's
-- command line, `heard`: whether its agent reported its session; `why`: what that start was for. `again`: why terminumd
-- is to start it anew, NULL when nothing asks. `fails`: when its last starts failed; `cause`: why it was given up.
CREATE TABLE boss_seats (
  project TEXT PRIMARY KEY REFERENCES projects ON DELETE CASCADE,
  state TEXT NOT NULL CHECK (state IN ('on', 'ending', 'off')),
  production INTEGER CHECK (production IN (0, 1)),
  agent TEXT,
  pane_key TEXT,
  mark TEXT,
  words TEXT NOT NULL DEFAULT '[]',
  why TEXT NOT NULL DEFAULT '',
  started_at INTEGER,
  heard INTEGER NOT NULL DEFAULT 0 CHECK (heard IN (0, 1)),
  again TEXT,
  fails TEXT NOT NULL DEFAULT '[]',
  cause TEXT
) WITHOUT ROWID;

-- The seat's conversations, one a chapter (AC-325).
CREATE TABLE boss_chapters (
  id INTEGER PRIMARY KEY,
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  session TEXT NOT NULL,
  cause TEXT NOT NULL,
  began_at INTEGER NOT NULL,
  ended_at INTEGER
);
CREATE INDEX boss_chapters_project ON boss_chapters (project, id);

-- The Boss acts for the owner as a manager does: the Supervisor leaves what it did alone too (AC-319).
DROP VIEW supervisor_human_actions;
CREATE VIEW supervisor_human_actions AS
SELECT e.rowid AS event_order, e.task, e.id, e.at, e.author FROM events e JOIN users u ON u.id = e.author
WHERE e.kind IN ('move','edit','why','comment','archive','link','session','reorder','project')
  AND (u.kind = 'human' OR e.author GLOB 'manager:*' OR e.author GLOB 'boss:*' OR json_extract(e.data, '$.by') IN ('manager', 'boss'));
