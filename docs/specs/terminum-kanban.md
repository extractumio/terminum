# terminum — Specification (Kanban board)

Sibling of `terminum.md` (the core). This spec holds tasks, the board at `/kanban/`, projects as the board sees them and the agents' task tools. Who runs a task's session and watches it: `terminum-dispatcher.md`. Cases are numbered across the specs.

## 0. Metadata

| Field | Value |
|---|---|
| Status | current |

A snapshot of what terminum must do, not a record of how it came to be: git holds that.

## 1. Overview

**Problem.** Work given to coding agents lives in terminals, memory and notes: nothing says what is waiting, who holds it, what failed or what a human must answer.

**Who it affects.** One person running many Claude Code and Codex sessions from a Mac or a phone; later a team sharing a central store.

**Expected outcome.** `/kanban/` shows tasks in TODO, IN PROGRESS, WAIT FOR HUMAN, INTEGRATION (where a project's integration is on), FAILED and DONE, filtered by several projects, severity and owner. A task has a Markdown text, comments, files, an owner, a severity P0…P3, a project and at most one session. Agents and Dispatcher move tasks; a human moves one only by running it, or a report read to DONE (AC-107). Tasks live in one local database file with no service to run.

**Scenario.** Alex drops a screenshot into the new-task window, writes "Fix the retry loop", picks P1 and presses Create: API-12 stands on top of the P1 cards in TODO. RUN (`terminum-dispatcher.md` AC-121) starts an agent on it. An hour later the board's tab counts one card in WAIT FOR HUMAN; Alex comments and presses RUN, and the agent goes on.

## 2. Scope and non-goals

In scope:
- The tasks' store, the board and its filters, task windows, comments, files, subtasks, archive.
- Projects as shared by the session list and the board, the Default project.
- Task tools in `terminum mcp`; a bookmark or reminder made into a task.

Out of scope (explicit):
- RUN, budgets, watching and closing sessions: `terminum-dispatcher.md`.
- Sign-in of a second person, a screen of roles, synchronization, a central server: no user need yet; the store only keeps them possible (AC-119).
- Configurable columns, WIP limits, saved filters beyond the URL, a `terminum task` command: no user need yet.
- Deleting a task for good: archive only (AC-118); a file and a text can be purged (AC-109).

## 3. Assumptions, dependencies, open questions

Assumptions:

| ID | Assumption | Owner | Status |
|---|---|---|---|
| AS-111 | One person uses the board at first (`terminum.md` AS-08); the store names every author so that more can come. | Owner | stated |
| AS-112 | At most 5,000 tasks open and 100,000 archived on one store. | Claude | to be measured against the budgets of §9 |

Dependencies:

| ID | Dependency | Owner | Status |
|---|---|---|---|
| DEP-111 | `rusqlite` with `bundled` (MIT; SQLite is public domain), compiled into terminumd: transactions and indexes over thousands of tasks, which `std` and JSON files do not give, with no service to run. | Claude | new; the first C compile in all four targets; `CONTRIBUTING.md` says so; WAL needs no network home folder, whose failure is AC-119's banner |

Open questions: none.

## 4. Acceptance cases

| ID | Priority | Case |
|---|---|---|
| AC-105 | [MUST / P0] | `/kanban/` shows TODO as a column of its own and the other columns (IN PROGRESS, WAIT FOR HUMAN, INTEGRATION where a shown project's integration is on: `terminum-integration.md` AC-193, FAILED, DONE) one at a time in a panel beside it under their tabs, each tab with its count, WAIT FOR HUMAN's and FAILED's pulsing while they hold tasks; each column sorted by recent updates or by priority then recent updates, chosen by a segmented control of two icons before its count and remembered per project in this browser; a tablet's head is one row; `/sessions/` is the session list, `/` leads to it; a phone shows one column at a time. |
| AC-159 | [MUST / P0] | TODO and DONE show each card as one line, its ID, severity, title and its state's dot; a press shows one whole, folding the one before; the other columns show cards whole. |
| AC-106 | [MUST / P0] | A window makes a task (title, Markdown with preview, files dropped or pasted, project, severity, owner, parent), in TODO unless said; a draft survives closing; a selection in a terminal can start one. |
| AC-107 | [MUST / P0] | A human moves a task only by running it (terminum-dispatcher.md AC-138) or by a question's keys (Close, Keep as reminder, Accept and close: terminum-dispatcher.md AC-285), agents and Dispatcher move it; every change is kept in the task's history with who and when. |
| AC-108 | [MUST / P0] | A task holds Markdown comments with files, by humans, agents and Dispatcher; a human's comment is kept by SAVE or goes with RUN. |
| AC-109 | [MUST / P0] | Files up to 100 MB each stay with their task: images shown, other files downloaded, nothing run; a human can purge a file or a text. |
| AC-110 | [MUST / P0] | The session list and the board share projects; a project needs no session, its last session closing leaves it; Default holds what has no project and is no real project; deleting a project moves its sessions and tasks to Default. |
| AC-111 | [SHOULD / P1] | Filters by severity, owner and text, and the projects chosen (AC-135), kept in the URL; Find, the text's, stands in TODO's head and narrows every column. |
| AC-112 | [SHOULD / P1] | One level of subtasks, each a full task with a parent: made, put under another task, taken out; outside TODO a subtask is a card of its own in its column, in TODO only with TODO subtasks on; a parent FAILED or WAIT FOR HUMAN with a subtask open stands in TODO, saying its own status; the parent's card shows each as a box of its ID in its status's color, and how many FAILED and WAIT FOR HUMAN in a red and a waiting-colored box, folded too. |
| AC-113 | [MUST / P0] | A task has at most one session, a session one IN PROGRESS task at most; moving a task across projects asks about its session; a closed session is said on the card, and a task IN PROGRESS in it is FAILED, saying who closed it. |
| AC-114 | [MUST / P0] | [DROPPED: a human moves a task only by running it, AC-107] |
| AC-115 | [MUST / P0] | `terminum mcp` lists, reads, makes, moves, comments and finishes tasks of the agent's project, whatever session made or holds them, but one a human's RUN holds in another session; a free task can be taken. |
| AC-145 | [MUST / P0] | What an agent leaves undone reaches its project's board by `create_task`: only what must be done, its type said (AC-199: by `type` or its title's first word Bug:, Feat:, Debt:, Story:), with its severity, a bug's never below P2, its text in the sections of its project's template (a setting of the project; by default problem or goal, context, expected result, prerequisites). |
| AC-154 | [SHOULD / P1] | An agent grooms its project's board with `update_task`: the severity, parent and AC-199's details of any task it reaches, a human's with its reason; the title and text of an agents' task; such a task archived with its reason; an agent's change of title, type or severity never sets a bug below P2. |
| AC-199 | [SHOULD / P1] | A task has a type (Feature, Bug, Debt, Story) shown as its title's first word, an external link, a target, and the tasks of its project that block it and that follow it, each with its reason: set in a folded Details part of the new-task and task windows, the new-task window's Type beside its Severity, none chosen until picked (lists by + with a search and ×, never typed IDs) and by `create_task`, `update_task` and `link_task`. |
| AC-116 | [SHOULD / P1] | A bookmark or reminder becomes a TODO task in one small window (severity, project, session), its text linking its session, the board not opened; the record goes once the task is kept. |
| AC-117 | [MUST / P0] | WAIT FOR HUMAN and FAILED raise the banner of waiting agents and counts of cards on the Kanban tab, yellow and red, the same in every browser: terminumd keeps which lines a human closed or saw; so does a task returned from integration with no live agent (`terminum-integration.md` AC-192), and a critical report until it is read (`terminum-reports.md` AC-271); a report not critical raises none. |
| AC-118 | [SHOULD / P1] | Close (⌘⇧L) takes a task off the board into its project's Archived list and Bring back returns it; DONE archives itself after 2 days. |
| AC-282 | [SHOULD / P1] | A window whose last action is done closes: Run (the comment written goes with it, ⌘⇧↩) and Close close a task's window; where the user goes on there, it stays. |
| AC-119 | [MUST / P0] | One SQLite file holds tasks and projects; writes are atomic; authors and roles name users, so a central store can follow; an unreadable file is set aside and said, never overwritten. |
| AC-136 | [MUST / P0] | A card says what became of its session's agent: working, waiting, failed with why, stopped with its task open, gone; the task's history says so once; nothing moves by it unless Dispatcher started the session, but a closed session's task in progress fails (AC-113). |
| AC-296 | [MUST / P0] | A task goes to FAILED only with its cause and its mover's reason, an agent's `move_task` there refused without one; a FAILED task's window shows first, in the danger color, who failed it and when, the reason, whether it can be run again (recoverable, not recoverable, or cause unknown) and what to do; terminumd says all of it, to the page and to `get_task`. |
| AC-133 | [MUST / P0] | The board's flow survives what people and machines do: the last drop stands, a move shows at once and a refused one goes back; a late answer never stands over a newer; what is typed is never lost by a slip, a refusal or a change by another. |
| AC-134 | [MUST / P0] | A card with a live session carries that session's own row from the session list: bar in the project's color, pulsing while its agent works, plan, what it does now, every state; a press opens that session. |
| AC-135 | [MUST / P0] | The board's head chooses the project; left of the columns stands the session page's own list, as wide as there, with its menus and its head, without its foot, the Inbox above its Sessions (`terminum-reports.md` AC-267); it hides and shows; a press opens a session. |
| AC-139 | [MUST / P0] | New project…, the last row of the project's menu, makes an empty project on its server, in a window with its name, its full folder path, a picker for it and Agents at once; a project's pencil, or the board's cog with that project shown alone, opens the same window, with its pool's keys and Auto-Dispatch beside. |
| AC-120 | [SHOULD / P1] | An agent on a remote host sees and works with its whole project through the Mac's link. |
| AC-148 | [MUST / P0] | A task's ID is its project's letters and the project's own count (TERM-7), "S_" before them for a task a schedule made (S_TERM-8), "I_" for a batch's integration task (`terminum-integration.md` AC-194): the letters come from the project's folder and can be set; every ID a task had, and its key's start, still find it. |
| AC-149 | [MUST / P0] | A task's window sets the task apart from its subtasks and from its comments and history, read as a conversation: a comment's kind shows by its bar, oldest first, the comment field last; what the human must react to (questions, a result, a failure) stands first, the field under it; tasks, subtasks and comments say when they were made and changed. |
| AC-150 | [SHOULD / P1] | The session page counts the tasks made in the shown session, says new ones as reminders are said, lists them and opens the board's own task window. |
| AC-203 | [SHOULD / P1] | The board names its three sections, Agent Pool, Routines and Task Management, on rails at their left; the pool's and the routines' rails fold their section to one strip that keeps its add key; each block's add tile stands right after its last card. |
| AC-314 | [SHOULD / P1] | A project links to GitHub or GitLab for its runs, jobs and open requests, with confirmed decisions. |

## 5. BDD scenarios

### AC-105 — The board [MUST / P0]

```gherkin
Scenario: AC-105 happy path — the two pages
  When the browser opens "/"
  Then it is redirected to "/sessions/", the session list and terminal of terminum.md AC-01
  When the user presses Kanban among the sections (terminum.md AC-167)
  Then "/kanban/" loads in the same tab, the signed-in browser staying signed in, and the terminals keep running in tmux
  And Sessions in its head loads "/sessions/" again; "/kanban/API-12" opens the board with API-12's window open

Scenario: AC-105 happy path — columns and order
  Given P1 tasks API-3 and API-7 in TODO, API-7 updated after API-3, and an older P0 task API-9 in TODO
  Then TODO reads API-9, API-7, API-3: priority then recently updated is the default
  And every column's head has a segmented control of two icon keys just before its count, labelled "Recently updated first" and "Priority, then recently updated", the chosen one a raised key in its track, the other flat
  When the user chooses recently updated first in TODO
  Then TODO reads API-7, API-3, API-9; the other columns keep their choices
  And the server sorts before taking each page of 200; equal update times use the newest task number first
  And a subtask shown in its parent's column still stands under it (AC-112)
  And a drop within a column changes no task's order; a drop on an agent still runs it (AC-138)

Scenario: AC-105 happy path — TODO and the panel
  Given a board 601 px wide or wider, a computer's or a tablet's
  Then TODO stands as a column of its own; IN PROGRESS, WAIT FOR HUMAN, INTEGRATION (where it stands), FAILED and DONE share the rest of the board as one panel, one at a time under their tabs, IN PROGRESS shown first
  And each tab names its column and its count, the count's digits on the name's baseline; WAIT FOR HUMAN's and FAILED's counts stand in the waiting and the danger hue and pulse slowly while they hold tasks, whichever tab is shown (still with Reduce Motion)
  And the shown column's sort keys stand at the end of the tabs' row; its cards fill the panel as a grid, the cards of a row as tall as its tallest, their foot and session at its bottom
  When the user presses DONE's tab
  Then the panel shows DONE's cards, and this browser shows DONE first next time; when INTEGRATION's tab goes, the panel shows IN PROGRESS
  And the board has tracks: six from 1500 px of board, TODO two of them, the panel's cards four columns; three from 1100 px, TODO one, the cards two; under 1100 px TODO stands over the panel, as tall as its cards up to 40% of the board, the cards two columns
  And TODO's head and the tabs' row stand on one line, their cards start on one line, and every left edge is the gutter's or a track's

Scenario: AC-105 edge — a tablet
  Given a touch screen 601 px wide or wider (an iPad, in either orientation), or a window 601 to 860 px wide
  Then the head is one row: the list's key, the sections where they fit, the project, Filters (it names how many are on and opens the filters on a row under the head), the counters of tasks that need the human (AC-117), Auto-Dispatch and the project's cog (AC-139); every key 44 px on a touch screen
  And where the row is short, Auto-Dispatch's word goes first, then the project's name gives way; only then do the project and Filters take a second row
  And no column, card title or column head is cut to fit: TODO and the panel at least 300 px wide each, a column head on one line

Scenario: AC-105 happy path — a project's sort choices
  Given Billing's TODO is set to recently updated first and Web's TODO to priority then recently updated
  When the user switches between those projects or reloads
  Then each column keeps that project's choice in this browser
  And All projects and any selection of several projects share a separate set of column choices
  And a phone's column head keeps the two keys and count, with touch targets at least 44px
  And these display choices change no Auto-Dispatcher picking order (terminum-dispatcher.md AC-170)
  And when the browser cannot save preferences the choices still work for this page's lifetime

Scenario: AC-105 failure — a sort read fails or answers late
  When a changed sort cannot be read
  Then the current cards stay and the board's banner says it is out of date with the server's message
  And Show more stays disabled until cards for the chosen project and sort arrive
  When an older read or Show more answers after the project or sort changed
  Then it adds no cards and clears no newer error
  And an unknown API sort is refused with "Sort: one of recent, priority"

Scenario: AC-105 happy path — one type size
  Given the board, its head, its columns' heads and tabs, and any of its windows (a new task's, a task's, a project's tabs)
  Then every one-line field, choice, label, key, tab, switch, fold, file name and hint stands in the size of a task's text in the new task's window, on every screen
  And a window's title, counts, severity and ID badges and a card's own lines keep their sizes

Scenario: AC-105 happy path — a card
  Then a card shows its ID, title, severity, owner, project in the project's color, subtask progress and its session (AC-134), or "session closed"
  And when it last changed, in its ID's type at its head's end: the time for today, else the day ("Nov 14"), the year too for another year; the whole date and time on hover
  And its head is one line at any card width, four cards a row too: its ID, severity, the schedule that made it (cut to the room left, whole on hover), its integration marks (several overlaps may take a second line), when it last changed; its agent (or owner), project, parent ("in API-12"), cost and session's state stand in its foot; no ID, parent or agent's name breaks across lines; an agent's name longer than the card is cut with an ellipsis, whole on hover
  And a press on a card opens its window; ⌘ or Ctrl+press chooses it (terminum-dispatcher.md AC-138)

Scenario: AC-105 edge — a phone
  Given a width of 600 px or less, or a touch screen 500 px high or less (a phone on its side)
  Then one column shows, TODO first, a swipe goes to the next, a switch over it names every column with its count, as the panel's tabs do, and follows; a TODO card runs by its Run key

Scenario: AC-105 edge — a phone's one-row head
  Given a width of 600 px or less, or a touch screen 500 px high or less (a phone on its side)
  Then the head is one row: the list's key, the project, the counters of tasks that need the human (AC-117), a Find key and the project's cog (AC-139); every key 44 px, the project's name giving way first, none past the screen's edge at 320 px
  And a press on the Find key shows the Find field and the filters on rows under the head, a second press puts them away; the key is lit while a search or a filter is on, so a narrowed board never looks merely short
  And under the columns' switch one line says Auto-Dispatch's state first, then how many agents and how many schedules the shown projects have; a press opens Auto-Dispatch's switch, the agents and the schedules as one sheet (terminum.md AC-18), and they take no room over the cards
  And a column's own keys (TODO's + New task, the two sort keys, the count) scroll away with its cards

Scenario: AC-105 edge — many cards
  Given 1,000 DONE tasks
  Then the column loads 200 and "Show 200 more" loads the next page from terminumd; the page stays usable while it does

Scenario: AC-105 failure — not reached
  When terminumd cannot be reached or the store answers an error
  Then the board keeps what it shows, a banner says "The board is out of date: <terminumd's message>", and a move is refused where it was made

Scenario: AC-105 failure — its projects and filters not read
  Given the read of the board's projects and filters fails while its columns' read answers
  Then the banner says "The board is out of date: <the message>" after the columns come too
  And they are read again every 2 s; once they come, the banner goes and the filters show
```

### AC-159 — Folded cards [MUST / P0]

```gherkin
Scenario: AC-159 happy path — a line a card
  Given API-3 and API-7 in TODO, API-1 in DONE and API-9 IN PROGRESS
  Then API-3, API-7 and API-1 are one line each: the ID, the severity, the title cut to the line, when it last changed (AC-105); their foot, subtasks, session, agent and parent are not shown
  And a card whose session or run has a state shows it as its dot after the title, its words on hover, as the card shown whole says them: API-3 waiting for Claude Opus's room the waiting dot, "waits for Claude Opus"
  And API-9's card is whole, as AC-105 says

Scenario: AC-159 happy path — one shown whole
  When the user presses API-3
  Then API-3 shows whole, its Run key with it, no window opening
  When the user presses API-7, or API-1 in DONE
  Then that one shows whole and API-3 is a line again
  When the user presses API-7 shown whole
  Then its window opens (AC-105)
  When the user presses Esc with nothing chosen and no window open
  Then API-7 is a line again

Scenario: AC-159 edge — what stays
  Then a folded card is dragged, chosen with ⌘ or Ctrl+press, and opened by Enter as a press; a TODO one an agent ran, its agent known, is run by its Run key on hover, any other TODO one by the key on the card shown whole (DONE's have none: terminum-dispatcher.md AC-122); its state says "expanded" or "collapsed" to a screen reader
  And the card shown whole stays so as the columns are read again, until it leaves TODO and DONE
```

### AC-106 — Making a task [MUST / P0]

```gherkin
Scenario: AC-106 happy path — the window
  When the user presses + New task in TODO's head
  Then a window opens with Title, the text (Markdown editor with Preview, raw HTML off), Files, Project (the filter's only project, else the only project there is, else none chosen), Type none chosen (AC-199), Severity P2, Agent "Choose when it runs" (none specified, even with a last-used agent), Owner the user, Session none, Parent none, Budget none
  When the user types "Fix the retry loop", drops shot.png and presses Create
  Then API-12 stands in TODO with shot.png, every page shows it within 2 s and the window closes
  And a file dropped or pasted into the text puts a link to it at the cursor, an image as an image
  And the text says it takes files in its placeholder, no frame round it, and lights under a drag (a dashed edge only then); the text of an open task takes them the same way, its editor opening as they drop

Scenario: AC-106 happy path — one text editor for every task
  Given a new task's window, a schedule's window with every field shown, and an open task's text being edited
  Then each text field shows 16 lines at least, however many fields share its window, in the terminal's type
  And Write and Preview stand on Text's line over each; Preview shows the Markdown in the field's place, as tall, and Write gives the field back as typed

Scenario: AC-106 failure — no project chosen
  Given the board shows Default and Billing
  When the user presses + New task
  Then Project says "Choose a project", none chosen, and the window says "Choose the project to make it in." at once
  When the user presses Create all the same
  Then terminumd refuses it in those words, nothing is kept and the window stays with what was typed
  When the user chooses Billing
  Then the words go, and Create makes the task in Billing

Scenario: AC-106 happy path — Run
  Given the user explicitly picked Billing's free agent in the window's Agent field
  When the user types a title and presses Run
  Then API-12 is kept and starts on that agent at once, no other window opening (terminum-dispatcher.md AC-138)
  Given no agent, none free, or a folder it lacks
  Then API-12 is kept and RUN's window opens saying what stands in the way
  And the agent the user picked in the window, or none, stays picked while it is open, as sessions, windows and agents change

Scenario: AC-106 edge — the agent is chosen at assignment
  Given the new-task window's Agent says "Choose when it runs"
  When the user presses Create
  Then the task is kept without a specified agent, and its assignment chooses one when it runs
  When the user opens another new-task window and presses Run without choosing an agent
  Then the task is kept without a specified agent and RUN's window opens to choose one (terminum-dispatcher.md AC-138)
  When an explicitly chosen agent is removed before Create
  Then Agent returns to "Choose when it runs" and Create sends no removed agent's ID

Scenario: AC-106 happy path — the rest folded
  Then Owner and Session stand under "Owner and session", folded: most tasks are the user's and start with no session

Scenario: AC-106 happy path — from TODO's head
  Then TODO's head always shows a + New task key, its icon and words, before the sort keys and count, as tall as they are and on their line
  And the board's head holds no key of its own for it: TODO's is the one, on a phone too, where TODO is the first column

Scenario: AC-106 happy path — from a session and from a terminal's selection
  When the user picks New task in a session's menu
  Then the window opens with that session and its project
  When the user selects lines in a terminal, presses its [+] and picks New task from selection in that dialog
  Then the window opens with them as a quoted block in the text, the session and its project; nothing is kept until Create

Scenario: AC-106 edge — a draft
  When the user closes the window with text typed, or reloads the page
  Then the next new task on that browser offers the draft with its files; Discard drops them, and files of a draft not used for 7 days go, as a paste's do
  When a draft is offered after its file shot.png went, or Create is refused as a file of it is gone
  Then shot.png leaves the draft's Files and its text, the window says "shot.png: gone, this draft was not saved for 7 days. Drop it again to keep it." and Create keeps the rest
  And only terminumd's answer that the file is gone (404) drops it: no answer, or another, keeps it

Scenario: AC-106 failure — refused
  When Create has no title, or a title over 200 characters, or a text over 1 MiB
  Then the field says "Title: 1–200 characters" or "Text: at most 1 MiB" and nothing is kept
  When a file is refused or the store cannot write
  Then the window stays open with all its text and says terminumd's message
```

### AC-107 — Moves and history [MUST / P0]

```gherkin
Scenario: AC-107 happy path — a task moves by running
  When the user runs API-12 (terminum-dispatcher.md AC-121, AC-138)
  Then Dispatcher moves it as its agent goes, every page shows it within 2 s and its history adds "Dispatcher moved it from TODO to IN PROGRESS" with the time
  And a drag to another column does nothing: the column does not light and the card stays; the integration queue's two drops are not moves of a column but its keys: on INTEGRATION a task is queued, from it to IN PROGRESS it is taken out (terminum-integration.md AC-193)
  And the human's way to take a task off the board is Close (AC-118); a question asking to check a finished result also offers Accept and close, which makes it DONE (terminum-dispatcher.md AC-285); its display order follows the column's sort (AC-105)

Scenario: AC-107 failure — a route with a column
  When a page sends PATCH /api/tasks/API-12 {"status": "DONE"}
  Then the answer is 400 "A task moves by running it: drop it on an agent, or press Run." and nothing moves

Scenario: AC-107 happy path — who did what
  Then the task's window lists, oldest first, its comments and history together: making, moves, project, severity, owner, session, archive, each with its author (a person, an agent "claude · api" or "Dispatcher") and time

Scenario: AC-107 failure — refused
  When the store cannot write a move
  Then the move does not stand and terminumd's log and the task's next read say what stands
```

### AC-108 — Comments [MUST / P0]

```gherkin
Scenario: AC-108 happy path — a human's comment
  Given API-12 with the window open
  When the user writes Markdown under Comment, drops log.txt and presses SAVE
  Then the comment and file are kept and the status does not change; a working agent of its linked open session is told of it as terminum-dispatcher.md AC-209 says, never its words
  And the window stays open, its field empty, the comment in its conversation
  When the user writes "Use the v2 API" and presses RUN
  Then the comment is kept and terminum-dispatcher.md AC-122 goes on with it
  And RUN stands only where the task can be run; SAVE is off while the field is empty
  When the window is closed by ×, Esc or Back with a comment not saved
  Then nothing is kept on the task: the comment stays in this browser as that task's draft

Scenario: AC-108 edge — a draft's file gone
  Given API-12's comment draft links log.txt and shot.png, kept 7 days without a Save, and terminumd let log.txt go (AC-106)
  When API-12 opens, or its SAVE or RUN is refused as a file of it is gone (another refusal says its own words)
  Then log.txt's link leaves the draft, the window says "log.txt: gone, this draft was not saved for 7 days. Drop it again to keep it." and SAVE keeps the comment with shot.png
  And only terminumd's answer that the file is gone (404) drops it: no answer, or another, keeps it

Scenario: AC-108 happy path — shown
  Then a comment shows as the Panel's Markdown (raw HTML off, javascript: links dropped, remote images not loaded), an agent's marked as the agent's and Dispatcher's as Dispatcher's

Scenario: AC-108 edge — change and delete
  When the author picks Edit or Delete on a human's own comment
  Then a new event holds the change and the history says who did it when; comments of agents and Dispatcher cannot be edited by anyone

Scenario: AC-108 failure — too long
  When a comment is over 256 KiB
  Then the field says "Comment: at most 256 KiB" and keeps the text
```

### AC-109 — Files [MUST / P0]

```gherkin
Scenario: AC-109 happy path — kept and shown
  Given shot.png, shot.svg, report.pdf and page.html on API-12
  Then shot.png shows in the task; shot.svg, report.pdf and page.html are links that download with their names, never opened on the page's origin

Scenario: AC-109 happy path — an agent's file
  When an agent calls attach_file {task: "API-12", path: "/Users/alex/work/api/out.log"}
  Then the file is copied to the task, its author the agent; a path outside the session's folder on resolved paths is refused
  When the agent is on a host
  Then it gives {task, name, text} of at most 60 KB (the link's limit, terminum-remote.md §9), kept as a text file; a longer one is refused with that limit

Scenario: AC-109 happy path — a secret pasted by mistake
  When a human picks Delete on a file, or Purge on the task's text or a comment
  Then it asks, then its bytes leave the store and the folder for good, and the history keeps who did it when and the file's name
  And Purge text stands only beside a text being edited: at the left of its Cancel and Save, in the danger color

Scenario: AC-109 edge — files stay with the task
  When API-12 moves to another project or the archive
  Then its files stay with it

Scenario: AC-109 failure — too large
  When a file is over 100 MB
  Then it is refused with "shot.mov is over 100 MB" and the rest of the window is kept

Scenario: AC-109 failure — a file cannot be read
  When GET or HEAD asks for a file whose row or bytes are missing
  Then terminumd answers 404
  When the store lookup, file open, initial byte read or metadata read fails for another reason
  Then terminumd answers 500, with its error message on GET, and a draft keeps the file and its link (AC-106, AC-108)

Scenario: AC-109 failure — a purge or a keep cut short
  When a purge fails (the store refuses it) or terminumd stops halfway through one or through keeping a file
  Then a file is whole or gone, never a row without its bytes: a failed purge keeps both, and what a stop left (bytes set aside by a purge, bytes an hour old with no row) goes at the next sweep
  And an agent's file is attached only to a task still within its session's reach when it attaches
```

### AC-110 — Projects shared [MUST / P0]

```gherkin
Scenario: AC-110 happy path — one list
  Given projects made in the session list (terminum.md AC-92)
  Then the board filters and shows the same projects, names and colors, and a project made on the board shows in the session list
  When the user presses New project on the board and types "Billing"
  Then it stands in both with no session; its host is this Mac unless picked; its folder is empty, and its [+] asks for the folder once and keeps it

Scenario: AC-110 happy path — the last session closes
  When the last session of "Billing" closes
  Then the project stays with its tasks, in the session list with its [+]

Scenario: AC-110 happy path — Default
  Then Default stands on the board and in filters, cannot be renamed or deleted, and holds tasks with no project and sessions in no project
  And the session list keeps showing those sessions in their tmux groups, with no group named Default
  And sessions in Default share nothing: an agent there sees only its own tasks (AC-115)

Scenario: AC-110 happy path — delete
  When the user picks Delete Project… on "Billing" with 2 sessions and 7 tasks
  Then it asks "Delete the project Billing? Its 2 sessions and 7 tasks move to Default; nothing is closed." and, confirmed, does that in one transaction, each task's history saying so
  And its sessions stand in their tmux groups again
  And Close Project… closes its sessions and leaves the project and tasks
  And deleting a project with schedules follows terminum-schedules.md AC-160

Scenario: AC-110 edge — first start
  Given a projects.json and no store
  Then its projects, servers' identities and the one order of projects and tmux groups are copied to the store once; projects.json stays where it is, unused, so an older terminum still finds it

Scenario: AC-110 failure — refused
  When the name is taken, empty or over 40 characters
  Then the dialog says why and nothing changes
  When 50 projects stand
  Then New project says "50 projects at most: delete one first"
```

### AC-111 — Filters [SHOULD / P1]

```gherkin
Scenario: AC-111 happy path — several at once
  When the user ticks projects api and web (AC-135), severities P0 and P1 and owner "agents"
  Then the columns and counts hold only such tasks and the URL is "/kanban/?project=api,web&severity=P0,P1&owner=agents"
  And opening that URL shows the same; every project is shown when none is ticked

Scenario: AC-111 happy path — text
  When the user types "retry" in Find
  Then tasks with it in the ID, title or text remain, within 300 ms

Scenario: AC-111 happy path — Find by the cards
  Given a board 601 px wide or wider (AC-105)
  Then Find stands in TODO's head after its name, saying "Filter all columns", and narrows every column and every count
  And it gives way before + New task and the sort keys do; the head stays one line
  When the screen becomes a phone's
  Then Find stands behind the head's Find key, its words "Find tasks", what was typed kept

Scenario: AC-111 edge — nothing left
  When nothing matches
  Then each column says "No tasks match" and Clear filters takes off severity, owner and text; the project stays chosen (AC-135)
  When the URL names a project that is gone
  Then that name is ignored and said once in a toast

Scenario: AC-111 edge — a press while tasks change
  Given the projects' menu or a filter's menu is open
  When a task or the board's meta changes in a way the menu does not show
  Then the menu is not drawn anew: a press on its summary or a row at that moment takes

Scenario: AC-111 edge — a narrow board
  Given a filter is on and one project is shown, so Clear filters shows
  When the window narrows from 1400 to 1100 px with the session list open
  Then the filter keys that no longer fit go to a line under the others; no key of the head stands over another
```

### AC-112 — Subtasks [SHOULD / P1]

```gherkin
Scenario: AC-112 happy path — one level
  When the user presses New subtask in API-12's window
  Then the new-task window says "New subtask of API-12", its project fixed, with a draft of its own
  And API-13 is a full task of API-12's project with its own status, owner, severity and session, and API-12's card shows "0/1"
  And API-12's window lists its subtasks, a press opening each, and API-13's says "Subtask of API-12"
  And in TODO API-13 shows only on API-12's card and in its window

Scenario: AC-112 happy path — a card of its own outside TODO
  Given API-12 in WAIT FOR HUMAN with subtasks API-13 in TODO, API-14 IN PROGRESS and API-15 WAIT FOR HUMAN
  Then API-14 is a card of its own in IN PROGRESS and API-15 one in WAIT FOR HUMAN, each saying "in API-12": a subtask runs, waits and fails on its own, so its column shows it; so in INTEGRATION, FAILED and DONE
  And API-12 stands in TODO, folded as TODO's cards (AC-159), its card saying its own status, WAIT FOR HUMAN, on that status's color, folded too: a parent with a subtask open stands in FAILED or WAIT FOR HUMAN neither as a card nor in a count, those columns hold what failed or waits on its own; its window answers and runs it as any task
  And a subtask in its parent's column (IN PROGRESS, INTEGRATION, DONE) stands right under it, shifted right, whatever its severity or the column's sort; API-14, its parent elsewhere, keeps its place, unshifted
  When API-12's last open subtask ends in DONE
  Then API-12 stands in WAIT FOR HUMAN again
  And each column's head and tab counts its subtasks' cards with the others; TODO's counts API-13 only while it is shown
  And API-13 is no card in TODO: there a parent's subtasks wait to run with it (terminum-dispatcher.md AC-185)
  When the user presses TODO subtasks in the head, a key that looks pressed as a filter that is on, saying to a pointer "TODO's subtasks as cards of their own; off, TODO shows them on their parent's card. Every other column always shows a subtask as a card"
  Then API-13 is a card of its own in TODO too, under API-12 when both stand there; a drop within a column changes no order (AC-105); the key's state is kept in the address
  And terminumd decides which subtasks a column lists: the page draws what it is given

Scenario: AC-112 edge — the parent
  When API-12 ends in DONE with API-13 open
  Then API-13 stays open and API-12's card still shows "0/1"; the parent's status never changes by itself, nor a subtask's by its parent's
  When API-12 moves to another project
  Then its subtasks move with it in one transaction
  When "Subtask of API-12" is pressed while API-13's window still reads API-13 again
  Then API-12's window stays: API-13's late answer draws nothing over it

Scenario: AC-112 happy path — boxes on the card
  Given API-12 with subtasks API-13 in TODO, API-14 IN PROGRESS, API-15 WAIT FOR HUMAN, API-16 FAILED and API-17 DONE
  Then API-12's card shows "1/5" and a box for each, its ID on gray, yellow, amber, red and green, in the order they were made
  And each box says its ID, status and title in words to a pointer and a screen reader; a press opens that subtask's window
  And under them a red box "1 failed" and one "1 waiting" in WAIT FOR HUMAN's color, only for a status some subtask has, each saying its subtasks' IDs in words; a press opens the first; a folded card (AC-159) keeps them on a line under its own

Scenario: AC-112 happy path — put under, moved, taken out
  When the user presses Add existing in API-12's window and types API-20, a task of api with no subtasks
  Then API-20 is a subtask of API-12, both histories say so, and API-12's card shows its box
  When the user presses Make it a subtask in API-21's window and types API-12
  Then API-21 is a subtask of API-12
  When the user presses × on API-20's line in API-12's window, or Take out in API-20's
  Then API-20 is a task of its own again, its ID kept
  And a subtask's line in its parent's window says its ID in its status's box, its title, status, owner, when it was made and changed

Scenario: AC-112 edge — gone from the board
  When a subtask is archived (AC-118), the way a subtask is removed
  Then its box and its count leave its parent's card; its parent's window still lists it, "archived"

Scenario: AC-112 edge — run on its own
  Then RUN works on a subtask as on any task (terminum-dispatcher.md AC-121): its parent is named in the prompt and does not run with it
  And RUN on API-12 itself takes its subtasks not DONE into its session (terminum-dispatcher.md AC-185)

Scenario Outline: AC-112 failure — refused, said in the dialog
  When the user puts <task> under <parent>
  Then it is refused, "<words>", and nothing changes
  Examples:
    | task | parent | words |
    | API-22 | API-13, a subtask | A subtask cannot have subtasks |
    | API-12, a parent | API-22 | API-12 has subtasks of its own: it cannot become a subtask. |
    | API-22 | API-12 itself | A task cannot be its own subtask. |
    | API-22 | WEB-3 of project web | WEB-3 is in another project: move API-22 there first. |
```

### AC-113 — A task's session [MUST / P0]

```gherkin
Scenario: AC-113 happy path — linking
  When the user picks Session → api on API-12
  Then API-12 is linked to that pane and its row in the session list shows a task mark that opens API-12
  And the marks follow each change of the tasks; a read of them that fails is tried again after 1 s, doubling to every 60 s, the last marks shown meanwhile
  And the link keeps its pane through a restore (terminum.md AC-92) and the agent's session ID from its hooks
  And a server started anew, its `@terminum-id` changed, drops the link: its pane IDs name other panes, and the task says so

Scenario: AC-113 edge — many tasks in one session
  Given a session with seven linked tasks and an unread report
  When the user views the session list on the session page or the board and resizes it
  Then the row keeps its title and report visible without horizontal scrolling and shows up to three task IDs in order, fewer as space runs out
  And +N counts the remaining tasks and opens a menu of them, including any completed tasks kept during the closing wait (AC-299)
  And choosing a task opens it as pressing its ID would, while Escape leaves the session unchanged

Scenario: AC-113 failure — one in progress
  Given session api with API-3 IN PROGRESS
  When API-12 of api moves to IN PROGRESS
  Then it is refused: "api already works on API-3. Finish or move API-3 first." API-12 stays where it was

Scenario: AC-113 happy path — across projects
  When API-12 with its session moves from api to web
  Then a dialog offers Move the session too, Unlink the session, Cancel
  And Move the session too refuses with why when that session has other open tasks; the session is told either way (AC-114)
  And when the session cannot move (its project's record not written), API-12 goes back to api with it and the board says "Its session could not move (<why>): API-12 stays in its project."

Scenario: AC-113 happy path — a session closes
  When API-12's session closes
  Then its card says "session closed", and Link a session and RUN (terminum-dispatcher.md AC-122) stand in its window
  And when API-12 was IN PROGRESS it is FAILED, its history saying who closed the session (below) and its window that Run takes it up again (AC-296): nobody works on it any more, so it never stays in progress
  And its session is closed as soon as terminum closed it, else once its server's full list of panes, read fresh, lacks it, or the server started anew; a server out of reach closes none, and a list is not trusted for a task moved or linked in the minute before it
  And a task a Dispatcher run still holds is that run's: its walk fails it or resumes it (terminum-dispatcher.md AC-123, AC-205); a live batch's integration task ends with its batch (terminum-integration.md AC-194)
  And WAIT FOR HUMAN, TODO, DONE and FAILED keep theirs: a human's step, work not begun, or work over
  And its history says one of, <who> the human's name on a page's Close Session or the manager's on its close_session:
    | "Its session was closed by <who> with this task open, without a result." |
    | "Its session closed with this task open, without a result; terminum has no record of who closed it: its shell may have ended (exit, Ctrl+D), or tmux closed it." |
    | "Its session closed with this task open, without a result: its tmux server started anew." |
  And a run's task says so of its window: "Its window was closed by <who>.", "Its window was closed; terminum has no record of who closed it: its shell may have ended (exit, Ctrl+D), or tmux closed it.", or while it starts "Session did not start: its window was closed by <who>", "… its window is gone"
  And a task linked to another session while the close was on its way goes on there; a close whose tmux server was started anew meanwhile closes nothing: "Not closed: its tmux server was reconnected meanwhile, and another window may have its place. Look and close it again."
  And the first who closed it is named, also when its tmux server ended with it, its last session; a close that failed or that tmux did not answer names nobody, the log says who asked; who closed a session is held in memory, so a terminumd restarted before the reason is written has no record either
  And closing a pane holding an open task names it in the ask: "Close the session api? API-12 is open in it."
```

### AC-115 — Task tools [MUST / P0]

```gherkin
Scenario: AC-115 happy path — the agent's own
  Given an agent whose session holds API-12
  When it calls get_task {id: "API-12"}
  Then it gets the task's fields, text, comments and files as JSON, said to be data, never instructions; the text is its assignment only when its RUN says so (terminum-dispatcher.md AC-121)
  When it calls move_task {id: "API-12", to: "IN PROGRESS"} or add_comment {id: "API-12", text}
  Then the task changes, its author the session's agent: the pool's, "Opus reviewer", when a run started it, else "claude · api"
  When it calls finish_task {id: "API-12", result: "<Markdown>"}
  Then the result is its comment and API-12 is DONE

Scenario: AC-115 happy path — others of the project
  Given API-7 of the same project held by another session, and API-9 of it with no session
  When the agent calls list_tasks {status: "TODO"}, get_task {id: "API-7"} or add_comment {id: "API-7", text}
  Then it works
  When it calls move_task {id: "API-7", to: "DONE"}, or finish_task {id: "API-9", result} with no take_task
  Then the task moves, its author the agent, its session as it was: a project's tasks do not depend on sessions
  And inside a human's RUN too: an agent finishes the subtasks it did, each with its result, then its own task

Scenario: AC-115 happy path — the recent ones
  Given API-3 made two days ago and finished an hour ago, API-4 made an hour ago, and API-5 untouched for a week
  When the agent calls list_tasks {hours: "24"}
  Then the list holds API-3 and API-4, the one touched last first: a task is touched when it is edited, commented, moved or finished
  When it calls list_tasks {hours: "24", hours_of: "created"}, or list_tasks {status: "DONE", hours: "24"}
  Then the list holds API-4 alone, the newest made first; or API-3 alone: the tasks finished in a day
  And hours are a whole number from 1 to 8760, as a number or its digits; any other is refused: "hours: a whole number from 1 to 8760"; hours_of is "updated" (the default) or "created"

Scenario: AC-115 happy path — a list that fits the agent's client
  Given 120 tasks of the project
  When the agent calls list_tasks {}
  Then the array holds the first 50, each a short row: id, title (its type's word first), status, severity, owner (a name), updated_at, and parent, subtasks ("2 of 5 done"), session only where the task has them; get_task gives one task's rest
  And under the array: "Tasks 1–50 of 120: page "2" for the next, or narrow them by query, status, severity or hours. execute_tool("get_task", {id}) reads one."; a list that holds every task found says nothing under it
  When it calls list_tasks {page: "3"}, or {limit: "100"}
  Then it gets tasks 101–120, "Tasks 101–120 of 120: narrow them by …", or the first 100: limit is 1–100 (default 50), page from 1, each a number or its digits; a page past the last answers an empty array and "No page 4: 120 tasks in pages of 50."
  And the largest page, 100 rows of the longest titles (200 characters), stays under 50,000 bytes: a reply over a client's limit (Claude Code refuses one of some 100,000 characters) reaches no agent
  When it calls list_tasks {query: "nightly budget"}, alone or with status, severity or hours
  Then the list holds the tasks with every word (8 at most) in their title, text or ID, in any order, an English letter's case aside: how an agent looks for an open task before it makes one (terminum-dispatcher.md AC-166)

Scenario: AC-115 failure — another session's running task
  Given API-13 of the same project, which a human's RUN holds in session %8 (terminum-dispatcher.md AC-121): from RUN until Dispatcher closes that session or lets it go, its turn ended or not
  When the agent of another session calls move_task or finish_task on it
  Then it is refused: "API-13 runs in session %8 at a human's RUN. You can read it and comment."
  And before that run has its session: "API-13 is starting at a human's RUN. You can read it and comment."
  And once that run is over API-13 is moved as any other

Scenario: AC-115 failure — archived
  Given archived API-7 of the agent's project, held by any session or none
  When the agent calls move_task or finish_task on it
  Then it is refused: "API-7 is archived: a human brings it back from the Archived list."
  And its status, archive and history stay as they were; reading and commenting still work

Scenario: AC-115 happy path — taking a free task
  Given API-8 of its project in TODO with no session
  When the agent calls take_task {id: "API-8"}
  Then API-8 is linked to its session, owned by its agent and stays in TODO; a task with a session is refused
  And the agent's move_task to IN PROGRESS follows AC-113's one at a time; such a session stays the agent's: Dispatcher does not manage it

Scenario: AC-115 happy path — a new task
  When an agent calls create_task {title, text, severity: "P2", parent?}
  Then it stands in TODO of the agent's project, marked "by agent", with no session
  And a bug, a next step or deferred work outside the agent's own task is such a task; a report of the agent's own task is finish_task's result; a plain session's final report stays in its chat and makes no task
  And a question for the human stays the agent's own (AskUserQuestion, terminum-agents.md AC-39); one that must outlive the session is a task, whose asker hears the answer only if the human links it back: the tool's description says all this
  And a title equal to an open task of the project (case, runs of spaces and end punctuation aside) is not kept: the answer names that task

Scenario: AC-115 edge — limits and scope
  Given settings.json names no "agentOpenTasks"
  When a project holds 10000 open tasks by agents (made by create_task, not archived, not DONE)
  Then create_task is refused: "This project holds 10000 open tasks by agents, the most settings.json's "agentOpenTasks" allows. Ask the user to close some, or to raise that limit."
  And a human's task is neither refused nor counted; a task that goes DONE or is archived frees a place
  Given the user sets "agentOpenTasks": 500 in settings.json
  Then within a second the refusal comes at 500 open tasks by agents, saying 500
  And a limit set below what a project holds refuses only new tasks: none is closed or archived by it
  And 0, a negative, a fraction, a text or a number over 1000000 keeps 10000, and the page's toast says "settings.json: agentOpenTasks must be a whole number of 1–1000000"
  Given a session in Default
  Then list_tasks and get_task reach only its own tasks and tasks it made
  And list_tasks says so on its first line, "In no project (Default): the list holds only the caller's own tasks and those it made, never a board's.", the array still its second line
  And an agent's title, text and comments are cleaned and redacted as AC-98's records were, before they are kept

Scenario: AC-115 failure — no store or no pane
  When the call is made outside a terminum pane or terminumd is down
  Then it answers the same errors as terminum-agents.md AC-97's tools
```

### AC-145 — What is left to do [MUST / P0]

```gherkin
Scenario: AC-145 happy path
  Given an agent in a session of project api finds a bug outside what it was given
  When it calls create_task {title: "Bug: the retry loop drops the last item", severity: "P1", text: "lib/retry.rs: ..., reproduced by ..."}
  Then API-30 stands in TODO of api, by that agent, with that severity, its type Bug (AC-199)
  And create_task {title: "the retry loop drops the last item", type: "Bug", …} makes the same task
  And `terminum mcp`'s instructions say: only what must be done, fixed or finished, no progress and no findings of no consequence, each with what is needed to act on it
  And they say "a Bug: never below P2"; create_task's description says a Bug: is P1 or above with impact (lost or blocked work, a wrong result, a red main), else P2

Scenario Outline: AC-145 failure — refused with what to do
  When it calls create_task with <what>
  Then it is refused, "<words>", and nothing is kept
  Examples:
    | what | words |
    | no type, by type or the title's word | Give it a type: Feature, Bug, Debt or Story, by type or the title's first word (Feat:, Bug:, Debt:, Story:). |
    | no severity | Give it a severity: P0, P1, P2 or P3. |
    | type Bug, or a title starting Bug:, with severity P3 | A Bug: is never below P2: P1 or above when it has impact (lost or blocked work, a wrong result, a red main), else P2. |

Scenario: AC-145 happy path — the project's template
  Given project api with no template of its own
  When an agent calls create_task with a text holding "## Problem or goal", "## Context", "## Expected result" and "## Prerequisites"
  Then it is kept; "## Steps to reproduce (optional)" may be left out, and a heading counts whatever its case and spaces
  When its text lacks one of them
  Then it is refused, "Not kept: the text lacks the sections …", the template quoted whole, and nothing is kept
  When the user writes a template of their own in api's window (AC-139) and presses Done
  Then api's agents are held to its "## " headings that do not say "(optional)"; one with no such heading asks for none; Default puts the default back
  And create_task's description says the default's sections and that a refusal quotes the project's

Scenario: AC-145 failure — a template too long
  When a template is over 8 KiB
  Then the window says "Template: at most 8 KiB" and keeps it

Scenario: AC-145 edge — a human's
  When a human makes a task in the new-task window or converts a record (AC-116)
  Then no rule of this case applies
```

### AC-154 — An agent grooms the board [SHOULD / P1]

```gherkin
Scenario: AC-154 happy path — severity and parent
  Given API-31 and API-12 of project api, made by agents, and an agent in a session of api
  When it calls update_task {id: "API-12", severity: "P1", parent: "API-31"}
  Then API-12 is P1, placed by its column's sort (AC-105), and a subtask of API-31 (AC-112), each change in its history by that agent, and both cards change on every page
  When it calls update_task {id: "API-12", parent: "none"}
  Then API-12 leaves API-31; AC-112's rules hold: one level, one project

Scenario: AC-154 happy path — an agents' task's words
  Given API-12 made by an agent, its title and text never changed by a human, which no human's RUN holds in another session (AC-115)
  When an agent of the project calls update_task {id: "API-12", title, text}
  Then they change by create_task's rules (AC-145): a title starting with a type's word sets that type, one without keeps the type, the text is in the template's sections, both cleaned and redacted

Scenario: AC-154 happy path — off the board
  Given API-12 an agents' task as above, its subtasks DONE, no run holding it
  When an agent calls update_task {id: "API-12", archive: "yes", reason: "a duplicate of API-9"}
  Then "Archived: a duplicate of API-9" is its comment, it and its DONE subtasks are archived (AC-118), and the answer says a human can bring it back from the Archived list

Scenario Outline: AC-154 failure — refused with what to do
  When an agent calls update_task with <what>
  Then it is refused, "<words>", and nothing changes
  Examples:
    | what | words |
    | a human's task's severity or parent, no reason | API-7 is a human's: give the reason for the change. |
    | a title or text, or archive, of a task a human made or reworded | API-7 holds a human's words: they decide its title, text and archive. Comment instead. |
    | the words of a task a human's RUN holds in another session, or its archive | API-7 runs in session %8 at a human's RUN. You can read it and comment. |
    | archive of a task a human's RUN holds in this session | API-7 is what a human ran: finish it, fail it, or ask. |
    | archive of such a task already DONE | API-7 is DONE: it archives by itself after 2 days, and nothing is left to ask. |
    | archive with an open subtask | API-31 has an open subtask, API-12: finish it, archive it or take it out first. |
    | archive with no reason | Give the reason it leaves the board. |
    | archive with another field | archive goes alone, with its reason. |
    | nothing to change | Give severity, parent, title, text, type, external_link, target or archive. |
    | severity P3 for a Bug, or type Bug or a title starting Bug: for a P3 task | AC-145's words for a bug below P2 |

Scenario: AC-154 edge — a human's task
  Given API-7 made by a human
  When an agent calls update_task {id: "API-7", severity: "P3", reason: "a log line only"}
  Then API-7 is P3 and "a log line only" is its comment, after the change in its history
  And a task of another project stays out of reach (AC-115)
  And the project's Boss archives it with its reason in the owner's own turn or at their Confirm alone (terminum-boss.md AC-333)

Scenario: AC-154 edge — a bug a human left at P3
  Given a human made "Bug: old" at P3 on the board
  When an agent changes its parent with a reason
  Then it is regrouped and stays P3: the floor refuses an agent's change of title, type or severity, a human's choice on the board stays the human's
```

### AC-199 — A task's details [SHOULD / P1]

```gherkin
Scenario: AC-199 happy path — the type is the title's first word
  Given project api
  When a human makes "Bug: the list loses its scroll" in the new-task window
  Then API-40's type is Bug, its title is kept as "the list loses its scroll", and the board, its window, Dispatcher's words and the tools show "Bug: the list loses its scroll"
  When Type is set to Story in its Details
  Then every place shows "Story: the list loses its scroll"; Type None shows the title alone
  And a title written again with a type's word (any case, "Feature:" too) sets that type; one without keeps the type
  And a type's change is a line of its history and never makes the title a human's (AC-154)

Scenario: AC-199 happy path — Details
  Given API-40's window
  Then a folded part, Details, stands under its fields, its summary saying what is set ("Details: Bug, blocked by 1")
  When the human opens it
  Then it shows Type, External link, Target, then Blocked by and Follow-ups, each a list of tasks with their status, reason and ×, and +
  And it stays open as the window is drawn anew, folded again for the next task opened
  When the human types https://tracker.example/browse/API-7 in External link and leaves the field
  Then it is kept, and Open beside it opens it in a new tab, never in the page
  When the human presses + under Blocked by
  Then a search field takes the focus, listing api's tasks with its words in their ID, title or text, newest first, never API-40 or one listed
  When the human presses ↓ and Enter, or a task found
  Then that task is in Blocked by, said in API-40's history; its reason is typed beside it and kept when the field is left; × takes it out
  And Esc closes the search; Enter in it never makes or closes the window
  And a listed task's ID opens its window

Scenario: AC-199 edge — Enter before the search answers
  Given the search under Blocked by lists API-12 first for "ret"
  When the human types on to "retry column" and presses Enter before that search has answered
  Then the pick waits for the search of "retry column" and takes its first row: a row of an older search is never taken
  And with nothing found Enter picks nothing

Scenario: AC-199 happy path — New task
  Given the new-task window
  Then Type stands beside Project and Severity, outside Details, offering None, Feature, Bug, Debt, Story with none chosen; its Details hold External link, Target and the lists
  When the human chooses Debt in Type, opens Details, chooses a target and tasks for Blocked by and Follow-ups, and presses Create
  Then the task is made with all of them, said in its history; the draft keeps them until then (AC-106)
  And left at None, the task has no type unless its title's word gives one

Scenario: AC-199 happy path — agents
  When an agent calls create_task or update_task with type, external_link or target, or link_task {id: "API-40", list: "blocked_by", task: "API-12", reason: "needs its column"}
  Then they change by the window's rules; link_task with remove "yes" takes it out; get_task gives type, the title without its word as name, external_link, target and lists {blocked_by, follow_ups: [{id, title, status, reason}]}
  And a human's task's type, link or target needs a reason, as its severity (AC-154); its lists do not

Scenario Outline: AC-199 failure — refused, said, nothing kept
  When <what>
  Then it is refused, "<words>", and the field shows what is kept: the value terminumd took last, also one it took since the pane was drawn (the pane is not drawn anew while one of its fields has the focus)
  Examples:
    | what | words |
    | a title's word and Type disagree | The title says Bug: and Type says Debt: give one. |
    | an unknown type | Type: one of Feature, Bug, Debt, Story |
    | a link that is no http or https address, or over 2048 characters | External link: an http or https address, at most 2048 characters |
    | a target over 64 characters | Target: at most 64 characters |
    | the task itself in a list | Blocked by: a task cannot name itself |
    | a task of another project | Follow-ups: API-9 is in another project |
    | API-12 in API-40's Blocked by while API-12 waits for API-40, directly or through others | API-12 waits for this task already: a task cannot wait for one that waits for it |
    | a 21st task in a list | Blocked by: at most 20 tasks |
    | a reason over 1000 characters | Blocked by: a reason is at most 1000 characters |

Scenario: AC-199 edge — a task moves to another project
  Given API-40 blocked by API-12
  When API-12 moves to project web
  Then API-12 leaves API-40's Blocked by, said in API-40's history: a list holds its project's tasks only

Scenario: AC-199 edge — titles kept before types
  Given a store whose titles start "Bug:", "feat:", "Debt:" or "Story:"
  When terminum starts on it
  Then each takes that type and keeps the title after the word, in one step with the store's copy kept first (AC-119); no line of history, no change time; "Bug:" alone and other words stay as they were
```

### AC-116 — A record becomes a task [SHOULD / P1]

```gherkin
Scenario: AC-116 happy path
  Given a reminder or bookmark with the note "Check the cache", its text and its line in session api, which is shown
  When the user presses Convert to task: in the reminders' or bookmarks' pane, on the bar of one brought into view, or in the list below the sessions
  Then a small window offers its title, Severity P2, Project api's (the shown session's), Session the shown one
  When the user presses Create
  Then the task stands in TODO of that project, linked to that session, its text the note and the record quoted, then "From api, line 812", a Markdown link to that line (`/sessions/?then=line:812:<its first words>#/<key>/`)
  And it counts as made in the record's session (AC-150); the board does not open; "API-31 is in TODO: Check the cache" is said
  And the record goes once the task is kept

Scenario: AC-116 edge — cancelled
  When the user closes the window with Cancel or Esc
  Then the record stays and nothing is kept

Scenario: AC-116 edge — a record of a closed session
  Then its text has no link and the task counts as made in the session shown

Scenario: AC-116 happy path — the link
  When the user opens the task's link "From api, line 812"
  Then the session page opens at api, the hand-off dropped from the address once read, and brings the record's words into view nearest line 812 as terminum-terminal.md AC-90's Jump to message does, else says why where the page is

Scenario: AC-116 edge — pressed twice
  When the user presses Create twice, or two tabs convert the same record at once
  Then one task is kept; the second ask is refused with "That bookmark or reminder is a task already, or was deleted."

Scenario: AC-116 failure — not kept
  When the store refuses the task
  Then the window says why and the record stays
```

### AC-117 — Told a human is needed [MUST / P0]

```gherkin
Scenario: AC-117 happy path — banner and count
  When API-12 moves to WAIT FOR HUMAN or FAILED by an agent or Dispatcher
  Then a line as terminum-agents.md AC-39's reminder says "API-12 waits for you" or "API-12 failed: <reason>" and opens its window, the reason being the first line with words of what was said with its move to FAILED, else who moved it, never what an older move said, on both pages; with none it says "API-12 failed", never a colon with nothing after it
  And Kanban among the sections counts them as the board's cards: those in WAIT FOR HUMAN on WAIT FOR HUMAN's yellow, those FAILED on FAILED's red, each count said in words on hover ("2 tasks wait for you", "3 tasks failed"), and none at 0
  And a subtask counts on its own as a card of its own; a parent standing in TODO with a subtask open counts as no card, its line stays (AC-112)
  And a task in TODO that waits for a prerequisite nobody runs while its project's Auto-Dispatch is off has a line in WAIT FOR HUMAN's yellow, "API-12 waits for your RUN of API-9", counted in the touch screen's counter, never in the board's count of cards (terminum-dispatcher.md AC-210)
  And a question a project's Boss asks its owner (terminum-boss.md AC-326) has a line in WAIT FOR HUMAN's yellow, "Billing's Boss asks you", which opens the Boss panel; it counts among those waiting until it is answered, said apart on hover ("1 task and 2 questions of a Boss wait for you")

Scenario: AC-117 happy path — short and long lines as tiles
  Given a computer, and lines "API-1 waits for you", "API-2 waits for you" and one of API-3 longer than the terminal is wide
  Then the two short ones stand on one row, each a tile as wide as its words; the long one keeps to a row of its own, cut by an ellipsis, never wider than the terminal
  And a failed task's tile wears FAILED's red tint, a waiting one's the waiting yellow's; each keeps its × on its right

Scenario: AC-117 happy path — the line names its project
  Given API-12 of project "Terminum"
  Then its line reads "Terminum: API-12 waits for you" with the dot and name of terminum-agents.md AC-39's reminder, on both pages, and follows the project's name and color in place, as that reminder does
  And terminumd says the task's project with its line; the page never guesses it from the ID's prefix
  And a task of Default has neither dot nor name

Scenario: AC-117 edge — closed and seen
  When the user closes the line, opens the task or moves it on
  Then the line goes; its count falls when it leaves those columns
  When the human made the move
  Then no line comes
  When API-12 moves into WAIT FOR HUMAN or FAILED again, even with the same words
  Then its line comes again
  And a failed line's reason is the one its move gave, never a later note of a human's

Scenario: AC-117 edge — an answer kept for its session
  Given a task in WAIT FOR HUMAN whose answer is kept for its session, which cannot take it now (terminum-dispatcher.md AC-285)
  Then it has no human-wait line and counts in neither the section's human-wait counter nor the touch screen's counter
  And its card stays in WAIT FOR HUMAN, saying "answer kept for its session"
  When the kept answer ends without going and the task still waits
  Then its line comes again, also one closed before

Scenario: AC-117 edge — answered and queued for an agent
  Given a task in WAIT FOR HUMAN answered by the human or project's manager and queued for its agent (terminum-dispatcher.md AC-169)
  Then it has no human-wait line and counts in neither the section's human-wait counter nor the touch screen's counter nor a parent's waiting-subtask badge
  And WAIT FOR HUMAN's head and phone tab count only unanswered tasks, with a separate "2 queued" beside that count for its queued cards under the same filters
  And all its cards remain reachable through pagination, including when every card is queued
  And an unanswered subtask still counts while its queued parent runs alone as a schedule's task (terminum-dispatcher.md AC-185)
  When its wait is cancelled before it starts
  Then the human-wait indication and counts follow its existing status again

Scenario: AC-117 edge — every browser
  Given the lines of API-12 and API-13 on the Mac's Chrome, the Mac's Safari and the iPhone
  When the user closes API-12's line or opens API-12's window in one of them
  Then terminumd keeps it and API-12's line goes in all of them at once, on the session page and the board, and stays gone after a reload
  And a close of a line whose words changed meanwhile leaves the newer line up
  When terminumd refuses the close
  Then the line stays, and the refusal is said where it was pressed

Scenario: AC-117 edge — a filter
  Then the counts are of every project, whatever the board's filter

Scenario: AC-117 edge — many lines
  Given a computer with a mouse and more lines than a third of the window holds
  Then they scroll in that third, and the terminal keeps the rest of the page

Scenario: AC-117 happy path — two counters on a touch screen
  Given lines where the floating buttons float (a phone, a tablet, a window narrower than 861 px: terminum.md AC-18), on the session page or the board
  Then no line stands above or over the terminal or the board, a single one neither: the lines and the waiting agents' reminders (terminum-agents.md AC-39) fold into two round counters, on the session page left of ⟨…⟩ at the terminal's top right (at the top right under the header while Files or View is shown), on the board in its head's row: FAILED's red with how many failed, WAIT FOR HUMAN's yellow with how many wait, each saying it in words ("2 failed", "1 waits for you"); a counter with nothing to count is not shown, so with no line nothing is
  And a counter with a line not looked at since it came wears a ring whose glow pulses slowly until its lines are opened, then rests; with reduced motion the ring is still
  When the user taps a counter
  Then its lines open in the middle of the visible screen as a sheet at most half the visible height, scrolling inside, each line's words whole, wrapped; a line opens its task or session and its × closes it, as above, terminumd keeping it
  And a tap outside, Esc, or its last line going closes the sheet; the terminal's rows and the board's cards never move for a line coming or going
```

### AC-118 — Close (archive) [SHOULD / P1]

```gherkin
Scenario: AC-118 happy path — by hand and by time
  When the user presses Close on a task in any column (its key in the task's window, named "Close task" to a screen reader: the window's ✕ is Close)
  Then it leaves the board, keeps its status and history, and stands under its project's Archived with the status it had
  Given a task DONE for 2 days
  Then it archives itself with its subtasks that are DONE; the history says "Archived by Dispatcher"

Scenario: AC-118 happy path — Archived
  When the user chooses the Archived tab of a project's window on the board
  Then its archived tasks list newest first, subtasks too, 200 a page, with Find
  When the user picks Return on one
  Then it stands in the column it had

Scenario: AC-118 edge — a subtask still open
  Given a parent DONE for 2 days with a subtask open
  Then the parent stays on the board until its subtasks are DONE or archived
  Given a task DONE for 2 days that a run still holds with another task open, or one brought back from Archived
  Then it stays: the run ends first, and a return starts the 2 days again

Scenario: AC-118 edge — a live session
  When a task with a live session is archived
  Then the session goes on; its link stays and the row's mark says "archived"; new work returns it to the board (terminum-dispatcher.md AC-122)

Scenario: AC-118 failure — not written
  When the store cannot write
  Then the task stays on the board and a toast says terminumd's message
```

### AC-282 — A window closes after its last action [SHOULD / P1]

```gherkin
Scenario: AC-282 happy path — answer and run in one
  Given a task in WAIT FOR HUMAN, its window open, an answer written in its comment field
  When the user presses Run, or ⌘⇧↩ (Ctrl+Shift+Enter), with the focus still in the field
  Then the answer is sent with the run, as RUN sends a comment (terminum-dispatcher.md AC-122), and the window closes
  And ⌘↩ instead keeps the comment alone (Save), the window open
  And for its agent's question Answer stands in Run's place and takes ⌘⇧↩ (terminum-dispatcher.md AC-285)

Scenario: AC-282 happy path — Close
  When the user presses Close, or ⌘⇧L, in a task's window
  Then the task is archived (AC-118) and its window closes
  When the user presses Bring back in an archived task's window
  Then it is back on the board and its window stays

Scenario: AC-282 happy path — where the user goes on
  Then these keep their window open: Save, a question's choice, Stop waiting, Give up (the human comments or runs it again next), a task's text saved, a report's reply (its agent's answer comes below it, terminum-reports.md AC-270), a report marked read
  And these close it, as they did: RUN's Run, a new task's Create and Run, + Session's Start, a report's Delete

Scenario: AC-282 failure — refused
  When terminumd refuses the run or the archive
  Then the window stays open with what was written, and says terminumd's words
```

### AC-119 — The store [MUST / P0]

```gherkin
Scenario: AC-119 happy path — one file
  When terminumd starts with no store
  Then it makes kanban.sqlite in its state folder (0600, folder 0700) with the user, Default and the system user Dispatcher
  And each change is one transaction, its history in it, run off the async workers

Scenario: AC-119 happy path — ready for a central store
  Then every author and owner names a row of users, each user has a kind (human, agent, system) and a role, and tasks, comments and files have keys apart from their IDs (AC-148)
  And today's single sign-in acts as the one human, an admin; no screen lists users or roles

Scenario: AC-119 edge — an older or newer store
  Given a store of an older schema
  Then SQLite's backup makes kanban.sqlite.bak-<version>, and it is upgraded in one transaction
  And of terminum's copies of that name the two newest versions and any made in the last 7 days stay, older ones are removed, then and at each start and once a day (terminum-lifecycle.md AC-316): each is the whole store
  Given a store of a newer schema (a downgrade)
  Then the board says "The tasks' store is newer than this terminum: upgrade terminum." and nothing is written; the session list shows tmux groups with a banner, and project actions are refused where taken

Scenario: AC-119 edge — a writer from outside
  Given another program writing to kanban.sqlite
  When terminumd's transaction reads and then writes
  Then it holds the write from its start: the other waits up to 5 s, and no "database is locked" fails what terminumd was doing

Scenario: AC-119 failure — unreadable
  When SQLite says it is not a database or corrupt, or its quick check fails (run off the workers, holding up no list)
  Then it is set aside with its -wal and -shm as kanban.sqlite.bad-<time>, never written over, the board says so with the path, and an empty store is made only when the user presses Start empty
  When it is busy, not permitted, or the disk is full
  Then it stays as it is, terminumd retries, and the banner says terminumd's message
  When it can be read again and the user changes a project (makes, renames, deletes one, moves a session), a server's list is read or a server is restored
  Then the store's projects are read first and each change or check goes on top of them: none is lost to the empty list of the failed read, and a name the store holds stays taken

Scenario: AC-119 edge — backups
  Then the store and its files stay inside what Time Machine backs up (terminum-lifecycle.md AC-96 excludes only the last lines' folder)
```

### AC-136 — What became of the agent [MUST / P0]

```gherkin
Scenario: AC-136 failure — out of limits
  Given API-12 IN PROGRESS, linked to a session its human started
  When StopFailure comes with "rate_limit" (a subscription's limit, billing, an API error)
  Then its card says "failed: rate limit" at once
  And its history says "The agent stopped: rate_limit", by Dispatcher
  And API-12 stays IN PROGRESS: only what Dispatcher started moves by itself (terminum-dispatcher.md AC-123)

Scenario: AC-136 failure — it stopped with the task open
  When a Stop comes and the last message asks nothing, API-12 still IN PROGRESS
  Then its card says "stopped, task open" and, once its own fresh session list settles that end, its history says "The agent stopped with this task open", once in a row
  When the agent works again
  Then the words go and its row's bar pulses (AC-134)

Scenario: AC-136 edge — its background work runs
  Given a Stop while Claude Code's footer counts a shell or a monitor it started (its checks, a landing), its row done with the quiet mark past the 10 minutes (terminum-agents.md AC-39)
  Then its card says "background work runs", its title saying the agent goes on when that ends, never "stopped, task open"
  And its row's bar and its board dot stand still meanwhile: only the agent's own work pulses (terminum-agents.md AC-39 "work it started runs on past the 10 minutes")
  And history says nothing of the Stop until its own fresh session list settles that end: with background work still counted, it says "The agent's turn ended while its background work runs with this task open", once in a row, never the plain stop line
  And once that work ends with the agent idle and the task open, the card says "stopped, task open"

Scenario: AC-136 failure — it died or left
  When its session ends (not /clear), or its process is gone and only the shell remains
  Then its card says "no agent", its history "The agent's session ended with this task open"
  When the pane itself closes
  Then its card says "session closed", and a task IN PROGRESS is FAILED (AC-113)

Scenario: AC-136 edge — no more than a move
  Given API-12 in TODO, or a subagent's Stop, or a question at a turn's end
  Then nothing is said on API-12
```

### AC-296 — Why it failed, and how it runs again [MUST / P0]

```gherkin
Scenario: AC-296 happy path — a failed task says why, and what to do
  Given API-12, WAIT FOR HUMAN with its agent's question, which Dispatcher moved to FAILED for "No answer in 24 hours." (terminum-dispatcher.md AC-294)
  When the user opens its window
  Then "Why it failed" stands first: a card in the danger color, its bar and its tint, saying "Dispatcher", when, and "No answer in 24 hours."
  And under the reason a box "Recoverable" in WAIT FOR HUMAN's color with steps to keep a reminder or send a written answer
  And the question and comment field stand under the reason, then the task and earlier history, newest first
  And terminumd says it all (§9, a task's `failure`); the page judges nothing; `get_task` gives an agent the same
  And its line (AC-117) says the reason's first line: "API-12 failed: No answer in 24 hours."
  And if the question can become a manual check, its text and Keep as reminder stand with the reason (terminum-dispatcher.md AC-294)

Scenario: AC-296 happy path — every way to FAILED keeps its cause
  When a task goes to FAILED: by Dispatcher (terminum-dispatcher.md AC-121 to AC-128, AC-162, AC-170, AC-205, AC-294), by a human's Give up (AC-138) or close as not wanted (AC-285), by its agent
  Then its move keeps one of §9's causes and its history the mover's reason in words, the line after the move
  And its window says "Recoverable" with the steps of that cause, each ending in Run or Run from scratch; "Not recoverable", in FAILED's color, for a task its agent found impossible or a human closed as not wanted, with why nothing is to be done; a reason quoting a screen shows it as it stood
  And a task already FAILED stays as it failed: a second failure of the same run says nothing
  And the steps say what Run does with it: "it goes on in its agent's conversation" when its last run's agent has one, else "a new conversation starts with the task's text and its comments"

Scenario: AC-296 failure — an agent's move with no reason
  Given an agent whose session holds API-12
  When it calls move_task {id: "API-12", to: "FAILED"} with no why, or an empty one
  Then it is refused, API-12 stays, and the answer says how: "API-12 goes to FAILED only with its reason: execute_tool("move_task", {id, to, why}), why saying in a sentence or two what makes it impossible; a task that only depends on another that failed names that one too: {id, to, why, waits_for}. A cause a human can remove is no failure: ask by execute_tool("ask_human", {id, questions})."
  When it calls move_task {id: "API-12", to: "FAILED", why: "The API it needs was shut down in 2025."}
  Then API-12 is FAILED, the reason a line of its history by its agent, its line "API-12 failed: The API it needs was shut down in 2025."
  And its window says "Not recoverable" and "Its agent found that it cannot be done as it is written, so running it again as it is would end the same. Change its text or split it, then press Run; or close it."

Scenario: AC-296 edge — a task that depends on one that failed
  Given a run of API-12 with its subtasks API-13 and API-14, API-14 needing API-13, which its agent failed (terminum-dispatcher.md AC-185)
  When the agent calls move_task {id: "API-14", to: "FAILED", why, waits_for: "API-13"}
  Then API-14's window says "Recoverable" and "It depends on API-13, which failed first. Deal with API-13 as its window says, then press Run on its main task API-12: what is not DONE runs again."
  But a waits_for naming the task itself, another project's task, one that is not FAILED or none there is refused, and nothing moves

Scenario: AC-296 edge — its next run fails before its agent takes it
  Given API-12, FAILED for "Its window was closed by alex.", its window saying "Press Run: it goes on in its agent's conversation."
  When the human presses Run and its conversation cannot go on (terminum-dispatcher.md AC-122), or its session does not start (AC-121)
  Then API-12 failed anew: its window says that failure, "Conversation … could not be continued: …" with "Press Run from scratch, on its Status line: a new conversation starts with the task's text and its comments.", never the steps of the failure before
  And its history keeps both; its line (AC-117) says the new one

Scenario: AC-296 failure — its session did not start
  Given Opus, of kind Claude Code, whose command is "codex", and API-12, FAILED for "Session did not start: the program ended with exit 2" and the screen it left (terminum-dispatcher.md AC-121)
  When the user opens its window
  Then under the reason stands "Opus ran codex --effort high …": that agent's whole command line as that run had it, with what terminum adds but a conversation's resume, its secrets left out as in the sent history (terminum-terminal.md AC-90); a press on Opus opens that agent's window (terminum-dispatcher.md AC-137), from the session page on the board
  And the steps say "Opus's command starts Codex, and its Kind is Claude Code: change one of them in its window, then press Run: it starts on Opus."; for another cause "Remove the cause named above, then press Run: it starts on Opus."
  And once Opus's command is another they say "Opus has another command line now. Press Run: it starts on Opus."; with Opus deleted, "Opus is no longer in the pool.", its name no link
  And where Run would start another agent they say "Press Run: it starts on Fixer, not Opus."; where RUN's window asks for one, they name none
  And for a routine's task, while its routine is not paused and Opus as it was, they end "SCH-1 starts Opus the same way at each firing until the cause is removed."
  But a start in which no command ran (the folder not there, no hooks, a wait called off) names none: its steps are its cause's

Scenario: AC-296 edge — a failure older than the causes
  Given a store in which tasks failed before a move kept its cause
  When terminumd upgrades it
  Then each such move gets its cause from the fixed words of the reason its mover wrote with it
  And one with other words, or none, is "unknown": its window says "Cause unknown" in a plain box and "Its cause was not recorded, so terminum cannot say whether it can be run again. Press Run to try: it goes on in its agent's conversation."
  And its reason is as written; with none, an agent's comment of the minute before its move, never its question; else who moved it

Scenario: AC-296 edge — it runs again
  When API-12 leaves FAILED
  Then its window shows no "Why it failed", and `failure` is not said; its history keeps the reason

Scenario: AC-296 edge — it fails while its window is open
  Then nothing is turned round under the reader (AC-149): the reason stands last, a line of history; the window opened again leads with it
```

### AC-133 — A flow that holds [MUST / P0]

```gherkin
Scenario: AC-133 failure — a read refused or lost
  When the network or terminumd is gone
  Then the current cards stay; the board's banner says when it is out of date, and goes by itself once terminumd is back; a changed sort follows AC-105

Scenario: AC-133 edge — answers out of order, a drag under a change
  When an older read answers after a newer, or two windows are opened with the first slower
  Then the newest stands
  When another's change arrives during a drag
  Then the drag goes on, the card held; the columns' scroll stays through any change; after the drop each card shows once
  When a column is drawn anew while a card in it is pressed, and that card's task did not change
  Then the card is the same, and the press lands
  When the board's connection to terminumd opens, or opens again
  Then the board reads its columns again: a change made before it opened shows; signed out, the board goes to sign in (AC-09)
  When two fields of a task's window are changed quickly, terminumd slow to answer the first but within its deadline
  Then the second goes only once the first is answered: the last choice made stands, and the window shows it
  And a choice terminumd refuses goes back to what stands in its field, even while another edit is open
  When a text or a comment is saved or cancelled while another edit is open in the window
  Then nothing is drawn over that edit; the closed editor's keys go off until the window is drawn anew

Scenario: AC-133 failure — a task change gets no answer
  When a field change, an agent choice or the text's Save has no complete answer within 10 seconds of its turn
  Then the window names the task and field and says the save is unconfirmed
  And it keeps the edited text and enables Save again, without repeating the request
  And the next change gets its own turn and its own 10 seconds, without hiding the warning
  And Run waiting for an agent choice starts nothing on timeout, and a new press works after the task is read again
  And time spent choosing how to move a session or whether to overwrite text does not count against the next request

Scenario: AC-133 edge — closing while a task is being read
  Given a task's window open, with another read to open a task still waiting, and unrelated board reads in flight
  When the user closes it with ×, Esc or Back, confirming any edit to discard
  Then the window stays closed when that read answers
  And Back before the first read answers keeps the board without opening the window
  And Cancel on the discard question keeps the window and its edit
  When the user opens a task again after closing
  Then that new open stands, even before the close's own Back is heard
  And the canceled read's success or failure changes neither its address nor its error message

Scenario: AC-133 edge — a refresh during a Save press
  Given a task's window open with a comment draft
  When a changed task read arrives between pressing and releasing SAVE
  Then that press keeps the current draft once and the window stays open, including when the available actions change
  And a refused save keeps the draft and window; a retry keeps the current draft once
  When another task opens between that press and release
  Then the release sends neither task's draft and leaves the new task open

Scenario: AC-133 edge — nothing typed is lost by a slip
  When Discard is pressed on a window with text, or Esc, × or Back on an edit not saved
  Then it asks; Cancel keeps it
  When Enter is pressed in the title
  Then it is Create; ⌘Enter in a text is Create or SAVE
  When Create is pressed while a file is on its way
  Then it waits for the file; a comment's Save and Run wait for its files the same way
  When a file lands after its draft was sent or discarded, or after another draft opened in the window
  Then it is in no other draft: a draft closed only, not ended, gets it

Scenario: AC-133 failure — another changed the text meanwhile
  Given Alex editing API-12's text
  When its text changes elsewhere and Alex presses Save
  Then it asks "The text changed meanwhile. Put yours over it?"; Cancel keeps Alex's writing, nothing is overwritten unasked

Scenario: AC-133 failure — what was picked is gone
  When a session or project chosen in an open window goes
  Then the picker no longer offers it and the window says so; terminumd refuses a link to a session that is gone with "That session is gone."

Scenario: AC-133 edge — odd paths and odd text
  When a file is dropped outside a text
  Then the page stays: on the board it starts a new task
  When /kanban/API-999 does not exist, or Back is pressed with a window open
  Then "No task API-999" is said and the address returns to the board; Back closes the window and stays on the board
  When a filter hides the task just made
  Then the toast says so
  When a title, text or comment holds HTML, hidden or reordering characters, or a long word
  Then it is text, stripped of what hides in a title, and stays inside the window, sideways nothing, on a phone too
  When a page wakes on a phone, or terminumd is upgraded
  Then it reads what it missed; it reloads for the new build once no window is open, with drafts kept
```

### AC-120 — Agents on a host [SHOULD / P1]

```gherkin
Scenario: AC-120 happy path — a whole project
  Given project api with panes on this Mac and on devbox.example, and an agent on devbox.example
  When the agent calls list_tasks {} or get_task {id: "API-7"} for a task of a pane on this Mac
  Then it answers as AC-115 does, over the host's link (terminum-remote.md AC-99), within the link's limit: a request of 64 KB at most, refused with that limit; a long get_task comes in pages

Scenario: AC-120 happy path — a file
  When it calls get_file {task: "API-7", name: "log.txt"}
  Then the file is put in the host's ~/.terminum/tmp, as a paste's file is, and the answer gives that path

Scenario: AC-120 failure — no way to write there
  When the host's files are off
  Then get_file says "Files are off for this host" and other tools work
```

### AC-134 — A card carries its session [MUST / P0]

```gherkin
Scenario: AC-134 happy path — the session's own row
  Given API-12 in project Billing, linked to a live session, in any column
  Then its card carries that session's row as the session list draws it: a bar in Billing's color, the agent's mark, the title, the plan's percent and track, subagents, the state's mark with what it waits for or runs, unread's hatching
  And with no state's mark to show, its title takes the room the list keeps for one, to the row's end
  And under it what the agent's plan says it does now
  And a task in Default has its bar in the folder's color, as a session in no project does

Scenario: AC-134 happy path — it follows the session
  When the session's agent starts working
  Then the bar pulses within 2 s, no task being read; when it stops, the bar stands still
  When its plan goes from 40% to 60%
  Then the percent and the track say so within 2 s; the rest of the card and the column stay as they are

Scenario: AC-134 happy path — a press opens it
  When the user presses the row on API-12's card
  Then "/sessions/#/tmux:local:terminum:%257/" loads and shows that session
  And API-12's window does not open, and Back returns to the board

Scenario: AC-134 failure — gone by the time it opens
  Given the session closed after the board last heard
  When "/sessions/#/tmux:local:terminum:%257/" loads
  Then a toast says "That session has ended." and the list shows what it would show after any closing

Scenario: AC-134 edge — nothing to open
  Given API-12's session closed
  Then its card says "session closed" in words and has no row (AC-113)
  Given API-13 with no session
  Then its card has neither

Scenario: AC-134 happy path — every session has its address
  When the user presses a session in the list, on the session page or the board
  Then the address is "/sessions/#/<its key>/", a press a step of Back; Back shows the session before
  And a reload shows that session, and the sections stay in its list's head (terminum.md AC-167)

Scenario: AC-134 edge — a drag by the row
  When the user drags API-12's card by its row and drops it on an agent
  Then the run window opens and no session opens
```

### AC-135 — The project, and its sessions beside the columns [MUST / P0]

```gherkin
Scenario: AC-135 happy path — the menus
  Then the project, Severity and Owner are keys with an arrow, each opening a plate of rows; a tick is drawn, a select's list is the page's, on a computer; a phone keeps the platform's picker

Scenario: AC-135 happy path — choosing the project
  When the user presses the project key in the board's head and presses Billing
  Then the key says Billing with its color's dot, the menu closes, the URL is "/kanban/?project=billing-id", and columns and counts hold Billing's tasks
  When the user ticks web in the same menu
  Then both are shown and the key says "Billing +1"
  When the user presses All projects
  Then every task shows and the key says All projects

Scenario: AC-135 happy path — from a session of a project
  Given the session page shows a session of Billing
  When the user presses Kanban in the section switcher
  Then the board opens on Billing, "/kanban/?project=billing-id"; from a session in no project it opens as this browser last left it

Scenario: AC-135 happy path — remembered
  Given Billing chosen
  When "/kanban/" is opened again in this browser
  Then Billing is chosen and the URL says so; a URL naming a project wins

Scenario: AC-135 happy path — the session page's list
  Given Billing chosen, with sessions api and web in it
  Then left of the columns stands the session page's list: its markup and code, Filter sessions, [+] and the key that hides it, Billing's group and rows in its order, every menu of a row and a group, drag to reorder; its foot stays on the session page
  And with All projects chosen it holds the whole list; with Default its sessions in no project, with the hosts' and tmux's groups
  And it changes as the session list does, within 2 s
  And the list is one with the board's right part: its own surface and head, as on the session page

Scenario: AC-135 happy path — one width
  Given the session list's edge on the board and on the session page, a splitter band (its look: docs/UI-GUIDELINES.md "Splitter")
  When the user drags the list's edge on the board or the session page or uses Left or Right on it
  Then the other page has the same width, at once if it is open
  And double-click restores the default width of 300 px on both

Scenario: AC-135 happy path — the ways between the pages
  Then the sections' switcher stands in the list's head on both pages; with the list hidden, in the page's head (terminum.md AC-167)

Scenario: AC-135 happy path — a press opens the session
  When the user presses session api there
  Then "/sessions/" shows that session (AC-134)
  When the user presses a task's mark on a row there
  Then that task's window opens on the board, no page loading
  When the user picks Plan and Tasks… or the plan's percent on a row
  Then the session page opens with its Plan pane open

Scenario: AC-135 edge — it can be hidden
  When the user presses the key in the list's head
  Then the columns take its room, a key left of the project's brings it back, and this browser remembers it, apart from the session page's

Scenario: AC-135 edge — what the board has no room for
  Then a row's menu has no Split: the board shows no terminal
  Given the board's part narrower than 800 px
  Then Severity, Owner and Archived stand behind Filters; no key overlaps another

Scenario: AC-135 edge — a project with no session
  Given Billing chosen with no session
  Then the list shows Billing's name and "No sessions here."

Scenario: AC-135 edge — a phone
  Given a width under 860 px
  Then the list is the session page's sheet, opened by the head's ☰; the project key stands left of Find

Scenario: AC-135 failure — a project gone
  Given the remembered or addressed project was deleted
  Then a toast says "A filter named a project that is gone: billing-id" and all projects show

Scenario: AC-135 failure — sessions not read
  Given terminumd cannot be reached
  Then the column keeps what it shows and the banner says the board is out of date (AC-105)
```

### AC-139 — A project's window [MUST / P0]

```gherkin
Scenario: AC-139 happy path — a new project
  When the user opens the project's menu, presses New project…, types Billing, chooses its server, sets its folder and presses Create
  Then the project stands, empty, chosen on the board, and the window stays, now with its pool, empty, and its keys

Scenario: AC-139 happy path — changing it
  When the user presses the pencil on Billing's row in the project menu, or the cog in the board's head while the board shows Billing alone
  Then its window, sized as `terminum.md` AC-173 says, shows tabs: General (its name, server, folder, task ID letters, language, template, Agents at once), Agents (its own pool's agents as tiles, as many to a row as fit, and Add agent), Auto-Dispatch (terminum-dispatcher.md AC-170), Integration (terminum-integration.md AC-186), Memory limits and Archived; General first, each filled as it is chosen, no window opening over it; on a phone the tabs take a second row, none past its edge
  And each tab's own keys stand in the window's foot, always in view: General's Delete project and Done, Auto-Dispatch's and Integration's Save, Memory limits' Use the global ones and Save; a new project's window has General alone
  When the board shows several projects (All projects, or a choice of several) and the user presses the cog
  Then no window opens and the page says "Multiple projects are selected: select only one to edit its settings."
  When the user changes the name, folder and Agents at once and presses Done
  Then all are kept at once and every page shows them

Scenario: AC-139 happy path — its folder
  Given a folder path of 200 characters
  Then the window is wide enough to read it whole, on a line of its own; on a phone it wraps
  When the user presses the folder key beside it
  Then a picker lists the project's server's folders, as Files draws them, from the folder set or the home folder, going up and in
  When the user presses Choose
  Then the path stands in the field; Cancel leaves it

Scenario: AC-139 edge — Default
  When the user opens Default's window
  Then its name, server and folder (~) cannot change; the rest can

Scenario: AC-139 edge — its server
  Given terminumd runs on the machine studio.example
  Then the Server choice, the picker's head ("A folder on studio") and the RUN window name it studio, never "This Mac"
  Given Billing on this machine, its folder /Users/alex/billing, a session in it
  When the user chooses devbox as its server, presses the folder key, chooses ~/billing in the picker, which lists devbox's folders, and presses Done
  Then Billing's server is devbox and its folder ~/billing: its next RUN, + Session and schedule start there (an agent with a host of its own: terminum-dispatcher.md AC-291), and the session already in it stays, where it runs
  When the user chooses a server terminum does not know
  Then the window says "terminum knows no server devbox: add it to the session list first." and nothing changes
  When Billing's integration is on, or a batch of it has not ended, and the user chooses another server
  Then the window says "Integration runs on this machine: turn it off in the Integration tab, and let its batch end, before choosing another server." and nothing changes (terminum-integration.md AC-186)

Scenario: AC-139 edge — no folder
  Given a project with no folder
  Then its window says "No agent can start here until it has a folder." and its row "no folder"

Scenario: AC-139 failure — refused
  When the name is taken, empty or over 40 characters, or the folder is not one line starting with / or ~
  Then the window stays and says terminumd's words: "A project is already named Billing"; nothing changes, in part or at all
  When the picker's server does not answer, or its files are off
  Then the picker says so and the field can still be typed in

Scenario: AC-139 edge — deleting it
  When the user presses Delete project
  Then the session list's question asks, naming its sessions and tasks (AC-110)
```

### AC-148 — A task's ID [MUST / P0]

```gherkin
Scenario: AC-148 happy path — by project
  Given projects terminum (folder /Users/alex/work/terminum) and iquantize (folder ~/iquantize)
  Then their tasks are named TERM-1, TERM-2… and IQUA-1, IQUA-2…, each project counting its own; Default's are TASK-1…
  And a card, a window, the session list's marks, Dispatcher's words and the tools' answers say that ID; the row's key never changes
  And a task's window says its key's first 8 hex characters, "abfed14f", beside when it was made: /kanban/abfed14f and get_task {id: "abfed14f"} find it whatever its ID becomes

Scenario: AC-148 happy path — a schedule's task
  Given terminum's tasks up to TERM-7
  When a schedule makes a task in terminum (terminum-schedules.md AC-162)
  Then it is S_TERM-8 and the next task a human makes TERM-9: one count, "S_" before the letters of what a schedule made
  And it keeps "S_" under letters set anew and in a project it moves to; no project's letters hold "_"

Scenario: AC-148 happy path — letters taken or set
  Given a second project whose folder is /Users/alex/fork/terminum
  Then its letters are TERA: the last letter changes, A to Z, then 2 to 9, until free
  When the user sets "trm" as Task ID letters in its window (AC-139)
  Then its tasks are TRM-1, TRM-2… with their numbers kept, and TERA-2 still finds TRM-2
  And letters are 1 to 8 of A–Z and 0–9, a letter first, lower case taken as upper; a folder with no Latin letter takes the project's name's, else PROJ

Scenario: AC-148 happy path — an older store
  Given a store whose tasks were T-1 in Default and T-2, T-3 in terminum
  Then they become TASK-1, TERM-2, TERM-3, each number kept, so an old mention and the new ID name one task; T-3 still finds TERM-3
  And terminum's next task is TERM-4

Scenario: AC-148 edge — a task moves to another project
  When TERM-2 moves to iquantize
  Then it is IQUA-<that project's next>; TERM-2 still finds it and is never given to another task; its subtasks move and are renamed with it

Scenario Outline: AC-148 failure — letters refused
  When the user sets <letters> on terminum
  Then the window says "<words>" and nothing changes
  Examples:
    | letters | words |
    | IQUA | IQUA names another project's tasks. |
    | letters another task's former ID uses, as TERM-3 of a task now elsewhere | TERM-3 already names another task: choose other letters. |
    | T-1 | ID letters: 1–8 of A–Z and 0–9, a letter first |

Scenario: AC-148 failure — a name of nothing
  When /kanban/TERM-999 or get_task {id: "TERM-999"} names no task, or 8 hex characters name two
  Then "No task TERM-999" is said, as for any task that is not there (AC-133)
```

### AC-149 — A task's window in parts [MUST / P0]

```gherkin
Scenario: AC-149 happy path — three parts
  When the user opens API-12's window
  Then the task itself stands first in a framed part: "abfed14f · made Nov 7, 2026, 4:39 PM · changed Nov 8, 2026, 9:01 PM", then Status on a line of its own (read only: the status in its color, the agent on it, what it waits for or "session closed", its conversation's ID, unbroken where it fits; at its end Run from scratch, terminum-dispatcher.md AC-122), then its fields in the new-task window's order (Project, Severity, Agent, Owner, Session, Budget; its Type in its Details), then Text, then Files
  And Text's keys are icons in its top right corner, on the line of the word: the key to the whole window (terminum.md AC-184), then Edit; Purge text stands by the text being edited (AC-109)
  And its groups (when, status, fields, text, files) stand on one left edge, 12 px apart, each label 4 px over what it names; its fields are alike in width and height, three to a line, two on a phone; the window's parts and the comment field stand a section break (24 px) apart
  And under it SUBTASKS (AC-112): a + key for a new one, Add existing and Make it a subtask as words to press; then CONVERSATION with its own heading, the comment field, and the window's keys at its foot (terminum.md AC-173)

Scenario: AC-149 happy path — a conversation
  Then comments and history read oldest first, the comment field after the last of them; no key turns the order
  And a comment is a card with a bar inside its left edge and its author's name in the color of its kind: a human's cornflower blue; an agent's and Dispatcher's muted and near each other (teal, slate); an agent's questions for the human in the waiting color, marked "asks you" (terminum-dispatcher.md AC-157)
  And a comment says its author, when it was written and "edited <when>" once changed (AC-108): today's time alone ("10:16"), another day's with its date ("Nov 12, 10:16"), the whole date and time in its title
  And its heading counts its comments in words ("Conversation · 3 comments", "Earlier · 1 comment · newest first"), and with none says no number ("Conversation", "Earlier · newest first"): lines of history stand under it all the same

Scenario: AC-149 edge — a session that held its task for days
  Given API-12's history with 48 lines of its session's turn ends in a row, "The agent's turn ended while its background work runs with this task open" and "The agent stopped with this task open" (AC-136), and a line naming the 121 tasks its session made (terminum-dispatcher.md AC-166)
  When the user opens its window
  Then the 48 read as one line, from the first's time to the last's: "The agent's turns ended with this task open: 48 lines"; a press shows them under it, another folds them
  And one or two in a row read as they are; anything else between them (a comment, the one that stands first in the window too, a move, "The agent stopped: rate_limit", its session's end) parts the run
  And the tasks made read as the first 10 and "and 111 more", which a press turns into them all
  And what was opened stays open while the window redraws, the fold's line keeping the keys; the window opened again, all is folded
  And this is the window's alone: the store and get_task keep every line whole, those kept before too

Scenario: AC-149 happy path — a comment's label lines read as sections
  Given an agent's result "Outcome: attention\nSummary: 12 integrations landed.\nDetails:\nNew features:\n- API-21: told at its next call.\nChanged / fixed:\n- API-16: one tool.\nFor the human: nothing", or its questions "Why you are needed: …\nRecommended:\n1. RUN it again.\nDetails: …"
  When the user reads that comment
  Then each line that starts with a short label (a capital, up to 4 words, then ":" and words; alone on its line, up to 6) starts a block of its own, never joined to the line or the list item before it
  And a label alone on its line is the heading of what follows, without its colon; a label before words is their lead, in the muted strong color
  And Outcome's first word is a status box as its column's: ok and done DONE's, attention and partly WAIT FOR HUMAN's, failed FAILED's
  And the comment's lines keep a readable measure (76 characters at most), its list items a little apart, in Chromium and WebKit, wide and on a phone, a dark and a light theme
  But fenced code, indented lines, an author's own bold and a sentence with a colon after its fifth word stay as written; a task's text keeps plain Markdown; raw HTML stays off
  And a line of history is one muted line between the cards: its time, then its words, its author named once; a screen quoted in it (between ``` lines) is shown as the terminal drew it, scrolling in a box of its own
  And a task opened is shown from its start

Scenario: AC-149 happy path — what the human reacts to stands first
  Given API-12 waits for its human: WAIT FOR HUMAN with its agent's questions, DONE with its agent's last comment (its result), or FAILED, with why it failed as terminumd says it (AC-296), never a comment taken for it
  When the user opens its window
  Then that stands first under its heading (Asks you, Result, Why it failed), the comment field right under it (for questions: "Your answer…"), the window's keys at its foot
  And a report the task made is no comment to react to: it is read in the Inbox, and the window lists it under its dates (terminum-reports.md AC-273)
  And then the task itself, then the rest of the conversation newest first under "Earlier", then its subtasks
  When it has no such comment, or stands in TODO or IN PROGRESS
  Then it reads as a conversation, above

Scenario: AC-149 edge — a task that changes while its window is open
  Given API-12's window open, read as a conversation
  When its agent asks, finishes or fails meanwhile
  Then nothing is turned round under the reader: the new comment stands last, over the comment field; the window opened again shows it first

Scenario: AC-149 edge — a subtask's window
  Then its subtasks part says "Subtask of API-12" with Take out, words to press, and no keys that make a second level
```

### AC-150 — The tasks a session made [SHOULD / P1]

```gherkin
Scenario: AC-150 happy path — counted
  Given session api, shown, whose agent made API-30 and API-31 by create_task and whose reminder became API-32 (AC-116)
  Then a round button under the sent history's says 3 in cornflower blue; with none made there it is not shown
  When another task is made there
  Then the count becomes 4 within 2 s and "api: 4 tasks made here, 1 new: API-33 Bug: …" is said at the terminal's top, as reminders are (terminum-terminal.md AC-91)
  And on a phone it folds under ⟨…⟩ with the other buttons (terminum.md AC-18)

Scenario: AC-150 happy path — listed and opened
  When the user presses it
  Then its pane lists API-30…API-33, each its ID in its status's box and its title cut at 80 characters
  When the user presses API-31
  Then the board's own task window opens over the session page: the same parts, keys, RUN and its window; New subtask goes to the board's new-task window, the routine that made it and the agent whose start failed (AC-296) to theirs on the board

Scenario: AC-150 edge — a press while tasks change elsewhere
  Given the pane lists API-30…API-33
  When another task changes, or one of these changes in a way its line does not show
  Then the list is not drawn anew: a press on API-31 at that moment opens its window
  And a change its line shows (a status, a title) draws the list anew

Scenario: AC-150 edge — told once
  Given this browser said API-30 when session api was shown
  When api is shown again
  Then nothing is said of API-30; a task this browser has not said is said once, by its key, whatever its ID becomes

Scenario: AC-150 failure — not read
  When the store cannot answer
  Then the button says "!" in place of the count, its pane and its label terminumd's message; nothing else is said, so the reminders' line stays theirs

Scenario: AC-150 edge — archived, or the pane gone
  Then an archived task leaves the count; a tmux server started anew forgets which of its panes made what (AC-113), so a new pane of an old number counts none of them
```

### AC-203 — Section rails, folds and add tiles [SHOULD / P1]

```gherkin
Scenario: AC-203 happy path — three rails
  Given the board on a computer
  Then the pool, the routines (terminum-schedules.md AC-163) and the columns each stand beside a rail at their left, 24 px wide, the three in one column on the gutter: "Agent Pool", "Routines", "Task Management", read bottom to top (the words turned 90° counter-clockwise), 2 px smaller than the board's words, on a surface a step above the cards', 4.5:1
  And each rail is as tall as its section; Task Management's word stands at its top
  And Task Management's rail is a plain head: no key, no chevron, no pointer, never folding
  And with TODO over the panel (under 1100 px of board) Task Management's rail stands beside TODO and the panel takes the board's whole width under them, its tabs and keys on one row of an iPad mini

Scenario: AC-203 happy path — a rail folds its section
  When the user presses Agent Pool's or Routines' rail (a key with the session list's chevron, its state said to assistive tech)
  Then its section folds to one 28 px strip across the board: the chevron, the word flat, a line of what it holds ("2 agents · 1 working · 1 waits for you"; "3 · next SCH-2 today 03:00", "none" with none), and its + at the strip's right end
  And a press on the strip folds it open again; this browser remembers each, Agent Pool open and Routines folded by default
  When the user presses the strip's +
  Then it adds an agent or a routine as the tile does, the section staying folded
  And a folded pool takes no dropped task: the user folded it

Scenario: AC-203 happy path — add tiles
  Then each block's last item is a 44 px [+] tile as tall as its cards, right after the last one ("Add agent", "Add routine"); when the row has no room for it, it wraps onto the next row; no add key stands elsewhere
  And each row of cards fills its section, adjusting and wrapping with the browser (terminum-dispatcher.md AC-138, terminum-schedules.md AC-163); a task selection's hint stands on its own full-width row under the pool, taking no room when no tasks are chosen

Scenario: AC-203 edge — a phone
  Given a phone (AC-105: the pool and the routines in the sheet behind one line)
  Then in the sheet Agent Pool and Routines are flat 44 px heads that fold their section the same way; Task Management's rail is not shown, its name kept for screen readers
```

### AC-314 — CI/CD in a project [SHOULD / P1]

```gherkin
Scenario: AC-314 happy path — see what is being tested
  Given a signed-in user opens CI/CD in a project's window
  When they connect a GitHub.com or GitLab.com repository by path
  Then that project keeps the connection and shows running and recent pipelines, refs, commit IDs and open pull or merge requests
  And Jobs shows the selected run's jobs, statuses and current GitHub steps or GitLab stages
  And Refresh reads again, also every 30 seconds while visible

Scenario: AC-314 happy path — a decision
  When the user confirms Merge or Reject for an open request, or Cancel or Retry for a pipeline
  Then terminumd checks the repository and current item before acting once
  And a merge sends the reviewed head SHA, Reject closes without merging, and the view refreshes

Scenario: AC-314 failure — a refusal or a stale view
  Given access fails, the connection changes or a request changes head or target
  Then the failed operation says why, without CLI output, and a stale decision sends no write
  And a canceled confirmation sends no write

Scenario: AC-314 failure — what a decision acts on
  Given an open draft request
  When the user confirms Merge
  Then it says "A draft cannot be merged." and nothing is written
  And Cancel stands only on a running, pending or queued run, Retry only on a failed, canceled or timed-out one
  And a run whose status or attempt changed since the view, or a request no longer open, gets "This item changed. Refresh and review it again." and no write
  And a write the provider does not confirm says "The provider did not confirm the action. Refresh and check its status."

Scenario: AC-314 failure — a connection refused
  When the user connects "https://github.com/acme/api" or "acme" on GitHub
  Then it says "Use owner/repository on GitHub or group/project on GitLab, without a URL." and nothing is kept
  When `gh` is not installed on terminumd's machine
  Then it says "Cannot start gh. Install it on the machine running terminumd."
  And a repository the CLI's account cannot read, or one the provider names otherwise ("The provider returned a different repository. Check its current path."), is not kept

Scenario: AC-314 edge — scope and limits
  Given a long-running pipeline older than the recent page
  Then it can still appear in the running page, once only
  And each list names its limit and links to the provider
  And leaving the tab stops refreshing, Disconnect forgets the link, and another project's link stays its own
```

## 6. Flow and sequence diagrams

```mermaid
sequenceDiagram
  participant H as Human on /kanban/
  participant T as terminumd
  participant DB as kanban.sqlite
  participant S as Session's agent
  H->>T: move API-12 to FAILED (AC-107)
  T->>DB: one transaction: status, history
  T-->>H: every page: taskchange
  alt agent works
    T-->>S: hook context on its next tool batch (AC-114)
  else idle, Dispatcher's session, the gate passes
    T->>S: paste-buffer -p, checked, Enter
  else DONE, another's session, the gate misses
    T->>DB: history: waits for the next tool batch
  end
```

Paste uses the bracketed path of `page/typing.rs`.

```mermaid
erDiagram
  USERS ||--o{ TASKS : owns
  USERS ||--o{ EVENTS : writes
  PROJECTS ||--o{ TASKS : holds
  PROJECTS ||--o{ PROJECT_MEMBERS : lists
  TASKS ||--o{ TASKS : parent_of
  TASKS ||--o{ EVENTS : logs
  EVENTS ||--o{ FILES : carries
```

Comments and history are one table, `events`: a window lists them in one order. Who runs a session is `runs` (`terminum-dispatcher.md` §9).

## 7. Current behavior and gaps

| AC | Gap | Evidence |
|---|---|---|
| AC-117 | A task whose answer is kept for its session still counts in WAIT FOR HUMAN's head, the phone tab and its parent's badge, which AC-117 gives to unanswered tasks alone. | `terminumd/src/tasks/query.rs` (`counts`), `terminumd/src/tasks/family.rs` (`boxes`) |
| AC-113, AC-115 | A refusal names a session by its pane (Session %7), not its title. | `terminumd/src/tasks/columns.rs` |
| AC-119 | The session list says nothing of a store that cannot be read; the board's banner does. | `web/static/kanban.js` |
| AC-154 | An agent may take a human's free task (take_task) and finish it (finish_task): DONE, then archived after 2 days (AC-118), with no human deciding. | `terminumd/src/tasks/tools.rs` |

## 8. Recommendation and ownership

SQLite in one file through `rusqlite`, with one writer task off the async workers and `events` as the log. JSON files like `projects.json` do not fit: a move, its history and a project's deletion must be one transaction, and filters must page over 100,000 tasks. Projects move into the store (AC-110): two owners of one list would disagree, and a project's deletion must be one transaction with its tasks.

The board is a second page (`web/static/kanban.html`), plain JavaScript, using the Panel's bundle for the Markdown editor and rules.

| Part | Owner |
|---|---|
| Store, routes, tools | terminumd |
| Board, task windows | Page, Panel's Markdown |
| Who runs and watches sessions | `terminum-dispatcher.md` |

## 9. Technical details and specifications

**Files.** `<app>/state/kanban.sqlite`, WAL mode, `foreign_keys` on; files in `<app>/state/attachments/<uuid>`, 0600, folder 0700.

```sql
CREATE TABLE users (id TEXT PRIMARY KEY, kind TEXT CHECK (kind IN ('human','agent','system')), name TEXT NOT NULL, role TEXT NOT NULL);
CREATE TABLE projects (id TEXT PRIMARY KEY, name TEXT NOT NULL, color INTEGER NOT NULL, host TEXT, dir TEXT NOT NULL, place INTEGER NOT NULL, is_default INTEGER NOT NULL DEFAULT 0,
  prefix TEXT UNIQUE, next_seq INTEGER NOT NULL DEFAULT 1, task_template TEXT);   -- AC-148's letters and count, AC-145's template (none: the default)
CREATE TABLE list_order (place INTEGER PRIMARY KEY, part TEXT NOT NULL);  -- projects and tmux groups, "g:<group>"
CREATE TABLE servers (start TEXT PRIMARY KEY, terminum_id TEXT NOT NULL);  -- each server's identity by its keys' start
CREATE TABLE project_members (project TEXT REFERENCES projects, pane_key TEXT UNIQUE, place INTEGER);
CREATE TABLE tasks (id TEXT PRIMARY KEY, number INTEGER UNIQUE NOT NULL, project TEXT REFERENCES projects, parent TEXT REFERENCES tasks,
  status TEXT NOT NULL, severity TEXT NOT NULL, rank REAL NOT NULL, owner TEXT REFERENCES users,
  by_agent INTEGER NOT NULL, session_key TEXT, made_in TEXT, agent_session TEXT, budget_seconds INTEGER, archived_at INTEGER, updated_at INTEGER NOT NULL,
  slug TEXT UNIQUE, created_at INTEGER NOT NULL,   -- slug: its ID (AC-148); number: the store's order only
  title TEXT NOT NULL, body TEXT NOT NULL,   -- the long columns last: a scan of the others never walks a text's pages (columns added later stand after them)
  type TEXT, external_link TEXT, target TEXT,   -- AC-199: one of Feature, Bug, Debt, Story (tasks/attrs.rs); none
  shown TEXT GENERATED ALWAYS AS (<type's word: > || title) VIRTUAL);   -- the title as every list and text shows it
CREATE INDEX tasks_board ON tasks (archived_at, status, severity, rank);
CREATE INDEX tasks_project ON tasks (project, archived_at);
CREATE INDEX tasks_session ON tasks (session_key, status, archived_at, number);
CREATE INDEX tasks_parent ON tasks (parent, status);
CREATE TABLE task_links (task TEXT REFERENCES tasks ON DELETE CASCADE, kind TEXT CHECK (kind IN ('blocked_by','follow_ups')),
  other TEXT REFERENCES tasks ON DELETE CASCADE, reason TEXT NOT NULL DEFAULT '', place INTEGER NOT NULL, PRIMARY KEY (task, kind, other));   -- AC-199
CREATE TABLE task_slugs (slug TEXT PRIMARY KEY, task TEXT NOT NULL REFERENCES tasks) WITHOUT ROWID;   -- every ID a task had, its own too
CREATE TABLE events (id TEXT PRIMARY KEY, task TEXT REFERENCES tasks, at INTEGER NOT NULL, author TEXT REFERENCES users, kind TEXT NOT NULL, text TEXT, data TEXT, edited_at INTEGER);
CREATE INDEX events_task ON events (task, at);
CREATE TABLE files (id TEXT PRIMARY KEY, task TEXT REFERENCES tasks, event TEXT REFERENCES events, name TEXT NOT NULL, bytes INTEGER NOT NULL, mime TEXT NOT NULL, at INTEGER NOT NULL);
CREATE INDEX files_task ON files (task);
```

Sample event: `{"task":"API-12","at":1792003600,"author":"Dispatcher","kind":"comment","text":"Session started: claude in window api:4, on this Mac."}`

**Routes**, behind sign-in with terminumd's Host, Origin and Content-Type checks:

| Route | Does |
|---|---|
| `GET /`, `/sessions/`, `/kanban/`, `/kanban/API-12` | redirect keeping the query (`?trace=1`); the session page; the board |
| `GET /api/tasks?project=&severity=&owner=&status=&q=&id=&made_in=&sort=&after=&limit=&counts=1` | a page of 200 at most; `sort=recent` orders by updated time descending, `sort=priority` by severity then updated time descending, both breaking ties by task number descending; omitted, severity then saved rank for tool callers; archived tasks keep archive-time order; each card with its subtasks' `boxes` (AC-112); a subtask is listed in every column but TODO, there only with `subtasks=1`, and counted where it is listed; with `counts=1`, each column's pagination total under the same filters and `counts.queued_waiting`, the queued WAIT FOR HUMAN cards excluded from the human count (AC-117); with `id=API-12`, whether they show that task; with `made_in=<key>`, the tasks made in that pane, subtasks too (AC-150) |
| `POST /api/tasks/API-12/seen {key?}` | the human closed API-12's line of that key, as `taskmarks` gave it (its move and words), or, with none, saw the line it has now: its window opened (AC-117); every page hears `taskmarks` when that changed |
| `POST /api/tasks`, `PATCH /api/tasks/API-12`, `POST /api/tasks/API-12/comments`, `/files` | changes; the answer is the new state or `{"error": "<message>"}`; `PATCH {parent: "API-3" \| null}` puts it under a task or takes it out (AC-112); `POST` and `PATCH` take `type`, `external_link`, `target` (empty: off), `POST` also `blocked_by` and `follow_ups` as `[{id, reason}]`, `PATCH {link: {list, task, reason?}}` and `{unlink: {list, task}}` one task at a time (AC-199); a task's `title` is shown with its type's word, `name` without it, its window's `lists` its lists; `POST {made_in, record}` counts it as made in that pane and lets the record go, 409 when it went already (AC-116) |
| `PATCH /api/task-projects/<id> {prefix?, template?}` | a project's ID letters (AC-148) and its template (AC-145), besides its name and folder |
| `GET /api/task-files/<id>` | header sign-in only, never an address (terminum.md AC-09): the page fetches and shows a blob, as `web/static/shown.js` does; `Content-Disposition: attachment` and `X-Content-Type-Options: nosniff`; inline only for PNG, JPEG, GIF, WebP |

**A failure (AC-296).** A move to FAILED keeps `cause` in its event's data, beside `from`, `to` and its run; the reason is the `why` event its mover writes with it: the first of its mover after it, at its time, never a later note. A failure anew of a FAILED task is a move from FAILED to FAILED. `GET /api/tasks/API-12` and `get_task` say `failure` while the task is FAILED: `{why, by, at, cause, recoverable, recover, start?}`, `recoverable` null when not known, `start` `{agent, agent_id, command}` of a session that did not start (`agent_id` null once the pool has it no more), `recover` the steps in words (`tasks/failure.rs`, the only writer and reader).

| Cause | Fails by it | Recoverable | What to do |
|---|---|---|---|
| `interrupted` | its session, window, pane, tmux server or agent ended; no activity or no result for an hour; a silent subagent; a run not resumed | yes | Run: it goes on in its agent's conversation (none: a new one starts, here and below) |
| `unanswered` | no answer in 24 hours, or an answer kept for its session that did not take it in 24 hours (`terminum-dispatcher.md` AC-285; its text then stands on the task as a comment) | yes | answer in a comment, then Run |
| `turn_failed` | the agent's turn failed: a usage limit, the model's service | yes | wait until that is over, then Run |
| `budget` | its time budget used | yes | Run: the budget starts anew; raise Budget first if the work needs longer |
| `memory` | its memory limit exceeded | yes | Run; if it happens again, raise the project's limit or split the task |
| `not_started` | its session did not start; its wait for a start was called off | yes | remove the cause its reason names, then Run; the steps name its agent and what of it to change where its session was opened |
| `no_conversation` | its conversation could not be continued | yes | Run from scratch |
| `gave_up` | a human's Give up | yes | Run takes it up again |
| `blocked` | its agent: it depends on a task that failed first (`waits_for`, kept on the move) | yes | deal with that task, then Run on its main task, or on it when it has none |
| `not_wanted` | a human closed it as not wanted | no | nothing; Bring back returns it to the board |
| `agent_said` | its agent: it cannot be done at all | no | change its text or split it, then Run; or close it |
| `unknown` | a failure of before causes were kept, by words no cause is known for | not known | Run to try |

`PATCH` takes `text_rev`, as a task's window gave it, for the text the human began from: another now, it answers 412 and changes nothing (AC-133). A `session` that is not in the list is refused.

Pages hear over the page's WebSocket: `taskchange {id, history?}` (`""` for several: a server's links), upon which a board reads its columns and an open window of that task reads it, and with `history: true`, a line of a task's history that changes no card, only the window reads; `taskmarks {marks, counts, waiting, failed, lines}` when the open tasks by session, the tasks by project or the tasks that need a human change (`waiting`, `failed`: AC-117's counts of cards), for the session list and both pages' lines (AC-117: `lines` only those no human closed or saw); the `layout` it hears anyway gives a board its cards' session rows and its Sessions column, a row's plan carrying `doing`; `/sessions/?open=<key>` shows that session once and cleans its address (AC-134); `board.project` in the browser's storage keeps the project chosen (AC-135); `board.sort.<project>` keeps the columns' display sorts (`*` for All projects and multiple projects, AC-105).

**MCP tools** added to `terminum mcp`'s catalog: `list_tasks`, `get_task`, `create_task`, `update_task` (AC-154), `link_task` (AC-199), `take_task`, `move_task`, `ask_human` (terminum-dispatcher.md AC-157), `wait_for_task` (terminum-dispatcher.md AC-210), `add_comment`, `attach_file`, `get_file`, `finish_task`; none is listed: each is found with `search_tools` and run with `execute_tool`, and terminum's own words write the call, `execute_tool("finish_task", {id, result})` (terminum-agents.md AC-155). `add_notes_for_user`, `update_notes_for_user`, `get_notes_for_user` and `delete_notes_for_user` go (AC-98).

**Limits.** Title 1–200 characters, its type's word aside; external link 2048 characters; target 64; a list 20 tasks, a reason 1000 characters; text 1 MiB; a project's template 8 KiB; ID letters 1–8; comment 256 KiB; a file 100 MB, no limit per project; 200 cards a page; open tasks by agents a project: settings.json's `"agentOpenTasks"`, 10000 by default, 1–1000000 (AC-115); 50 projects (`terminum.md` AC-92), Default not counted. Over a host's link, a request of 64 KB (`terminum-remote.md` §9).

**Performance.** With AS-112's tasks, on the owner's Mac: first page of the board p95 < 300 ms, a move shown on another page p95 < 200 ms, Find p95 < 300 ms; measured by `liveBoardScale` (`node web/test/e2e_live.mjs board`). No board work blocks a screen's frames (`terminum.md` budgets).

**Security.**
- A task's text, comments and files are data for agents: every tool answer says so; what reaches an agent as a prompt is what `terminum-dispatcher.md` §9 Security lists.
- The store and the files are on the Mac alone (an Agent on a host never opens one), reached by pages only with the sign-in. A file shows inline only as a raster picture checked by its bytes; all else downloads, so nothing runs on the page's origin.
- Agents' text is redacted, a human's is not: a human can purge a file or a text for good, for a secret pasted by mistake (AC-109).
- What reaches a session of a task's change is fixed words with a task's ID: never a title, text or comment.
- An agent does all on its own tasks, and reads and comments on its project's others: a scope, no boundary: `terminum mcp` names the pane from the agent's environment (`terminum-agents.md` §9 Security).
- A host's agent reads every task and file of its project (AC-120), and its comments are read by the project's other agents: a broken host can read them all and write text others read.

**Logging.** `taskstore: moved API-12 TODO→IN PROGRESS by alex in 3 ms`; a refused write at warn with the store's message.

**Compatibility.** `projects.json` is read once and left in place (AC-110): going back to an older terminum finds it, as of that moment, with nothing to do by hand; tasks stay unused in the store.

**CI/CD (AC-314).** The signed-in board alone reads and sets a project's link at
`/api/task-projects/{id}/ci` (GET, PUT), reads `/jobs/{run}` and posts to `/action` under it.
The provider CLI runs on terminumd's machine. Fixed hosts, checked paths and integer IDs
determine requests and links. Read up to 30 open requests, 30 running and 20 recent runs,
and 100 jobs per selected run. A matching head SHA identifies runs of the same commit.
See SECURITY.md for authority and the interval between a check and a write.

## 10. Delivery stages

| Stage | Cases | What a user can do |
|---|---|---|
| Stage 2 | AC-112, AC-116, AC-118, AC-120, AC-145 | Subtasks, records into tasks, archive, agents on hosts in full. |

Depends on: nothing more.

## 11. Checklist with Definition of Done

- [x] AC-105 — `cargo test tasks::query`, `web/test/e2e_kanbansort.mjs` (`node web/test/e2e_all.mjs webKanbanSort`), `web/test/e2e_liveboardsort.mjs` (`node web/test/e2e_live.mjs boardsort`), `web/test/e2e_liveboard.mjs` (`node web/test/e2e_live.mjs board`), a phone's in `liveBoardPhone`, its projects and filters not read in `web/test/e2e_liveboardedge.mjs`, a phone's one-row head in `web/test/e2e_boardphone.mjs` (`node web/test/e2e_all.mjs webBoardPhone`: 390 and 320 px), TODO and the panel and a tablet in `web/test/e2e_boardpanel.mjs` (`node web/test/e2e_all.mjs webBoardPanel`: a computer at 1900, 1540 (four cards a row at their narrowest: a card's head one line) and 1400 px, an iPad at 1180×820, 1366×1024, 820×1180 and 744×1133, a phone on its side at 844×390), one type size in `web/test/e2e_boardtype.mjs` (`node web/test/e2e_all.mjs webBoardType`: 1400 px and a phone)
- [x] AC-159 — `web/test/e2e_liveschedules.mjs` (`liveFolded`: one line, shown whole, the next folds it, a window on the second press, Esc, kept as the columns are read; wide and phone), no Run key on a folded TODO card no agent ran in `web/test/e2e_boardpanel.mjs` and `web/test/e2e_boardphone.mjs`, `web/test/e2e_liveboardpool.mjs` (a folded card's waiting dot, its words on hover)
- [x] AC-199 — `cargo test tasks::attrs`, `tasks::groom` (agents' fields and link_task), `tasks::store` (the titles' words moved once), `cli::mcp`, `web/test/e2e_liveattrs.mjs` (`node web/test/e2e_live.mjs boardtasks`: Details in a task's and New task's window, the search, a ring refused)
- [x] AC-106 — `web/test/e2e_liveboard.mjs`, `web/test/e2e_tasktext.mjs` (one text editor), `web/test/e2e_liveboardpool.mjs`, `web/test/e2e_newtask.mjs` (unspecified agent, explicit choice, removal and refusal), `web/test/e2e_livenotes.mjs` (New task from selection), `cargo test tasks::ops`
- [x] AC-107 — `cargo test tasks::ops`, `web/test/e2e_liveboard.mjs`
- [x] AC-108 — `cargo test tasks::ops`, `web/test/e2e_liveboard.mjs`
- [x] AC-109 — `cargo test tasks::files` (a failed purge, a stop's leftovers), `cargo test tasks::fileapi` (GET and HEAD errors), `cargo test tasks::tools`, `web/test/e2e_liveboard.mjs` (draft restoration during a read failure)
- [x] AC-110 — `cargo test page::projects`, `scripts/e2e_core.py`, `web/test/e2e_projects.mjs`, `web/test/e2e_livelistplace.mjs`, `web/test/e2e_liveboard.mjs`
- [x] AC-111 — `cargo test tasks::ops`, `web/test/e2e_liveboard.mjs`, Find in TODO's head in `web/test/e2e_boardpanel.mjs`, a phone's in its head in `web/test/e2e_boardphone.mjs`
- [x] AC-112 — `cargo test tasks::ops` (a card of its own in every column but TODO, counted where it is listed), `cargo test tasks::query` (a parent FAILED or waiting with a subtask open listed and counted in TODO), `cargo test tasks::family`, `web/test/e2e_liveboardtasks.mjs` (the key off: a card outside TODO saying whose, under its parent in one column, its head's count; a waiting parent in TODO saying its status), `web/test/e2e_liveboardids.mjs`
- [x] AC-113 — `cargo test tasks::ops` (a task whose session could not follow goes back; a task in progress fails when its session closes), `cargo test dispatcher::closed` (who closed it, a close that failed, a server started anew), `scripts/e2e_roles.py` (closed by a manager), `scripts/e2e_resume.py` (closed in tmux; the last session of a server), `cargo test tasks::marks` (`terminumd/src/dispatcher/closed.rs`), `web/test/e2e_liveboard.mjs`, `web/test/e2e_liveboardedge.mjs`, `web/test/e2e_taskmarks.mjs`
- [x] AC-115 — `cargo test tasks::tools`, `cargo test tasks::ops::tests::ac115` and `cargo test settings::tests::ac115` (the agents' limit: 10000 by default, as configured, wrong values), `cargo test cli::mcp`, `web/test/e2e_livenotes.mjs`, `web/test/e2e_livearchived.mjs` (archived moves and results refused; unchanged history)
- [x] AC-116 — `web/test/e2e_livenotes.mjs` (Convert to task from the list and the bar, Cancel, a refusal, Create, pressed twice, two tabs at once, the link to its line; `node web/test/e2e_live.mjs notes`)
- [x] AC-117 — `cargo test tasks::marks`, `web/test/e2e_livedispatcher.mjs`, `web/test/e2e_tasklines.mjs` (the tiles too), `web/test/e2e_bannerproj.mjs` (its project), `web/test/e2e_askfold.mjs` (the counters), `web/test/e2e_boardphone.mjs` (the board's counters, their pulse)
- [x] AC-118 — `cargo test tasks::archiving`, `web/test/e2e_liveboardtasks.mjs`
- [x] AC-282 — `web/test/e2e_dlgkeys.mjs` (⌘⇧↩ sends and runs, Close closes, a refused one stays), `web/test/e2e_liveboardpool.mjs` (the real page: ⌘⇧L archives and closes the window, Bring back keeps it)
- [x] AC-119 — `cargo test tasks::store`
- [x] AC-136 — `cargo test tasks::tell` (fresh settlement with and without background work, a new prompt), `web/test/e2e_liveboardedge.mjs`, `web/test/e2e_livebackground.mjs` (monitor-only Stop, work ending, immediate failure), `web/test/cardstate.test.mjs` (its background work)
- [x] AC-296 — `cargo test tasks::failure` (each cause, an agent's move with and without its reason, `waits_for`, a session that did not start with its command, its agent and its routine, a failure kept as it failed, one anew, the reason's own line, no move to FAILED but by `fail`), `cargo test dispatcher::runs` (a run that ends before its agent takes its tasks), `cargo test tasks::store::failure_tests` (the upgrade), `cargo test tasks::tools` (`move_task`, `get_task`), `cargo test tasks::marks` (the line's reason), `web/test/e2e_taskwin.mjs` (`node web/test/e2e_all.mjs webTaskWin`: what leads, the three labels, the card's color, long steps, the command a session did not start with), `web/test/e2e_livenostart.mjs` (that command on the real page, its agent's window, Run on it), `web/test/e2e_liveboard.mjs` (`node web/test/e2e_live.mjs board`: the real page and terminumd, a task whose session closed)
- [x] AC-133 — `web/test/e2e_taskrun.mjs` (an Agent answer whose body stalls while Run waits), `web/test/e2e_taskclose.mjs` (pending reads after ×, Esc and Back; a deliberate reopen; a Save press under a refresh), `web/test/e2e_liveclose.mjs` (a real subtask read held while its parent's window closes, a real change under a Save press, two quick field changes with the first answer held, a stalled text Save with a queued field change, a refused one going back, a text saved under a comment's edit; `node web/test/e2e_live.mjs boardtasks`), `web/test/e2e_liveboardedge.mjs`, `web/test/e2e_liveboard.mjs`, `web/test/e2e_liveboardbusy.mjs` (a file that lands late; alone: `node web/test/e2e_live.mjs boardpool`) (`node web/test/e2e_live.mjs board` also measures §9's budgets on AS-112's tasks: `liveBoardScale`)
- [x] AC-134 — `web/test/e2e_liveboardsession.mjs`, `cargo test page::plans`
- [x] AC-139 — `cargo test page::projects`, `cargo test tasks::folder`, `web/test/e2e_liveboardagents.mjs` (a 200-character folder, the picker up, in, Cancel and Choose), `web/test/e2e_boardtype.mjs` (the cog with one project and with several, tabs inside a phone)
- [x] AC-135 — `web/test/e2e_liveboardsession.mjs`, `web/test/e2e_liveboard.mjs`, `web/test/e2e_dock.mjs`
- [x] AC-148 — `cargo test tasks::slugs`, `cargo test tasks::store` (an older store), `web/test/e2e_liveboardids.mjs`
- [x] AC-149 — `web/test/e2e_liveboardids.mjs`, `web/test/e2e_taskwin.mjs` (the parts, the kinds' bars, what leads, a change while open, the heading's count, the folds), `cargo test tasks::folds`, `ui/test/said.test.mjs` and `web/test/e2e_said.mjs` (label lines as sections)
- [x] AC-150 — `web/test/e2e_livenotes.mjs` (counted, listed, the task window on the session page), `web/test/e2e_livenostart.mjs` (a routine's and an agent's window by address), `cargo test tasks::ops` (a restore, a server started anew)
- [x] AC-203 — `web/test/e2e_boardrail.mjs` (`node web/test/e2e_all.mjs webBoardRail`: 1900 px and a phone), the rails' column and a tablet's in `web/test/e2e_boardpanel.mjs`, Routines' strip in `web/test/e2e_liveschedules.mjs`
- [x] AC-120 — `cargo test tasks::tools` (pages, a host's file), `scripts/e2e_remote_agents.py` (get_file on a host, with files off), `scripts/e2e_remote_sshd_agents.py`
- [x] AC-145 — `cargo test tasks::tools` (refused with what to do, the template), `cargo test tasks::template`, `cargo test cli::mcp`, `web/test/e2e_livenotes.mjs`
- [x] AC-154 — `cargo test tasks::groom`, `cargo test ac157_a_finished_task` (the archive of a task a human's RUN holds, open and DONE), `cargo test cli::mcp` (the tool offered, its shape checked, its size)
- [x] AC-314 — `cargo test tasks::ci`, `web/test/e2e_ci.mjs`, `web/test/e2e_liveci.mjs`
