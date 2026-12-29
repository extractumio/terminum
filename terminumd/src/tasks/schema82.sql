-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- The Boss's journal (terminum-boss.md AC-321): a row for each act, look, wake and event of its seat (`kind`), whose
-- project may be deleted before it (no reference). `what`: the tool or the event; `task`, `session`: on whom, a task's ID
-- or a session's title; `typed`: the words typed into a session, no other argument's text. `outcome`: done, refused, or
-- partly (refused, and what it had written stays); NULL: opened before the call ran, no end recorded. `lasting`: it cannot
-- be undone. A row takes its end once; then nothing changes it, and nothing deletes it for 180 days. An upgrade that
-- loses or changes a row fails (tasks/store.rs); one that makes these tables anew makes their triggers anew too.
CREATE TABLE boss_journal (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  project TEXT NOT NULL,
  at INTEGER NOT NULL,
  kind TEXT NOT NULL,
  what TEXT NOT NULL,
  task TEXT,
  session TEXT,
  why TEXT,
  typed TEXT,
  outcome TEXT,
  result TEXT,
  lasting INTEGER NOT NULL DEFAULT 0 CHECK (lasting IN (0, 1)),
  ended_at INTEGER
);
CREATE INDEX boss_journal_project ON boss_journal (project, id);
CREATE INDEX boss_journal_kind ON boss_journal (project, kind, id);

-- The owner's remarks on a row, for the Boss's next wake. Their reference has no action: a table dropped to be made
-- anew then fails, where a cascade would take every remark in silence.
CREATE TABLE boss_remarks (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  row INTEGER NOT NULL REFERENCES boss_journal,
  text TEXT NOT NULL,
  at INTEGER NOT NULL
);
CREATE INDEX boss_remarks_row ON boss_remarks (row);

-- INSERT OR REPLACE takes the old row away and fires no trigger of a deletion.
CREATE TRIGGER boss_journal_once BEFORE INSERT ON boss_journal
WHEN EXISTS (SELECT 1 FROM boss_journal WHERE id = NEW.id)
BEGIN SELECT RAISE(ABORT, 'A row of the Boss''s journal is not changed.'); END;

CREATE TRIGGER boss_remarks_once BEFORE INSERT ON boss_remarks
WHEN EXISTS (SELECT 1 FROM boss_remarks WHERE id = NEW.id)
BEGIN SELECT RAISE(ABORT, 'A remark on the Boss''s journal is not changed.'); END;

CREATE TRIGGER boss_journal_sealed BEFORE UPDATE ON boss_journal
WHEN OLD.outcome IS NOT NULL OR NEW.outcome IS NULL OR (OLD.task IS NOT NULL AND NEW.task IS NOT OLD.task)
  OR (NEW.id, NEW.project, NEW.at, NEW.kind, NEW.what, NEW.session, NEW.why, NEW.typed) IS NOT (OLD.id, OLD.project, OLD.at, OLD.kind, OLD.what, OLD.session, OLD.why, OLD.typed)
BEGIN SELECT RAISE(ABORT, 'A row of the Boss''s journal is not changed.'); END;

CREATE TRIGGER boss_journal_kept BEFORE DELETE ON boss_journal
WHEN OLD.at > unixepoch() - 180 * 86400
BEGIN SELECT RAISE(ABORT, 'A row of the Boss''s journal is kept 180 days.'); END;

CREATE TRIGGER boss_remarks_sealed BEFORE UPDATE ON boss_remarks
BEGIN SELECT RAISE(ABORT, 'A remark on the Boss''s journal is not changed.'); END;

CREATE TRIGGER boss_remarks_kept BEFORE DELETE ON boss_remarks
WHEN (SELECT at FROM boss_journal WHERE id = OLD.row) > unixepoch() - 180 * 86400
BEGIN SELECT RAISE(ABORT, 'A remark is kept as long as its row.'); END;
