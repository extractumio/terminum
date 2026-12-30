// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What wakes a project's Boss (`terminum-boss.md` AC-323), as the store keeps it: an event makes one wake, a row of the
//! journal from its beginning, which waits until its facts reached the Boss, in a prompt (give.rs) or a chapter's brief,
//! or its cause has passed. A new kind of wake joins here (`Kind`, `passed`), in find.rs, which raises it, and in facts.rs,
//! which tells of it.

mod facts;
mod find;
mod give;
mod quiet;

use rusqlite::{OptionalExtension, Transaction};
use serde_json::{json, Value};

use self::facts::Facts;
use super::journal::{self, New, Outcome};
use super::{looks, reports, seat};
use crate::app::Shared;
use crate::tasks::api::store;
use crate::tasks::cron::stamp;
use crate::tasks::marks;
use crate::tasks::ops::{self, sql, Task};

pub(super) use facts::named;
pub(super) use find::{find, over, turned_on, unanswered, UNANSWERED};
pub(super) use give::{give, ours};
pub(crate) use find::in_front;
pub(crate) use give::{handed, heard, Offer};
pub(super) use quiet::Looked;

/// A chapter begins with the wakes of this many seconds before it; a Boss turned on is woken by nothing older.
pub(crate) const LATEST: i64 = 15 * 60;
/// Of the wakes that are not the owner's word, as many wait behind his draft.
const BEHIND_A_DRAFT: usize = 10;

/// What woke the Boss.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    /// a session's turn ended, and no human typed there since
    Turn,
    /// a task entered WAIT FOR HUMAN
    Asks,
    /// a subagent has been silent and idle while its main agent waits
    Silent,
    /// the owner's remark on a row of the journal
    Remark,
    /// the integration queue holds a commit as the Boss's work (AC-327)
    Held,
    /// the owner's answer to a card (AC-326)
    Card,
    /// the owner's Decline of a card's call (AC-333)
    Declined,
    /// a card's call whose 7 days passed with no press
    Late,
    /// a request for a report closed: given, or why not (AC-334)
    Report,
    /// the last process a session's mark holds ended (AC-332)
    Over,
    /// a mark's time came
    Past,
}

impl Kind {
    const ALL: [Kind; 11] = [Kind::Turn, Kind::Asks, Kind::Silent, Kind::Remark, Kind::Held, Kind::Card, Kind::Declined, Kind::Late, Kind::Report, Kind::Over, Kind::Past];

    /// As the store and `about` name it.
    fn word(self) -> &'static str {
        match self { Kind::Turn => "turn", Kind::Asks => "asks", Kind::Silent => "silent", Kind::Remark => "remark", Kind::Held => "held", Kind::Card => "card",
            Kind::Declined => "declined", Kind::Late => "late", Kind::Report => "report", Kind::Over => "over", Kind::Past => "past" }
    }

    /// As its row of the journal says it.
    fn what(self) -> &'static str {
        match self {
            Kind::Turn => "Turn ended",
            Kind::Asks => "Task waits for a human",
            Kind::Silent => "Subagent silent",
            Kind::Remark => "The owner's remark",
            Kind::Held => "Landing held",
            Kind::Card => "The owner's answer",
            Kind::Declined => "The owner declined",
            Kind::Late => "A card's 7 days passed",
            Kind::Report => "Report closed",
            Kind::Over => "Expected process ended",
            Kind::Past => "Expected process past its time",
        }
    }

    /// Whether it is the owner's own word: never dropped, never left out.
    fn owners(self) -> bool {
        matches!(self, Kind::Remark | Kind::Card | Kind::Declined)
    }

    /// Whether it is told whatever became of its session, but not once that was another project's.
    fn outlives(self) -> bool {
        matches!(self, Kind::Report | Kind::Over | Kind::Past)
    }
}

/// An event as it is raised.
struct Event {
    kind: Kind,
    /// what tells it from every other of its kind
    of: String,
    /// its session's stay in the project (boss/lives.rs), and title
    stay: Option<i64>,
    session: Option<String>,
    task: Option<String>,
    data: Value,
    /// when it came, however late it is found
    at: i64,
}

/// A wake that waits.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Wake {
    pub id: i64,
    pub kind: Kind,
    pub stay: Option<i64>,
    pub data: Value,
    /// how often a prompt with its facts was typed, and when last
    pub tries: i64,
    pub typed: i64,
    pub at: i64,
}

/// What names the event in the store: its kind, and what tells it from every other of the kind.
fn about(kind: Kind, of: &str) -> String {
    format!("{}:{of}", kind.word())
}

/// Whether `project`'s Boss has, or had, a wake for that event.
fn known(tx: &Transaction, project: &str, kind: Kind, of: &str) -> Result<bool, String> {
    there(tx, "SELECT EXISTS (SELECT 1 FROM boss_wakes WHERE project = ?1 AND about = ?2)", (project, about(kind, of)))
}

/// The one yes or no `query` asks of the store.
fn there(tx: &Transaction, query: &str, of: impl rusqlite::Params) -> Result<bool, String> {
    tx.query_row(query, of, |r| r.get(0)).map_err(sql)
}

/// Keeps `event`, found at `now`, for `project`'s Boss, with its row of the journal: whether it is a new one.
fn raise(tx: &Transaction, project: &str, event: &Event, now: i64) -> Result<bool, String> {
    if known(tx, project, event.kind, &event.of)? {
        return Ok(false);
    }
    let row = journal::open(tx, project, &New { kind: journal::WAKE, what: event.kind.what(), task: event.task.as_deref(), session: event.session.as_deref(), ..New::default() }, now)?;
    tx.execute("INSERT INTO boss_wakes (project, kind, about, stay, data, row, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        (project, event.kind.word(), about(event.kind, &event.of), event.stay, event.data.to_string(), row, event.at)).map_err(sql)?;
    Ok(true)
}

/// The owner's remark `remark`, `text`, on row `on` of `project`'s journal wakes its Boss, on or not, in the remark's
/// transaction; a project deleted since has its rows still, and no Boss. The wake holds the words: the row may go with its
/// 180 days before the Boss is on.
pub(super) fn remarked(tx: &Transaction, project: &str, on: i64, remark: i64, text: &str, at: i64) -> Result<(), String> {
    if !there(tx, "SELECT EXISTS (SELECT 1 FROM projects WHERE id = ?1)", [project])? {
        return Ok(());
    }
    let row: String = tx.query_row("SELECT what || coalesce(', ' || coalesce(task, session), '') FROM boss_journal WHERE id = ?1", [on], |r| r.get(0)).map_err(sql)?;
    raise(tx, project, &Event { kind: Kind::Remark, of: remark.to_string(), stay: None, session: None, task: None, data: json!({"row": on, "of": row, "text": text}), at }, at).map(drop)
}

/// The queue holds `commit` of the task `key`, its own checks over: the Boss is woken once by that commit, where the project
/// has one.
pub(crate) fn held(tx: &Transaction, project: &str, key: &str, commit: &str, now: i64) -> Result<(), String> {
    if seat::of(tx, project)?.is_none() {
        return Ok(());
    }
    let task = crate::integrate::store::slug(tx, key)?;
    raise(tx, project, &Event { kind: Kind::Held, of: format!("{key}:{commit}"), stay: None, session: None, task: Some(task), data: json!({"task": key, "commit": commit}), at: now }, now).map(drop)
}

/// The owner answered card `card`, `about` it, with `answer`: their word, kept with the wake as a remark's is.
pub(super) fn answered(tx: &Transaction, project: &str, card: i64, about: &str, answer: &str, at: i64) -> Result<(), String> {
    of_card(tx, project, Kind::Card, json!({"card": card, "of": about, "text": answer}), at)
}

/// The call of card `card`, `about` it, runs no more: `why`, Declined or Late.
pub(super) fn not_run(tx: &Transaction, project: &str, card: i64, about: &str, why: Kind, at: i64) -> Result<(), String> {
    of_card(tx, project, why, json!({"card": card, "of": about}), at)
}

fn of_card(tx: &Transaction, project: &str, kind: Kind, data: Value, at: i64) -> Result<(), String> {
    raise(tx, project, &Event { kind, of: data["card"].to_string(), stay: None, session: None, task: None, data, at }, at).map(drop)
}

/// The request `open` for a report closed at `at` (unix ms), as `data` says, by the `end` of its turn or before it: its
/// Boss is woken for it at once.
pub(super) fn reported(tx: &Transaction, open: &reports::Open, end: bool, data: Value, at: i64) -> Result<(), String> {
    let stay: i64 = tx.query_row("SELECT max(id) FROM session_stays WHERE life = ?1 AND project = ?2", (open.life, &open.project), |r| r.get(0)).map_err(sql)?;
    let task = tasks_of(tx, &open.project, &open.key)?.into_iter().next().map(|t| t.id);
    let of = open.turn.as_ref().filter(|_| end).map_or_else(|| format!("{}, asked {}", open.conversation, open.at), |turn| turn_of(open.conversation, turn));
    let event = Event { kind: Kind::Report, of, stay: Some(stay), session: Some(open.title.clone()), task, data, at: at / 1000 };
    raise(tx, &open.project, &event, ops::now()).map(drop)
}

/// What became of a process that a session of `project` expects, `life` its session, called `title`: `kind`, Over or Past,
/// told from every other by `of`. No news to a Boss turned on since, or to none.
pub(super) fn expected(tx: &Transaction, project: &str, (life, title): (i64, &str), kind: Kind, of: String, data: Value, at: i64) -> Result<(), String> {
    let place: Option<(i64, String)> = tx.query_row("SELECT s.id, l.pane_key FROM session_stays s JOIN session_lives l ON l.id = s.life JOIN boss_seats b ON b.project = s.project AND b.wakes_from <= ?3
        WHERE s.life = ?1 AND s.project = ?2 ORDER BY s.id DESC LIMIT 1", (life, project, at), |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)?;
    let Some((stay, key)) = place else { return Ok(()) };
    let task = tasks_of(tx, project, &key)?.into_iter().next().map(|t| t.id);
    raise(tx, project, &Event { kind, of, stay: Some(stay), session: Some(title.into()), task, data, at }, ops::now()).map(drop)
}

/// What tells a turn's end from every other.
fn turn_of(conversation: i64, turn: &str) -> String {
    format!("{conversation}:{turn}")
}

/// The end of `turn` may wake `project`'s Boss anew, where its wake was dropped untold: the mark that quieted it is removed
/// (AC-332).
pub(super) fn anew(tx: &Transaction, project: &str, conversation: i64, turn: &str) -> Result<(), String> {
    tx.execute("UPDATE boss_wakes SET about = about || ', dropped ' || id WHERE project = ?1 AND about = ?2 AND state = 'gone'", (project, about(Kind::Turn, &turn_of(conversation, turn)))).map(drop).map_err(sql)
}

/// Whether `project`'s Boss has, or had, a wake for the end of `turn` as its report's.
pub(super) fn told_of_report(tx: &Transaction, project: &str, conversation: i64, turn: &str) -> Result<bool, String> {
    known(tx, project, Kind::Report, &turn_of(conversation, turn))
}

/// `project`'s wakes that wait, the oldest first.
fn waiting(tx: &Transaction, project: &str) -> Result<Vec<Wake>, String> {
    let all = ops::rows(tx, "SELECT id, kind, stay, data, tries, typed_at, at FROM boss_wakes WHERE project = ?1 AND state = 'waiting' ORDER BY at, id", [project], |r| {
        let kind = r.get::<_, String>(1)?;
        let Some(kind) = Kind::ALL.into_iter().find(|k| k.word() == kind) else { return Ok(None) };
        let data = serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default();
        Ok(Some(Wake { id: r.get(0)?, kind, stay: r.get(2)?, data, tries: r.get(4)?, typed: r.get(5)?, at: r.get(6)? }))
    })?;
    Ok(all.into_iter().flatten().collect())
}

/// `project`'s wakes that wait, for what is open (AC-325): what woke the Boss, on whom, when it came.
pub(super) fn owed(tx: &Transaction, project: &str) -> Result<Vec<Value>, String> {
    ops::rows(tx, "SELECT j.what, coalesce(j.task, j.session), w.at FROM boss_wakes w JOIN boss_journal j ON j.id = w.row WHERE w.project = ?1 AND w.state = 'waiting' ORDER BY w.at, w.id", [project],
        |r| Ok(json!({"wake": r.get::<_, String>(0)?, "on": r.get::<_, Option<String>>(1)?, "when": stamp(r.get(2)?)})))
}

/// The end of a wake that waits, and of its row of the journal: `state`, and what the row says of it.
fn end(tx: &Transaction, wake: i64, state: &str, words: &str, at: i64) -> Result<(), String> {
    let row = tx.query_row("UPDATE boss_wakes SET state = ?2 WHERE id = ?1 AND state = 'waiting' RETURNING row", (wake, state), |r| r.get(0)).optional().map_err(sql)?;
    if let Some(row) = row {
        journal::end(tx, row, if state == "given" { Outcome::Done } else { Outcome::Refused }, words, None, at)?;
    }
    Ok(())
}

/// A wake that has nothing to tell any more, and why.
type Gone = (i64, &'static str);

/// The wakes that wait and still have their cause, and the others.
fn sorted(tx: &Transaction, project: &str) -> Result<(Vec<Wake>, Vec<Gone>), String> {
    let (mut standing, mut gone) = (Vec::new(), Vec::new());
    for wake in waiting(tx, project)? {
        match passed(tx, project, &wake)? {
            Some(why) => gone.push((wake.id, why)),
            None => standing.push(wake),
        }
    }
    Ok((standing, gone))
}

/// The open tasks of the session in pane `key`, those of `project` alone: one it holds of another is not this Boss's to hear.
pub(super) fn tasks_of(tx: &Transaction, project: &str, key: &str) -> Result<Vec<Task>, String> {
    let all = marks::of_session(tx, key)?.iter().map(|id| ops::get(tx, id)).collect::<Result<Vec<_>, _>>()?;
    Ok(all.into_iter().filter(|t| t.project == project).collect())
}

/// The wakes that wait and still have their cause; the others end, their rows say why.
fn standing(tx: &Transaction, project: &str, at: i64) -> Result<Vec<Wake>, String> {
    let (standing, gone) = sorted(tx, project)?;
    gone.into_iter().try_for_each(|(id, why)| end(tx, id, "gone", &format!("Not given: {why}."), at))?;
    Ok(standing)
}

/// Whether each wake of `told` waits and has its cause still: what was gathered for them may be told.
pub(super) fn stand(tx: &Transaction, project: &str, told: &Told) -> Result<bool, String> {
    let (standing, _) = sorted(tx, project)?;
    Ok(told.wakes.iter().all(|id| standing.iter().any(|w| w.id == *id)))
}

/// Why `wake` has nothing to tell any more.
fn passed(tx: &Transaction, project: &str, wake: &Wake) -> Result<Option<&'static str>, String> {
    let data = &wake.data;
    if wake.kind.outlives() {
        let its = "SELECT EXISTS (SELECT 1 FROM session_stays s JOIN session_lives l ON l.id = s.life WHERE s.id = ?1 AND l.project = ?2
            AND NOT EXISTS (SELECT 1 FROM session_stays n WHERE n.life = l.id AND n.id > s.id AND n.project <> ?2))";
        if !there(tx, its, (wake.stay, project))? {
            return Ok(Some("the session went to another project"));
        }
    } else if wake.stay.is_some() && !there(tx, &format!("SELECT EXISTS (SELECT 1 {} AND s.id = ?2 AND c.id = ?3)", find::IN_FRONT), (project, wake.stay, data["conversation"].as_i64()))? {
        return Ok(Some("the session closed, left the project, or began another conversation"));
    }
    Ok(match wake.kind {
        Kind::Turn => {
            let over = "SELECT EXISTS (SELECT 1 FROM last_turns WHERE conversation = ?1 AND turn = ?2 AND how IS NOT NULL)";
            if !there(tx, over, (data["conversation"].as_i64(), data["turn"].as_str()))? {
                Some("the session went on")
            } else {
                find::quiet(tx, project, wake.stay, data)?.then_some("what the turn left running is expected")
            }
        }
        Kind::Asks => {
            let entered = find::entered(tx, project, data["task"].as_str().unwrap_or_default())?;
            (entered.map(|e| e.event).as_deref() != data["event"].as_str()).then_some("the task waits no more, or anew")
        }
        Kind::Silent => quiet::still(tx, data)?.is_empty().then_some("the subagent went on, or ended"),
        Kind::Held => {
            let held = crate::integrate::held::of(tx, data["task"].as_str().unwrap_or_default())?;
            (held.map(|h| h.commit).as_deref() != data["commit"].as_str()).then_some("the owner released it, or it left the queue")
        }
        Kind::Past => {
            let until = "SELECT EXISTS (SELECT 1 FROM expected WHERE id = ?1 AND until = ?2)";
            (!there(tx, until, (data["mark"].as_i64(), data["until"].as_i64()))?).then_some("its mark was moved or removed")
        }
        Kind::Report | Kind::Over | Kind::Remark | Kind::Card | Kind::Declined | Kind::Late => None,
    })
}

/// Of the wakes that wait behind the owner's draft, all that are his word and the ten oldest others stay.
fn behind_a_draft(tx: &Transaction, project: &str, at: i64) -> Result<(), String> {
    for wake in waiting(tx, project)?.iter().filter(|w| !w.kind.owners()).skip(BEHIND_A_DRAFT) {
        end(tx, wake.id, "left", "Left out: ten older ones wait behind the owner's draft.", at)?;
    }
    Ok(())
}

/// The wakes left out that the Boss was not told of: how many, and the last of them.
fn left_out(tx: &Transaction, project: &str) -> Result<(i64, i64), String> {
    tx.query_row("SELECT count(*), coalesce(max(id), 0) FROM boss_wakes WHERE project = ?1 AND state = 'left'", [project], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql)
}

/// The facts of `told` reached `project`'s Boss, `by` a prompt or a brief: these wakes are over, the ones left out that it
/// said are counted in a row, and the next look waits an interval from its digest.
pub(super) fn given(tx: &Transaction, project: &str, told: &Told, by: &str, at: i64) -> Result<(), String> {
    told.wakes.iter().try_for_each(|id| end(tx, *id, "given", by, at))?;
    let counted = tx.execute("UPDATE boss_wakes SET state = 'counted' WHERE project = ?1 AND state = 'left' AND id <= ?2", (project, told.left)).map_err(sql)?;
    if counted > 0 {
        let row = journal::open(tx, project, &New { kind: journal::WAKE, what: "Wakes left out", ..New::default() }, at)?;
        journal::done(tx, row, &format!("{counted} left out behind the owner's draft: the Boss was told how many."), None, at)?;
    }
    told.digest.as_ref().map_or(Ok(()), |shown| looks::taken(tx, project, shown, at))
}

/// What a text of facts told of: its wakes, the last of those left out that it counted (0: none), and the digest in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Told {
    pub wakes: Vec<i64>,
    pub left: i64,
    pub digest: Option<looks::Shown>,
}

impl Told {
    /// Whether it is a look, not a wake.
    fn look(&self) -> bool {
        self.digest.as_ref().is_some_and(|d| d.look)
    }
}

/// A chapter of `project` begins: what waited longer than 15 minutes is dropped, but the owner's word.
pub(super) fn begins(tx: &Transaction, project: &str, at: i64) -> Result<(), String> {
    for wake in waiting(tx, project)?.iter().filter(|w| !w.kind.owners() && w.at < at - LATEST / crate::dispatcher::scale()) {
        end(tx, wake.id, "gone", "Not given: older than 15 minutes when the Boss's conversation began.", at)?;
    }
    Ok(())
}

/// The facts of the wakes that wait as `project`'s chapter reads its brief: they are given once it has (`given`).
pub(super) async fn of_brief(app: &Shared, project: &str) -> Result<Option<Facts>, String> {
    let p = project.to_string();
    let (seat, wakes) = store(app, move |tx| Ok((seat::of(tx, &p)?, standing(tx, &p, ops::now())?))).await?;
    match seat {
        Some(seat) => give::gathered(app, &seat, wakes, facts::OF_A_BRIEF).await,
        None => Ok(None),
    }
}

/// The wakes whose rows of the journal went with their 180 days go too.
pub(super) fn prune(tx: &Transaction, old: i64) -> Result<usize, String> {
    tx.execute("DELETE FROM boss_wakes WHERE state <> 'waiting' AND at <= ?1", [old]).map_err(sql)
}

#[cfg(test)]
mod expected_tests;
#[cfg(test)]
#[path = "tests.rs"]
pub(super) mod tests;
