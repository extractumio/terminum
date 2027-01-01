# Using terminum

Commands, the page, tasks, your own tmux, other devices, remote hosts, configuration. Overview and
install commands: [README](../README.md). Exact behavior and limits: the specs
([docs/README.md](README.md) says which).

## What it is

| Part | What it does |
|---|---|
| **terminumd** | One server on `127.0.0.1:48080`: drives a private tmux server (`tmux -L terminum`) and each remote host's tmux, serves the page ([how the parts fit](ARCHITECTURE.md)). |
| **The page** | Session list with coding agents' states; terminal (keys and mouse reach full-screen programs); code, Markdown, diagrams and tables rendered in the output; folds, bookmarks, search, hot keys for phones, paste and upload. |
| **The Files panel** | Tree of the shown pane's folder; viewer and editor with highlighting; create, rename, Trash, live refresh. |

**Files**

- Rendered: Markdown with Mermaid, JSON and YAML as a tree, CSV and TSV as a table ("Source" shows
  the text); pictures; PDF, video and sound in the browser's own viewer and player (AU and AIFF
  decoded where it cannot play them).
- MIDI plays with the bundled General MIDI SoundFont, or yours: `~/.terminum/soundfont.sf2` or
  `midi.soundfont` in settings.json.
- Open folder (the header's folder-and-magnifier button): type a full path, `~/…` or a path
  relative to the shown folder, Return: the tree shows it instead of the session's folder, also
  after a `cd`, until Back (the arrow beside it). The folders opened so are listed under the field,
  the newest first: press one, or ↓ ↑ and Return; typed words narrow the list, × forgets one.
- Esc in View returns to the terminal; Esc in the tree hides it and keeps the keys there (Enter,
  Esc, ↓, Enter… walks the files).
- Wide window: docked beside the terminal, open or closed per session, width by dragging its
  border. Phone: a
  view of its own.

**Sizing**

- The page that opens a pane, comes to the front or types sizes it to its view (45×14 to 240×70
  cells). Text is never scaled: it re-flows; a full-screen program is drawn as its grid, scaled
  when wider.
- Where a coding agent (Claude Code in its default TUI) draws on the normal screen, looking
  changes nothing: only typing sizes its window. Such an agent prints its answer again at every
  new size, and tmux's history would hold it twice. Until you type, the pane is re-flowed to
  your view. A phone or a tablet never makes such a window narrower, typing included: it keeps
  re-flowing the window a computer sized, so going from the computer to the phone and back
  prints nothing again; a session started on the phone gets the computer's width at the
  computer's first key.
- In a window of several panes the one you look at is zoomed, the layout kept; only typing
  shrinks the window. Your own tmux, or a tmux client showing that window, keeps its layout
  unzoomed.

**Sessions outlive everything**

- Terminals live in tmux; terminumd comes back after a crash (launchd).
- After a reboot or a killed tmux server, sessions, windows, splits and folders are restored:
  terminum's, each host's, and attached sessions of your own tmux (`"restore": true`).
- A task Dispatcher was running, in progress, goes on by itself in a new window, its agent told
  the session was resumed; one waiting for you, or a window you closed, does not. A second end of
  that tmux server within the hour resumes nothing: those tasks are FAILED, and RUN resumes them.
- Each session's last 300 lines are kept (`"lastLines"`: up to 2000, 0 for none and to delete
  them) in `~/.terminum/state/lastlines/` (private, not in Time Machine) until the pane closes: **Show Last 300 Lines** in the
  row's menu. A full-screen program's screen is not kept.

## Install

Commands: [README](../README.md#install). What they do:

- **Installer**: checks the release's signature; installs into `~/.terminum/` (`builds/<build>`,
  `current`, `bin/terminum`, `daemon/terminumd`); loads the launchd agent `io.terminum.terminumd`,
  which holds the page's port ([SECURITY.md](../SECURITY.md)).
- **Folder prompts (macOS)**: during the install, on the Mac's screen, once per folder: may
  terminum's terminals read
  Desktop, Documents, Downloads and each cloud folder (`~/Library/CloudStorage`). Allow covers
  every shell and agent and stays across upgrades. The install waits 5 s and names the folders
  still asked about; `terminum folders` asks again and waits. Refused: System Settings › Privacy & Security ›
  Files and Folders.
- **iCloud Drive** (`~/Library/Mobile Documents`) stays closed: macOS refuses it without Full Disk
  Access and never asks. Keep work in Documents, Desktop (also when they sync to iCloud) or
  `~/Library/CloudStorage`.
- **tmux server started by another program** (an older build, a build run by hand, `tmux -L
  terminum` typed in Terminal): macOS judges the terminals by it, and `terminum status`, the
  install and `terminum folders` say so. Restart it at a quiet moment (reboot, or `tmux -L terminum
  kill-server`): sessions, windows, splits, folders and projects come back; programs do not
  (`claude --continue`, `codex resume --last`).
- **Linux**: the systemd user service `io.terminum.terminumd` (`~/.config/systemd/user/`), started
  at every login; restart, upgrade and uninstall end
  terminumd alone, never the terminals. Without linger everything ends at logout (`terminum
  status` says so; the command is in the [README](../README.md#on-a-ubuntudebian-server)). No
  Finder, no default apps.
- **From a checkout**: `make install` (Rust, Node 26, Xcode Command Line Tools;
  [CONTRIBUTING](../CONTRIBUTING.md#worktrees)).

## Use

```bash
terminum password             # the password every browser signs in with (8+ characters)
terminum open                 # the page in this Mac's browser: http://127.0.0.1:48080/
terminum status               # build, pid, port, password set, tmux servers and sessions, hosts, pages
terminum folders              # macOS asks now for the protected folders the terminals read
terminum signout              # every browser signs in again
terminum upgrade              # the latest signed release (--to vX.Y.Z); rollback; uninstall
terminum restart              # load the launchd agent again (a new port in settings.json; a port taken back)
terminum logs                 # terminumd's log (-n N, -f)
terminum hooks install        # Claude Code's and Codex's hooks and MCP server: states, plans, the board's tools
terminum import               # workspaces, bookmarks and hosts of iterm-enhancer
terminum help                 # every command
```

Every browser signs in with the password ([SECURITY.md](../SECURITY.md)). `tmux -L terminum attach`
in any terminal shows the same sessions.

### Move to another server

Stop terminumd, then make a copy of its state for the new server, with every place renamed: this
machine's tmux becomes a host's, a host's may become the new server's own, and a host left behind is dropped
with everything it held.

```bash
terminum relocate --from ~/.terminum --to ~/moved --server local:terminum=mac:default \
  --server devbox:default=local:default --drop ci
```

It writes a new folder outside the source and only reads the source; it refuses a running server, unless
`--rehearsal` makes a copy that can run beside the live one and act on nothing. Start a rehearsal copy as
`TM_HOME=<the copy> TM_PORT=<a free port> terminumd`, never by `terminum install` or `restart`: it refuses to
start without `TM_PORT`, with `TM_APP_DIR` or `TM_PASTE_DIR` outside it, or with `TM_TMUX_SOCKET`, each of
which would point it at the live installation. A dropped host's rows, entries and bookmarks
go, but free text that mentions it (a task's body, an event, a report) and attachments stay: the report lists
where. Sign-ins are not copied: set the password again. The report names this machine's sessions
the new server will list. One made just before the stop, or any made while `restore` is off, may be missing: compare
with `tmux -L terminum list-sessions` here and add it there with `terminum tmux attach <session> --host mac`. The new server runs plain
`tmux` on a host, so it reaches these sessions only once that command does there. What moves and what is refused:
[terminum-lifecycle.md](specs/terminum-lifecycle.md) AC-297.

To split an installation, make two copies from the stopped state: the new server's, keeping only the
projects that move (by their ID letters or ids), and this machine's, without them:

```bash
terminum relocate --from ~/.terminum --to ~/moved --keep-project API --keep-project WEB \
  --server devbox:default=local:default --history old
terminum relocate --from ~/.terminum --to ~/pruned --drop-project API --drop-project WEB --same-machine
```

`--history old` keeps what the moved projects did in this machine's own tmux (their runs, messages and
inputs) as history of a machine "old" the new server never reaches; `--drop local:terminum` instead
deletes it, and the report says per project how many rows were kept and lost. Work still going on here (a
run, an integration, a Supervisor round, a task in progress linked to a session here) refuses the copy:
end it first. A host no kept project names is dropped from the first copy; drop one only the removed
projects used from the second with `--drop`. With terminumd stopped, put the pruned copy in place of `~/.terminum`. The two are
separate installations from then on and are never merged back.

## The page

### Keyboard shortcuts

- **A window's buttons**: in a dialog, a task's window, + Session's box or a report in the Inbox,
  press ⌘⇧ and a button's underlined letter (Ctrl+Shift on Linux and Windows), also while you type
  in one of its fields. Run is ⌘⇧↩ (Ctrl+Shift+Enter), Cancel is Esc, and ⌘↩ in a text field keeps
  it (Save, Send). Example: + Session's Discard is ⌘⇧D, Start ⌘⇧S.
- **The letters**: one rule gives them, so the same label keeps its letter. Only A B D F G H L O S
  Y are used: the other letters belong to the browser (⌘⇧T, ⌘⇧N, reload), its developer tools, the
  system or text editing (⌘⇧Z redo). A button with none of these letters has no key.
- **The list**: ⌘/ (Ctrl+/), Settings → Keyboard shortcuts… on the session page, or the keyboard
  button at the top of the board. It shows the open window's keys and the page's.
- With no window open, every key goes where it went: the terminal gets them all.

### Session list

| Thing | What you can do |
|---|---|
| A row | Hatched = unread (its agent ended a turn nobody saw). Its bar pulses while its agent works; a flashing ? = it waits for you, a red triangle = it stopped on an error, a quiet terminal mark = done, with a shell or task it started still running. Clone opens a window beside it in its folder. |
| Reorder | Drag a row, or a group's or a project's header. |
| A row's menu (right click; touch: rest a finger, lift) | Clone, Add to Project, Mark as Unread or Read, Diagnostics…, Split Below, Right, Left, moves, Move to Session, Close. |
| Diagnostics… | What terminumd and tmux see of the pane, for a bug report. It holds the pane's folder, host and title: check before sharing. |
| A tmux session's group | Header buttons: copy, import, [+], ⋯. Menu: New Window, moves, Close Group. A host whose sessions all stand in one project is a line at that project's foot, "devbox  connected", its state and Reconnect there when it drops; spread over projects it is one line saying where they are ("devbox  2 sessions in API, Web"). |
| A project | A named, colored group of sessions, the same on every browser; [+] opens a window in its folder, the board key its tasks on the board. Menu: New Window, Rename, moves, Delete Project (its sessions and tasks go to Default), Close Project (closes its sessions, keeps it); both ask. |
| Under the list | New session, Bookmarks / Reminders, Add host, Attach tmux sessions. |
| The header's ⋯ | Settings. |
| Tip of the day | At the list's foot on a computer: Next, × (until tomorrow), Turn off. Settings brings it back. |

The list has your own sessions. A session Dispatcher runs a task in is not listed: open it from its
task's card on the board (the session's row on the card), and it stands in the list while you look
at it. Settings' **Show task sessions** lists them too, on every browser (`page.taskSessions` in
settings.json). A session you gave up on or let go of is yours again, and listed.

Claude Code in a worktree: its row, the header's folder, the Files tree and the paths it prints
follow it. Off: Settings' Follow the agent's folder (this browser); `page.followAgent` in
settings.json (browsers that did not choose).

### Terminal

- **Header**: the pane's folder (the copy button copies its path), tmux's `session:window`, what
  runs there.
- **Quick shell**: the header's button (or the menu's Quick shell below / on the left) opens a
  shell beside the shown pane, in its folder: drag its edge to size it, ⇄ moves it, × closes it. It is a tmux window, listed under its
  pane.
- A Markdown reply from Claude Code or Codex has one toolbar for its introduction, sections, tables, and closing text. **Copy** copies the document. **Raw** shows the original terminal rows. Click a file path, a Markdown file link, or an image description to open it in File on the session’s host.
- **The view's menu**: 20 color schemes (one for all browsers, in settings.json), the Markdown
  text size, the history lines of new
  terminals.
- **Sent history** (the speech bubble under the split): what you sent in the pane's folder, newest
  first (↑ older, ↓ newer); Jump to message, Insert into chat (no Enter). The blue number under it: the tasks made in
  this session.
- **Side marks** (wide window, the right edge): your messages (white), ends of the agent's answers
  (pale blue), bookmarks (orange), reminders (pink), quotes you asked about (a blue wave); press one to go there. Off in Settings.
- **Ask**: select text, press the blue speech bubble with a question mark, type a question: Add to
  Chat puts the selection as a numbered Markdown quote (`> Quote #0007`) and your question into the
  input, without Enter. The asked text keeps a light blue wavy line.
- **Full-screen programs with the mouse** (Claude Code's fullscreen mode, vim with `set mouse=a`,
  mc): drags and clicks are the program's. When it copies its selection to the clipboard (OSC 52),
  the page shows Copy, [+] and Ask by it. Hold **Shift** while dragging to select in the browser
  instead.
- **Idle agents' exit** (Settings: "Exit idle agents after, days"; off until set): a Claude Code or
  Codex idle at an empty box, in a pane nothing of yours showed for that many days, is ended
  (Ctrl+C twice, then `/exit`); never one that works, asks, holds a draft or is Dispatcher's. Its
  pane then shows a `Resume:` line with the options it had (`specs/terminum-agents.md` AC-153).

| Key | Does |
|---|---|
| ⌘[ ⌘] | Back and forward through the last 20 sessions shown |
| ⌘F | Search the history |
| ⌘B | Open or close Files |
| Option or ⌘ with ↑/↓ | Page up and down |
| Page Up, Page Down | In Claude Code's classic TUI (`/tui classic`), page the history, which it does not page itself; with Shift, Option or Ctrl, and anywhere else, the program's |
| ⌘Z, ⌘⇧Z | The program's undo (Claude Code, zsh, bash, fish) and redo (fish) |
| ⌘X; Backspace, Delete | Cut or delete the text selected in a coding agent's input |
| Ctrl+Shift+V, Ctrl+Shift+C | Paste clipboard text and copy the terminal selection. On by default on Linux and Windows. Turn off the shortcut pair in Settings to send both keys to the program. |

**On a phone**

- The floating buttons but the keyboard's two fold into ⟨…⟩ at the top right: a tap shows them
  for 3 s.
- A selection shows the page's Copy, [+] and Ask instead of iOS's menu.
- On the input: hold a finger half a second and lift for Cut, Clear, Paste, Copy, Undo, Redo; a
  quick swipe right is →, left is Undo; two taps select a word.

### Paste, drop and upload

| You do | You get |
|---|---|
| Paste a screenshot into the terminal (⌘V) | Saved in `~/.terminum/tmp` (on a host: the host's), its path pasted; Claude Code takes it as an image. |
| Drop files or folders from Finder on a session of this Mac, in this Mac's browser | Their own paths at the input, quoted, no Enter. Nothing is uploaded, at any size. |
| Drop a file anywhere else (a host's session, a phone, from a browser or Mail), or Upload | Uploaded as a screenshot is, its path pasted; up to 100 MB (larger: give its path; in Finder ⌥⌘C copies it). |
| Drag files or folders from Files onto the terminal | Their paths at the input, quoted, no Enter; a selected row brings every selected row's. |
| Drag files from Finder onto the Files tree | Uploaded into the folder under the pointer (below the rows: the root), on this Mac or the pane's host. A name already there asks Keep Both or Skip. |

### Bookmarks and reminders

- **A reminder** is a bookmark with Reminder picked in its dialog. Its bell comes up when the
  session's agent ends a turn; the terminal's top says so for 4 seconds ("api: 16 reminders, 3
  new").
- **They show** only in the session they were made in. Bookmarks / Reminders under the list holds
  them all; after their session closes, only there ("orphaned").
- **The window** (the bookmarks' button; the bell opens it with open reminders only): the list on
  top, the chosen one's content under it. ↑ ↓ choose, Enter shows it in the terminal, Resolve or
  Delete settles one (Undo for 5 seconds), Esc closes.
- **Quote in chat** pastes a bookmark's or a reminder's note and text into the session's input, no
  Enter. **Convert to task** makes a task in TODO.
- **Limits**: 300 bookmarks and 100 open reminders (a save past them says so). Coding agents'
  records: 50 bookmarks and 20 open reminders a session, their oldest going first (a banner says
  so). A resolved reminder is deleted after 30 days.

## Coding agents

`terminum hooks install` sets both up (refreshed at each upgrade, where you installed them);
`terminum hooks` says what is set up; `terminum hooks remove` or `terminum uninstall` takes them
out.

- **Hooks**: Claude Code (terminum's plugin, added with `claude plugin`) and Codex (entries in
  `~/.codex/hooks.json`) tell terminum when they work, wait for an approval or an answer, stop,
  fail or run subagents. Without hooks terminum reads their screens.
  When Codex asks to review new or changed hooks, a banner appears under the session header.
  Choose **Review hooks** (or open `/hooks` later). Press Enter on each event to inspect the
  full command and path. Press **t** in the individual hook's details only if you recognize
  and trust the command. The event list's **t** trusts all hooks, including other programs'.
  An update can add a hook, as the one before Codex's `request_user_input_async` (it lets terminum
  know of the question before the turn goes on): trust it once and start Codex again.
- **MCP server** (`terminum mcp`): the agent keeps its plan and works the board. Claude Code gets
  it through the plugin; Codex as one block in `~/.codex/config.toml` between `# >>> terminum: MCP
  server …` and `# <<< terminum` (the file backed up first, nothing else changed). An
  `[mcp_servers.terminum]` of your own, or a file changed during the install, is refused. Restart
  running Codex sessions. Check `/mcp` for `terminum: connected` independently of hook review.
  If startup fails, open the warning with F2 and check `/mcp verbose` for details.
- **Its tools**: the list holds only `search_tools`, `get_tool_info`, `execute_tool` and
  `update_session_plan`; every other tool is found by its action and run through `execute_tool`
  (`execute_tool("finish_task", {id, result})`). Outside a terminum pane the server offers no
  tools and costs nothing.
- **Notices when an agent starts**: when Claude Code or Codex starts where terminum does less, the
  first page that shows its pane opens a window once for that run, with the commands to copy (to
  start the agent again they are its own command line, an alias expanded, with one option added):
  - *full screen* (Claude Code's `"tui": "fullscreen"`, Codex on the alternate screen): no history to
    scroll back, no widgets, folds, find or copy of earlier output. Switch Claude Code with `/tui
    classic` (or `"tui": "default"` in `~/.claude/settings.json`); start Codex with `codex -c
    tui.alternate_screen=never`.
  - *Codex without terminum* (plain `codex` attached to a shared `codex app-server`): no state,
    plan, board or tools; restart it as the window says (also under "When the Plan pane is empty or
    wrong").

  Tick **Do not show again** to turn that kind off on every browser; **Agent notices** in Settings
  turns both back on (settings.json's `agentNoticesOff`). vim, mc and other programs never get one;
  nor do a host's panes.

### MCP call metrics

New `terminum mcp` processes write one JSON line per answered tool call to
`~/.terminum/logs/mcp-calls.jsonl` on the machine running the client. A running process keeps
its build until the client reconnects. Files rotate as terminumd's own log
(`terminum-lifecycle.md` AC-196). Argument values, session IDs, response text and unknown names stay out.

To measure the error rate for calls reaching this server, use jq in the logs folder. The first
table groups by client and build. The second ranks failures by inner tool, role and schema.

```sh
cd "${TM_HOME:-$HOME/.terminum}/logs"
jq -rs '
  map(select(.outer == "execute_tool")) |
  (group_by(.client,.build)[] |
    length as $n | (map(select(.error)) | length) as $e |
    [.[0].client, .[0].build, $n, $e, 100*$e/$n]),
  (map(select(.error)) | group_by(.client,.build,.role,.tool,.schema,.outcome) |
    sort_by(-length)[] |
    [.[0].client, .[0].build, .[0].role, .[0].tool, .[0].schema, .[0].outcome, length]) |
  @tsv' mcp-calls.jsonl*
```

`client` is the recognized handshake family or `unknown`. The external namespace and calls
blocked by the client are invisible here. Compare like tools, roles and builds. `schema` is
the first 16 hex digits of SHA-256 over the role's input schema, or null when unavailable.
`missing` lists absent required fields and `extra_fields` counts unrecognized keys.
`error` counts MCP errors, including local validation and server refusals. A `comment_only`
outcome means the server kept a comment but left the task open.

Retries are estimates over five minutes in one connection, role, session (when supplied)
and tool. Success resets the counters. `attempt`, `corrections` (changed submissions after a
failure) and `schema_repeats` (schema reads after the first) are cumulative. `success_ms`
includes time between attempts. `duration_ms` and `response_bytes` cover one call and its
JSON-RPC reply excluding the newline. A request for several schemas counts as one call.

## Tasks

The board: `/kanban/` (Kanban among the sections, top left). A task has an ID (TERM-7), a type, a
severity, an owner, a project, Markdown text and comments, files, subtasks, and stands in TODO, IN
PROGRESS, WAIT FOR HUMAN, FAILED or DONE.

The session list shows up to three linked task IDs beside a session title. Select **+N** to
choose from the remaining tasks. A narrow sidebar leaves more IDs in this menu.

### The board

- **Columns**: TODO is always shown; the others share the rest under tabs with counts (a phone:
  one column). WAIT FOR HUMAN and FAILED also show in a line on both pages.
- **A FAILED task** opens with **Why it failed** first, in red: who failed it and when, the reason,
  **Recoverable** or **Not recoverable**, and what to do to run it again (most often: press Run,
  and it goes on in its agent's conversation). When its session did not start, it also shows the
  command line that was run; press the agent's name there to change that command, then press Run.
- **A card** carries its session's row (a press opens the session), its CPU, memory, running time
  and tokens, and its subtasks as boxes. TODO and DONE cards are one line: a press unfolds one, a
  second press opens its window.
- **A subtask** is a card of its own in every column but TODO, saying whose it is; in TODO it
  shows on its parent's card, or as a card with **TODO subtasks** pressed. A parent FAILED or
  waiting for you with a subtask still open stands in TODO, its card saying its own status.
- **Order**: per column, recently updated first, or priority then recently updated (the default);
  kept per project in this browser. A drop inside a column changes no order; a drop on an agent
  runs the task.
- **Projects**: the key in the head chooses one; the pencil on its row, or New project…, opens its
  window.
- **CI/CD** opens in the project window (Kanban → project cog → CI/CD). Install and sign in
  to `gh` with `gh auth login` for GitHub.com or `glab` with `glab auth login` for GitLab.com
  as the user running terminumd, on that machine. Choose the provider, enter `owner/repository`
  or `group/subgroup/project` and press **Connect**. Who can use that account: `SECURITY.md`
  "Project CI/CD".
  - **Pipelines** shows running and recent runs. **Jobs** shows the step or stage and links to
    the provider for logs. **Cancel run** stops a run. **Retry** reruns a GitHub workflow or
    retries failed or canceled GitLab jobs. The view refreshes every 30 seconds while visible.
  - **Pull requests** or **Merge requests** lists open requests with matching commits from
    those runs. A merge-result pipeline may use another SHA. Follow the request link to review
    the diff and all checks. **Merge** submits the reviewed head. **Reject** closes the request
    without merging or deleting its branch. Review the confirmation before either action.
  - **Disconnect** removes the project's link. The CLI stays signed in.
- **Agents** stand over the columns. Each project has its own pool (the Agents tab of its window).
  An agent's window: its subscription stripes and reset times, its tokens of 7 and 30 days, its
  live sessions with their tasks.
- **Limits** under the session list, on both pages, on a computer's window: for the machine the shown session runs on and
  its project, redrawn for each session you show (no session: this machine),
  a bar for each subscription window (5h, week, a month when the account has one): the fill is
  what is used, under it the window's name and when it resets; then the agents' own token limits, in two columns where the list is wide enough. A subscription is told by its agent's mark, its name and machine in the hover; limits of a machine other than the shown session's stand under that machine's name. A kind whose account has no subscription limits
  says "no limits", one whose usage command failed "not read", as does the shown session's agent when
  nothing read it on that machine. Hover a bar for its percent and the details. Machines signed in
  to one account show the same numbers, the newest reading, and the hover says which machine read
  it. A kind no longer asked on a machine (no session of it in the list, no pool agent there)
  keeps that machine's own last numbers and drops out once they are two hours old.
- **Sections**: Agent Pool, Routines and Task Management, each named on a rail at its left. The
  pool's and Routines' rails fold their section to one strip that keeps its +; each section's +
  tile follows its last card.
- **+ Session** on an agent's card opens a box under the pool: type a prompt, paste or add files,
  drop task cards to name their IDs; Start folds the box, opens that agent's session and types the
  prompt once; the board stays, a line under the pool links the new session; a failure opens the
  box again with the draft and the reason.
  The list head's + Session starts one in the project in view, with nothing typed.
- **New task**: + New task in TODO (drop or paste files in), a file dropped on the board, a
  session's menu, a terminal's selection (New task from selection), Convert to task on a bookmark.
  ⌘Enter in a text keeps it.
- **A task linked to a session** shows on its row; when you move it, its agent hears of it at its
  next tool call.

### A task's window

- **Layout**: the task, its subtasks (+, Add existing, Make it a subtask, ×), then comments and
  history as a conversation, the comment field last. What waits for you (a question, a result, a
  failure) comes first.
- **Keys**: Save keeps your comment. When Run continues a task, it sends your saved comments since
  the previous Run, followed by the comment in the field, and the window closes: to answer a task
  waiting for you, write the answer and press ⌘⇧↩. Close (⌘⇧L) takes the task off the board and also closes the window. Run from
  scratch is on the Status line.
- **Comment notices** reach the open session's agent through its hooks. The next prompt or tool
  call carries the task ID and who wrote the comment. The agent reads the comment in `get_task`.
  A notice that waits outlives a restart of terminumd. With older hooks, it waits for a tool call.
  Restart Claude Code or Codex to load updated hooks, and trust the changed UserPromptSubmit hook in
  Codex's `/hooks`. Run has the agent act now.
  Each comment says "told the session", "waiting to tell the session" or "not told the session"
  (the history line says why). A session's
  own agent hears nothing of its own comments.
- **A fresh start** (the first Run, Run from scratch, a manager's `run_task`) carries the humans'
  and the project's manager's comments in its words; agents' comments only by a count, to read
  with `get_task`.
- **Details**: Type (Feature, Bug, Debt, Story; also set by the title's first word), an External
  link (http or https), a Target, Blocked by and Follow-ups (tasks of the same project, each with
  a reason; kept and shown, nothing waits on them).
- **ID**: the project's letters and a number. The letters come from the project's folder and can
  be changed in its window; an old ID (T-12) and the window's 8-character id still find the task.

### Running a task

A task moves only by running.

- **Start**: drop it on a free agent (⌘+press selects several), add a message, press Run; or Run
  in the new-task window.
- **Dispatcher** opens a window, types the task when the agent's box is empty, moves the card,
  closes the session 5 minutes after it ends.
- **The agent's command** runs as you wrote it: put the permissions it needs there (`claude
  --dangerously-skip-permissions`). Dispatcher adds only the inline TUI, Codex's own process, and
  the effort; Run's window shows the whole line. A Claude Code command with its own `--settings`
  gets none added: set `"tui": "default"` there. Without permission prompts, allow `execute_tool`
  (Claude Code: `--allowedTools mcp__plugin_terminum_terminum__execute_tool`): that allows every
  task tool. Codex needs
  terminum's hooks trusted in `/hooks`.
- **Budget**: the agent gets the task's Budget in minutes, is told at the start and the end, and
  is ended at the limit.
- **Memory**: a session over the project's limits is warned, then ended (4 and 8 GiB unless set:
  `dispatcher` in settings.json, or the project's Memory limits tab).
- **A question** comes with `ask_human` (why you are needed, the recommended answers, the whole
  issue). The task waits in WAIT FOR HUMAN and its session closes. In the task window, press an
  option to answer at once; with several questions, pick an option for each (a line counts them)
  and press Send choices. Continue with Recommended takes the agent's recommended options, and
  Answer sends what you wrote. The answer resumes the same conversation. In a session you opened
  yourself that cannot take it now (its agent works, its box holds a draft), the answer is kept: the
  card says "answer kept for its session", terminum sends it once the session can take it, within 24
  hours, and Cancel answer in the task window takes it back. For an ordinary question, a task with no word
  from you for 24 hours is FAILED with "No answer in 24 hours."; its question stays, and a
  comment with RUN still goes on in that conversation. A comment you save starts the day again.
- **A manual check** stays in WAIT FOR HUMAN as a reminder without a deadline. Under Check when ready,
  follow the steps and press Accept and close when satisfied. Your optional comment stays on the task.
  It moves to DONE without running an agent. For an older question that timed out, choose Keep as
  reminder if only your check remains. Agents mark these checks with `ask_human`, `closes: "yes"`.
- **A report** for you to read (a review, an audit, an answer) goes to the **Inbox** by
  `create_report`, and the task is DONE as any; a schedule's result becomes one by itself. See
  "The Inbox" below.
- **A wait for another task** comes with `wait_for_task` (a prerequisite whose change it needs;
  work that only overlaps another task's just integrates): the prerequisite joins the waiting task's Blocked by. Project Auto-Dispatch starts an eligible TODO
  prerequisite in either picking mode. With Auto-Dispatch off, a wait tracks work started elsewhere. The waiting task stays in TODO ("waits for TERM-9") and its session closes; once TERM-9 is DONE Dispatcher goes on
  with it in the same conversation, no one asked. Only a task it waited for that ends FAILED,
  archived or deleted comes to you.
- **The result** comes in fixed sections (Outcome, Done, Checked, Not done, Needs a human, New
  tasks, Tasks changed, Issues and discoveries, Further recommendations), in the project's
  "Language of agents' writing on the board" (empty: English), also used for its tasks and
  comments. What the agent noticed becomes tasks.
- **Subtasks** not DONE run in the same session, in the agent's order, the main task last; one
  that cannot be done fails with the main task, and Run again runs what is left.

**Queue**

- Run on a busy agent offers Add to queue: the task starts when a slot frees. New waits join last,
  whatever their severity.
- The agent's "queued" key opens the queue: drag or use the arrows to reorder, the cross to take
  one out (also Stop waiting in the task's window).
- A manager moves a waiting run to the front with `promote_queued_task {id}` (the primary task
  `list_runs` shows): the same agent and conversation; slot limits still apply.
- Sessions waiting in INTEGRATION do not count toward the at-once limits; a returned run counts
  again.

### Agents on the board

- **Tools**: `list_tasks`, `get_task`, `create_task`, `link_task`, `take_task`, `move_task`,
  `update_task`, `ask_human`, `wait_for_task`, `add_comment`, `attach_file`, `get_file`, `finish_task`, on every
  task of their project, except one a human's RUN holds in another session, until that session
  closes.
- **`create_task`** follows the project's template (its window: Template for agents' tasks).
- **An agent's bug** (type Bug, or a title starting `Bug:`) is never below P2 (its tools refuse
  P3): P1 or above with impact (lost or blocked work, a wrong result, a red main), else P2.
- **`update_task`** grooms the board: severity and parent of any task (a human's with a reason,
  kept as a comment); title, text and archiving only of tasks agents wrote. Your words and tasks
  are never reworded or archived by an agent.

### Auto-Dispatch

A switch in the board's bar, off by default: it starts a project's TODO tasks by itself. With
several projects shown the switch only turns it off; each project turns it on in its own window.

| Setting (the project's window, Auto-Dispatch tab; the bar's cog with one project shown) | As made |
|---|---|
| The agent that picks | none: choose one |
| An agent for tasks that name none | None: such tasks are left to you |
| Severities it takes | P0 and P1 |
| Minutes a task stands in TODO first | 10 |
| Tasks started in 24 hours at most | 10 |
| How tasks are picked: an agent's scoring, or priority and saved order | none: choose one |

- **An agent's scoring**: when slots are free, one more session of the picking agent scores the
  first tasks by RICE and starts the best, each on the task's Agent, else the default.
- **Priority and saved order**: P0 first, then saved rank, started by terminum itself.
- What a round leaves is passed over for a day. A task it started is started again only after you
  move or edit it.
- A failed round or two failed tasks turn it off; the switch says why.

### Schedules

Routines, the board's word for them, are a strip over the columns; its + opens one.

- **Fields**: title, text, project, severity, agent, When, a time budget (required), Paused. What
  the agent gets shows the prompt, the command and where it runs.
- **When**: every 1, 5, 10, 15, 20, 30 or 45 minutes, every N hours, every day, weekdays, chosen
  days of the week, a day of the month, once, or five cron fields; the Mac's local time; the next
  three runs are shown.
- **A firing** makes a task S_TERM-8 (S_ and the project's next ID), IN PROGRESS, never in TODO, in
  the project's folder, and runs it on
  the schedule's agent; its result has Outcome, Summary, Details and For the human, its task goes
  to DONE and the result waits unread in your Inbox as a report (every one stays), or it asks you
  with `ask_human`. Its card says SCH-1, its last report and how many are unread.
- **No run**: a firing while a task of it still runs is skipped (counted on the card); one while
  a task of it waits for room replaces that wait and, when that task never ran, its card (counted
  too), unless you ran that task yourself; one missed while the Mac slept is not run on wake; one
  that cannot start (no folder, no hooks, agent gone) fails its task and says why, and the next
  firing tries again.
- **Run now** starts one at once; the cadence stays.
- A schedule in Default runs in no project: its agent reaches only its own task. An agent keeps
  one slot for every two of its schedules not paused, shared by them; with no room, a schedule's
  task waits ahead of the agent's and project's other waits.
- You and a project's manager make schedules; a worker cannot.
- `/scheduled/` (Scheduled beside History): every firing, newest first, with the prompt that went
  in and the result that came out, or why nothing ran.

### The Inbox

Reports, what agents, routines and the Supervisor give you to read, stand in the **Inbox** at the
top of the board's session list and its phone's sheet (the session page has none): unread in bold,
critical in red and first, the count of unread in its head. Each row says its type (ok, attention,
failed, incident, digest, report) and who sent it ("From Routine Nightly deps · Opus"). WAIT FOR HUMAN keeps only what needs your answer.

- **Read**: press a report; its pane covers the agents, routines and columns
  (`/kanban/?report=R_TERM-7`, a link to share). Its body reads as the Files viewer shows a
  document: code highlighted, Mermaid diagrams drawn, an HTML report in a frame without scripts.
  Open 2 seconds, it is read. × or Esc gives the columns back.
- **Keys** on a row: ↑ ↓, Enter opens, U marks read or unread, Backspace or Delete archives. A
  right click (a long press on a phone) and the row's buttons do the same, and Copy link, Open
  source task, Open in new tab.
- **Archive** (under the report, on its row, Backspace) hides it at once with Undo; the clock
  button in the Inbox's head shows the archived ones, restorable for 30 days, then they go with
  their files.
- **Create task** under a report opens the new-task window filled with its title and message, the
  caret above them for your own words.
- **Alerts**: none, but for a critical report: a red line as a waiting task's, until you read it
  or close the line. With the project's Supervisor on, a critical report opens (or joins) its
  task's incident instead, which alerts once and links it; reading the report acknowledges the
  incident, and acknowledging the incident reads its reports (a snooze leaves them unread). A
  report alerts once: unread again later, it raises nothing. A Supervisor incident's own report
  alerts through the incident alone.
- **Ask** under a report: your message and the agent to send it to. By default its own
  conversation, when the report was made in a task's run: Send (⌘Enter) goes on in that task's
  conversation as Run with your words does; or a new session on one of the project's agents, your
  message its first prompt with the report's ID, its answer below the report. In its own
  conversation, "Opus is answering" until its agent answers below the report (it is unread again)
  or in a new report that follows it. A report of a session terminum did not start, a digest or an
  incident's offers only new sessions, and says where its own conversation is (an incident: its
  Talk).
- **Links**: a session's row wears an envelope with its unread reports, which opens the newest on
  the board; a report's ID in a comment opens it.
- **Find** on the board finds reports too; the Inbox follows the board's project.
- Agents report by `create_report` (title, summary, a Markdown body or an HTML document, files by `attach_report_file`,
  comments by `append_to_report`); a worker only on its own task, at most 10 an hour; a manager or
  the Supervisor also changes or deletes reports of its project. A report's ID, R_TERM-7, is in
  the project's count of task IDs.
- Agents tell you what got in their way in terminum, its tools or the project's rules by
  `send_feedback` (an issue or a suggestion), and may give an `intent` with the calls whose
  arguments do not say why. Nothing answers either and no page lists them: ask the project's
  manager session to read them ("list the agents' feedback", `list_feedback`, `list_intents`), or
  run `terminum tool list_feedback` in it.

### Integration

Off until turned on in the Integration tab of a project's window: the target, the Check, Publish
and After commands, the batch's size, and the pool's agent that reads a red check's log, with its
budget and prompt. The whole design: `docs/specs/terminum-integration.md`.

- A task's agent queues its commit with `integrate` (from a shell: `terminum integration queue
  <ID> --result-file <path> --wait`).
- terminumd builds batches of the commits, runs the Check on each, publishes a green one, and
  gives a red one to that agent, which returns the task that broke it, checks again or adds a fix.
- The INTEGRATION column shows the batch in work, then the queue, each card with its place or what
  it waits for; Pause and Batches… in its head; Integrate and Take out in a task's window, and Release… where [the Boss's work](#a-projects-boss) is held.
- When terminum's tmux server ends (a crash, a reboot), queued tasks stay queued; a Check, Verify
  or Publish runs again; an After does not, and a P1 task "After's outcome is not known for batch
  N", yours, asks you to check its work and do it by hand if it is not done.

### Managers and workers

- **Manager**: the session + Session starts for a project, or one you open in a project from the
  session list (a crown on its row). **Worker**: every other session but the
  Supervisor's and the project's Boss's.
- **A manager's tools**: run the project's tasks on its pool (`run_task`), follow them
  (`list_runs`, `get_task`), answer and run again (`run_task` with a comment), stop them; move one
  filed in the wrong project to another (`move_task_to_project`, by its ID letters: it takes that
  project's next free ID, the old one still finds it; on the board, the task window's Project); add,
  change and remove the pool's agents and the project's schedules, run a schedule now; list, read,
  type into and close the project's other sessions; read its numbers. A worker neither finds nor
  runs these.
- What a manager makes is in force at once and carries its name ("Opus · manager"); what it tells
  a worker is said to be the manager's, never yours.
- **From a shell**: `terminum tools` lists what the pane's session may run; `terminum tool <name>
  '<json>'` runs one.
- **From a program outside terminum**: a token in `TERMINUM_TOKEN`. `terminum tokens add <name>
  --role manager|worker --project <project> [--days N]` (in a terminal outside terminum) prints it
  once; `terminum tokens` lists them; `terminum tokens remove <name>` ends one.
- Roles guide agents; they are no wall against a program of yours ([SECURITY.md](../SECURITY.md)).

### A project's Boss

One standing session a project, on Claude Code, which terminum starts and keeps. It reads the project's
tasks, runs and numbers, its sessions and its files, and makes, changes, comments on and runs its tasks
by terminum's tools alone: it has no shell and no other tool.

- **Turn it on**: the project's window on the board, **Boss** tab: say whether a landing on the target
  reaches production (unanswered counts as yes), choose the agent whose model it runs, press **Turn on**.
- **Its row** is the first of the project's group, with a gold crown. Its menu has Restart, Past chapters…
  and Turn off; it has no Close. Only you type into it; no tool closes it.
- **Your text for it**: the same tab holds its constitution in five parts: Persona and tone; Goals and nevers; What stays the
  owner's; Standing rules; How the owner works. Each starts from terminum's own text, the goals from the project's charter where you
  saved one; change a part and press **Save text**, empty it to go back. At most 6,000 words, kept on this machine, never in the project's
  repository; a line that looks like a secret is refused. No agent can change it. The Boss reads it first in each of its
  conversations, with its notes, its last day and your last ten exchanges: press Restart to have a change read now.
- **Its conversation is renewed** before it grows long, after ten minutes without your typing there, or when its agent compacts it: terminum asks it for a
  note, clears it and gives it its text, that note and what is open again. A key of yours before that calls it off for ten minutes; what you type while the row says
  "Starting a new chapter…" goes in after. While you talk on in a long one the row offers **Restart**. **Past chapters** in its menu lists each with its dates and its note.
- **Ask it in its terminal**: it says your request back in one line, makes the tasks and runs them on the pool's agents; it objects once
  where the work is costly to undo or against a priority, and then you decide.
- It starts again after its agent exits, its pane closes or the machine reboots. After three failed starts
  within ten minutes it stops, its row says why, and a critical report says so once.
- **It reads every session of the project**, also those you opened: turn by turn from where it stopped, one
  turn's items, a search over the last 30 days, and keeps a card of each. It needs the agents' hooks
  (`terminum hooks install`); a session on a host also needs that host's files turned on in Files. It reads the text files of the project's
  folder, none named like a secret. Nothing it reads is written anywhere.
- **It types into the project's sessions**, yours included, under a first line that says "From the project's Boss, not the
  human.": only when a coding agent stands there with its turn over and its box empty, and nobody typed there for a minute. Else
  the text is kept, one a session, and typed once within 24 hours; the session's row says "A Boss's message waits", and the
  Boss panel lists each with **Cancel**. Prompt that session yourself and the kept text is dropped.
- **It asks a session where it stands**: terminum types its own words there for a report of at most 8 lines, under the same first
  line, only where that session is idle and has asked you nothing; the Boss gets the answer at once. A report neither reopens nor fails that
  session's task. A session with no turn for 50 minutes is asked only where the Boss says so, as the question makes it read its conversation again uncached.
- **It asks you** by a card on its panel, **For you**: what it is about, why you decide, what it recommends, the other options and
  what happens with no answer. The banner says "Billing's Boss asks you" in every browser. Take its advice, choose an option or write your own words: your answer
  reaches it at once. A task's question it prepares in a comment, and the task waits for you.
- **It answers a task's question in your place** only where the asking agent marked it operational and a line of your
  Standing rules settles it; the answer quotes that line. **Decisions** marks each such answer. Comment on the task, reopen it, or press **Wrong** on the row, and
  the Boss does nothing there for 24 hours.
- **A landing**: say that landings here do not reach production, and it may tell a session to land finished, green work. Else its words
  say that they are no go-ahead, and the integration queue holds the commits of its work: the card says "held: the Boss's work", and its menu and its
  window have **Release…**, for the very commit shown, and **Take out**. With integration off nothing is held; the Boss tab says so.
- **It wakes by itself** when a session's turn ended and nobody typed there for 5 minutes, when a task goes to WAIT FOR HUMAN,
  when a subagent has said nothing for 20 minutes, and when you add a remark in the Boss panel. What happens while it works, or
  while your own words stand in its box, comes together afterwards. While it is off nothing wakes it; turned on again, it is
  told of the last 15 minutes and of all your remarks.
- **A process left running on purpose** (a training run, a server you asked for) need not wake it: the session's agent marks it as
  expected until a time with terminum's tool `expect`, or the Boss does. Then the turn that left it wakes nobody, and the Boss hears
  when the process ended and when its time came. The Boss panel lists the marks under **Left running**; **Remove** takes a mark
  away and stops nothing. A job in a container or on another machine is known by its time alone.
- **It looks at the project by the clock**, every 15 minutes while an agent works or a plan is unfinished, else every 50: terminum
  lists what is off its plan (a silent or unanswered session, a late plan, a red target, a failed routine, an agent over its limit, a
  note past its time) and the Boss answers "on plan" or acts. Your draft in its box holds a look back, and its row says so. When it
  takes no look for two intervals its row says since when, its session is restarted once, and then a critical report tells you.
- **Turn off** takes its tools away at once and ends its agent when its turn is over. Runs it started or
  queued go on: stop them on the board.
- Its comments and runs carry its name ("Billing · Boss"). An agent it starts hears that no release, act on
  production, secret or change of rules may rest on its word: an instruction, not a wall
  ([SECURITY.md](../SECURITY.md#a-projects-boss)).
- **Its line** under its row says what runs, what landed today and what waits for you, which opens **For you**; when it is off, late or
  waits on your draft, that stands there instead. Without integration terminum does not know what lands and leaves that out.
- **What it is worth**: **Measure** in the Boss panel has the last 7 and 28 days beside the 28 before you first turned it on: how long
  tasks waited for you, its answers and those you reversed, its texts typed close to your keys, its looks and tokens. A number terminum has no source for
  says "Not known". Sessions you opened yourself are in no token count.
- **What it did**: **Decisions** in the Boss tab opens the Boss panel: each of its acts, done or refused, each event that woke it and each
  start and stop of its session, by day, with why it acted, what came of it and whether it can be undone. Keep the acts or
  its session's own life alone by the keys above the rows; **Add remark** keeps your words with a row and tells the Boss; a look's row has its answer and the tokens it took. No agent changes or deletes a
  row; terminum keeps them 180 days, also when the Boss is off.
- **Empty its journal**: **Purge…** beside Decisions says how many rows go, until which day, and what stays, such as a call still running or an
  answer you may still reverse. **Purge N rows** cannot be undone, and leaves a row of itself. **Deleted projects** below the rows
  links the journals of projects you deleted.
- **Run the project through it**: type in its session on terminum's page, and until that answer ends the Boss has a manager's tools: the
  project's setup, routines, the pool's agents, runs stopped, sessions closed (yours too), your tasks archived. Words typed in another terminal
  do not count.
- **Confirm**: in its own turns it can only propose such a call, on a card under **For you** that says it in words and shows it exactly.
  **Confirm** runs it once, unless what it is about changed since; **Decline**, or 7 days with no press, runs nothing. An agent's
  command and its spending limits come to such a card in your turn too. Decisions marks what ran on your word.

### Onboard a project

Type **onboard my project** in a Claude Code session of the project (terminum's plugin carries the
`terminum-onboard` skill once `terminum hooks install` ran). The agent reads the folder's rules,
docs, build files and git history, asks you once (Auto-Dispatcher, a weekly limit, which routines,
the Supervisor's level), then fills only what is missing (pool agents, routines, agents at once, an empty Supervisor
charter) and ends with what it set and the presses left to you. It changes the ID letters, language,
task template or memory limits only when you ask.

- **A folder in no project yet**: it asks you for one press, the session's row menu › Add to
  Project › New project…; the session is then the project's manager.
- **Yours alone, with their values in its summary**: the Supervisor's Enabled, Level, tiers and Design reviewer
  (Supervisor tab), Auto-Dispatcher (Auto-Dispatch tab), integration, the folder.
- **The charter** is written only while the Supervisor is off and its charter is empty or still the
  agent's draft; the Supervisor tab marks the draft until your Save. Otherwise the agent shows its
  draft in the chat instead.
- **Its tools** (a manager's): `get_project_setup` (the setup and what it lacks),
  `update_project_setup` (ID letters, language, template, agents at once, memory limits),
  `set_supervisor_charter`.

### Subscription limits on the board

Each agent shows two stripes: the used share of its subscription's five-hour window and week, one
reading for every agent of its kind. Its window says when each resets.

| A stripe | Means |
|---|---|
| Green, yellow, red | Under 40%, 40% to 90%, over 90% |
| "not known" | Nothing said it yet |
| "reset" | The window started anew since |
| "none reported" | The account has no such window (a Codex plan with a week alone) |
| "no limits" | The account has no subscription (an API key, Bedrock, Vertex); asked hourly at most |
| Faded | Read over two hours ago |

- **The usage command** reads them with no model call, so no tokens (one exception: a Claude
  Code that says no meters there, signed in by a long-lived token or on an account with no
  subscription, is then asked one word on its smallest model, a few thousand of its tokens an
  ask, while its line keeps `-p /usage --output-format json`): when terminumd starts, every
  10 minutes while a run of that kind works, when one of its tasks ends, hourly otherwise. It
  runs on this machine and, over ssh, on each host whose link is up, wherever a pool agent of
  that kind starts or the session list shows a session of it. A
  failure shows in the agent's window; the last reading stays, and it asks again every 10 minutes
  (hourly where only your own sessions run).
- **Defaults**: `claude -p /usage --output-format json --no-session-persistence
  --strict-mcp-config --setting-sources local` (none of your hooks run) and `codex app-server`
  (asked `account/rateLimits/read`). Change one, or turn it off with `""`, in
  `~/.terminum/settings.json`, for example when the program is not on terminumd's PATH:

  ```json
  "dispatcher": { "usageCommands": { "claude": "/Users/alex/.local/bin/claude -p /usage --output-format json", "codex": "" } }
  ```

- **Codex** also says its limits in its session log; terminum's hook reads them at each turn's end.
- **Claude Code** also says them to its status line. terminum never edits Claude Code's settings:
  add it yourself in `~/.claude/settings.json`, your own status line command after it as one
  argument:

  ```json
  "statusLine": { "type": "command", "command": "terminum statusline 'your own status line command'" }
  ```

  Alone, `terminum statusline` prints "5h 34% · week 21%". It sends terminumd only percents, window
  lengths and reset times, only from a pane terminum lists; with an API key, Bedrock or Vertex
  nothing is sent.

### Project Supervisor

On Kanban, select a project, open its settings and choose **Supervisor**. Each project starts
with the Supervisor off. To use a starter, open **Project template**, choose **Open-source tool**,
**Commercial app**, **Prototype** or **Internal tool**, and press **Fill settings draft**.
Review the never list, priorities, indicator targets, T2 and T3 paths, and standard probes before
you press **Save**. The template fills those fields and grants no command authority.
Use **Preview last month** in **Surface map** to see where the draft would have called for review.
You can also start with the default settings and leave the template unused.

Turn on the switch to scan the project's retained history. Use **Refresh scan** to see which
detectors can run and their calibrated thresholds. With fewer than
three weeks of history, ordinary findings have impact at most 1. The default Operator level
uses code alone until you choose tier agents or a Design reviewer from the project's pool. Live-at-attach rules
can raise findings immediately. Their holds stay in shadow until seven days pass or replay
verifies at least two-thirds of three or more past firings. A verified charter breach bypasses
that wait. A detector enabled after attach starts in shadow. Turning a live rule off
retires its live-at-attach eligibility.

In **Detectors and mutes**, **P0 waiting to Card level, hours** and **Then to Incident level,
further hours** set when a P0 task waiting in TODO reaches Card and Incident level: 24 and 24 by default,
whole hours from 1 to 720.

An enabled project checks store changes every ten seconds. It keeps queue waits, available
subscription readings and active plan ETAs every 15 minutes. Hook counts keep 30 days of
numeric totals per session. Turning the Supervisor off stops collection and active
investigations. It keeps settings, signals, measurements and earlier cases.

In **Import and export**, export saved preferences or choose a file and import it. Import
replaces the project preferences and keeps the switch, level, tier agents and approved probe
commands. In **Probe commands**, use **View command** to read the full text and then
**Approve command** to set it. Commands from an import start unset.

Enabled projects sample the selected **Git** and **Gate records** sources and approved commands
once a day, independently of the collector heartbeat. The Supervisor screen shows each
source's last status. Git reads local stable `vMAJOR.MINOR.PATCH` tags and local history.
Gate records come from `terminum-gate.jsonl` in Git's common directory. The optional
**Git source file line limit** flags supported source files at 90% of the limit.
The dependency check reads Cargo and npm lockfile additions. Git and gate probes
use local data and do not fetch.

Approved commands run in the project's local directory with `/usr/bin:/bin`,
a fixed locale and timezone, and an empty inherited environment. They run as the
server user. Approve only commands that read data and produce the same result for
the same inputs. Each metric line must be a JSON object containing `metric`, finite
numeric `value`, `unit`, and Unix seconds `at`. Optional `dims` maps short
identifiers to short identifiers. A command has five seconds and 64 KiB of
standard output. A failed, timed-out, or invalid probe raises a signal. A missing
source leaves its measurements unavailable and other sources continue.

The scoreboard reports the median task-days from creation to the earliest containing
release, and lists known unreleased commits separately. Task-to-release time requires
integration. Release cadence and quick patches only need tags. Cadence is normalized to
an average calendar month. A patch counts as quick when it follows the preceding
release within 72 hours. The time to DONE remains available from task history.
The owner-work indicator uses the recorded question kind and reports older unclassified
answers. The `product.allocation` detector compares usage by task type, untyped work included,
with the target shares when configured: by price, or by tokens once a run is not known to be paid by the token.

In **Indicators**, use **Add outside indicator** to name an approved custom probe,
its metric and its guard metric. Set the favorable direction for each metric. The
scoreboard shows the probe name and compares the latest reading from each week across
two four-week periods. Supply undimensioned readings in consistent units. A worsening
guard cancels a favorable move. The seven project indicators determine the project verdict.
The `product.external` detector raises a signal when an indicator's metric moves against
its favorable direction by more than its weekly noise; its threshold adds a margin in the
metric's own units.

In **Feedback probes**, add the ID of an approved custom probe and an HTTPS reference
base ending in a slash, such as `https://example.com/issues/`. The command can emit
feedback objects alongside metric lines. Each feedback object has `outside_text` and
a positive integer `reference`, for example `{"outside_text":"The navigation is confusing.","reference":42}`.
The local reader uses English keywords to assign a theme, kind and sentiment from fixed
lists. Each new reference creates one **Review outside feedback** task with those fields,
the report count and a link formed from the base and reference. The server discards the
prose. Move the task between columns to let Auto-Dispatcher consider it under its usual
settings. A probe may emit up to 32 feedback objects per sample and may output nothing
when there is no new feedback.
To watch replies, the same probe can also emit one list of the items still unanswered,
by reference and the Unix seconds each was opened, for example
`{"unanswered":[{"reference":42,"since":1800000000}]}`. It carries no prose and holds up
to 256 distinct references. The `product.feedback_age` detector raises a signal for each
item older than its threshold, three days (4320 minutes) by default, at the probe's latest
sample. A probe that omits the list leaves the detector unavailable and says so.

In **Surface map**, enter repository-relative patterns, one per line. Use `*` and `?`
within a path segment and `**` as a whole segment for any depth. T2 paths are contracts other parts rely on: a change to one needs a design review by another
agent. A change or deletion on a T3 path cannot be undone: it needs its design reviewed first and your
sign-off. A new file on a T3 path is reviewed as T2. Add a small set
of T3 phrases to flag likely designs when their tasks are created. **Preview last month**
counts the tasks the draft map would have gated by tier. It shows coverage for completed
tasks and identifies how many lack a recorded diff. The map starts empty.

**Design reviewer**, in sight in the same tab, is the pool agent that makes these reviews. Choose one that
runs on this Mac, best another model than your workers', without a bypass of its permission questions.
With one chosen, a review never comes to you:

- The task's agent is told once which of its files need the review. If it already had another agent look,
  it records that with `record_design_review`, naming the reviewer.
- With no review 20 minutes later, once the design is committed, terminum starts **Review the design for
  …** on the reviewer, at most twice a design. It starts sooner when the agent asks with
  `request_design_review`, when the commit is queued for integration, or when Verify returned it for want of a review.
- What the review asks to change goes to the task's agent as a comment: it fixes each item or says why
  not, then asks for the second look. If the task landed meanwhile, the open items become one task.
- A review that could not start or ended without a verdict is told to the task's agent, never asked of you.
  **Design reviews** on the Supervisor screen says where each design stands, why no reviewer ran, and
  which tasks landed without a review.

With **None** no review starts: the task's agent is told to arrange one itself.

For a change that cannot be undone the agent first gives its design by `request_design_review`: the design
note, what happens to existing data, the way back, and each file, one a line. After an approved review
you get one card. **Approve the design** lets the agent go on. **Request changes**, or what you write with
**Answer**, goes to its agent, and the new design is reviewed again before you see it. With no answer
nothing is approved. If the change grows while it asks, the card closes and the larger design comes back to
you once it is reviewed.

Before you go back to an older terminum, set the Design reviewer to None and press Save: a version that does
not know it refuses the project's Supervisor settings.

To enforce the saved map during integration, put `terminum integration verify-review`
in the project's **Verify** command. Put it first and join further commands with `&&`.
A missing review returns the task, says what is missing and starts the reviewer. Once the review is
recorded, queue the same commit again. The check is opt-in, uses the task's submitted
diff, and works when the project runs at Advisor or Operator.

**Open Supervisor screen** groups open issues by subject. **Diagnostics and history** contains the scoreboard and signal archive. Open an indicator
for its guard, any target you saved and missing inputs. The measured verdict uses the comparison and
guard. Open a signal for the measurement, threshold and
evidence. Use **More signals** to see older results and **Refresh** to see the
latest investigation status. Press **Investigate now** on a signal or incident to
request a round. Its configured tier agent needs a kept slot; a waiting press says why it waits.

A signal's response level, from 0 to 3, shows as its word: Record, Digest, Card or Incident
level, the number in a tooltip. Level 3 is the strongest response, the reverse of task severities,
where P0 is the highest (`docs/specs/terminum-supervisor.md` §9).

Only your press starts a round, whatever a signal's level. The one agent the Supervisor starts by
itself is the Design reviewer, where you chose one, at the Advisor level too. One round can run per fingerprint, and one press starts one round. When several
presses wait for the same slot, the first pressed goes first.

Investigations use the small, medium and strong tiers for Digest, Card and Incident levels.
A manually requested Record level investigation uses the small tier. Choose local
pool agents in **Tiers**. Dispatcher starts the agent with fixed words and a case
ID and ends it when it returns a checked finding or reaches the project's **Round time limit**,
30 minutes unless you set another, from 5 to 240, in the Supervisor tab. It is a round's one
limit: no token count stops it. Critical alerts go out independently. An expensive run alerts
you once, and again each time its spend has grown by half since; what it spends between is on
its incident's timeline. Only a run whose account pays by the token can: on a subscription, whose windows
terminum reads by the agent's usage command, a run's price raises no alert and stops nothing. A run whose
account terminum could not read is not judged by its price either, so there an expensive run alerts nobody:
the usage command is off or fails, the host cannot be reached, or the agent's command sets its own
`CLAUDE_CONFIG_DIR` or `CODEX_HOME`. The detector says so in the Supervisor tab. Task and comment excerpts appear in capped data fields
in the retained case. So does the project's matching memory: keep `project-memory/INDEX.md`
in the project's folder, really there rather than linked from elsewhere, a table whose rows
each name a Markdown file of that folder in backticks (which rows match: terminum-supervisor.md §9, "Caller, rounds and case files").
Terminum verifies evidence references and reruns each named query before keeping the finding.

The **Problem register** ranks measured problems and keeps their signal fingerprints,
hypothesis, disproof, fix options and linked tasks. Open a problem to see the detectors'
thresholds and observation windows. **Accept as is** records your reason. A materially
new evidence row can reopen the problem, while a repeated reading alone leaves the ruling
in force. Advisor and Operator rounds can use `open_problem`, `update_problem` and
`propose_rank`. Their proposed fixes wait for a checked finding. The round can lengthen
the observation window.

**Spend** shows the tokens your rounds used in the last seven days, and the rounds whose
usage reading is missing, partial or delayed. No limit applies to it.

At Advisor level and above, the Supervisor makes a fix task for each high-impact problem,
highest impact first, P0 for a verified charter breach and P1 otherwise. A fix task never
starts by itself: Auto-Dispatcher passes it over and the Supervisor's own `run_task` refuses
it. Run it yourself, or have the project's manager run it. Other tasks made by the Supervisor
carry a **Supervisor** mark; the project's **Auto-Dispatch** tab controls whether they can
start automatically. The picker's round can read advisory ranks. A human or manager action on
a task takes precedence over Supervisor actions for 24 hours.

#### Measured repairs

In the project's **Auto-Dispatch** tab choose a default worker, enable **Include Supervisor tasks**
and **Repair measured regressions**, then save with Auto-Dispatch on. This permission starts off.
It allows measured P1 repairs even with only P0 selected. The Supervisor must be on at Operator
level with **Gate records** enabled under **Advanced settings**. Integration must be active
with a Check command. The worker has 30 minutes. One repair runs at a time, at most two
automatic starts per project in 24 hours within the normal dispatch quota.

A second confirmed failure on the integration target can use its existing Dispatcher bug.
The probe checks for new results every 15 seconds and keeps a daily fallback.
It reads selected nightly steps, including Supervisor checks, single-task
integration durations and the quiet timing run's debug measurements. The latter uses 200 keys
and 20 private servers listing 10,000 files. Compare results on the same runner and load.
A slowdown needs two samples well above the preceding median; its target is near that median.
Changing the test workload starts a fresh baseline. Unversioned history remains available for
statistics. An unsuccessful, missing or incompatible measurement cannot establish an improvement.
The exact thresholds and windows: `terminum-supervisor.md` §9 "Measured improvements".

**Open issues** links P1 tasks waiting at least a day that hold other work. Dispatcher can
recheck its own unchanged red target when work is waiting, even without a nightly record.
An untouched confirmed target Bug remains subject to the measured repair limits. Other P1
prerequisites get priority within allowed severities. A title alone never authorizes a start.

**Optimization opportunities** lists all eligible expensive steps, ranked by potential savings per agent minute:
a step qualifies after three long, stable, comparable clean runs, and two expensive runs give a preview,
with its weekly potential and estimated break-even.
In **Project Settings → Auto-Dispatch**, enable **Optimize expensive steps** for measured
optimizations on the next gate collection. Leave ordinary P2 off to exclude unrelated work.
Repairs take priority. Each optimization goes to an independent critic first. The critic
assesses expected impact, risk, effort and evidence. A rejection blocks implementation.
Existing project concurrency and daily limits apply. Review costs count even on rejection.

Review inactive P1s in **Open issues**. Two matching nightly passes after the last activity
can suggest closure. Reproduce external CI failures on their original runner before closing.

With **Repair measured regressions**, an Operator can start a P1 after one direct failure
of any versioned rehearsal step with a content ID. The Mac suite has its own check,
`release.failure`. Follow the runner and log. A pass on retry records instability.
A returned measured P1 can resume once after a day without a session on fresh failure
evidence. Submit the same task again. A small isolated change to the failing test goes
through independent review before verification. Protected changes still need the owner.
Two direct passes after the test changes show health separately without claiming savings.

Project probes may emit up to 32 numeric `project_<name>_ms` and `project_<name>_mb`
readings per performance record with a commit and a 16-hex workload ID per metric.
Use lowercase names and a new workload ID whenever inputs or measurement methods change.

If a queued failure clears
before work starts, the Operator can close its own untouched Bug after two fresh passes of
the original check on the same workload. The task records the commits and times. This
counts as recovery without a repair. A matching title alone only supports a suggestion.
**Unpublished** means no trusted landing is known. A later publication of the exact submitted
commit through another task in this project links that task and resumes measurement.

The 30-day summary counts distinct non-shadow signals first seen in that period. Useful signals
have at least one favorable latest action verdict and no adverse verdict. The percentage excludes unjudged signals and shows their count separately. The same period selects started experiments, including failed
attempts. Agent minutes use consumed run budgets. Model prices require usage for every run.
Estimated CI and integration wait savings compare the first confirming pair with the
baseline once per verified repair. Actual developer time saved is unknown.

**Measured improvements** links the task and shows the goal, baseline, published commit and
latest observed result. Two qualifying samples after publication on the local first-parent
line confirm a repair. This measures the outcome on that line, where later changes may also
contribute. The probe checks up to 1,024 commits and 32 samples per metric.
Review failed, edited or inconclusive work manually. A protected change requires a separate
reviewed task. Switching off either permission prevents new starts and publication of pending
work of that type. Running sessions remain available.

#### Decisions and incident conversations

The Supervisor asks you nothing it can settle by leaving things as they are. Under **Decisions and
reports** on its screen, **Decided without you** lists what it settled so: what happened, what stays as it
is, and keys to choose otherwise, each with what it does. A key you press stays there with what came of it;
work it leaves goes to a task that you or the project's manager starts. Only two things wait for you in
**WAIT FOR HUMAN**, without end: a stuck task whose next step is yours, and the sign-off of a change that
cannot be undone. **Decisions waiting** links them.

A drift notice, known problem, hold or critical incident adds
one comment per signal and task. The linked agent hears about the comment at its next usual hook, so the session
whose work raised a critical incident knows of it too; an incident on a task no session is linked to adds none.

The **Exception digest** on the same screen appears only with new live or
digest-mode signals at Digest level or higher. It shows at most five measurements,
actions and links, followed by the collector's last successful run. It needs no
agent.

Open an incident's **Thread** to comment on its task. A live investigation hears
the ordinary comment notice and can answer in the thread. Use **Talk** on the
incident to open the strong-tier agent on this Mac with the incident's case ID.
**Record owner ruling** saves your reason in the thread and suppresses the same
evidence. New evidence can raise the signal again.

A critical live signal, failed collector or failed delivery command opens an incident. Related signals within
15 minutes share a timeline. Red means an active alert or a hold that needs attention.
If the issue clears before acknowledgment, a neutral notice shows when it cleared.
**Mark as read** dismisses that notice and marks its linked reports read. The project’s
Supervisor screen shows the recovery inline. A monitoring delay means Supervisor missed
updates and its view may be stale. The application itself can still be healthy.
The project board pins the incident at the top of **WAIT FOR HUMAN**, and **Timeline**
opens the Supervisor screen with its updates and all-clear. An acknowledged incident
stays on the board while its cause is active.

Use **Acknowledge** on the Mac or phone to dismiss the bar across signed-in pages.
**Snooze 1 hour** defers repeats and takes the bar off your pages for that hour; the
board's card and the Supervisor screen still show the incident. The timeline records
when you pressed each key. The local bar, card and timeline are available without an
agent or a delivery command.

In **Critical line**, enter an absolute path to each executable, in delivery order. Use
a wrapper script if your notifier needs arguments. **Save line settings** authorizes the
commands to send fixed incident messages. These settings apply to every project and
stay out of project imports and exports. Leave the channel list empty for local alerts
only. The optional HTTPS origin adds a link to the signed-in timeline. Messages carry
incident IDs, levels and counts. Task and comment text stay in Terminum.

The first channel sends new incidents and updates. When several notices are ready across projects,
the line sends the highest level first. The default ladder repeats after 10
and 30 minutes, then hourly. The second channel joins at the second repeat. A failed
command falls through to the next one. Quiet hours use the server’s clock and default
to 23:00–08:00. A charter-never breach or reversibility 3 bypasses quiet hours. An
acknowledgment stops repeats. Snooze delays them for an hour.

A waiting notice always carries its incident's latest state, so quiet hours end without a
burst: an incident that opened and cleared overnight sends only its all-clear. Turning a
project's Supervisor off drops its waiting notices; turning it back on sends each open,
unacknowledged incident once. The line sends at most one message a second.

Use **Send a test alert** to run a saved channel and check that the message arrives.
The command receives the fixed message on standard input. For the weekly health check,
it receives a fixed health-check message and the argument `--check`. In that mode the
wrapper should check its route silently and exit nonzero on failure. Line failures
appear on the incident bar and Supervisor screen while working channels and local
incident actions remain available.

#### Holds

An Operator can stop a marked run, pause Auto-Dispatcher, pause integration, or take
a waiting task out of integration. Each hold needs current evidence at Card or
Incident level. A detector in shadow records its proposal without changing the board.

The Supervisor screen shows each active hold, its signal, its reason and its undo.
Use **RUN** for a stopped run and the corresponding switch or queue key for the
other holds. Requeuing from the Supervisor screen restores the commit and result
the task originally queued. Use the board's **Integrate** key when you intend to
queue the task's current work.

Pausing Auto-Dispatcher or integration opens an incident with **Keep the hold**
and **Release the hold**. Turning Supervisor off leaves work held and lists the
remaining holds in its project tab. The owner can release them while it is off.

#### Rule outcomes and breakers

**Rule outcomes** shows one count per decision for each detector and response.
Terminum checks the store after a day, a week and four weeks. Pending decisions
are waiting for their first check. Undecided means the store lacks conclusive
evidence. A rule with mostly undecided outcomes raises `self.unjudged`.

Use **This is wrong** beside the relevant alert on the incident's Supervisor
screen. That verdict opens the alert's rule breaker immediately. Two distinct
wrong decisions also open a breaker. One example is releasing two holds whose
targets have stayed the same. The rule's later holds, task runs and alerts
become decisions for you. Other rules keep acting at the project's selected level.

To restore a rule, change its measurement settings while it is Live and unmuted.
Open the breaker in **Rule outcomes**, choose **Review rule change** and compare
the replay before and after. **Restore autonomy** applies to that review and
settings revision. Rules without measurable retained replay stay paused.

#### Pool agent scorecards

**Pool agent scorecards** shows the last seven days for each agent by task
type. Failed and returned runs use runs, questions use distinct tasks and
cost uses priced runs. An interval and a sample size accompany each measured
rate. Fewer than 30 observations are advisory only. Return data is unavailable
when integration is off. Routing stays your choice.

#### Supervisor scorecard

**Supervisor scorecard** shows decisions judged right, fixes that stayed resolved,
misses, detection times, overrides, refused findings, the rounds' use and owner load (cards and pages).
Each number shows its sample. Shares include a 95% interval and samples below 30
are advisory. A fix counts as stayed resolved once the signals meet the recorded
yardsticks for the full window after landing. The score tracks recurrence after
landing. Its incomplete count includes fixes whose observation window is still open.

Terminum checks owner-created P0 and P1 Bugs, verified red target commits and
Incident level collector watchdog pages for earlier signals on the same subject. For a
Bug, a parent or follow-up link can identify the existing work it reports. The
scorecard keeps the earliest supported time and whether the evidence was already
raised, in shadow or muted. Observations start when this version receives those
events. Round tokens, cards and delivered pages cover the last seven days.

Only the owner can change
the Supervisor's authority and protected settings. Code owns the score formulas,
existing yardsticks and historical ledger.

#### Supervisor configuration changes

Advisor and Operator rounds can call
`replay_config_change` with a detector ID and a typed action. Pass the returned
replay unchanged to `propose_config_change`. Terminum reruns it before accepting
the change. The replay shows firing counts over retained inputs and identifies
the weeks with labels. It gives a quality count only for exact replay matches
with a retained judgment. Snapshot and counter history starts with the first
retained sample for that detector.

Open **Decisions and reports → Configuration changes** for the diff, replay and
**Revert change**. Open requests and applied changes come first; a request whose
task is done, failed or archived reads as closed and comes after them. A tune
within its band applies automatically unless the replay shows a drop over 30%
since the detector's prior or pre-tuning configuration.
Changes to protected detectors, open breakers and larger coverage reductions are not
made: **Decided without you** lists each with what the replay found, and **Make this change**
makes it. Paging, charter and surface-map requests there open the place where you set them.

A newly enabled detector, and one terminum gains after the project attached,
records its findings in shadow: they open no incident. **Decisions and reports →
Detectors in shadow** lists them with their findings in shadow. **Make live** beside
one makes it live with no rating asked; its change, with its replay and **Revert
change**, joins Configuration changes. Only Incident level opens an incident: lower
levels are listed. An engine
request goes to the **Engine project** selected in Supervisor settings. With no
destination selected, **Decided without you** lists it, with a key that makes the task
in this project.

A mute records its owner, reason and expiration. Temporary shadow and digest-only
delivery use the same mute rules. A full pause, protected detector, mute over
two weeks or recent renewal needs owner approval. When the mute expires, the
detector resumes its prior delivery. A live detector with no acted-on findings
for eight weeks goes quiet and is listed under **Configuration changes**. After sixteen weeks
the list proposes removal for the owner to consider. T3 and Incident level detectors are exempt.

#### Signed-in Supervisor API

All routes below are relative to `/api/task-projects/<ID>/supervisor`.
`POST /config/<change>/revert` takes an empty JSON object and reverts the versioned
change shown on the Supervisor screen; `POST /detectors/<detector>/live` takes one and
makes a detector listed in shadow live.

| Request | Result |
|---|---|
| GET the base route | Switch, last successful beat in Unix seconds, collector health, the attachment report when ready and active holds. |
| PUT the base route with `{"enabled": true}` or `{"enabled": false}` | Change the switch for this project and return its active holds. |
| GET or PUT `/line` | Read or save the owner-wide channel paths, HTTPS origin, quiet hours and ladder. PUT requires the current revision. |
| POST `/line/test` | Run the saved channel at the zero-based `channel` index with the current `revision`. |
| GET `/screen` | Active holds, decisions, detectors in shadow, digest, scoreboard indicators, pool agent scorecards, the Supervisor scorecard, the rounds' use and the newest page of signals. |
| GET `/holds` | This project's active holds and their undo keys. |
| POST `/holds/<id>/release` | Use the held action's undo as the owner. |
| GET `/signals?after=<cursor>` | The next page of signals for the same project. |
| POST `/signals/<fingerprint>/investigate` | Request an investigation of the signal. |
| GET `/rounds/<case>` | Read the retained case, result or failure, refusal count and end time. |
| GET `/incidents?before=<cursor>` | The project's newest incidents, or the next page with a cursor. |
| GET `/settings` | Pack, revision, project templates, detector defaults and confirmed and unset probe IDs. |
| PUT `/settings` with `revision` and `settings` | Replace the project's preferences. Use the latest revision. |
| POST `/export` with `{}` | Download a versioned JSON text file. Select `include_commands` and `include_secrets` independently. |
| POST `/import` with `revision` and the text `file` | Copy preferences and stage proposed probe commands as unset. Keep the destination switch, level, tier agents and approved commands. The owner-wide critical line stays outside the file. |
| POST `/probe-candidates/<probe>` with `command` | Stage a new probe command for approval. |
| POST `/probe-candidates/<probe>/preview` with `{}` | Read the full proposed command and obtain its approval value. |
| POST `/probe-candidates/<probe>/confirm` with `approval` | Set that command after a separate owner confirmation. Restaging or reimporting invalidates old approvals. |
| DELETE `/probe-candidates/<probe>` or `/probe-commands/<probe>` | Discard a proposed command or clear a confirmed one. |

Use `POST /api/supervisor/incidents/<id>/investigate` to request an
investigation of the incident's highest-level retained signal.
`POST /api/supervisor/incidents/<id>/talk` opens its conversation.
`POST /api/supervisor/incidents/<id>/ruling` records the owner's `reason`.
To act on a hold on that incident, send `action` as `keep_hold` or `release_hold`
and its numeric `hold` ID to `POST /api/supervisor/incidents/<id>`.

The export selection for secrets controls redaction of recognized secret formats in free text.
When commands are selected without secrets, a command that would need redaction is omitted.
Review the file before sharing it. The attachment report gives the configured threshold
and, for measured inputs, the range of effective thresholds per metric.

### Supervisor replay

Run `terminum supervisor replay --project <ID>` to inspect a project's retained history.
Use the project ID (`default` for the default project). The command shows ranked findings,
the evidence and weekly amounts behind them, historical firings at weekly cutoffs, unavailable detector inputs, and the seven
improvement indicators with their guards.
Its last section measures the Supervisor's judgment only in weeks with labels: judged
decisions, hold verdicts, miss checks and confirmed fixes. It says
"insufficient labels" where there are none; historical firings alone are not a quality measure.

Replay anchors the report to the newest retained observation for that project. Use
`--at <unix-seconds>` to choose an earlier UTC cutoff. Historical results omit checks
that depend on present-day slots, links or priorities. Replay opens the tasks store
read-only, even before the Supervisor is enabled, and starts no agent. The report contains
private project data.

## Message Hub

Open **Hub** at `/hub/`. All signed-in browsers see these conversations. The Kanban Inbox holds task reports.
Use the gear to add a named connection for each account or service. Choose **API** for your own plugin,
**Webhook** to forward answers, or **Slack**, **Jira**, **Gmail** for a provider bridge. Store the one-time
credential in your service's secret manager. The connection is enabled immediately. A provider needs its
bridge running separately on the server.

**Inbox** ranks conversations by impact, severity and urgency. New connections can reach P2. Raise the
ceiling under the gear for a trusted alert source. **Why P2?** shows the winning event and offers a manual
override. Search matches message text and titles. **Needs reply** filters conversations with pending questions.
Use **Reply here** for a specific question. Check the recipient, then send text or confirm a choice.
**No reply** closes just that request. The sender sees `cancelled`. Drafts stay in this page until reload or close.
Open the file name for an inert text preview. Archive a conversation once requests and uncertain deliveries are resolved.
New events return it to Inbox. Revoke a connection to disable its credential and cancel pending questions.
Delete removes its Hub history. Remove adapter state separately after stopping it.

### A service or custom plugin

Use HTTP on the local Unix socket `~/.terminum/state/hub.sock`. Include the connection credential as an
Authorization bearer and set Content-Type to application/json for POST. Keep the bearer out of URLs and
command lines. For a remote producer, run a trusted relay locally. There is no public ingest route.

| Method and path | Contract |
|---|---|
| POST `/v1/messages` | Send the [example event](specs/terminum-hub.md#9-technical-details-and-specifications). Keep the returned `id`. Identical retries return 200. Changed payload under the same event_id returns 409. |
| GET `/v1/messages/{id}/response` | Poll for `state` and, when answered, `answer.id`, `answer.value` and `answer.at`. A choice returns its ID. |
| POST `/v1/messages/{id}/cancel` | Send `{}` to cancel a pending request. |
| GET `/v1/answers` | Up to 100 saved, unclaimed answer message IDs for this connection. |
| POST `/v1/messages/{id}/claim` | Send `{}` once before forwarding a saved answer. Only a successful claim permits forwarding. |
| POST `/v1/messages/{id}/receipt` | Send `{"status":"delivered"}` or `{"status":"failed"}` after a definite result. Reconcile uncertain outcomes with the provider before recording a receipt. |

Use UTC Unix seconds. Send at most 64 KiB of JSON including an optional `file` with `name` and `text`.
Each connection accepts 10,000 events. The next new event gets 429.
The socket takes 16 connections at once: after a closed connection, a 408 or a 503, send the same `event_id` again. Use one stable thread_key per topic.
Fields `impact`, `severity` and `urgency` each range from 0 to 3. Use `due_at` for priority, `expires_at`
to stop accepting answers. A simple notification omits `response`. Free text uses `{"kind":"text"}`.

For MCP use the stdio command `terminum hub mcp` with `TM_HUB_TOKEN` injected into that process only.
Call `hub_post_message` with the event object, then `hub_get_response` or `hub_cancel_request` with its `id`.
The regular agent profile does not expose these tools.

### Running an adapter

From the checkout run `python3 scripts/hub/bridge.py --once` for one pass, or omit `--once` for polling.
Use Python 3.11 or later. Give the process one line of JSON on standard input through a private launcher.
Include `kind` as shown below and `hub_token`. For providers include a current OAuth `access_token`.
The operator supplies and renews grants. Replies require `write` set to true and provider write permissions.
Use a small scope. The first run binds the configuration to this connection. Credential renewal is allowed.
Use a new connection to change the audience or enable writes.

| kind | Configuration and coverage |
|---|---|
| Slack | User token, `team` and `user` IDs, `channels` array of conversation IDs, optional `threads` object mapping channel IDs to arrays of root timestamp strings. Reads selected histories plus explicitly listed threads. Replies go to the thread root. Grant history for selected conversation types and chat:write for replies. |
| Jira | Jira Cloud `cloud` ID, `account` ID, narrow `jql`, optional `high_priority_ids` array of strings. Reads issue updates and unrestricted comments. Replies are public issue comments. Grant read:jira-user, read:jira-work and, to reply, write:jira-work. |
| Gmail | Primary `address`, optional `aliases` array, `label` ID (default INBOX). Reads raw mail with gmail.readonly. Replies with gmail.send to one unambiguous Reply-To or From address. Imports one small text attachment when present. |
| Webhook | Fixed public HTTPS `endpoint` on port 443 without query or fragment and `signing_secret` of at least 32 bytes. POST body contains message `id` and `answer`. Verify Hub-Signature as hex HMAC-SHA256 of Hub-Timestamp, a dot, Hub-Delivery, a dot and the exact body bytes. Reject stale timestamps and deduplicate by Hub-Delivery. Return 2xx to acknowledge. |

Slack and Gmail start at the first scan unless `since` specifies an earlier Unix second. Jira scans the JQL
result, including existing visible comments. Providers poll about every 65 seconds, webhooks every 10.
These are partial feeds. Review the original for missing files, edits, changes in access and gaps. Monitor
adapter exit status. On a refusal, expired grant or rate limit, fix access or wait for the provider's retry
window before restarting with the same configuration. **Answer saved** means the service can read it.
**Unconfirmed** requires checking the remote system. The adapter will not send it again automatically.

## History and dashboard

Both live in `~/.terminum/state/kanban.sqlite`, kept 180 days.

- **Input log** (table `inputs`): everything terminum writes into a pane: what you type (a row per
  Enter), paste or the Files panel types, from which browser and address, and what Dispatcher pastes and launches, with
  its run, tasks and agent. Input at a password prompt, or a line begun with a space, keeps only
  why it is not kept. Read it with `sqlite3` (columns and a query: `docs/specs/terminum.md` §9,
  AC-147).
- **Message history** (`/history/`, Messages among the sections; table `messages`): every prompt
  and command sent, each row saying who sent it (you, Dispatcher, a manager), to which agent or
  shell, in which session, project and tasks. The rail narrows by kind, sender, day and project,
  with counts. Search by words (`"a phrase"`, `-word` to leave out; a word also matches as a
  start). A row opens to its text, its session at that message, its tasks and what was sent around
  it. Every filter is in the address, so Back and links work.
- **Dashboard** (`/dashboard/`): a period (Day, 2 weeks, Month, Quarter, Year), one project or all.

| Tab | Shows |
|---|---|
| **You** | Active time and days, engagement, longest stretch, switches between sessions an hour, board actions, how long tasks waited for you, off hours, the phone's share, each against the span before; by project, by hour and day. Never Dispatcher's work. |
| **Tasks** | The operations on tasks you decided (made, edited, moved, commented on, run, archived) beside the agents' and Dispatcher's, over time and per task. |
| **System** | Dispatcher's sessions and how their tasks ended, failures by reason, the agents' load, schedules' firings. |
| **Costs** | Tokens and dollars at API list prices of Dispatcher's sessions by agent, project and model; each agent's use against its limits. |

- **Active time**: what you send, type, press, scroll and do on the board; a pause over 5 minutes
  ends a stretch (15 with a page in front). **Engagement**: the share of active minutes you acted
  or read in, counted from the day the pages first counted.
- **Counted** by the minute into the table `user_interaction`: how many presses, keys and scrolls
  and where, never which key or what text.

## Plans, progress and notes

With terminum's hooks installed, a coding agent's plan shows where it is.

- **The percent** is the items completed of all, never the agent's guess; it dims when the plan is
  stale. It shows on the session's row, in a circle among the floating buttons, and on the
  header's Plan button.
- **The Plan pane** (press any of the three; Esc closes): the plan's title, the current step, the
  items, the agent's ETA and when it was updated.
- **Marks**: ✓ completed, ▶ in progress, ○ pending, ! blocked. "partial: some updates were
  missed": an update named an item terminum never saw; the next whole list heals it.
- **"No plan: the agent has not sent one for this session."**: Claude Code makes tasks only for
  longer work, or when asked ("make a plan with tasks"). A session started before the hooks were
  installed reports nothing until restarted; a new agent session in the pane starts with no plan.
- **How agents feed it**: their own plan tool, read by the hooks (Claude Code's tasks and
  TodoWrite, Codex's update_plan where it has one), or `update_session_plan` of `terminum mcp`:
  the current step, an ETA in minutes, and the plan itself for an agent without a plan tool.
- **The reminder**: a working agent that has not updated its plan for 10–30 minutes is asked once,
  through its hook's answer; nothing is typed into the pane.
- **At a turn's end**: Claude Code stopping with a step still in progress is asked once, through
  its Stop hook, to send the final plan (completed, or blocked or pending for what is not done); it
  answers and stops. Not asked: a turn that ends with a question to you, or with its own background
  work or subagents still running; Codex (its plan stays as it left it). A plan with every step
  completed keeps its 100% on the row until your next request. Sessions started before an upgrade
  keep their old hooks until restarted.
- **Compactions**: each time the agent's session compacts its context, the terminal gets one more
  small dot in its bottom left corner (hover: how many). A Codex whose hooks were installed
  before this needs `terminum hooks install codex` once more, then trust in its /hooks.

### When the Plan pane is empty or wrong

| What you see | Why, and what to do |
|---|---|
| No percent at all; "terminum's hooks are not running in this session" | The hooks are not installed (`terminum hooks` says), or Codex does not trust them: open `/hooks` in Codex and trust terminum's, the changed SessionEnd one too. |
| A session started before the install or an upgrade | Restart it: agents read their plugins and `config.toml` only at start. |
| "This session does not run in a terminum pane" | An agent in another terminal, or under sudo, su, a container or a nested ssh, is not seen. |
| Codex lists one terminum tool, `why_no_terminum_tools`, and shows no state or plan; `terminum hooks` says "a shared codex app-server runs" | Plain `codex` attached to a shared app-server a Codex app or editor started, which runs terminum's MCP server and hooks outside your pane. Press Restart in the window terminum shows for it (it quits that idle Codex and starts it again in the pane with `--no-daemon`), or start Codex with `-c tui.alternate_screen=never` or `--no-daemon`; or run `codex features disable daemon_auto_start`, then `codex app-server daemon stop` (it ends that server's conversations). terminum stops neither. |
| "terminum is not running" | `terminum status`, then `terminum restart`. |
| After `terminum rollback` | Hooks and MCP keep working (they run `~/.terminum/bin/terminum`, which a rollback never moves); a tool the older terminumd does not know fails as a tool error. |
| "MCP server failed" after `terminum uninstall`, or `terminum upgrade --to` a release older than 0.23.0 (an upgrade moves `bin/terminum`, a rollback does not) | That build has no `terminum mcp`. Run `terminum hooks remove` with the newer build first; after the fact, delete terminum's block in `~/.codex/config.toml` and run `terminum hooks install` with the build you kept. |
| A host's agents do not show | Remote hosts, below. |

Plans are stored in `~/.terminum/state/plans.json`, agents' records with your bookmarks in
`web-bookmarks.json` there. To clear the plans: stop terminumd (`launchctl
bootout gui/$(id -u)/io.terminum.terminumd`; Linux: `systemctl --user stop io.terminum.terminumd`),
remove the files, `terminum restart`. Terminals are not touched.

## Your own tmux sessions

```bash
terminum tmux attach work                 # or "Attach tmux sessions" under the list: a session of plain `tmux`
terminum tmux attach work --socket dev    # one of `tmux -L dev`
terminum tmux attach work --host devbox   # one of a host's tmux (the import icon on its group)
terminum tmux                             # what is attached and whether it runs
terminum tmux detach work                 # terminum forgets it; it goes on running
```

- terminum shows the session as its own and never closes a session there.
- While the session does not run, its group's [+] starts it (on this Mac with your own tmux config,
  starting that server if it does not run); terminum never starts it by itself.
- Its windows are sized to the page that shows them; with no page showing one, it gets tmux's own
  size back.
- When that whole tmux server is gone (a reboot, a kill), terminum makes the attached sessions
  again with their windows and folders; a session you close while the server runs stays closed.
- A new host whose tmux runs other sessions offers them; later the import icon on its group does.
  Each attached session on a host is one more ssh connection.

## A phone or another computer

terminumd listens only on `127.0.0.1:48080`. Other devices reach it through `tailscale serve`
(HTTPS on your tailnet) and sign in with the same password.

### Over Tailscale

Tailscale gives one name per machine, `https://<mac>.<tailnet>.ts.net`, with one service on each
port. Pick where terminum goes:

| Setup | terminum at | Steps |
| --- | --- | --- |
| Nothing else on the Mac's name | `https://<mac>.<tailnet>.ts.net/` | 1–3 below |
| Another service keeps the Mac's name | `https://terminum.<tailnet>.ts.net/` | 1 below, then the Tailscale Service |

1. Set the password, if you have not yet: `terminum password`.
2. Serve it over HTTPS. This replaces what port 443 served: move another service first (below).

   ```bash
   tailscale serve --bg --https=443 http://127.0.0.1:48080
   ```

3. Open `https://<mac>.<tailnet>.ts.net/` on a device in your tailnet and sign in.

Without a tagged machine for a Service, another service on the Mac's name can move to a port of
its own instead, here one on 8765:

```bash
tailscale serve --https=443 off                            # if it had the address without a port
tailscale serve --bg --https=8443 http://127.0.0.1:8765    # it moves to https://<mac>.<tailnet>.ts.net:8443
tailscale serve status                                     # :443 → 48080 (terminum), :8443 → 8765
```

Notes:

- Give `--https` every time: `tailscale serve --bg 48080` also takes port 443, silently.
- `http://…` does not open: `tailscale serve` cannot redirect port 80. Type `https://`.
- terminum answers to any `*.ts.net` name; another name a proxy forwards goes in `allow_hosts` in
  `~/.terminum/state/web.json`.
- Through a proxy, Finder and typing a path from Files into a terminal are off; the rest works.
- `tailscale funnel` (the public internet) is refused with 403.
- Stop serving: `tailscale serve --https=443 off`.
- tailscaled keeps `serve --bg` and `--service` across a restart of the Mac; terminumd starts at
  login.

#### A name of its own: a Tailscale Service

`https://terminum.<tailnet>.ts.net` is a Tailscale Service: it leaves the Mac's name to another
service, and only a tagged machine can serve it (`tag:personal` below).

1. In the tailnet policy (admin console → Access controls), let your devices reach the service and
   let the Mac host it without a manual approval:

   ```json
   "grants": [{ "src": ["tag:personal"], "dst": ["svc:terminum"], "ip": ["tcp:443"] }],
   "autoApprovers": { "services": { "svc:terminum": ["tag:personal"] } }
   ```

2. In admin console → Services, define `terminum` with the endpoint `tcp:443`.
3. On the Mac:

   ```bash
   tailscale serve --service=svc:terminum --https=443 http://127.0.0.1:48080
   ```

   `autoApprovers` approves only a host that advertises after the service is defined: approve the
   Mac on the service's page when it advertised earlier, or without `autoApprovers`.
4. Open `https://terminum.<tailnet>.ts.net/` and sign in.
5. Give the Mac's name back to the other service if step 2 of the first list took it, and check:

   ```bash
   tailscale serve --bg --https=443 http://127.0.0.1:8765   # the Mac's name → the other service
   tailscale serve status   # <mac>…:443 → 8765; terminum…ts.net (svc:terminum) → 48080
   ```

Remove it: `tailscale serve clear svc:terminum`.

## Remote hosts

```bash
terminum hosts add devbox 'alex@devbox.example -p 2222'   # or "Add host" under the list
terminum hosts                                             # each host, its state, files and agents
terminum hosts enable devbox                               # consent to agent setup on this host
terminum hosts agents devbox on|off                        # coding agents' progress from devbox, off or on again
terminum hosts off|on|retry|remove|files-remove devbox
```

- **A host** is its ssh string (options `-p -l -i -J -4 -6 -C`). terminumd holds its tmux session
  `terminum` (and the sessions you attach) over ssh, reconnecting after a drop.
- **Install agent** in the session list copies `~/.terminum/bin/terminumd-agent` over SSH, checks
  Files and sets up hooks and MCP for Claude Code and Codex where available. Codex asks for trust
  in `/hooks`. Restart existing coding sessions to pick up the changes. For scripts, add `--files`
  to `terminum hosts add` to request this setup on connection.
- **No thanks** keeps the terminal and remembers your choice across reconnects and restarts.
  The host's **…** menu lets you install later. Changing the SSH recipe asks again. Typing
  `ssh` in a terminal never triggers setup.
- **Update agent** in Files or the host menu installs the matching build on the named host after
  confirmation. A compatible agent keeps serving Files until then. An older agent may still show
  coding progress while Files waits for an update. If the agent is missing, choose **Install agent**
  in Files to restore it. **Force reinstall** in the host menu also works on the current build.
  These actions keep your Files and coding progress choices.
- **Settings → Auto-update remote agents** updates installed agents on all connected hosts when
  their build differs, including hosts that connect later. It starts off (`autoUpdateAgents` in
  `settings.json`). A missing agent always needs manual installation.
- **Off**: `hosts files-remove devbox` (Files' menu: "Remove Helper from devbox…") and `hosts
  agents devbox off` (removing the host takes the hooks out too); what you turned off stays off.
- **`hosts agents devbox on`** (the host menu: "Coding agents' progress on devbox…") prints a line
  per agent: installed, not found, needs Codex trust (/hooks), uses devbox's own terminum, refused
  (a terminum entry of another command), or failed and why. A host with no coding agent
  is looked at again when terminum next starts; an agent installed later gets the hooks when
  terminum next starts or upgrades (on a host whose agent is older, once that is updated), or at once
  with this command.
- Only agents in the host's default tmux server are seen.
- **Folder and project…** in the host's menu: the host's [+] opens a window in that folder, and,
  with a project, that window joins it (its manager), while every other session on the host
  reaches the project's tasks as a worker (never integration: integrate from this Mac or from a
  session added to the project). The header says `→ <project>`.
- **An agent on a host**: its window on the board has a Server field, the project's place or a
  host whose project it is; RUN, + Session and schedules start it there, in the host's folder,
  and its stripes read that host's account (its usage command runs there over ssh).
- **tmux 3.8 or newer**, on the Mac and on hosts: before 3.6 tmux leaks memory with every screen
  read; before 3.8 its server can crash when a session ends, ending every terminal in it. The
  install says when terminum's own server is older. After `brew upgrade tmux` the running server
  keeps its version until restarted (`tmux -L terminum kill-server` at a quiet moment).

| Trouble | Why, and what to do |
|---|---|
| ssh works, the host's tmux does not answer | After three tries the host is left alone: its group says why and has **Reconnect** (`terminum hosts retry devbox`). Usually a new tmux binary with the old server still running: restart that server, or bring the old binary back. |
| "reconnecting" | A lost network shows within about 30 s. |
| A long wait | Copying the helper may take 300 s: `hosts enable` waits up to 6 minutes, `hosts agents … on` up to 10½. |
| "forwarding refused by devbox's sshd" for agents; Files work | Agents' events need a reverse Unix-socket forward, which `AllowStreamLocalForwarding local` refuses: set `AllowStreamLocalForwarding yes` (the default) and, on Alpine, `AllowTcpForwarding yes`. Tried again after 10 minutes, then less often (up to every 2 h 40 min). |
| "Files cannot reach the helper" | `DisableForwarding yes` or `AllowStreamLocalForwarding no` refuse the Files tunnel too. Dropbear forwards no Unix socket: neither Files nor agents work there. |
| The host menu shows ssh's last lines | A ForceCommand or a login file ends the session. |
| ssh refuses to connect | A `RemoteCommand` for the host in `~/.ssh/config`: give terminum a `Host` alias without one. |

## Configure

Everything is in `~/.terminum/` and is read again within a second of a change; a wrong value keeps
its default and is said once in the page.

| File | What |
|---|---|
| `settings.json` | `port`, `tmux.socket`, `tmux.history`, `restore`, `lastLines`, `agentExitDays` (idle agents' exit, also in Settings), `agentNoticesOff` (`codexShared`, `fullScreen`: the notices turned off, also in Settings), `agentOpenTasks` (open tasks by agents a project may hold before create_task is refused: 10000, 1–1000000), `themes` rules (by host and session), `page` defaults (`textSize`, `markdownSize`, `colorScheme`, `widgets`, `folds`, `followAgent`), `midi.soundfont` (the .sf2 MIDI files play with), `integration.trees` (the folder integration builds its candidates in, with their builds' caches, for a disk that is not backed up; default `~/.terminum/integration`; read at a start: `terminum restart` after changing it), `dispatcher` (memory limits, `usageCommands`), `hosts` (each with `attach`: sessions of its tmux), `attach` (sessions of your own tmux by socket) |
| `themes/*.json` | colors, ANSI palette, font; `local.json` and `remote.json` ship as defaults |
| `hotkeys.json` | the hot keys panel's rows (`"F5"`, `"C-r"`, `"text:git status"`, `"Paste"`) |
| `custom.css` | your stylesheet, loaded after the page's own |
| `tmux.conf` | the private tmux server's configuration (written once; yours to edit) |
