-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- What a project's Boss may read of its sessions (terminum-boss.md AC-330); times in unix ms. Of a transcript's text
-- nothing is here.

-- A pane of a project from its start to its close: what is known of its session hangs on this row, never on the
-- pane's key, which a tmux server started anew gives to another pane. `project`: the one it is in, or was last.
-- `gone`: its server is no more, its key another's.
CREATE TABLE session_lives (
  id INTEGER PRIMARY KEY,
  pane_key TEXT NOT NULL,
  project TEXT REFERENCES projects ON DELETE SET NULL,
  gone INTEGER NOT NULL DEFAULT 0 CHECK (gone IN (0, 1))
);
CREATE UNIQUE INDEX session_lives_key ON session_lives (pane_key) WHERE gone = 0;

-- When it was in which project, none once that was deleted, and its pane's key then, which a tmux server made again
-- changes; `ended_at` NULL: it is.
CREATE TABLE session_stays (
  id INTEGER PRIMARY KEY,
  life INTEGER NOT NULL REFERENCES session_lives ON DELETE CASCADE,
  project TEXT REFERENCES projects ON DELETE SET NULL,
  pane_key TEXT NOT NULL,
  began_at INTEGER NOT NULL,
  ended_at INTEGER
);
CREATE INDEX session_stays_life ON session_stays (life);
CREATE INDEX session_stays_project ON session_stays (project);

-- An agent's conversation, as its hooks named it: its ID and its transcript's path.
CREATE TABLE conversations (
  id INTEGER PRIMARY KEY,
  agent TEXT NOT NULL,
  session TEXT NOT NULL,
  path TEXT NOT NULL,
  UNIQUE (agent, session)
);

-- Where it ran, each from its beginning until the next, and when a hook first said so: `life` NULL in a pane of no
-- project, or one long closed.
CREATE TABLE conversation_runs (
  id INTEGER PRIMARY KEY,
  conversation INTEGER NOT NULL REFERENCES conversations ON DELETE CASCADE,
  life INTEGER REFERENCES session_lives ON DELETE SET NULL,
  began_at INTEGER NOT NULL,
  heard_at INTEGER NOT NULL
);
CREATE INDEX conversation_runs_conversation ON conversation_runs (conversation);
CREATE INDEX conversation_runs_life ON conversation_runs (life);

-- Who began a turn, by the ID its agent gives it.
CREATE TABLE conversation_turns (
  conversation INTEGER NOT NULL REFERENCES conversations ON DELETE CASCADE,
  turn TEXT NOT NULL,
  sender TEXT NOT NULL,
  PRIMARY KEY (conversation, turn)
) WITHOUT ROWID;

-- The Boss's cursor in a session's conversation: `place` how far each of its files was read and the last ended turn
-- given (JSON), `at` that turn's time, `read_at` when the Boss read it.
CREATE TABLE boss_reads (
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  life INTEGER NOT NULL REFERENCES session_lives ON DELETE CASCADE,
  conversation INTEGER NOT NULL REFERENCES conversations ON DELETE CASCADE,
  place TEXT NOT NULL,
  at INTEGER NOT NULL,
  read_at INTEGER NOT NULL,
  PRIMARY KEY (project, life, conversation)
) WITHOUT ROWID;

-- The Boss's card of a session, and the page of its history it was given last (JSON).
CREATE TABLE boss_sessions (
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  life INTEGER NOT NULL REFERENCES session_lives ON DELETE CASCADE,
  card TEXT,
  card_at INTEGER,
  page TEXT,
  PRIMARY KEY (project, life)
) WITHOUT ROWID;

-- The sessions of today. Which project a conversation of theirs was in before, nobody kept: each is read from its next
-- prompt on.
INSERT INTO session_lives (pane_key, project) SELECT pane_key, project FROM project_members;
INSERT INTO session_stays (life, project, pane_key, began_at) SELECT id, project, pane_key, 0 FROM session_lives;
