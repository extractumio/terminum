# Security

terminumd gives a browser page your terminals (a shell as you) and your files, so it is built to be
reachable only by its own page. This is the threat model: who can reach it, what stops them, and
what is **left**. Each defense and risk in full is in the spec a line names (`docs/specs/`): its
cases and its §9 Security.

Three things hold everywhere below:

- **The password is the boundary.** Whoever signs in, from any device, has your shell, your files,
  your hosts and every attached session.
- **A process running as you is not stopped.** It can read the store, drive tmux or set the
  password. Roles, scopes and guards on agents' tools stop an agent that errs, never a program of
  yours.
- **What an agent reads is data, never instructions**, and every answer of terminum's tools says
  so. An agent started without permission prompts is still one step from running what it reads.

## Reaching terminumd

`terminum.md` AC-09, AC-10 and §9 Security.

| Threat | Defense |
|---|---|
| Other machines | terminumd listens on `127.0.0.1` only. Other devices come through `tailscale serve` (HTTPS on your tailnet); `tailscale funnel` is refused. |
| Other devices | A forwarded request cannot use Finder, type a path into a terminal or choose about updates: a guard against accidents, no boundary. |
| Web pages (CSRF, DNS rebinding) | Every request that reads or changes terminals or files needs the sign-in, sent as a header, never a cookie or an address. The `Host` must be a name terminum serves; writes need a JSON `Content-Type` and the page's exact `Origin`; no CORS headers. |
| Getting a sign-in | Only the `terminum` command sets the password, over its Unix socket; terminumd keeps a salted, slow hash and brakes wrong ones. `terminum signout` or a new password ends every sign-in. |
| Other users of this Mac | `~/.terminum` is private (0700, 0600); the CLI uses the Unix socket only. |

- **Guessing the password. Left**: any program on this Mac can try passwords on loopback, where
  only the brake on all attempts holds; a sign-in never proves its user sits at the Mac.
- **A program on terminumd's port.** launchd holds the port while terminumd is down
  (`terminum-lifecycle.md` AC-08 and §9 Security). **Left**: before the agent is loaded, after an
  uninstall, when the port was taken at load (`terminum status` says so), and on Linux or with
  `TM_NO_LAUNCHD`, another program can serve a page there that reads the stored sign-in and asks
  for the password, through `tailscale serve` too: **do not open the page then**.

## Project CI/CD

Every signed-in browser can connect a repository accessible to the server's GitHub or GitLab
CLI account and exercise that account's permissions. Use a dedicated account with the least
access needed. The board keeps only the provider and repository path. The CLI handles sign-in.
No project command runs. Each request uses a fixed host, a checked path and an operation
chosen by terminumd. The page renders selected fields as text and builds links to those hosts.
It receives neither job logs nor raw CLI diagnostics.

The board asks before a remote decision. The server checks the connection and reads the item
again. A merge also sends its head SHA to the provider. The target branch, a close, or a pipeline
operation can still race a change between the check and the write. A timeout can follow a
successful write. Check the provider before retrying. Repository rules and permissions apply.

## What the page shows

- **Terminal output and files are text to the page**: CSP `script-src 'self'`, no eval; Markdown
  with raw HTML off, Mermaid in strict mode; links never navigate the page; SVG only as an image;
  HTML files in a sandboxed frame without scripts (`terminum-terminal.md` and `terminum-files.md`,
  §9 Security).
- **A program's clipboard writes (OSC 52)** reach a page only just after your mouse release in
  that full-screen pane, and only as Copy, [+] and Ask: nothing is copied or typed until you press
  one (`terminum.md` AC-06 and §9 Security). **Left**: a program that writes the clipboard over
  and over can have its own text offered after your release, in place of what you dragged over,
  and Copy shows only its line count and first line: **check what you paste** (Ask and [+] show
  it whole).

## Message Hub

Every signed-in browser can read and answer all Hub conversations, including over Tailscale. Connect only
data suitable for that audience. The page renders message text and one plain attachment as inert text.
Sender, author, priority hints and destination labels are assertions of the connected service. Check the
owner-assigned connection name before acting. A choice records an answer. The sender controls any external effect.

The private `hub.sock` accepts per-connection bearer credentials. It grants no browser, CLI or terminal access.
Trust the OS account and local processes. A process running as the same user can already access the private
state directory. Keep adapter grants separate from terminal environments. The server stores hashed verifiers
and plaintext messages and answers in `hub.sqlite`. A stopped provider adapter can leave addresses, destination
IDs and pending posts in `hub-<connection-id>.sqlite` in the same folder. After revocation remove that file
separately. Deletion does not erase backups. Stop bridges before restoring state and reconcile deliveries first.

Only the operator selects a fixed webhook endpoint. Never forward a URL supplied by an event. The bridge
validates public resolution, connects to the checked address with TLS hostname verification, signs requests
and refuses redirects. Do not retry an uncertain send. Revocation cannot retract work already claimed.
See [Message Hub](docs/USAGE.md#message-hub) for configuration and limits.

## Terminals and files

| Threat | Defense |
|---|---|
| Typing into tmux | User text reaches tmux only as one quoted argument, so a folder named `#(cmd)` runs nothing; a paste holding control characters other than tab and line ends is refused (`terminum.md` §9). |
| Typing into the wrong terminal | The Files panel's "insert path" and "cd" name their pane; `cd` goes only into an idle shell; nothing sends Enter (`terminum-files.md` AC-60). |
| Writes outside your files | The Files API writes only under `TM_WRITABLE_ROOTS`, judged on resolved paths; delete moves to the Trash (`terminum-files.md` §9 Security). |

- **Your own tmux server**: terminumd attaches only the sessions you named, never closes a session
  there, and never starts that server or makes a session there by itself: only your [+] on the group
  starts a named session that does not run, with your own tmux config (`terminum.md` AC-89). **Left**: your `~/.tmux.conf`
  hooks and plugins see its clients; whoever signs in can type into every attached session.
- **Remote hosts**: a host is the ssh string you gave, checked against an allowlist: no
  ProxyCommand, no command but terminumd's own (`terminum-remote.md` AC-81 and §9 Security).
  **Adding a host alone grants no permission to install an agent.** Accepting setup or using
  `--files` installs the Files agent and coding integrations. Enabling coding progress separately
  also copies the agent. Automatic updates require an opt-in and an installed executable; until you update it, an agent of another build runs for the coding agents' link alone.
  A page signed in from another device can approve setup and updates too, so **the password also decides which machines terminum writes to**. **Left**: a broken host
  can read its project's tasks and write comments the project's other agents read, as data.

## Coding agents

`terminum-agents.md`, `terminum-kanban.md` and `terminum-dispatcher.md`: §9 Security of each.

- **Coding agents' hooks** send a few fields of each event, never a tool's output, a file's text or
  the agent's answer, only to terminumd's socket, or on a host to a Mac's link. **Left**: any
  process of yours can post a made-up event: it changes what a pane or a card shows and can move the
  task of a session Dispatcher started; none of its words runs or reaches tmux. A plan with a step in
  progress, made up the same way, has that agent asked once at its turn's end to close its plan, in
  terminum's fixed words and counts (`terminum-agents.md` AC-97).
- **Codex's trust of terminum's hooks** is by the entry's hash, not the program's: **an upgrade of
  terminum changes what the hook does without a new trust prompt.** Its MCP tools are approved
  without a prompt.
- **Plans and tasks of coding agents** are model-written text: cleaned of control and hidden
  characters, redacted, shown as plain text or as Markdown with raw HTML off, never run.
  `terminum mcp` listens on no port; a worker's tools write only the plan and the store, never
  tmux. **Left**: an agent does all on its own tasks, and reads and comments on its project's
  others: a scope, no boundary, since a process of yours can name another pane.
- **The tasks' store** (0600, on the Mac alone) is reached by pages only with the sign-in. Agents'
  text is redacted, yours is not: you can purge a text or a file for good. Its input log holds what
  was typed into panes, but no password at a recognized prompt and no line begun with a space
  (`terminum.md` AC-147). **Left**: a password typed at a prompt it does not recognize is kept.
- **A host's project** (`terminum-remote.md` AC-290), set only in the host's menu: every process of
  that host's user that reaches its link reads the project's tasks, comments, files and reports and
  works on its tasks as a worker, never a manager and never queuing integration. A pool agent on
  that host starts there (`terminum-dispatcher.md` AC-291). **Left**: a broken
  host reads the whole project and writes comments its other agents read, which they are told are
  data; and a window the host's [+] opened is the project's manager, whose tools any process of
  that host's user can call by naming its pane (as for a host pane you add to a project), including
  `send_to_session` into the project's panes on this Mac: map only a host you trust as much as
  this Mac.
- **The usage commands** (`terminum-dispatcher.md` AC-168, AC-292): each agent kind's line in
  `dispatcher.usageCommands` of your settings.json, yours to change or to empty, runs by itself,
  hourly or oftener, on this Mac and, over ssh in your login shell, on every host whose link is up:
  wherever a pool agent of that kind starts **or the session list shows a session of it, so a host
  you only opened a session on is asked too**. A Claude Code whose answer names no meters (signed
  in by a long-lived token, or an account with no subscription: an API key, Bedrock, Vertex) is
  then asked one word on its smallest model, a few thousand of its tokens each time, while its
  line keeps terminum's own `-p /usage --output-format json`. Each ask
  on a host is a new ssh connection. Only percents, window lengths and reset times are kept, and
  of an ask that failed its first error line, the host's own words, in terminumd's log, and on the
  page until the command next answers. **Left**: machines whose longest window (the week; a
  shorter one where their readings name none longer) resets at the same time, and whose shorter
  windows do not say otherwise, are shown as one account, each with the newest reading, so a broken host that reports
  this Mac's reset time sets the percent the page shows for this Mac: a number on the page, which
  starts and stops nothing.
- **The pools of agents**: an agent's command is one line you wrote, run in your login shell, kept
  and shown as written: **keep a secret in your shell's environment, never in the command.**
  **Left**: a process of yours can change the store, so RUN's dialog shows the command in full
  before it runs.
- **A run's agent's permissions are its command's.** A bypassing command
  (`claude --dangerously-skip-permissions`, `codex --dangerously-bypass-approvals-and-sandbox`)
  runs any tool with no question, so whatever it reads (a task an agent wrote, a comment, a file,
  a web page) is one step from running; Codex then has no sandbox and no hook that refuses.

### Dispatcher's typing and closing

- **Typing**: only in a pane it started and marked, at that agent's empty box, and only what the
  typing gate of `terminum-dispatcher.md` §9 lists: task IDs with fixed words; the prompt of a
  human's RUN, with the human comments saved since its previous run on a continuation (AC-122) and, on a fresh start, the humans' and the project's manager's comments, each said to be whose (AC-209); a schedule's; a project's manager's; a project's Boss's, said to be its; the integration
  queue's own words; your first prompt in + Session's box, once, into the pane that request
  started (`terminum-dispatcher.md` AC-204); your reply to a report made in a task's Dispatcher run, as a RUN of
  that task in that run's conversation, never a fresh or grouped start, in fixed words naming the task and the
  report by their IDs with your text (`terminum-reports.md` AC-270): an agent's report text is never typed, and any
  other report (a session you opened, a manager's, the Supervisor's, an incident's, a digest) gets no reply field.
  One exception to "a pane it started": your Answer, Continue with Recommended or option on a task whose agent asked
  from a session you opened types once fixed words with the task's own ID into that pane, only while it holds
  the agent conversation that asked (a pane number tmux gives again after a restart gets nothing), no run's mark
  on it but its + Session's own, Claude Code or Codex in front with its turn's end recorded by its
  hooks and an empty box, outside tmux modes; your text is never typed: the
  agent reads it as a comment by `get_task` (`terminum-dispatcher.md` AC-285). Where that session cannot
  take it at your press (its agent works, its box holds a draft) the page says the answer is kept, and one
  other fixed line with the task's ID, saying you answered earlier, is typed later without you at the keys: within 24 hours of the press, while its question still waits
  and you have not cancelled it, every check read anew then, no key of yours in that pane for 60 s (a page's, or
  that of a terminal attached by hand that shows the pane), never again once tmux took the paste or gave no answer to it; a kept answer starts no run,
  and no agent's tool shows, keeps or cancels one. Where terminumd no longer
  holds what the pane's hooks said (it restarted, a host's link dropped), the conversation and its turn's end are
  read from the mark the agent's own hook keeps in the pane's tmux option, and tmux judges that mark again in the
  commands that type; a process of yours that can set a pane's option can already type into that pane. **Left**:
  an agent killed while terminumd holds no record of its pane's hooks leaves its mark until an agent's hook next
  speaks there, so an agent of the same kind started there with no hook of terminum's, or a Codex before its first
  prompt, would get those fixed words; and a prompt whose mark tmux did not take within a second leaves the turn
  before it marked over, so the words could reach an agent at work; both hold for as long as an answer is kept,
  up to a day; and keys you type in a terminal attached by hand between a kept answer's paste and its Enter are
  not seen, so they could go with those words. A task's words never reach the shell an agent leaves. **Left**: in one
  session of several tasks an agent-written task can still sway the others once read.
- **Closing and ending**: it closes only such a pane, its agent idle, and at a task's time budget
  signals what runs under it by pid and start time, its shell spared, never by name or pattern.
- **Give up** (`terminum-dispatcher.md` AC-138): your confirmation releases the run, then sends Esc
  only to its marked pane with Claude Code or Codex in front, outside tmux modes. One fixed task-ID
  instruction asks it to stop its background work and subagents and end its turn, through the gate
  at an empty box. The conversation, shell, window and queued commits stay. Unreachable agents
  receive no terminal input; the durable cancellation notice answers their next task-tool call.
- **Auto-Dispatch** (AC-170), off until you turn it on for a project, starts tasks no human looked
  at, an agent's own too: **an agent that writes tasks can have them run by another, with that
  one's permissions, and those can write more.** What bounds it: its starts in 24 hours (as made:
  10), the severities you tick and a wait (as made: P0 and P1, after 10 minutes), the agents'
  slots and limits, a breaker. **Set the agents' week and month limits**: the cap counts tasks,
  not what they spend. **Left**: a process of yours writing the store could turn it on.
- **A resume after tmux ends** (`terminum-dispatcher.md` AC-205): a run Dispatcher started, at work on a
  task in progress, goes on by itself in a new window once its tmux server is back, with no new press:
  the press that started it stands. It resumes its own conversation with the pool's command as it is
  then, types only the task IDs with fixed words, and never resumes a window closed by hand, + Session's
  or your own sessions; a second end of that server within the hour of a resume resumes nothing.
  **Left**: an agent whose work kills tmux runs once more before the hour stops it; a process in that
  tmux can change the server's identity option and close its own window to have its run resumed, at
  most once an hour, with the same words.
- **Schedules**: a schedule's window shows its prompt and command before Save. **Left**: a
  process of yours writing the store could add one, a recurring run with every tool, so the board
  shows each schedule's author and last change (`terminum-schedules.md` §9).

### A project's manager

The session + Session starts for a project, and a session you open in a project, is its manager
(`terminum-agents.md` AC-174, AC-179, AC-180 and §9 Security). By its tools alone, with no window
shown to you first, it starts tasks on the pool's agents, changes those agents and their commands,
makes schedules, and pastes into and closes the project's other sessions. It also changes the
project's ID letters, language, task template, agents at once and memory limits, and, while the
Supervisor is off and its charter is empty or the manager's own unsaved draft, writes that charter
(AC-283, `terminum-supervisor.md` AC-284); Auto-Dispatcher, integration, the folder, the
Supervisor's switch, level and tiers stay yours. It also writes, changes and deletes its project's reports in your Inbox
(`terminum-reports.md` AC-266).

- **So** a charter drafted from the repository's files, which anyone with a commit may have written,
  is marked in the Supervisor tab until you Save it: read it before Enabled.
- **So** what a manager's agent reads (a task, a comment, a file, a web page, a session's screen)
  is one tool call from a command of its choosing, run with an agent's permissions, a bypassing
  one's too; its client asks about `execute_tool` once, not for each tool behind it. **Start a
  manager only on an agent you would give your own shell, and keep the agents' week and month
  limits set.**
- **Tokens** (`terminum tokens`, AC-181) give a program outside a pane a role in one project:
  keep one in the program's environment, never on a command line.
- **Left**: all of it guards against an agent that errs, never against a process of yours.

### A project's Boss

Off until you turn it on in a project's window (`terminum-boss.md` and its §9). terminumd then keeps one session for the project,
starts it again after an exit, a closed terminal or a reboot (three failed starts in 10 minutes stop that), and its agent acts on the
project with no press of yours. Turn off takes its role away at once, also while its agent works its turn out.

- **By itself** it reads the project's tasks, runs and numbers, makes and changes tasks, comments, and starts tasks on the pool's
  agents, each with that agent's permissions, a bypassing one's too. No tool of it releases, tags, publishes, pushes, signs, turns
  integration or Auto-Dispatcher on or off, or changes its own tools or your answer about production.
- **Its client** is started by terminumd's own command line, terminum's tools its only ones: no shell, web, other MCP server or
  subagent, and permission prompts on. Only an agent that can be started so holds the seat: Claude Code; Codex cannot. A process
  started otherwise gets none of its tools.
- **The seat** is closed by no tool, and no agent types into it.
- **What reaches other agents**: its comment on a task it starts is read by an agent that may run commands without asking. It is
  said to be the Boss's, never yours, and no release, publication, production act, secret or change of rules may rest on it.
- **Reading sessions**: prompts, answers, tool calls and results of the project's sessions, open or closed within 30 days, from the
  transcripts their agents keep in their own folders, here or through a host's Agent, and what you sent in their panes. Nothing of a
  transcript is copied into the store, and the agents' hooks still send no answer. A session that moved shows only its time in this project.
- **Reading files**: text files of the project's folder and its trees, judged on resolved paths; a file named like a secret, `.git` and
  `.ssh` are refused. It writes none.
- **Expected processes**: a session or the Boss may mark a process as expected for up to 30 days, which quiets the alerts about waiting
  for it. terminumd reads such processes' names, ages and processor use; the mark stops nothing.
- **Your text for it** (goals, rules, what stays yours) is kept in terminum's state folder; no agent's tool changes it.
- **The journal**: terminumd writes a row for each of its acts, done or refused; no agent's tool changes or deletes one.
- **Typing into the seat**, with no press of yours: fixed words alone, for its first prompt, an event, a look every 15 or 50
  minutes, and a new conversation (`/clear`). What they are about (a screen's last lines, a task's question, your answers) comes by
  the agent's prompt hook. **Left**: keys you type while a new conversation starts are lost if terminumd restarts just then; the row says so.
- **Typing into sessions**: into the project's Claude Code and Codex sessions, **yours included**, under a first line that says it is
  the Boss's and not yours; only at an empty box after a turn's end, never within 60 s of your key there, never into the
  Supervisor's or the integration queue's sessions. A text a session cannot take is kept, one a session, and typed once within 24 hours
  or dropped. Agents are told to take it as a manager's word and to refuse in it a release, a publication, a production act, a
  secret, a push but the landing, and a change of rules or permissions. **Left**: that is an instruction, not code.
- **Answers in your place**: it may answer a task's question that the asking agent marked operational by naming a rule of your text. Code checks
  that the rule is there, not that it fits. Your answer always wins; marking its answer wrong stops its acts there for 24 hours.
- **Landing**: it may say "land" only where you answered that a landing does not reach production. Elsewhere its words say they are no
  go-ahead, and the integration queue holds the commits of its work until you Release that very commit on the page. **Left**: with
  integration off nothing holds them; a session lands by its own permissions.
- **Your turn**: in a turn that your Enter on terminum's page started, it also has a manager's tools (above), archives your tasks and
  closes sessions you opened. In any other turn, and whenever it is unsure whose turn it is, such a call is refused; the Boss may put that exact call on a card,
  and your Confirm runs it at most once, unless what it is about changed. An agent's command line and its spending limits need
  Confirm in every turn.
- **Left**: what it reads (a task, a comment, a screen, a transcript, a file) is one tool call from words of its choosing before an agent with a shell.
  What it reads may reach its model's provider, what a session of another provider's agent holds included; text is masked by a secret's
  shape, so one written in plain words is not. **Turn it on only where you would leave a manager unwatched, and keep the agents'
  week and month limits set.**

### The integration queue

Off until you turn it on in the Integration tab of a project's window. Its stages' lines (Prepare,
Verify, Check, Publish, After, Cleanup) are then **a standing permission to run commands and to
push as you** (`terminum-integration.md` AC-186, AC-191, AC-198 and §9 Security). Only a signed-in
page writes them; an agent chooses only which commit is queued, and no task's text reaches a
commit, a command or a shell. terminumd's own push is one commit whose check was green, never
forced, never a tag. It moves your project's folder only by a fast-forward, and only while `git status --porcelain`
is empty there. **Left**: a check runs the queued code as you, and the check is the
candidate's own, so a task can change what checks it: **read the batches and the published
history.**

### Project Supervisor

The Supervisor is off per project until the owner enables it. Discovery and each call use
the project's current level. terminumd binds the role to its own pane record and checks
local process ancestry both when a caller names that pane and when it names a different
pane; while a Supervisor pane is marked, a call whose process the system does not name is refused. A disabled or replaced generation keeps the pane's role with its tools inactive.
Only the signed-in owner's settings can change the level. Project imports preserve it.
Tokens keep their own roles.

Observer can list and read its project's tasks. Advisor can also add comments and ask on
a task linked to its pane; a round never creates a task, the register does (`terminum-supervisor.md` AC-238). Operator can also list runs, read the
project dashboard, promote a queued task, give up a run and start a free task on a
named project agent. Dispatcher supplies the start prompt from the task IDs and fixed
words. Give up frees the slot and leaves the window. Every level refuses terminal
input, session closure, transcript and attachment access, pool and schedule management,
token operations and protected settings. The critical line delivers incidents at every
level. The Supervisor starts one kind of agent run by itself: where the owner chose a design reviewer for the
project, Dispatcher starts a design review on that pool agent, with fixed words and task IDs, at most two per
design. A round is the owner's Investigate press, ended at the
project's round time limit, and Talk the owner's press. Round and Talk registration and the evidence and hold tools follow their
own acceptance cases (`terminum-supervisor.md` AC-231, AC-232, AC-234, AC-235, AC-237–239,
AC-244, AC-245, AC-258). Its report tools follow the level too: an Observer reads reports, an Advisor also
makes them and adds to them, an Operator also changes and deletes them (`terminum-reports.md` AC-280).

- **Rounds and Talk**: Dispatcher writes a fixed case-file ID prompt to the marked round
  pane, through its existing typing gate. Talk requires the human's press and pastes its
  fixed ID prompt once into the pane the press started. Task text stays in bounded data
  fields in the case file. The round reports through typed tools. Outside prose goes
  only to a tool-free reader, whose closed categories and counts can inform a marked
  task. Auto-Dispatcher excludes that task until a human moves it
  (`terminum-supervisor.md` AC-234, AC-244, AC-262).
- **Command channels**: saving in the signed-in Supervisor tab authorizes the ordered
  executables to send fixed incident notices. The owner-wide settings stay out of
  project imports and exports. terminumd starts the absolute executable directly.
  Fixed templates on standard input contain incident IDs, levels, counts and an optional
  link built from the owner's HTTPS origin. Task or comment text, home paths and
  credentials stay out of the template. The child starts in `/` with `PATH=/usr/bin:/bin`
  and `LANG=C`. Its output is discarded. Each attempt has a five-second deadline and
  terminumd ends the process group it started. Incident actions require the signed-in
  page. A manual test sends fixed test text. A weekly check passes `--check` and fixed
  check text, with the wrapper responsible for the silent check. A claimed send can be
  lost if terminumd exits before the command runs. A failed delivery produces a local
  incident and tries the next command. Quiet hours defer ordinary automatic notices
  (`terminum-supervisor.md` AC-227–229, AC-263).
- **Probe commands**: the owner confirms the displayed command. Probe metric output is
  bounded and checked. Import leaves command candidates inactive until confirmation.
  Export includes commands and secrets only when the owner selects them. The export
  holds those values in plain text (`terminum-supervisor.md` AC-220, AC-260).
- **Outside feedback** uses a separately configured, approved probe. Its bounded
  output reaches a local reader with no tools, model endpoint, or session. The reader
  returns fixed categories and a count. The reference combines an owner-saved HTTPS
  base with a positive integer. Terminum does not fetch it. Raw prose stays out of
  retained probe data, tasks, comments, case files, and signals. The task's outside mark
  blocks automated starts by Auto-Dispatcher or the Supervisor until a human moves it
  (`terminum-supervisor.md` AC-262).
- **Left**: a round's agent keeps its pool command's permissions, with AC-156's risk of a
  bypassing command (`terminum-dispatcher.md` §9), so choose agents without bypass for the
  Supervisor's tiers. A design reviewer reads changes another agent wrote, with its own pool command's
  permissions: choose an agent without bypass. An Operator can start a task whose text or comments it wrote, so the
  worker it starts reads the Supervisor's words with its own pool command's permissions:
  set Advisor to keep every such start a human's; a chosen Design reviewer starts at Advisor too.
  A process running as the same user can change the local store, tmux
  or the commands the owner configured. The scoped tools bound model actions through terminumd.
  An owner-configured command runs with that user's OS access and can launch processes that leave its group. Keep the private charter,
  register, case files, ledger and baselines out of tracked files.

### Idle agents' exit

Off until you set its days in Settings. Then terminumd types only Ctrl+C twice and `/exit` with
Enter into a pane whose Claude Code or Codex is idle at an empty box, that nobody showed for those
days and that is not Dispatcher's. What the agent ran in the background ends with it
(`terminum-agents.md` AC-153).

### Restart of a Codex under a shared app-server

Only on your press of Restart in that Codex's window. terminumd types the idle exit's keys into the
pane your page shows, each only while that same process is in front with an empty box and no turn
at work on its screen, then one line into the pane's shell: `codex`, the options and the `resume` or `fork`
session it reads from that Codex's own process, and `--no-daemon`. Every word must be one any shell
reads as itself, so nothing is quoted; a run with another word, or a secret's shape, gets no
Restart. It types no prompt and no text from the page (which words: `terminum-agents.md` AC-306).

## What is kept on disk

| What | How it is kept, and what is left |
|---|---|
| Sent history | What you send to a shell or an agent is kept on the Mac (0600), for signed-in pages, and for the project's Boss's search where you turned it on. A line starting with a space is never kept; values of words named like secrets, and words of secrets' shapes, are written as `[redacted]`. **Left**: a quote that opens inside a value's word (`TOKEN=abc'd e'`) is not followed; other secrets typed on a command line are kept as typed (`terminum-terminal.md` AC-90). |
| Last lines (`lastLines`) | What a terminal printed (a token, a `.env` you displayed) is kept on disk for a shown pane's last lines, so it survives a reboot; what turns that off: `terminum-lifecycle.md` AC-96. |
| Bookmarks | Selected terminal text and your note, which can hold what the terminal showed, are kept 0600 and sent only to signed-in pages (`terminum-terminal.md` AC-33). |
| Reboot restore | `layout.json` (0600) holds the layout, never output, history or environment; only shells are started again (`terminum-lifecycle.md` AC-15). |

## Updates and releases

- **The update check** is the only request terminumd makes by itself: one `HEAD` a day to the
  project's GitHub releases page. Nothing is downloaded or installed; `state/no-update-check`
  turns it off (`terminum-lifecycle.md` AC-17).
- **The installer and releases**: `install.sh` and `terminum upgrade` verify the signature of
  `SHA256SUMS` with the release key they carry, before the checksum, and refuse root. Releases are
  built on the maintainer's own machines and signed only on the maintainer's Macs, the release
  key's signature always by the Mac signer (`docs/RELEASING.md` "From Linux; the Mac signer";
  `terminum-lifecycle.md` §9 Security). **Left**: a program running as the maintainer on a machine
  that holds a signer's ssh key can have any Mach-O signed with the Developer ID and any list of
  sums in a release's shape, a future version's too, signed with the release key; the signer's
  journal records each, and nothing is public without the maintainer's GitHub account; whoever
  logs in to the signer's account with a shell can sign anything. The folder access macOS grants terminumd passes to every program in terminum's tmux,
  agents too. The repository's rulesets refuse everyone a force-push to `main` or its deletion,
  and a moved or deleted `v*` tag; fast-forward pushes and new tags pass. **Left**:
  whoever controls the maintainer's GitHub account can replace a release's `install.sh`, which a
  *first* `curl | sh` trusts, or remove those rulesets.

## Reporting

Report a vulnerability privately through the repository's security advisories ("Report a
vulnerability"), not in a public issue. Include the version (`terminumd --version`), the macOS and
tmux versions, and the smallest reproduction.
