-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- The Boss's questions, its answers in the owner's place and the hold on its work (terminum-boss.md AC-326, AC-327);
-- times in unix seconds, but where said.

-- A session that took words of the Boss's, or a run of its going on, since its last human's prompt, by its
-- conversation. `pane_key`: where, NULL once a human prompted another conversation there; `row`: the journal's row of
-- a text, by which the mark goes when nothing was typed. `at`: unix ms.
CREATE TABLE boss_told (
  id INTEGER PRIMARY KEY,
  conversation TEXT NOT NULL,
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  pane_key TEXT,
  row INTEGER,
  at INTEGER NOT NULL
);
CREATE INDEX boss_told_conversation ON boss_told (conversation);
CREATE INDEX boss_told_pane ON boss_told (pane_key) WHERE pane_key IS NOT NULL;
-- the texts of before: when a human last prompted there was not kept, so each stands until the next such prompt
INSERT INTO boss_told (conversation, project, pane_key, at)
  SELECT c.session, l.project, CASE l.gone WHEN 0 THEN l.pane_key END, unixepoch() * 1000 FROM conversations c
  JOIN conversation_runs r ON r.id = (SELECT max(id) FROM conversation_runs WHERE conversation = c.id)
  JOIN session_lives l ON l.id = r.life
  WHERE l.project IS NOT NULL AND EXISTS (SELECT 1 FROM conversation_turns t WHERE t.conversation = c.id AND t.sender = 'boss');

-- Whether a run was started by such a session, or goes on from one of the Boss's work; NULL: not known.
ALTER TABLE runs ADD COLUMN led INTEGER CHECK (led IN (0, 1));
UPDATE runs SET led = 0 WHERE NOT EXISTS (SELECT 1 FROM boss_chapters c WHERE c.project = runs.project AND c.began_at <= runs.last_walk);

-- A commit queued for integration as the Boss's work, and why it is; `released_at`: the owner released that very commit.
CREATE TABLE boss_commits (
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  commit_sha TEXT NOT NULL,
  task TEXT REFERENCES tasks ON DELETE SET NULL,
  why TEXT NOT NULL,
  at INTEGER NOT NULL,
  released_at INTEGER,
  PRIMARY KEY (project, commit_sha)
) WITHOUT ROWID;
INSERT OR IGNORE INTO boss_commits (project, commit_sha, task, why, at)
  SELECT e.project, e.commit_sha, e.task, 'whose work it is was not kept when it was queued', e.queued_at FROM integration_entries e
  WHERE EXISTS (SELECT 1 FROM boss_chapters c WHERE c.project = e.project);
-- The commit of the Boss's work a queued commit carries, which would land with it.
ALTER TABLE integration_entries ADD COLUMN carries TEXT;

-- A question of the Boss's for its owner. `row`: the journal's row of its call; `options`: a JSON array; `default_at`:
-- when the Boss goes on with what it recommends; `answer`: the owner's words, NULL while it waits; `seen`: its line was
-- closed in the banner.
CREATE TABLE boss_cards (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  row INTEGER NOT NULL,
  about TEXT NOT NULL,
  why_you TEXT NOT NULL,
  recommended TEXT NOT NULL,
  options TEXT NOT NULL,
  default_at INTEGER,
  at INTEGER NOT NULL,
  answer TEXT,
  answered_at INTEGER,
  seen INTEGER NOT NULL DEFAULT 0 CHECK (seen IN (0, 1))
);
CREATE INDEX boss_cards_project ON boss_cards (project, id);

-- An answer the Boss gave in the owner's place, by the journal's row that tells of it, once it reached the agent:
-- `question` the event that asked it, `run` the run it went on in, `session` and `conversation` where. `reversed_at`:
-- the owner decided otherwise, `how` in words.
CREATE TABLE boss_answers (
  row INTEGER PRIMARY KEY REFERENCES boss_journal,
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  task TEXT NOT NULL REFERENCES tasks ON DELETE CASCADE,
  question TEXT NOT NULL,
  rule TEXT NOT NULL,
  run TEXT,
  session TEXT,
  conversation TEXT,
  at INTEGER NOT NULL,
  reversed_at INTEGER,
  how TEXT
);
CREATE INDEX boss_answers_task ON boss_answers (task);

-- The question a kept text answers, and the rule it names (JSON).
ALTER TABLE boss_texts ADD COLUMN answer TEXT;
