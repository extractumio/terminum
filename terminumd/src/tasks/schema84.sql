-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- The Boss's constitution, brief and working state (terminum-boss.md AC-320). `parts`: a JSON object of the parts the
-- owner wrote, by key; one left out reads as terminum's own text. `rev`: a save goes in only over the one it was made on.
CREATE TABLE boss_constitutions (
  project TEXT PRIMARY KEY REFERENCES projects ON DELETE CASCADE,
  parts TEXT NOT NULL,
  rev INTEGER NOT NULL
) WITHOUT ROWID;

-- What the Boss notes for its later chapters. `due`: when it is to be looked at (AC-324).
CREATE TABLE boss_notes (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  text TEXT NOT NULL,
  due INTEGER,
  at INTEGER NOT NULL
);
CREATE INDEX boss_notes_project ON boss_notes (project, id);

-- A chapter's brief: owed until the Boss read it; NULL for one that ended before there were briefs. How many times its
-- prompt was typed, and when last.
ALTER TABLE boss_chapters ADD COLUMN brief TEXT CHECK (brief IN ('owed', 'read'));
ALTER TABLE boss_chapters ADD COLUMN brief_tries INTEGER NOT NULL DEFAULT 0;
ALTER TABLE boss_chapters ADD COLUMN brief_typed_at INTEGER;
-- One that goes on has an agent started without get_brief: with more tries than are ever made, nothing is typed to it and
-- its row asks for a Restart.
UPDATE boss_chapters SET brief = 'owed', brief_tries = 1000 WHERE ended_at IS NULL;
