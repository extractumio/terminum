-- SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
-- AC-285. An answer its session could not take at the press, kept until it can: one a task. `body`: the press as
-- the page sent it; `session`: the pane it is for; `typing`: a try claimed it before tmux was touched.
CREATE TABLE answer_waits (
    task TEXT PRIMARY KEY REFERENCES tasks(id) ON DELETE CASCADE,
    question TEXT NOT NULL,
    session TEXT NOT NULL,
    body TEXT NOT NULL,
    why TEXT NOT NULL,
    typing INTEGER NOT NULL DEFAULT 0,
    at INTEGER NOT NULL
);
