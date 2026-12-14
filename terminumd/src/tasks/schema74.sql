-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- terminum-agents.md AC-300, AC-301: what agents tell the owner of terminum, its tools and the project's rules,
-- and the intent they give with a call. Apart: they differ in number, in how long they are kept and in who reads them.
CREATE TABLE agent_feedback (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  session_key TEXT,
  agent TEXT NOT NULL,
  role TEXT NOT NULL,
  task TEXT REFERENCES tasks ON DELETE SET NULL,
  category TEXT NOT NULL,
  tool TEXT,
  created_at INTEGER NOT NULL,
  text TEXT NOT NULL
);
-- ids rise with time: the newest first, a window's start and the oldest to drop are all found by (project, id)
CREATE INDEX agent_feedback_project ON agent_feedback (project, id);
CREATE INDEX agent_feedback_session ON agent_feedback (session_key, created_at);

CREATE TABLE tool_intents (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  session_key TEXT,
  tool TEXT NOT NULL,
  ok INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  text TEXT NOT NULL
);
CREATE INDEX tool_intents_project ON tool_intents (project, id);
