-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- The Boss's chapters (terminum-boss.md AC-325). A chapter: the note it left the next one, the size its conversation
-- started at (tokens of its last main-agent message; none: not measured yet), whether its client compacted it.
ALTER TABLE boss_chapters ADD COLUMN note TEXT;
ALTER TABLE boss_chapters ADD COLUMN start_size INTEGER;
ALTER TABLE boss_chapters ADD COLUMN compacted INTEGER NOT NULL DEFAULT 0 CHECK (compacted IN (0, 1));

-- A new conversation on its way into a seat, from its beginning until its brief's prompt is taken, the owner's keys waiting
-- meanwhile: since when, and why where terminumd cleared the one before for it (none: the agent was started). One that a
-- terminumd's end cut short, which its row says until the owner types there again: since when it was on its way.
ALTER TABLE boss_seats ADD COLUMN begins_at INTEGER;
ALTER TABLE boss_seats ADD COLUMN begins_why TEXT;
ALTER TABLE boss_seats ADD COLUMN cut_at INTEGER;
