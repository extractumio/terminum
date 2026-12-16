// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A human's Restart of a Codex attached to a shared app-server (`terminum-agents.md` AC-306), pressed
//! in that run's window (AC-208): terminumd quits that Codex with the idle exit's keys (Ctrl+C twice,
//! then `/exit` and Enter while it stays, each only while it is idle with its box shown empty), then
//! types into the pane's shell the run's own command line with `--no-daemon` added, and Enter. The
//! line is read from the run's process: its options and the conversation it was started in (`resume`
//! and its session), never its prompt, and only words no shell reads as anything but themselves: the
//! shell in front may be any (fish, tcsh), so nothing is quoted and a word that would need it gives no
//! Restart. Only the run that window was about, still attached, in a shell's pane that is not
//! Dispatcher's and in no tmux mode; idle is read from its screen (such a Codex sends no hooks); every
//! key only while that same process is in front; any miss types nothing more and says why.

use std::sync::Arc;
use std::time::Instant;

use crate::agentnotice::{agent, noticed, CODEX_SHARED, COMMAND, IN_MODE, NOTICED, RUN, START};
use crate::app::Shared;
use crate::dispatcher::screen::{self, Screen};
use crate::idle_exit::{ask, quit, send, shell_root, PROMPT_FIRST};
use crate::page::Page;
use crate::process::codex::{self, may_attach, NO_DAEMON};
use crate::process::program_at;
use crate::tmux::titles::is_shell;
use crate::tmux::Server;

/// The line that starts the Codex of `words` (a process's) again in its own process: `codex`, its
/// options as the idle exit's resume reads them (AC-153), the conversation it was started in, and
/// `--no-daemon`. None where the options cannot be read or hold a secret, where a word is not plain
/// (letters, digits, `_@%+=:,./-`, no `=` or `%` first: what every shell reads as itself, so no control character either),
/// where they name a remote server (Codex refuses that with `--no-daemon`), and for a Codex that would not attach.
pub fn line(words: &[String]) -> Option<String> {
    let rest = &words[program_at(words, "codex")? + 1..];
    if !may_attach(words) || rest.iter().any(|w| w.starts_with("--remote")) {
        return None;
    }
    let opts = crate::agentopts::resumed("codex", rest)?;
    let all: Vec<String> = std::iter::once("codex".to_string()).chain(opts).chain(crate::agentopts::codex_session(rest)).chain([NO_DAEMON.to_string()]).collect();
    let line = all.join(" ");
    // a leading `=` is zsh's command path, a leading `%` fish's process
    let plain = |w: &String| crate::termtext::posix_word(w) == *w && !w.starts_with(['=', '%']);
    (all.iter().all(plain) && crate::sent::redact(&line) == line).then_some(line)
}

/// Why the pane takes no restart, by what tmux says of it (agentnotice's fields); none when it may.
fn refused(f: &[String]) -> Option<&'static str> {
    if !f[RUN].is_empty() {
        return Some("it is Dispatcher's pane: its run ends it");
    }
    if f[IN_MODE] != "0" {
        return Some("the pane is in a tmux mode");
    }
    if !shell_root(&f[START]) {
        return Some("Codex is the pane's own program: quitting it would close the pane");
    }
    None
}

/// The line a Restart would type for the run of `words` in front of the pane of fields `f`, where the pane takes one.
pub fn offered(f: &[String], words: &[String]) -> Option<String> {
    line(words).filter(|_| refused(f).is_none())
}

/// Why the next key may not go, read just before it: none while process `pid` still runs in front of a pane in
/// no mode and not Dispatcher's, no human typed since `at`, and its screen shows an empty box and nowhere "esc to interrupt".
async fn holds(app: &Shared, server: &Server, pane: &str, key: &str, pid: u32, at: Instant) -> Option<String> {
    let (f, run) = match crate::agentnotice::read(server, pane).await {
        Ok(read) => read,
        Err(e) => return Some(e),
    };
    if run.is_none_or(|r| r.pid != pid) {
        return Some("that Codex no longer runs in front".into());
    }
    if f[IN_MODE] != "0" || !f[RUN].is_empty() {
        return Some("the pane is in a tmux mode, or Dispatcher took it".into());
    }
    let rows = match ask(server, format!("capture-pane -e -p -t {pane}")).await {
        Ok(rows) => rows,
        Err(e) => return Some(e),
    };
    // last: a human's keys wait behind this queue, marked before it
    if app.inputs.human_since(key, at) {
        return Some("you typed in it meanwhile".into());
    }
    match screen::read("codex", &rows) {
        // stricter than the gate's `interrupt_ready`: no hook says this Codex is idle, so its words anywhere count
        Screen::Empty if !screen::says_interrupt(&rows) => None,
        Screen::Empty => Some("Codex is at work (its screen says \"esc to interrupt\"): press Restart once it is idle".into()),
        Screen::Holds(_) => Some("its box holds a draft: send or clear it first".into()),
        Screen::Asks => Some("it asks a question: answer it first".into()),
        Screen::Unknown => Some("its screen is not known".into()),
    }
}

/// The process in front of `pane` and the line that starts it again, where it is the Codex the window of
/// AC-208 was about (`@tm-noticed` names its process), still attached to a shared server that runs.
async fn check(server: &Server, pane: &str) -> Result<(u32, String), String> {
    let (f, run) = crate::agentnotice::read(server, pane).await?;
    let run = run.filter(|r| agent(&f[COMMAND], &r.words) == Some("codex")).ok_or("Codex does not run in front of this pane")?;
    if !noticed(&f[NOTICED], run.pid).contains(&CODEX_SHARED) {
        return Err("this is not the Codex that window was about".into());
    }
    if !may_attach(&run.words) || run.children {
        return Err("this Codex runs in its own process already".into());
    }
    let line = line(&run.words).ok_or("terminum cannot read how this Codex was started")?;
    if let Some(why) = refused(&f) {
        return Err(why.into());
    }
    // last: it reads every process
    match tokio::task::spawn_blocking(codex::running).await.map_err(|e| e.to_string())? {
        Some(_) => Ok((run.pid, line)),
        None => Err("no shared codex app-server runs".into()),
    }
}

/// Quits the Codex (process `pid`) in front of `pane` and types `line` and Enter into its shell, on the pane's
/// typing queue as a human's input.
async fn restart(app: &Shared, server: &Arc<Server>, pane: &str, key: &str, pid: u32, line: &str, who: crate::inputs::Who) -> Result<(), String> {
    let _held = app.inputs.human_queue(server, pane, key).await;
    let at = Instant::now();
    let (_, quitted) = quit(app, server, pane, who.clone(), "Codex", || holds(app, server, pane, key, pid, at)).await;
    quitted?;
    tokio::time::sleep(PROMPT_FIRST).await;                   // its shell's prompt comes first
    let by_hand = |why: &str| format!("Codex ended, but {why}; start it with: {line}");
    let (f, _) = crate::agentnotice::read(server, pane).await.map_err(|e| by_hand(&e))?;
    if !is_shell(&f[COMMAND]) || f[IN_MODE] != "0" {
        return Err(by_hand("no idle shell is in front"));
    }
    let typed = format!("-l -- {}", crate::tmux::args::quote(line));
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
        let (pid, line) = check(&server, &pane).await?;
        let who = crate::inputs::Who::user("restart", Some(page.id), &page.client);
        restart(app, &server, &pane, id, pid, &line, who).await.map(|()| line)
    }.await;
    match got {
        Ok(line) => tracing::info!(event = "notice.restarted", key = id, line),
        Err(why) => crate::page::client::error(page, format!("Codex was not restarted: {why}"), None),
    }
}

#[cfg(test)]
#[path = "agentrestart_tests.rs"]
mod tests;
