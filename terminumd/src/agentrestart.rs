// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A human's Restart of a Codex attached to a shared app-server (`terminum-agents.md` AC-306), pressed
//! in that run's window (AC-208): terminumd quits that Codex with the idle exit's keys (Ctrl+C twice,
//! then `/exit` and Enter while it stays, each only while it is idle with its box shown empty), then
//! types into the pane's shell the run's own command line with `--no-daemon` added, and Enter. The
//! line is read from the run's process: its options and the conversation it was started in (`resume`
//! and its session), never its prompt. Only the run that window was about, still attached, in a
//! shell's pane that is not Dispatcher's and in no tmux mode; any miss types nothing more and says why.

use std::sync::Arc;

use crate::agentnotice::{agent, noticed, CODEX_SHARED};
use crate::app::Shared;
use crate::idle_exit::{ask, busy, quit, send, shell_root, PROMPT_FIRST};
use crate::page::Page;
use crate::process::codex::{self, may_attach, NO_DAEMON};
use crate::process::{foreground, program_at};
use crate::tmux::titles::is_shell;
use crate::tmux::Server;

const FIELDS: &str = "#{pane_in_mode}\t#{@terminum-run}\t#{pane_current_command}\t#{pane_tty}\t#{@tm-noticed}\t#{pane_start_command}";

/// What tmux says of the pane (FIELDS).
#[derive(Debug, Default)]
struct Pane {
    in_mode: bool,
    run: String,
    command: String,
    tty: String,
    noticed: String,
    start: String,
}

async fn read(server: &Server, pane: &str) -> Result<Pane, String> {
    let said = ask(server, format!("display -p -t {pane} '{FIELDS}'")).await?;
    let f: Vec<&str> = said.first().ok_or("tmux does not answer")?.splitn(6, '\t').collect();
    let at = |i: usize| f.get(i).copied().unwrap_or("").to_string();
    Ok(Pane { in_mode: at(0) != "0", run: at(1), command: at(2), tty: at(3), noticed: at(4), start: at(5) })
}

/// The line that starts the Codex of `words` (a process's) again in its own process: `codex`, its
/// options as the idle exit's resume reads them (AC-153), the conversation it was started in, and
/// `--no-daemon`. None where the options cannot be read, hold a secret or a control character, or
/// name a remote server (Codex refuses that with `--no-daemon`), and for a Codex that would not attach.
pub fn line(words: &[String]) -> Option<String> {
    let rest = &words[program_at(words, "codex")? + 1..];
    if !may_attach(words) || rest.iter().any(|w| w.starts_with("--remote")) {
        return None;
    }
    let opts = crate::agentopts::resumed("codex", rest)?;
    let session = crate::agentopts::codex_session(rest);
    let line = crate::termtext::posix_line(std::iter::once("codex".to_string()).chain(opts).chain(session).chain([NO_DAEMON.to_string()]));
    (crate::tmux::args::check_text(&line).is_ok() && crate::sent::redact(&line) == line).then_some(line)
}

/// Why the pane takes no restart, by what tmux says of it; none when it may.
fn refused(p: &Pane) -> Option<&'static str> {
    if !p.run.is_empty() {
        return Some("it is Dispatcher's pane: its run ends it");
    }
    if p.in_mode {
        return Some("the pane is in a tmux mode");
    }
    if !shell_root(&p.start) {
        return Some("Codex is the pane's own program: quitting it would close the pane");
    }
    None
}

/// The line a Restart would type for the run of `words` in front of `pane`, where the pane takes one.
pub async fn offered(server: &Server, pane: &str, words: &[String]) -> Option<String> {
    let line = line(words)?;
    read(server, pane).await.ok().filter(|p| refused(p).is_none()).map(|_| line)
}

/// Why the next key may not go, read just before it: none while `first`'s program still runs in front of
/// a pane in no mode, idle, its box shown empty.
async fn holds(app: &Shared, server: &Server, pane: &str, key: &str, first: &Pane) -> Option<String> {
    let p = match read(server, pane).await {
        Ok(p) => p,
        Err(e) => return Some(e),
    };
    if p.command != first.command {
        return Some("Codex no longer runs in front".into());
    }
    if p.in_mode || !p.run.is_empty() {
        return Some("the pane is in a tmux mode, or Dispatcher took it".into());
    }
    if busy(app, key) {
        return Some("Codex is at work: press Restart once it is idle".into());
    }
    use crate::dispatcher::screen::Screen;
    match crate::dispatcher::read_screen(server, pane, "codex").await {
        Err(e) => Some(e),
        Ok(Screen::Empty) => None,
        Ok(Screen::Holds(_)) => Some("its box holds a draft: send or clear it first".into()),
        Ok(Screen::Asks) => Some("it asks a question: answer it first".into()),
        Ok(Screen::Unknown) => Some("its screen is not known".into()),
    }
}

/// The checks of the run in front of `pane` and the line that starts it again: the Codex the window of
/// AC-208 was about (`@tm-noticed` names its process), still attached to a shared server that runs.
async fn check(server: &Server, pane: &str) -> Result<(Pane, String), String> {
    let first = read(server, pane).await?;
    let tty = first.tty.clone();
    let run = tokio::task::spawn_blocking(move || foreground(&tty)).await.map_err(|e| e.to_string())?;
    let run = run.filter(|r| agent(&first.command, &r.words) == Some("codex")).ok_or("Codex does not run in front of this pane")?;
    if !noticed(&first.noticed, run.pid).contains(&CODEX_SHARED) {
        return Err("this is not the Codex that window was about".into());
    }
    if !may_attach(&run.words) || run.children {
        return Err("this Codex runs in its own process already".into());
    }
    if tokio::task::spawn_blocking(codex::running).await.map_err(|e| e.to_string())?.is_none() {
        return Err("no shared codex app-server runs".into());
    }
    let line = line(&run.words).ok_or("terminum cannot read how this Codex was started")?;
    match refused(&first) {
        Some(why) => Err(why.into()),
        None => Ok((first, line)),
    }
}

/// Quits the Codex in front of `pane` and types `line` and Enter into its shell, under the pane's typing queue.
async fn restart(app: &Shared, server: &Arc<Server>, pane: &str, key: &str, first: &Pane, line: &str, who: crate::inputs::Who) -> Result<(), String> {
    let _held = server.typing(pane).lock_owned().await;
    let (_, quitted) = quit(app, server, pane, who.clone(), "Codex", || holds(app, server, pane, key, first)).await;
    quitted?;
    tokio::time::sleep(PROMPT_FIRST).await;                   // its shell's prompt comes first
    let by_hand = |why: &str| format!("Codex ended, but {why}; start it with: {line}");
    let now = read(server, pane).await.map_err(|e| by_hand(&e))?;
    if !is_shell(&now.command) || now.in_mode {
        return Err(by_hand("no idle shell is in front"));
    }
    let typed = format!("-l {}", crate::tmux::args::quote(line));
    let sent = send(server, pane, &[&typed, "Enter"]).await;
    crate::inputs::wrote(app, who, "keys", server, pane, &format!("{line}<Enter>"), sent.clone().err(), None);
    sent.map_err(|e| by_hand(&e))
}

/// The page's `noticerestart {id}`: the human pressed Restart in the window of the pane it shows.
pub async fn handle(app: &Shared, page: &Arc<Page>, id: &str) {
    let got = async {
        if page.state.lock().shown.as_ref().is_none_or(|s| s.key != id) {
            return Err("show its pane first".to_string());
        }
        let (server, pane) = app.tmux.resolve(id).filter(|(s, _)| s.is_local()).ok_or("the pane is not on terminum's own machine")?;
        let (first, line) = check(&server, &pane).await?;
        let who = crate::inputs::Who::user("restart", Some(page.id), &page.client);
        restart(app, &server, &pane, id, &first, &line, who).await.map(|()| line)
    }.await;
    match got {
        Ok(line) => tracing::info!(event = "notice.restarted", key = id, line),
        Err(why) => crate::page::client::error(page, format!("Codex was not restarted: {why}"), None),
    }
}

#[cfg(test)]
#[path = "agentrestart_tests.rs"]
mod tests;
