-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- The owner's turn and his Confirm (terminum-boss.md AC-333). A row of the journal: on whose word its call ran beside
-- the Boss's own (`owner`), and the exact call where a card held it (`call`, JSON).
ALTER TABLE boss_journal ADD COLUMN owner TEXT CHECK (owner IN ('turn', 'confirm'));
ALTER TABLE boss_journal ADD COLUMN call TEXT;
DROP TRIGGER boss_journal_sealed;
CREATE TRIGGER boss_journal_sealed BEFORE UPDATE ON boss_journal
WHEN OLD.outcome IS NOT NULL OR NEW.outcome IS NULL OR (OLD.task IS NOT NULL AND NEW.task IS NOT OLD.task)
  OR (NEW.id, NEW.project, NEW.at, NEW.kind, NEW.what, NEW.session, NEW.why, NEW.typed, NEW.owner, NEW.call)
    IS NOT (OLD.id, OLD.project, OLD.at, OLD.kind, OLD.what, OLD.session, OLD.why, OLD.typed, OLD.owner, OLD.call)
BEGIN SELECT RAISE(ABORT, 'A row of the Boss''s journal is not changed.'); END;

-- A card's call: `act` the call itself, {tool, arguments}, as it runs; `says` it in words; `relies` what it names, by ID,
-- with the fields it relies on, as they were (JSON). `how` such a card closed; `row` the journal's of its run, whose end is
-- the call's, and `result` that end's words. Its `answer` says the same in words, so a card is open while it has none.
ALTER TABLE boss_cards ADD COLUMN act TEXT;
ALTER TABLE boss_cards ADD COLUMN says TEXT;
ALTER TABLE boss_cards ADD COLUMN relies TEXT;
ALTER TABLE boss_cards ADD COLUMN how TEXT CHECK (how IN ('confirmed', 'declined', 'late', 'called off'));
ALTER TABLE boss_cards ADD COLUMN row INTEGER REFERENCES boss_journal ON DELETE SET NULL;
ALTER TABLE boss_cards ADD COLUMN result TEXT;
CREATE INDEX boss_cards_row ON boss_cards (row) WHERE row IS NOT NULL;
