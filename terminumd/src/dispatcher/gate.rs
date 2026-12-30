// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The typing gate (`terminum-dispatcher.md` AC-121, AC-122, §9): the only way Dispatcher types. All in order, on the
//! pane's typing queue; any miss types nothing, or no Enter, and says which. The paste and the Enter
//! are tmux's own to refuse: it reads the mark and the exit in the same command that types.

mod miss;
pub(super) mod seat;
pub(super) mod session;

use std::time::Duration;

use super::runs::Run;
use super::screen::{self, Screen};
pub use miss::Miss;
use crate::app::Shared;
use crate::boss::led;
use crate::tmux::control::Control;
use crate::tmux::{turnmark, Server};

/// What a press types may hold line ends, nothing else unseen: tmux would refuse it after the run was written.
pub(crate) fn has_stray(text: &str) -> bool {
    text.split(['\n', '\t']).any(crate::termtext::has_control)
}

/// How long what was pasted may take to show in the box.
const SHOWN: Duration = Duration::from_millis(1500);
/// A first prompt's: an agent still starting on a busy machine shows it seconds late, and one
/// given up on stands there unsent. Not scaled by a test's clock: the agent's own real time.
const SHOWN_FIRST: Duration = Duration::from_secs(30);

/// Why nothing is typed into an agent at work.
pub(super) const WORKING: &str = "the agent is working";
const DRAFT: &str = "its input box holds a draft";
const ASKS: &str = "the agent asks a question";
const HUMAN_TYPED: &str = "a human typed in its pane";
/// How a press ends that failed after its paste: in the session's box, or sent.
pub(crate) const MAY_STAND: &str = "; its words may be in the session already";

fn other(why: impl Into<String>) -> Miss {
    Miss::Other(why.into())
}

/// The screen of `kind`'s agent in `pane`.
pub async fn read(server: &Server, pane: &str, kind: &str) -> Result<Screen, String> {
    let rows = server.run(format!("capture-pane -e -p -t {pane}")).await.map_err(|e| format!("tmux did not give its screen: {e}"))?;
    Ok(screen::read(kind, &rows))
}

/// What the gate's other branch prints: the pane was no more `run`'s, or its agent's exit was recorded.
const REFUSED: &str = "terminum-gate-refused";

/// `line`, if at that moment the pane still carries `mark`, `agent_live`: with its agent's exit not recorded: tmux judges
/// both in the command that types; the answer is `line`'s own (`Control::run_if`).
pub(super) async fn guarded(client: &Control, mark: (&str, &str), pane: &str, line: &str, agent_live: bool) -> Result<(), String> {
    guarded_front(client, mark, pane, line, agent_live, None, None).await
}

/// The pane option a run marks its pane by.
pub(super) const RUN: &str = "@terminum-run";

/// `line` while the pane carries `mark`, an option and its value; "": while it carries none (AC-285). `turn`: also while
/// the pane's turn mark is still the one that admitted the press.
async fn guarded_front(client: &Control, mark: (&str, &str), pane: &str, line: &str, agent_live: bool, command: Option<&str>, turn: Option<&str>) -> Result<(), String> {
    let marked = format!("#{{==:#{{{}}},{}}}", mark.0, mark.1);
    let test = if agent_live { format!("#{{&&:{marked},#{{==:#{{@terminum-exit}},}}}}") } else { marked };
    let test = match turn {
        Some(mark) => format!("#{{&&:{test},{}}}", turnmark::is(mark)),
        None => test,
    };
    let test = match command {
        Some(name) => {
            let front = format!("#{{==:#{{pane_current_command}},{name}}}");
            let ready = format!("#{{&&:{front},#{{==:#{{pane_in_mode}},0}}}}");
            format!("#{{&&:{test},{ready}}}")
        }
        None => test,
    };
    match client.run_if(pane, &test, line, &format!("display -p {REFUSED}")).await? {
        said if said.iter().any(|line| line == REFUSED) && command.is_some() => Err("its run mark, live agent, foreground program, tmux mode or turn no longer permits typing".into()),
        said if said.iter().any(|l| l == REFUSED) => Err("its pane is no more this run's, or its agent has ended".into()),
        _ => Ok(()),
    }
}

pub(super) async fn check_scope(app: &Shared, run: &Run, scope: super::firstprompt::Scope) -> Result<(), Miss> {
    let id = run.id.clone();
    super::store(app, move |tx| {
        if super::giveup::was_given_up(tx, &id)? {
            return Err("the human gave up on this run".into());
        }
        if crate::boss::answers::called_off(tx, &id)? {
            return Err(crate::boss::answers::OVERRULED.into());
        }
        scope.check(tx, &id)
    }).await.map_err(other)
}

enum Delivery<'a> {
    Normal { first: bool, scope: super::firstprompt::Scope },
    GiveUp { command: &'a str, since: std::time::Instant },
}

impl Delivery<'_> {
    fn command(&self) -> Option<&str> {
        match self {
            Self::Normal { .. } => None,
            Self::GiveUp { command, .. } => Some(command),
        }
    }

    async fn check(&self, app: &Shared, run: &Run, key: &str) -> Result<(), Miss> {
        match self {
            Self::Normal { scope, .. } => check_scope(app, run, *scope).await,
            Self::GiveUp { since, .. } if app.inputs.human_since(key, *since) => Err(other(HUMAN_TYPED)),
            Self::GiveUp { .. } => Ok(()),
        }
    }
}

/// Pastes `text` into `run`'s pane and sends it. `first`: its first prompt, no turn has ended yet:
/// the caller knows the agent has started. A run that is the Boss's work hears that a landing is not its to begin
/// (terminum-boss.md AC-327), by what the owner said of production now: read once nothing else types there.
pub async fn deliver(app: &Shared, run: &Run, server: &Server, pane: &str, text: &str, first: bool) -> Result<(), Miss> {
    deliver_within(app, run, server, pane, text, first, super::firstprompt::Scope::Human).await
}

pub(super) async fn deliver_within(app: &Shared, run: &Run, server: &Server, pane: &str, text: &str, first: bool, scope: super::firstprompt::Scope) -> Result<(), Miss> {
    let _held = server.typing(pane).lock_owned().await;
    let (id, project, words) = (run.id.clone(), run.project.clone(), text.to_string());
    let text = crate::tasks::api::snapshot(app, move |tx| led::with_line(tx, &project, &id, &words)).await.map_err(other)?;
    deliver_locked(app, run, server, pane, &text, Delivery::Normal { first, scope }).await
}

pub(super) async fn deliver_scoped(app: &Shared, run: &Run, server: &Server, pane: &str, text: &str, first: bool, scope: super::firstprompt::Scope) -> Result<(), Miss> {
    let _held = server.typing(pane).lock_owned().await;
    deliver_locked(app, run, server, pane, text, Delivery::Normal { first, scope }).await
}

pub(super) async fn interrupt_and_deliver(app: &Shared, run: &Run, server: &Server, pane: &str, text: &str, at: std::time::Instant) -> Result<(), Miss> {
    let key = server.key(pane);
    let _held = tokio::time::timeout(Duration::from_secs(5), app.inputs.act_queue(server, pane, &key, at)).await
        .map_err(|_| other("its typing queue did not become available within 5 seconds"))?
        .ok_or_else(|| other(HUMAN_TYPED))?;
    let rows = server.run(format!("display -p -t {pane} '#{{pane_current_command}}'")).await.map_err(other)?;
    let command = rows.first().ok_or_else(|| other("its foreground program is unknown"))?;
    if app.hooks.agent_in_front(&key, command) != Some(run.kind.as_str()) {
        return Err(other(format!("its coding agent no longer runs in front (its program: {command})")));
    }
    match read(server, pane, &run.kind).await.map_err(other)? {
        Screen::Empty | Screen::Holds(_) => {}
        Screen::Asks => return Err(Miss::NotEmpty(ASKS)),
        Screen::Unknown => return Err(other(format!("screen not known ({})", run.kind))),
    }
    let client = server.client(pane).ok_or_else(|| other("tmux does not answer"))?;
    if app.inputs.human_since(&server.key(pane), at) {
        return Err(other(HUMAN_TYPED));
    }
    let sent = guarded_front(&client, (RUN, &run.id), pane, &format!("send-keys -t {pane} Escape"), true, Some(command), None).await;
    let who = crate::inputs::Who::dispatcher("dispatcher.give_up", &run.id, &run.ids, &run.agent_id);
    if let Some((server, _)) = app.tmux.resolve(&server.key(pane)) {
        crate::inputs::wrote(app, who, "key", &server, pane, "<Esc>", sent.as_ref().err().cloned(), None);
    }
    sent.map_err(other)?;
    let until = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if app.inputs.human_since(&server.key(pane), at) {
            return Err(other(HUMAN_TYPED));
        }
        let rows = server.run(format!("capture-pane -e -p -t {pane}")).await.map_err(other)?;
        match screen::read(&run.kind, &rows) {
            Screen::Holds(_) => return Err(Miss::NotEmpty(DRAFT)),
            Screen::Asks => return Err(Miss::NotEmpty(ASKS)),
            Screen::Empty if screen::interrupt_ready(&run.kind, &rows) => break,
            _ => {}
        }
        if tokio::time::Instant::now() >= until {
            return Err(other("its agent did not show an idle empty input box within 5 seconds"));
        }
    }
    deliver_locked(app, run, server, pane, text, Delivery::GiveUp { command, since: at }).await
}

/// Waits until what was pasted shows in `kind`'s box; else no Enter.
async fn shown(server: &Server, pane: &str, kind: &str, text: &str, first: bool) -> Result<(), Miss> {
    let until = tokio::time::Instant::now() + if first { SHOWN_FIRST } else { SHOWN };
    loop {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if super::start::exit_of(server, pane).await.is_some() {
            return Err(other("the agent ended before what was pasted showed: no Enter"));
        }
        if screen::shows(&read(server, pane, kind).await.map_err(other)?, text) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= until {
            return Err(other("what was pasted did not show in its box: no Enter"));
        }
    }
}

/// An empty box on `kind`'s screen, else what stands in it.
async fn empty_box(server: &Server, pane: &str, kind: &str) -> Result<(), Miss> {
    match read(server, pane, kind).await.map_err(other)? {
        Screen::Empty => Ok(()),
        Screen::Holds(_) => Err(Miss::NotEmpty(DRAFT)),
        Screen::Asks => Err(Miss::NotEmpty(ASKS)),
        Screen::Unknown => Err(other(format!("screen not known ({kind})"))),
    }
}

/// What lets a press into a session the human opened: its + Session's run's mark, if one, and the pane's turn mark
/// where that, not terminumd's record of its hooks, said the pane holds the asking conversation (`holds`).
#[derive(Clone, Copy, Default)]
pub(super) struct Admitted<'a> {
    pub mark: Option<&'a str>,
    pub turn: Option<&'a str>,
    /// the turn mark as the caller saw it, "" for none, whoever admitted: tmux judges it with the paste and the Enter
    pub stood: Option<&'a str>,
    /// the conversation the pane holds: another's hooks heard since let nothing in
    pub asker: Option<&'a str>,
}

/// Why a pane does not hold the conversation that asked, or cannot be known to (AC-285).
pub(super) enum NotHeld {
    /// its hooks, or its mark, name another conversation, or the question's asker was never said
    Other,
    /// neither terminumd's record nor the pane's mark says which conversation it holds
    NotHeard,
    /// its mark says the turn is at work: so it is, or its end was not marked (an interrupt, work in the background)
    NoEnd,
    NotRead,
}

/// Whether pane `pane` holds `asker` (AC-285), on terminumd's record of its hooks (None), or, where that says no
/// turn's state (gone with a restart or its host's link, made again by a late event), on the mark the agent's own
/// hook keeps in the pane: the mark's value, when it names `asker` with its turn over.
pub(super) async fn holds(app: &Shared, server: &Server, pane: &str, asker: Option<&str>) -> Result<Option<String>, NotHeld> {
    let asker = asker.ok_or(NotHeld::Other)?;
    match app.hooks.heard(&server.key(pane)) {
        Some((session, _)) if session != asker => return Err(NotHeld::Other),
        Some((_, Some(_))) => return Ok(None),
        _ => {}
    }
    let value = turnmark::read(server, pane).await.map_err(|_| NotHeld::NotRead)?;
    match turnmark::parse(&value) {
        None => Err(NotHeld::NotHeard),
        Some(mark) if mark.session != asker => Err(NotHeld::Other),
        Some(mark) if !mark.over => Err(NotHeld::NoEnd),
        Some(_) => Ok(Some(value)),
    }
}

/// What AC-285's typing missed, whether tmux took the paste before it, and whether the miss is one that does not
/// pass by itself (the pane is Dispatcher's, no agent or another one is in front): a press is refused on it, never kept.
pub(super) struct Undelivered {
    pub miss: Miss,
    pub pasted: bool,
    pub lasting: bool,
}

/// How long AC-285's typing waits for the pane's typing queue: a slow server holds up neither a press nor the walk.
const QUEUE: Duration = Duration::from_secs(5);
/// Each tmux client: whether it is a control client, the pane it shows, and when its last key came (its server's
/// clock, in seconds).
const CLIENTS: &str = "list-clients -F '#{client_control_mode}\t#{pane_id}\t#{client_activity}'";

/// Whether a human pressed a key within `quiet` in a tmux client attached to `pane` by hand: `clients` as `CLIENTS`
/// lists them, `now` that server's clock in seconds. terminumd's own clients are control clients.
fn at_the_keys(clients: &[String], now: i64, pane: &str, quiet: Duration) -> bool {
    clients.iter().filter_map(|line| line.strip_prefix("0\t")?.split_once('\t'))
        .any(|(shown, active)| shown == pane && active.parse::<i64>().is_ok_and(|at| now - at < quiet.as_secs() as i64))
}

/// Whether a human was at `pane`'s keys within `quiet` (AC-285's kept answer): in the page or by an agent's prompt
/// there, as terminumd saw it, or in a tmux client attached by hand, as its server says.
pub(crate) async fn human_at(app: &Shared, server: &Server, pane: &str, quiet: Duration) -> Result<bool, String> {
    if std::time::Instant::now().checked_sub(quiet).is_none_or(|since| app.inputs.human_since(&server.key(pane), since)) {
        return Ok(true);
    }
    by_hand(server, pane, quiet).await
}

/// Whether a human pressed a key within `quiet` in a tmux client attached to `pane` by hand: no page's keys.
async fn by_hand(server: &Server, pane: &str, quiet: Duration) -> Result<bool, String> {
    let [now, clients]: [_; 2] = server.run_all(vec!["display -p '%s'".to_string(), CLIENTS.to_string()]).await
        .try_into().map_err(|_| "tmux did not answer both")?;
    let now = now?.first().and_then(|line| line.trim().parse().ok()).ok_or("tmux did not say its time")?;
    Ok(at_the_keys(&clients?, now, pane, quiet))
}

/// Pastes AC-285's fixed `text` for `task` into `pane`, a live session the human opened, and sends it (CLAUDE.md §2):
/// no run's mark but its + Session's own (`mark`), Claude Code or Codex in front, its turn's end recorded by its hooks
/// and its box empty, no tmux mode, no human typing since `since`; tmux judges the mark, the program and the
/// mode again in the commands that type. A press its pane's turn mark admitted (`by.turn`): the mark's agent must
/// be the one in front, and tmux judges the mark's value again too.
pub(super) async fn open_theirs<'a>(app: &'a Shared, server: &'a Server, pane: &'a str, by: Admitted<'a>, text: &'a str, since: std::time::Instant) -> Result<Open<'a>, Undelivered> {
    let Admitted { mark, turn, .. } = by;
    let before = |miss| Undelivered { miss, pasted: false, lasting: false };
    let never = |miss| Undelivered { miss, pasted: false, lasting: true };
    if has_stray(text) {
        return Err(never(other("the words have control or invisible characters")));
    }
    let held = tokio::time::timeout(QUEUE, server.typing(pane).lock_owned()).await
        .map_err(|_| before(other("its typing queue did not become available within 5 seconds")))?;
    let key = server.key(pane);
    let said = server.run(format!("display -p -t {pane} '#{{@terminum-run}}\t#{{pane_in_mode}}\t#{{pane_current_command}}'")).await.map_err(|e| before(other(format!("tmux does not answer: {e}"))))?;
    let fields: Vec<&str> = said.first().map_or(Vec::new(), |l| l.split('\t').collect());
    let field = |i: usize| fields.get(i).copied().unwrap_or("");
    if field(0) != mark.unwrap_or("") {
        return Err(never(other("its pane is Dispatcher's")));
    }
    if field(1) != "0" {
        return Err(before(other("the pane is in a tmux mode")));
    }
    let command = field(2).to_string();
    let marked = turn.and_then(turnmark::parse);
    let kind = app.hooks.agent_in_front(&key, &command)
        .ok_or_else(|| never(other(format!("no coding agent runs in front (its program: {command}): answer in its window"))))?;
    if marked.as_ref().is_some_and(|m| m.agent != kind) {
        return Err(never(other(format!("another coding agent runs in front than the one that asked (its program: {command}): answer in its window"))));
    }
    let open = Open { app, server, pane, by, text, since, key, command, kind, marked, _held: held };
    open.busy().map_err(before)?;
    empty_box(server, pane, kind).await.map_err(before)?;
    Ok(open)
}

/// A pane AC-285's gate found ready for `text`, its typing queue held: what the store keeps of the answer is written
/// between this and `deliver`, so a pane that cannot take it has nothing written of it.
pub(super) struct Open<'a> {
    app: &'a Shared,
    server: &'a Server,
    pane: &'a str,
    by: Admitted<'a>,
    text: &'a str,
    since: std::time::Instant,
    key: String,
    command: String,
    kind: &'static str,
    marked: Option<turnmark::Mark>,
    _held: tokio::sync::OwnedMutexGuard<()>,
}

impl Open<'_> {
    /// Idle only on its hooks' word: Claude Code's box reads empty while it works. A record that says its turn's
    /// state decides, also one that came back since the mark admitted the press (another conversation's: never);
    /// with none, the mark's own word. And no human typed there since `since`.
    fn busy(&self) -> Result<(), Miss> {
        let heard = self.app.hooks.heard(&self.key);
        if let (Some((session, _)), Some(asker)) = (&heard, self.by.asker) && session != asker {
            return Err(other("its pane holds another conversation now"));
        }
        let over = match (heard, &self.marked) {
            (Some((session, _)), Some(mark)) if session != mark.session => false,
            (Some((_, Some(over))), _) => over,
            _ => self.marked.is_some(),
        };
        if !over { Err(other(WORKING)) }
        else if self.app.inputs.human_since(&self.key, self.since) { Err(other(HUMAN_TYPED)) } else { Ok(()) }
    }

    /// Pastes the words as `who`'s and sends them, every check read again before the paste and before the Enter, the
    /// caller's own `also` after them.
    pub(super) async fn deliver<F, Fut>(self, who: crate::inputs::Who, also: F) -> Result<(), Undelivered>
    where F: Fn() -> Fut, Fut: std::future::Future<Output = Result<(), String>> {
        let before = |miss| Undelivered { miss, pasted: false, lasting: false };
        self.busy().map_err(before)?;
        let client = self.server.client(self.pane).ok_or_else(|| before(other("tmux does not answer")))?;
        let Admitted { mark, turn, stood, .. } = self.by;
        let to = Target { pane: self.pane, client: &client, mark: (RUN, mark.unwrap_or("")), agent_live: mark.is_some(), command: Some(&self.command), kind: self.kind, first: false, turn: turn.or(stood) };
        let (this, also) = (&self, &also);
        let (entered, pasted) = paste_and_enter(self.app, self.server, self.text, to, who, move |_| async move {
            this.busy()?;
            also().await.map_err(other)?;
            this.busy()                              // `also` takes its time: a key may have come meanwhile
        }).await;
        if pasted {
            self.app.dispatcher.later.typed(&self.key);      // tmux took words there: no others for a minute
        }
        entered.map_err(|miss| Undelivered { miss, pasted, lasting: false })
    }
}

/// `open_theirs`, then `deliver`, with nothing between them.
#[cfg(test)]
pub(super) async fn deliver_theirs(app: &Shared, server: &Server, pane: &str, by: Admitted<'_>, task: &str, text: &str, since: std::time::Instant) -> Result<(), Undelivered> {
    open_theirs(app, server, pane, by, text, since).await?.deliver(crate::inputs::Who::press("dispatcher.answer", task), || async { Ok(()) }).await
}

/// Where the gate types: the pane and its server's client, the option and value that mark it as the one meant (a run's;
/// `RUN` and "": no run's; a Boss's seat's), whether its agent's exit must still be unrecorded, the program that must
/// stay in front, the agent's kind for its screen, a first prompt's longer wait for the echo, the turn mark that must
/// stay as it admitted the press.
struct Target<'a> {
    pane: &'a str,
    client: &'a Control,
    mark: (&'a str, &'a str),
    agent_live: bool,
    command: Option<&'a str>,
    kind: &'a str,
    first: bool,
    turn: Option<&'a str>,
}

/// Pastes `text` and sends it, `check(enter)` before the paste and before Enter, tmux judging `to` in each; the buffer
/// goes either way, the input log keeps what went in as `who`'s (AC-147). Its miss, and whether tmux took the paste.
async fn paste_and_enter<F, Fut>(app: &Shared, server: &Server, text: &str, to: Target<'_>, who: crate::inputs::Who, check: F) -> (Result<(), Miss>, bool)
where F: Fn(bool) -> Fut, Fut: std::future::Future<Output = Result<(), Miss>> {
    let (pane, client) = (to.pane, to.client);
    let (key, by_boss) = (server.key(pane), who.sender == crate::inputs::BOSS);
    let buffer = match crate::page::typing::load_buffer(app, client, server, text).await {
        Ok(buffer) => buffer,
        Err(e) => return (Err(other(e)), false),
    };
    // a paste no answer came to (the link failed, AC-132) may stand in the box: nothing says tmux did not take it
    let mut unknown = false;
    let pasted = match check(false).await {
        Ok(()) => guarded_front(client, to.mark, pane, &format!("paste-buffer -p -b {buffer} -t {pane}"), to.agent_live, to.command, to.turn).await.map_err(|error| {
            unknown = client.may_have_gone(&error);
            other(format!("tmux {} the paste: {error}", if unknown { "did not answer" } else { "did not take" }))
        }),
        Err(miss) => Err(miss),
    };
    let took = pasted.is_ok() || unknown;
    let shown = match pasted {
        Ok(()) => shown(server, pane, to.kind, text, to.first).await,
        Err(miss) => Err(miss),
    };
    let _ = client.run(format!("delete-buffer -b {buffer}")).await;
    let entered = match shown {
        Ok(()) => async {
            check(true).await?;
            if by_boss { app.sent.bosses.remember(&key, text) } else { app.dispatcher.remember_typed(&key, text) }
            guarded_front(client, to.mark, pane, &format!("send-keys -t {pane} Enter"), to.agent_live, to.command, to.turn).await.map_err(|e| {
                // refused: who sends these words now is the human at the pane
                let _ = by_boss && !client.may_have_gone(&e) && app.sent.bosses.has(&key, text, true);
                other(format!("tmux did not take Enter: {e}"))
            })
        }.await,
        Err(m) => Err(m),
    };
    if let Some((server, _)) = app.tmux.resolve(&key) {
        let words = if entered.is_ok() { format!("{text}<Enter>") } else { text.to_string() };
        crate::inputs::wrote(app, who, "prompt", &server, pane, &words, entered.as_ref().err().map(Miss::to_string), None);
    }
    (entered, took)
}

async fn deliver_locked(app: &Shared, run: &Run, server: &Server, pane: &str, text: &str, delivery: Delivery<'_>) -> Result<(), Miss> {
    let command = delivery.command();
    let first = matches!(delivery, Delivery::Normal { first: true, .. });
    let said = server.run(format!("display -p -t {pane} '#{{@terminum-run}}\t#{{pane_in_mode}}\t#{{@terminum-exit}}\t#{{pane_current_command}}'")).await.map_err(|e| other(format!("tmux does not answer: {e}")))?;
    let fields: Vec<&str> = said.first().map_or(Vec::new(), |l| l.split('\t').collect());
    let field = |i: usize| fields.get(i).copied().unwrap_or("");
    if field(0) != run.id {
        return Err(other("its pane is not this run's"));
    }
    // its last screen still shows a box: a shell under it is told by the exit, or by its name
    if !field(2).is_empty() || crate::tmux::titles::SHELLS.contains(&crate::termtext::shell_name(field(3))) {
        return Err(other("the agent has ended: only its shell remains"));
    }
    if field(1) != "0" {
        return Err(other("the pane is in a tmux mode"));
    }
    if command.is_some_and(|name| field(3) != name) {
        return Err(other("its coding agent no longer runs in front"));
    }
    let key = server.key(pane);
    if !first && command.is_none() && (!run.turn_ended || app.hooks.working(&key)) {
        return Err(other(WORKING));
    }
    empty_box(server, pane, &run.kind).await?;
    delivery.check(app, run, &key).await?;
    let client = server.client(pane).ok_or_else(|| other("tmux does not answer"))?;
    let to = Target { pane, client: &client, mark: (RUN, &run.id), agent_live: true, command, kind: &run.kind, first, turn: None };
    let who = crate::inputs::Who::dispatcher("dispatcher.gate", &run.id, &run.ids, &run.agent_id);
    // Give up's Enter follows its own Esc: only a Normal delivery is checked again before it
    let (delivery, key) = (&delivery, key.as_str());
    let (entered, took) = paste_and_enter(app, server, text, to, who, move |enter| async move {
        if enter && !matches!(delivery, Delivery::Normal { .. }) { Ok(()) } else { delivery.check(app, run, key).await }
    }).await;
    entered.map_err(|miss| match miss { Miss::Other(why) if took => other(format!("{why}{MAY_STAND}")), miss => miss })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac285_a_key_in_a_client_attached_by_hand_counts_as_a_human_at_the_pane() {
        let clients = ["0\t%3\t1000".to_string(), "1\t%3\t1059".into(), "0\t%4\t1059".into(), "0\t%3\t".into()];
        let minute = Duration::from_secs(60);
        assert!(at_the_keys(&clients, 1059, "%3", minute), "a key 59 s ago");
        assert!(!at_the_keys(&clients, 1060, "%3", minute), "a minute of quiet");
        assert!(!at_the_keys(&clients[1..], 1060, "%3", minute), "terminumd's own control client, another pane's client, one of no time");
    }
}
