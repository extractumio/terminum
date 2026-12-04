// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Runs with a retained case and an absolute deadline (terminum-supervisor.md AC-233 and AC-234).

use std::time::Duration;

use crate::app::Shared;
use crate::http::off;
use crate::supervisor::rounds;
use crate::tasks::ops::{self, now, rows, sql};
use crate::tmux::Server;

use super::{Held, firstprompt, places, pool, procs, runs::{self, Phase, Run}, scale, start, store};

const MEMORY_READ: Duration = Duration::from_secs(5);
/// With no round open, the owner's requests are read on a press's wake, else this often while a project's
/// Supervisor is on: a request whose slot was full, a missed wake.
const IDLE_LOOK: Duration = Duration::from_secs(30);

pub(crate) async fn watch(app: Shared) {
    let mut clock = tokio::time::interval(Duration::from_secs(2));
    clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let (mut busy, mut looked) = (true, std::time::Instant::now());
    loop {
        tokio::select! {
            _ = clock.tick() => {}
            _ = app.supervisor.rounds_woken() => busy = true,
        }
        let look = busy || (app.supervisor.any_on() && looked.elapsed() >= IDLE_LOOK);
        if look { looked = std::time::Instant::now(); }
        let (open, done) = beat(&app, look).await;
        busy = open;
        if let Err(error) = done {
            tracing::warn!(event = "supervisor.rounds", %error);
        }
    }
}

struct Active {
    run: String,
    expired: bool,
    disabled: bool,
    finished: bool,
    failed: bool,
}

/// AC-237: a round with a checked finding keeps its pane until its turn-end reading arrives, at most this long
/// (test clock aside): Codex reports no usage at an MCP tool call, so killing it earlier loses the round's spend.
const FINAL_READING_WAIT: i64 = 60;

/// The open rounds at `at`; one is finished 5 seconds after its finding, once its final reading came or the wait passed.
fn open_rounds(tx: &rusqlite::Transaction, at: i64) -> Result<Vec<Active>, String> {
    rows(tx, "SELECT r.run, r.deadline <= ?1 AND r.finding IS NULL,
        NOT EXISTS (SELECT 1 FROM project_supervisor p WHERE p.project = r.project
            AND p.enabled = 1 AND p.generation = r.generation),
        coalesce(r.found_at <= ?1 - 5 AND (r.final_usage_at IS NOT NULL OR r.found_at <= ?1 - ?2), false),
        r.failure IS NOT NULL
        FROM supervisor_rounds r WHERE r.ended_at IS NULL", (at, FINAL_READING_WAIT / scale()),
        |row| Ok(Active { run: row.get(0)?, expired: row.get(1)?, disabled: row.get(2)?,
            finished: row.get(3)?, failed: row.get(4)? }))
}

/// When it `look`s: ends the rounds that are due to end, then admits the owner's requests; always moves the design
/// gates on. The deadline is a round's one limit (AC-237): it is read in its own snapshot, so no admission error can
/// hold it. Answers whether a round is open or may be (an error), so the next tick looks again.
async fn beat(app: &Shared, look: bool) -> (bool, Result<(), String>) {
    let (open, admitted) = if look { (end_due(app).await, admit_waiting(app).await) } else { (Ok(false), Ok(false)) };
    let busy = *open.as_ref().unwrap_or(&true) || *admitted.as_ref().unwrap_or(&true);
    (busy, open.and(admitted).and(gates(app).await))
}

async fn gates(app: &Shared) -> Result<(), String> {
    let a = app.clone();
    let due = off(move || a.tasks.snapshot(crate::tasks::store::SCHEMA_VERSION, |tx|
        crate::supervisor::design_gates::due(tx, now()))).await?;
    if due {
        let changed = store(app, |tx| crate::supervisor::design_gates::advance(tx, now())).await?;
        for id in changed { crate::tasks::api::told(app, &id); }
    }
    Ok(())
}

/// Whether it admitted one.
async fn admit_waiting(app: &Shared) -> Result<bool, String> {
    let a = app.clone();
    let waiting = off(move || a.tasks.snapshot(crate::tasks::store::SCHEMA_VERSION, |tx| rounds::waiting(tx, None))).await?;
    let mut admitted = false;
    for (project, key) in waiting {
        match admit(app, &project, &key).await {
            Ok(()) => admitted = true,
            Err(why) => store(app, move |tx| rounds::waiting_reason(tx, &key, &why)).await?,
        }
    }
    Ok(admitted)
}

/// Whether a round is open.
async fn end_due(app: &Shared) -> Result<bool, String> {
    let a = app.clone();
    let active = off(move || a.tasks.snapshot(crate::tasks::store::SCHEMA_VERSION, |tx| open_rounds(tx, now()))).await?;
    let open = !active.is_empty();
    // A launch can link its pane and finish between two awaits. Exclude launches before reading tmux,
    // so a round that just finished opening cannot be paired with an older list.
    let active: Vec<_> = {
        let starting = app.dispatcher.starting.lock();
        active.into_iter().filter(|round| !starting.contains(&round.run)).collect()
    };
    let panes = if active.is_empty() { Vec::new() } else {
        app.tmux.local.run("list-panes -a -F '#{pane_id}\t#{@terminum-run}\t#{@terminum-exit}\t#{pane_pid}'").await?
    };
    let panes = std::sync::Arc::new(panes);
    for r in active {
        let a = app.clone();
        let Some(hold) = Held::take(app, |d| &d.ending, &r.run) else { continue };
        let panes = panes.clone();
        tokio::spawn(async move {
            if let Err(error) = check(&a, r, &panes).await {
                tracing::warn!(event = "supervisor.round_end", %error);
            }
            drop(hold);
        });
    }
    Ok(open)
}

async fn admit(app: &Shared, project: &str, key: &str) -> Result<(), String> {
    let (p, k) = (project.to_owned(), key.to_owned());
    let (desired, terms) = store(app, move |tx| {
        let candidate = rounds::candidate(tx, &p, &k)?;
        if ops::project_place(tx, &p)?.1.is_some() {
            return Err("Supervisor investigations need a local pool agent for pane identity checks.".into());
        }
        let agent = crate::tasks::agents::chosen(tx, &candidate.agent, &p)?;
        if agent.host.is_some() {   // an agent on a host (terminum-dispatcher.md AC-291) is no local one
            return Err("Supervisor investigations need a local pool agent for pane identity checks.".into());
        }
        if let Some(full) = pool::Slots::read(tx)?.check_in(tx, &agent, &p, Some(pool::Slot::Supervisor), None)? {
            return Err(full.words);
        }
        let terms = candidate.memory_terms();
        Ok((candidate.agent, terms))
    }).await?;
    let (agent, host, folder, server) = places::place(app, project, Some(desired)).await?;
    // AC-234: the project's own memory, read off the store's write turn and bounded in time, so a stuck file
    // never holds the rounds' beat; admission below checks the folder is unchanged.
    let dir = crate::tasks::integration::local_dir(&folder);
    let read = off(move || Ok(crate::supervisor::case_memory::snapshot(&dir, &terms)));
    let memory = Some(tokio::time::timeout(MEMORY_READ, read).await
        .unwrap_or_else(|_| Ok(serde_json::json!({"unavailable": "Reading the project's memory timed out."})))?);
    let like = Run::of(&agent, host, folder.clone(), project.to_owned(), None);
    let key = key.to_owned();
    let (run, prompt) = store(app, move |tx| {
        let at = now();
        let mut candidate = rounds::candidate(tx, &like.project, &key)?;
        candidate.memory = memory;
        let (_, current_host, current_folder) = ops::project_place(tx, &like.project)?;
        if candidate.agent != agent.id || current_host.is_some() || current_folder != like.folder
            || crate::tasks::agents::in_project(tx, &agent.id, &like.project)?.is_none_or(|current| current.line != agent.line || current.at_once != agent.at_once || current.kind != agent.kind)
            || rounds::waiting(tx, Some(&key))?.is_empty()
        {
            return Err("The investigation changed during admission.".into());
        }
        if let Some(full) = pool::Slots::read(tx)?.check_in(tx, &agent, &like.project, Some(pool::Slot::Supervisor), None)? {
            return Err(full.words);
        }
        let id = runs::add(tx, &like, &[], runs::Started::of(runs::How::Supervisor), at)?;
        let prompt = rounds::save(tx, &id, candidate, at, scale())?;
        Ok((id, prompt))
    }).await?;
    let hold = Held::take(app, |d| &d.starting, &run).ok_or("Its start is already watched.")?;
    let (a, project) = (app.clone(), project.to_owned());
    tokio::spawn(async move {
        let result = launch(&a, &server, &project, &folder, &run, prompt).await;
        if let Err(why) = result
            && let Err(error) = store(&a, move |tx| rounds::failure(tx, &run, &why, false)).await
        {
            tracing::warn!(event = "supervisor.round_start", %error);
        }
        drop(hold);
    });
    Ok(())
}

async fn launch(app: &Shared, server: &std::sync::Arc<Server>, project: &str, folder: &str, run: &str, text: String) -> Result<(), String> {
    let name = places::project_named(app, project);
    let id = run.to_owned();
    let r = store(app, move |tx| runs::by_id(tx, &id)).await?;
    let opening = start::Opening { server, project: name.as_ref().map(|(id, name)| (id.as_str(), name.as_str())),
        folder, run, tasks: &[], command: &r.command, program: &r.kind, agent: &r.agent_id };
    start::open_supervisor(app, opening).await?;
    firstprompt::type_once(app, run, &text, firstprompt::Scope::Supervisor).await
}

async fn check(app: &Shared, active: Active, panes: &[String]) -> Result<(), String> {
    let id = active.run;
    let wanted = id.clone();
    let run = store(app, move |tx| runs::by_id(tx, &wanted)).await?;
    let mut why = if active.disabled {
        Some("The Supervisor was disabled.")
    } else if active.expired && !active.finished {
        Some("The investigation reached its time limit without a checked finding.")
    } else if run.is_starting() && !active.failed {
        Some("Dispatcher restarted before the round took its prompt.")
    } else {
        None
    };
    let mut gone = run.pane_key.is_none();
    if let Some((server, pane)) = run.place(app) {
        let found = panes.iter().find_map(|line| {
            let mut fields = line.split('\t');
            if fields.next()? != pane { return None; }
            Some((fields.next()?, fields.next()?, fields.next()?))
        });
        match found {
            Some((mark, exit, pid)) if mark == id => {
                if !exit.is_empty() && !active.finished {
                    why.get_or_insert("The agent exited without a checked finding.");
                }
                if !active.finished && !active.failed && why.is_none() { return Ok(()); }
                let _lock = server.typing(&pane).lock_owned().await;
                if exit.is_empty() {
                    let targets = procs::under_root(app, &server, pid).await?;
                    let current = server.run(format!("display -p -t {pane} '#{{@terminum-run}}\t#{{@terminum-exit}}\t#{{pane_pid}}'")).await?;
                    if current.first().is_some_and(|line| line == &format!("{id}\t\t{pid}")) {
                        procs::term(app, &server, &targets).await;
                        procs::kill_left(app, &server, pid, &targets, Duration::from_millis(500)).await;
                    }
                }
                start::marked_command(&server, &pane, &id, &format!("kill-pane -t {pane}")).await?;
                gone = true;
            }
            None => {
                let current = server.run("list-panes -a -F '#{pane_id}'").await?;
                if current.contains(&pane) { return Ok(()); }
                gone = true;
            }
            _ => (),
        }
    }
    if !gone {
        why.get_or_insert("The pane no longer carries the investigation's mark.");
    } else if why.is_none() && !active.finished && !active.failed {
        why = Some("The round's marked pane is gone.");
    }
    store(app, move |tx| {
        let found: bool = tx.query_row("SELECT finding IS NOT NULL FROM supervisor_rounds WHERE run = ?1",
            [&id], |r| r.get(0)).map_err(sql)?;
        if let Some(why) = why.filter(|_| !found) {
            rounds::failure(tx, &id, why, false)?;
        }
        if gone {
            tx.execute("DELETE FROM supervisor_panes WHERE round = (SELECT id FROM supervisor_rounds WHERE run = ?1)",
                [&id]).map_err(sql)?;
        }
        runs::change(tx, &id, |r| r.state = Phase::Closed)?;
        tx.execute("UPDATE supervisor_rounds SET ended_at = ?2 WHERE run = ?1", (&id, now())).map_err(sql)?;
        Ok(())
    }).await?;
    app.dispatcher.soon.notify_one();
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use rusqlite::OptionalExtension;

    use super::*;
    use crate::dispatcher::{round_usage, runs::{How, Started}};
    use crate::tasks::store::Store;

    /// AC-237: the time limit is a round's one bound, so ending a round never waits on admission: with the owner's
    /// requests unreadable, a round past its deadline still ends.
    #[tokio::test]
    async fn ac237_a_round_past_its_time_limit_ends_though_admission_fails() {
        let Some(tm) = crate::testutil::Tmux::start("round-expiry", (80, 24), "/bin/sh") else { return };
        let link = crate::tmux::server::Link::Local { tmux: crate::config::find_program("tmux", "TM_TMUX").unwrap(),
            socket: tm.socket.clone(), conf: "/dev/null".into() };
        let (root, mut app) = crate::testutil::app_linked("round-expiry", link);
        std::sync::Arc::get_mut(&mut app).unwrap().tasks = std::sync::Arc::new(Store::open(root.join("kanban.sqlite")));
        app.tmux.local.sync_clients(&["main".into()]).unwrap();
        let at = now();
        let run = app.tasks.with(|tx| {
            tx.execute("INSERT INTO project_supervisor(project,enabled,generation,enabled_at) VALUES('default',1,1,?1)", [at]).map_err(sql)?;
            let like = Run { kind: "codex".into(), project: "default".into(), agent_id: "fixture".into(), ..Run::default() };
            let run = runs::add(tx, &like, &[], Started::of(How::Supervisor), at - 60)?;
            tx.execute("INSERT INTO supervisor_rounds(id,run,project,generation,fingerprint,signal_revision,case_file,deadline)
                VALUES ('late',?1,'default',1,'late',1,'{}',?2)", (&run, at - 1)).map_err(sql)?;
            tx.execute_batch("DROP TABLE supervisor_round_requests").map_err(sql)?;
            Ok(run)
        }).unwrap();
        let (busy, done) = beat(&app, true).await;
        assert!(done.is_err() && busy, "admission cannot read the owner's requests: the next tick looks again");
        let mut ended = None;
        for _ in 0..50 {
            ended = app.tasks.with(|tx| tx.query_row("SELECT failure FROM supervisor_rounds WHERE run = ?1 AND ended_at IS NOT NULL",
                [&run], |r| r.get::<_, Option<String>>(0)).optional().map_err(sql)).unwrap();
            if ended.is_some() { break; }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(ended.flatten().is_some_and(|why| why.contains("time limit")), "the round ended at its time limit");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    /// A Codex round says no usage at its MCP tool calls: its pane stays open after the finding until the turn-end
    /// reading, which is charged, or the wait runs out.
    #[test]
    fn ac237_a_codex_round_stays_open_for_its_final_reading_and_is_charged() {
        let path = crate::testutil::fresh_dir("round-final-reading").join("kanban.sqlite");
        let at = 2_000_000;
        Store::open(path).with(|tx| {
            tx.execute("INSERT INTO project_supervisor(project,enabled,generation,enabled_at) VALUES('default',1,1,?1)", [at]).map_err(sql)?;
            for case in ["read", "silent"] {
                let like = Run { kind: "codex".into(), project: "default".into(), agent_id: "fixture".into(), ..Run::default() };
                let run = runs::add(tx, &like, &[], Started::of(How::Supervisor), at)?;
                tx.execute("UPDATE runs SET pane_key=?2, agent_session='session' WHERE id=?1", (&run, case)).map_err(sql)?;
                tx.execute("INSERT INTO supervisor_rounds(id,run,project,generation,fingerprint,signal_revision,case_file,deadline,finding,found_at)
                    VALUES (?1,?2,'default',1,?1,1,'{}',?3,'{}',?4)", (case, &run, at + 600, at)).map_err(sql)?;
            }
            let receipt: String = tx.query_row("SELECT usage_receipt FROM supervisor_rounds WHERE id='read'", [], |r| r.get(0)).map_err(sql)?;
            let finished = |tx: &rusqlite::Transaction, at| open_rounds(tx, at)
                .map(|all| all.into_iter().filter(|r| r.finished).count());
            assert_eq!(finished(tx, at + 5)?, 0, "no reading yet: both stay open past the 5 seconds");
            let stop = json!({"round_reading": receipt, "session": "session", "agent": "codex", "sample_event": "Stop",
                "tokens": {"model": "gpt-6-sol", "input": 400, "output": 20, "cache_read": 0}});
            assert!(round_usage::record(tx, "read", &stop, at + 12)?);
            assert_eq!(finished(tx, at + 12)?, 1, "its final reading came: it ends");
            tx.execute("UPDATE supervisor_rounds SET ended_at=?1 WHERE id='read'", [at + 12]).map_err(sql)?;
            assert_eq!(crate::supervisor::governor::spending(tx, "default", at + 12)?.tokens, 420, "the ended Codex round is counted in full");
            assert_eq!(finished(tx, at + FINAL_READING_WAIT - 1)?, 0);
            assert_eq!(finished(tx, at + FINAL_READING_WAIT)?, 1, "a reading that never comes holds the pane no longer than the wait");
            Ok(())
        }).unwrap();
    }
}
