-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- A Boss's text its session could not take yet (terminum-boss.md AC-322): one a session, typed once within 24 hours or
-- dropped. `facts`: what the session was when the text was sent (JSON), of which a change drops it; `why`: why it is
-- not typed yet; `typing`: the journal's row of the try that is typing it, or was when terminumd ended.
CREATE TABLE boss_texts (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  pane_key TEXT NOT NULL UNIQUE,
  project TEXT NOT NULL REFERENCES projects ON DELETE CASCADE,
  title TEXT NOT NULL,
  text TEXT NOT NULL,
  reason TEXT NOT NULL,
  facts TEXT NOT NULL,
  why TEXT NOT NULL DEFAULT '',
  typing INTEGER,
  at INTEGER NOT NULL
);
