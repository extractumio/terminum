// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The marked processes' ends and their times' passing (`terminum-boss.md` AC-332), looked for at each beat of a seat that is
//! on; and what a session's agent left running that no mark holds. One reading of a machine serves them all for half a
//! minute; a machine that does not answer says nothing of its processes.

use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::Mutex;
use rusqlite::Transaction;
use serde_json::json;

use super::left::{Held, Left, Look, Turn};
use super::{get, named, of_session, standing, turns, Mark};
use crate::app::Shared;
use crate::boss::looks::span;
use crate::boss::wakes::{self, Kind};
use crate::cli::commands::plural;
use crate::dispatcher::{procs, scale, BEAT};
use crate::inputs::now_ms;
use crate::tasks::api::{snapshot, store};
use crate::tasks::ops::{self, sql};
use crate::tmux::Server;

/// A reading of a machine: when it was asked for (unix ms), and what it answered.
type Reading = (i64, Option<Arc<Look>>);

/// The last one of each tmux server's.
#[derive(Default)]
pub(in crate::boss) struct Machines(Mutex<HashMap<String, Reading>>);

/// `server`'s machine as it was at `since` (unix ms) or later, read anew where no reading is that late; none: it did not
/// answer.
pub(super) async fn seen(app: &Shared, server: &Server, since: i64) -> Option<Arc<Look>> {
    let of = server.key("");
    if let Some((_, look)) = app.boss.machines.0.lock().get(&of).filter(|(at, _)| *at >= since) {
        return look.clone();
    }
    let at = now_ms();
    let (tree, roots) = tokio::join!(procs::read_whole(app, server), server.run("list-panes -a -F '#{pane_id} #{pane_pid}'".to_string()));
    let roots = roots.unwrap_or_default().iter().filter_map(|line| line.trim().split_once(' ')).map(|(pane, pid)| (pane.to_string(), pid.to_string())).collect();
    let look = tree.map(|tree| Arc::new(Look::new(tree, at, roots)));
    app.boss.machines.keep(of, at, look.clone());
    look
}

impl Machines {
    /// Keeps what `of` answered to the reading of `at`, unless one asked for later was answered first.
    fn keep(&self, of: String, at: i64, look: Option<Arc<Look>>) {
        let mut all = self.0.lock();
        if all.get(&of).is_none_or(|(kept, _)| *kept <= at) {
            all.insert(of, (at, look));
        }
    }
}

/// Reads the machines of `panes`, each with the time its reading must not be older than, all at once and each once, for
/// `seen`: one that does not answer holds up no other.
async fn read(app: &Shared, panes: impl Iterator<Item = (&str, i64)>) {
    let mut servers: HashMap<String, (Arc<Server>, i64)> = HashMap::new();
    for (key, since) in panes {
        let Some((server, _)) = app.tmux.resolve(key) else { continue };
        let one = servers.entry(server.key("")).or_insert((server, since));
        one.1 = one.1.max(since);
    }
    futures_util::future::join_all(servers.values().map(|(server, since)| seen(app, server, *since))).await;
}

/// A reading this late serves a beat.
fn lately() -> i64 {
    now_ms() - BEAT.as_millis() as i64 / scale()
}

/// What became of a mark.
#[derive(Debug, PartialEq)]
enum Seen {
    /// none of its processes is left, at this time (unix ms)
    Over(i64),
    /// its time came: what still runs, by name; or why nobody can say
    Past(Result<String, &'static str>),
    /// kept by its time alone, which came, in a session that closed: nothing more can become of it
    Done,
}

/// What became of `mark` at `now` (unix seconds), as its machine's last reading says.
fn judged(mark: &Mark, look: Option<&Look>, now: i64) -> Option<Seen> {
    if mark.past && mark.held.is_empty() && !mark.open {
        return Some(Seen::Done);
    }
    // a reading asked for before the mark was made may not know its processes
    let runs = look.filter(|look| look.at >= mark.made).map(|look| (look.at, mark.held.iter().filter(|h| look.runs(h)).cloned().collect::<Vec<Held>>()));
    if let Some((at, left)) = &runs && left.is_empty() && !mark.held.is_empty() {
        return Some(Seen::Over(*at));
    }
    if mark.past || mark.until > now {
        return None;
    }
    match runs {
        _ if mark.held.is_empty() => Some(Seen::Past(Err("it was kept by its time alone"))),
        None => Some(Seen::Past(Err("its machine does not answer"))),
        // it may have ended before its time, unseen: another reading says
        Some((at, _)) if at < mark.until * 1000 => None,
        Some((_, left)) => named(&left).map(|left| Seen::Past(Ok(left))),
    }
}

/// Looks at the marks of `project` that stand, and wakes its Boss of what became of them.
pub(in crate::boss) async fn look(app: &Shared, project: &str) -> Result<(), String> {
    let of = project.to_string();
    let marks = snapshot(app, move |tx| standing(tx, &of)).await?;
    let (now, mut seen_of) = (ops::now(), Vec::new());
    // one whose time came is judged by a reading made after it
    let since = |mark: &Mark| if !mark.past && mark.until <= now { lately().max(mark.until * 1000) } else { lately() };
    read(app, marks.iter().filter(|m| !m.held.is_empty()).map(|m| (m.key.as_str(), since(m)))).await;
    for mark in marks {
        let look = match app.tmux.resolve(&mark.key).filter(|_| !mark.held.is_empty()) {
            Some((server, _)) => seen(app, &server, since(&mark)).await,
            None => None,
        };
        seen_of.extend(judged(&mark, look.as_deref(), now).map(|seen| (mark, seen)));
    }
    if seen_of.is_empty() {
        return Ok(());
    }
    store(app, move |tx| seen_of.iter().try_for_each(|(mark, seen)| became(tx, mark, seen, now))).await
}

/// Keeps what became of `mark`, with the wake it is, unless it was moved or removed meanwhile.
fn became(tx: &Transaction, mark: &Mark, seen: &Seen, now: i64) -> Result<(), String> {
    if get(tx, mark.id)?.is_none_or(|m| m.over.is_some() || m.until != mark.until) {
        return Ok(());
    }
    let mut data = json!({"mark": mark.id, "what": mark.what, "title": mark.title, "until": mark.until});
    let (kind, of, at) = match seen {
        Seen::Over(at) => {
            tx.execute("UPDATE expected SET over_at = ?2 WHERE id = ?1", (mark.id, at)).map_err(sql)?;
            data["over"] = json!(at / 1000);
            (Kind::Over, mark.id.to_string(), at / 1000)
        }
        Seen::Past(runs) => {
            tx.execute("UPDATE expected SET past_at = ?2 WHERE id = ?1", (mark.id, now)).map_err(sql)?;
            match runs { Ok(runs) => data["runs"] = json!(runs), Err(why) => data["unknown"] = json!(why) }
            (Kind::Past, format!("{}:{}", mark.id, mark.until), mark.until)
        }
        Seen::Done => return tx.execute("UPDATE expected SET over_at = ?2 WHERE id = ?1", (mark.id, now * 1000)).map(drop).map_err(sql),
    };
    wakes::expected(tx, &mark.project, (mark.life, &mark.title), kind, of, data, at)
}

/// What an open session leaves running.
#[derive(Debug, Default)]
pub(crate) struct Its {
    pub marks: Vec<Mark>,
    /// what its agent left that no mark holds; none either where its processes could not be read
    pub(in crate::boss) left: Vec<Left>,
}

/// Those of the open sessions `of` of `project`, each its pane's key and its number, by their keys.
pub(crate) async fn of_sessions(app: &Shared, project: &str, of: Vec<(String, i64)>) -> Result<HashMap<String, Its>, String> {
    let project = project.to_string();
    let sessions = snapshot(app, move |tx| {
        let marks = standing(tx, &project)?;
        of.into_iter().map(|(key, life)| Ok((key, turns(tx, &project, life)?, marks.iter().filter(|m| m.life == life).cloned().collect::<Vec<_>>()))).collect::<Result<Vec<_>, String>>()
    }).await?;
    read(app, sessions.iter().map(|(key, ..)| (key.as_str(), lately()))).await;
    let mut all = HashMap::new();
    for (key, turns, marks) in sessions {
        let left = left_in(app, &key, &turns, &marks).await.unwrap_or_default();
        all.insert(key, Its { marks, left });
    }
    Ok(all)
}

/// Those of `project`'s session `life`, which closed: its marks alone.
pub(crate) async fn of_closed(app: &Shared, project: &str, life: i64) -> Result<Its, String> {
    let project = project.to_string();
    Ok(Its { marks: snapshot(app, move |tx| of_session(tx, &project, life)).await?, left: Vec::new() })
}

/// What the agent in pane `key` left of its `turns` that none of `marks` holds; none: its processes could not be read.
async fn left_in(app: &Shared, key: &str, turns: &[Turn], marks: &[Mark]) -> Option<Vec<Left>> {
    let (server, pane) = app.tmux.resolve(key)?;
    let look = seen(app, &server, lately()).await?;
    Some(look.left(look.roots.get(&pane)?, turns, &marks.iter().flat_map(|m| &m.held).collect::<Vec<_>>()))
}

impl Its {
    /// Its lines for the Boss: what is expected, but mark `told`, the `most` that are over first, and what runs with no mark.
    pub fn lines(&self, told: Option<i64>, most: usize) -> Vec<String> {
        let mut marks: Vec<&Mark> = self.marks.iter().filter(|m| told != Some(m.id)).collect();
        marks.sort_by_key(|m| m.until);
        let mut lines: Vec<String> = marks.iter().take(most).map(|m| format!("It expects a process, {}.", m.line())).collect();
        if marks.len() > most {
            lines.push(format!("It has {}: get_session names them all.", plural((marks.len() - most) as u64, "more mark")));
        }
        if !self.left.is_empty() {
            let each = self.left.iter().map(|l| format!("{} (pid {}) for {}, {:.0} s of processor time used", l.job().name, l.job().pid, span(l.age as i64), l.cpu)).collect();
            lines.push(format!("Its agent left running, with no mark: {}. Where that is to run on, call expect {{session, what, until}}.", wakes::named(each)));
        }
        lines
    }
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
