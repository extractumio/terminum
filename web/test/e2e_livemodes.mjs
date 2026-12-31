// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Focused modes of the private-server live runner; no option means its full suite.
export const SORT_ALONE = process.argv.includes("boardsort");
export const BOARD_ALONE = process.argv.includes("board");
export const TASKS_ALONE = process.argv.includes("boardtasks");   // while working on a task's family and its end
export const WAITING_ALONE = process.argv.includes("waiting");  // RUN before a waiting session closes, with a normal clock
export const POOL_ALONE = process.argv.includes("boardpool");     // while working on the pool and what runs on it
export const SMOKE = process.argv.includes("smoke");
export const LINKS_ALONE = process.argv.includes("links");       // while working on addresses and paths in the output
export const FOLDED_ALONE = process.argv.includes("folded");     // AC-138 keyboard Run and folded cards
export const FOLDS_ALONE = process.argv.includes("folds");       // AC-32 output synchronization and history folding
export const SPLIT_ALONE = process.argv.includes("split");       // AC-13 and AC-88: the quick shell, then a split under the pane
export const HISTORY_ALONE = process.argv.includes("history");   // while working on the Message history and the Dashboard
export const AUTO_ALONE = process.argv.includes("auto");             // while working on Auto-Dispatcher
export const SCHEDULES_ALONE = process.argv.includes("schedules");   // while working on schedules and folded cards
export const NOTES_ALONE = process.argv.includes("notes");       // while working on bookmarks, reminders and their tasks
export const ICONS_ALONE = process.argv.includes("iconkeys");    // while working on icon keys' focus
export const REQUESTS_ALONE = process.argv.includes("requests");
export const SIGNIN_ALONE = process.argv.includes("signin");  // delayed sign-in across live board navigation
export const QUEUE_ALONE = process.argv.includes("queue");  // the agent queue, without the scheduling suites
export const INTEGRATION_SLOTS_ALONE = process.argv.includes("integration-slots");
export const MAIN_ALONE = process.argv.includes("main");             // while working on a main task's run with its subtasks
export const BACKGROUND_ALONE = process.argv.includes("background");
export const ARCHIVED_ALONE = process.argv.includes("archived");     // archived tasks, their hooks and tools
export const RAISE_ALONE = process.argv.includes("raise");           // AC-92: a session in no project raised in its tmux group

export const PREREQUISITE_ALONE = process.argv.includes("prerequisite");

export const REPLY_ALONE = process.argv.includes("agent-reply");
export const GROW_ALONE = process.argv.includes("grow");         // AC-31: a Markdown document drawn as it grows and as its pane does
export const REDRAW_ALONE = process.argv.includes("redraw");     // AC-02: a coding agent's redraw in two parts is never a frame
export const NO_BOARDS = process.argv.includes("noboards");   // all but the board's suites: the full run's other step
export const BOARDS_STEP = process.argv.includes("boards");   // the board's suites alone, the wide size only: the full run's step
export const INCIDENTS_ALONE = process.argv.includes("incidents");
export const SHORT = PREREQUISITE_ALONE || SMOKE || LINKS_ALONE || FOLDS_ALONE || INCIDENTS_ALONE || REPLY_ALONE || GROW_ALONE || REDRAW_ALONE;   // a few checks, the wide size only
