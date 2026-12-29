// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The clock of a silent subagent (`terminum-boss.md` AC-323), in every session of a project with a Boss that is on: the
//! time it was seen to say nothing, with no tool of its own under way and its pane's processes idle. It is the store's, so
//! a restart of terminumd stops it and does not set it back; time nobody looked at counts for nothing.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use rusqlite::{OptionalExtension, Transaction};
use serde_json::{json, Value};

use super::{raise, tasks_of, Event, Kind};
use crate::app::Shared;
use crate::boss::seat::Seat;
use crate::dispatcher::{procs, scale, BEAT, GAP};
use crate::tasks::api::{snapshot, store};
use crate::tasks::ops::{self, sql};
use crate::tmux::hookstate::subs::SubsSeen;

/// A subagent silent and idle this long, in seconds, while its main agent waits, wakes the Boss.
const SILENT: i64 = 20 * 60;

/// The last look at a project's subagents: when, and the processor time of each pane's processes then.
pub(in crate::boss) struct Looked {
    at: Instant,
    cpu: HashMap<String, f64>,
}

/// A session of the project's that has subagents, or had as the store last said.
pub(super) struct Session {
    pub conversation: i64,
    pub stay: i64,
    pub key: String,
    /// what its hooks say; none: nothing since terminumd's start
    pub seen: Option<SubsSeen>,
    /// whether its processes worked since the last look; none: not known
    pub busy: Option<bool>,
}

/// One look at the subagents of the seat's project, at most one a beat of Dispatcher's walk, whose figures these are.
pub(super) async fn look(app: &Shared, seat: &Seat) -> Result<(), String> {
    let now = Instant::now();
    let before = {
        let mut all = app.boss.looks.lock();
        if all.get(&seat.project).is_some_and(|l| now.duration_since(l.at) < BEAT / scale() as u32) {
            return Ok(());
        }
        all.insert(seat.project.clone(), Looked { at: now, cpu: HashMap::new() }).map(|l| l.cpu).unwrap_or_default()
    };
    let project = seat.project.clone();
    let open = snapshot(app, move |tx| ops::rows(tx, &format!("SELECT c.id, c.session, l.pane_key, s.id, EXISTS (SELECT 1 FROM quiet_subs q WHERE q.conversation = c.id) {}", super::find::IN_FRONT), [&project],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, bool>(4)?)))).await?;
    let mut sessions: Vec<Session> = open.into_iter().filter(|(_, _, key, ..)| Some(key) != seat.pane.as_ref()).filter_map(|(conversation, id, key, stay, kept)| {
        let seen = app.hooks.subs(&key, now);
        // another conversation's in the pane: the store hears of it in a moment
        let any = kept || seen.as_ref().is_some_and(|s| !s.all.is_empty() && s.session == id);
        any.then_some(Session { conversation, stay, key, seen: seen.map(|s| if s.session == id { s } else { SubsSeen { all: Vec::new(), ..s } }), busy: None })
    }).collect();
    if sessions.is_empty() {
        return Ok(());
    }
    let cpu = processor(app, &sessions).await;
    for s in &mut sessions {
        // no agent in front (it was killed, or a page has not said yet): nothing is known of its subagents
        let there = crate::page::marks::find_item(&app.layout.read(), &s.key).is_some_and(|it| it["agent"].is_string());
        s.busy = cpu.get(&s.key).zip(before.get(&s.key)).filter(|_| there).map(|(now, was)| procs::worked(*was, *now));
    }
    if let Some(looked) = app.boss.looks.lock().get_mut(&seat.project) {
        looked.cpu = cpu;
    }
    let (project, titles) = (seat.project.clone(), sessions.iter().map(|s| crate::page::sent::title_of(app, &s.key)).collect::<Vec<_>>());
    store(app, move |tx| {
        for (session, title) in sessions.iter().zip(&titles) {
            counted(tx, &project, session, title, ops::now())?;
        }
        Ok(())
    }).await
}

/// The processor time of what runs under each session's pane, one `ps` a machine; none for one that did not answer.
async fn processor(app: &Shared, sessions: &[Session]) -> HashMap<String, f64> {
    let mut servers = HashMap::new();
    for (server, pane) in sessions.iter().filter_map(|s| app.tmux.resolve(&s.key)) {
        servers.entry(server.key("")).or_insert_with(|| (server, Vec::new())).1.push(pane);
    }
    let read = futures_util::future::join_all(servers.into_values().map(|(server, panes)| async move {
        let Some(tree) = procs::read(app, &server).await else { return Vec::new() };
        let pids = server.run_all(panes.iter().map(|pane| format!("display -p -t {pane} '#{{pane_pid}}'")).collect()).await;
        panes.iter().zip(pids).filter_map(|(pane, pid)| Some((server.key(pane), procs::under(&tree, pid.ok()?.first()?.trim()).cpu))).collect()
    })).await;
    read.into_iter().flatten().collect()
}

/// A subagent's clock, as the store holds it (schema86.sql).
pub(super) struct Clock {
    pub sub: String,
    pub kind: String,
    pub idle: i64,
    pub began: i64,
    pub looked: i64,
    pub told: bool,
}

/// The clocks of `session`'s subagents after one more look at `now`; those over their time wake the Boss, in one wake.
pub(super) fn counted(tx: &Transaction, project: &str, session: &Session, title: &str, now: i64) -> Result<(), String> {
    let conversation = session.conversation;
    let mut clocks = ops::rows(tx, "SELECT sub, kind, idle, began, looked, told FROM quiet_subs WHERE conversation = ?1", [conversation],
        |r| Ok(Clock { sub: r.get(0)?, kind: r.get(1)?, idle: r.get(2)?, began: r.get(3)?, looked: r.get(4)?, told: r.get(5)? }))?;
    if let Some(seen) = &session.seen {
        let there: HashSet<&str> = seen.all.iter().map(|s| s.id.as_str()).collect();
        for gone in clocks.extract_if(.., |c| !there.contains(c.sub.as_str())) {
            tx.execute("DELETE FROM quiet_subs WHERE conversation = ?1 AND sub = ?2", (conversation, gone.sub)).map_err(sql)?;
        }
        for new in &seen.all {
            if clocks.iter().all(|c| c.sub != new.id) {
                clocks.push(Clock { sub: new.id.clone(), kind: new.kind.clone(), idle: 0, began: now, looked: now, told: false });
            }
        }
    }
    let waits = session.seen.as_ref().and_then(|s| s.main).is_none_or(|main| main.as_secs() as i64 * scale() >= SILENT);
    let mut due = Vec::new();
    for clock in &mut clocks {
        let seen = session.seen.as_ref().and_then(|s| s.all.iter().find(|s| s.id == clock.sub));
        clock.look(seen.map(|s| (s.silent.as_secs() as i64, s.tool)), session.busy, now);
        if waits && !clock.told && clock.idle >= SILENT {
            clock.told = true;
            due.push(json!({"sub": clock.sub, "began": clock.began}));
        }
        tx.execute("INSERT INTO quiet_subs (conversation, sub, kind, idle, began, looked, told) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT DO UPDATE SET idle = ?4, began = ?5, looked = ?6, told = ?7", (conversation, &clock.sub, &clock.kind, clock.idle, clock.began, clock.looked, clock.told)).map_err(sql)?;
    }
    let Some(first) = due.first() else { return Ok(()) };
    let of = format!("{conversation}:{}:{}", first["sub"].as_str().unwrap_or_default(), first["began"]);
    let task = tasks_of(tx, project, &session.key)?.into_iter().next().map(|t| t.id);
    raise(tx, project, &Event { kind: Kind::Silent, of, stay: Some(session.stay), session: Some(title.into()), task, data: json!({"conversation": conversation, "subs": due}), at: now }, now).map(drop)
}

impl Clock {
    /// One look more, at `now`. `heard`: the seconds since its last event, and whether a tool of its is under way; none:
    /// its hooks have said nothing since terminumd's start. `busy`: its pane's processes worked; none: not known.
    pub fn look(&mut self, heard: Option<(i64, bool)>, busy: Option<bool>, now: i64) {
        let since = now - self.looked;
        // told of, only its own word begins another silence: the processes under its pane are not its alone
        if heard.is_some_and(|(silent, tool)| tool || silent < since) || busy == Some(true) && !self.told {
            (self.idle, self.began, self.told) = (0, now, false);
        } else if busy.is_some() && since * scale() <= GAP {
            self.idle += since * scale();
        }
        self.looked = now;
    }
}

/// A subagent in the silence a wake tells of.
pub(super) struct Silence {
    sub: String,
    pub kind: String,
    /// in seconds, as it was at the last look, `looked`
    pub idle: i64,
    looked: i64,
}

/// Of the subagents a wake's `data` names, those still in that silence at the last look.
pub(super) fn still(tx: &Transaction, data: &Value) -> Result<Vec<Silence>, String> {
    let mut all = Vec::new();
    for sub in data["subs"].as_array().into_iter().flatten() {
        let found = tx.query_row("SELECT sub, kind, idle, looked FROM quiet_subs WHERE conversation = ?1 AND sub = ?2 AND began = ?3", (data["conversation"].as_i64(), sub["sub"].as_str(), sub["began"].as_i64()),
            |r| Ok(Silence { sub: r.get(0)?, kind: r.get(1)?, idle: r.get(2)?, looked: r.get(3)? })).optional().map_err(sql)?;
        all.extend(found);
    }
    Ok(all)
}

impl Silence {
    /// Whether it lasts at `now`, as the hooks of its session say: a look may be half a minute old.
    pub fn lasts(&self, seen: Option<&SubsSeen>, now: i64) -> bool {
        let Some(seen) = seen else { return true };        // nothing was heard since terminumd's start
        seen.all.iter().any(|s| s.id == self.sub && !s.tool && s.silent.as_secs() as i64 >= now - self.looked)
    }
}
