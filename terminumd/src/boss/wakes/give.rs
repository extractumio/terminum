// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! How the wakes that wait, and a look that is due, reach the Boss (`terminum-boss.md` AC-323, AC-324): fixed words typed
//! into its seat by the gate, and their facts, never typed, handed to the prompt hook those words start. The facts are owed
//! until that hook says it printed them. A wake carries the digest too, and stands for the look.

use serde_json::Value;

use super::facts::{self, Facts};
use super::{behind_a_draft, given, stand, Told, Wake, BEHIND_A_DRAFT};
use crate::app::Shared;
use crate::boss::seat::{self, Seat, State};
use crate::boss::{looks, start, typing};
use crate::dispatcher::{same_prompt, scale, Keys, SeatMiss as Miss};
use crate::idle_exit::{self, DRAFT};
use crate::tasks::api::store;
use crate::tasks::ops::{self, sql};
use crate::tmux::Server;

/// The wake's words: nothing of what woke the Boss is in them (CLAUDE.md §2).
pub(super) const WORDS: &str = "terminum: something in your project waits for you, and its facts came with this prompt. Read them, then act by your constitution or let it be, and say in at most three lines what you did. If no facts came, do nothing: they come again.";

/// Facts that were not printed are typed for again after this many seconds times the tries, 15 minutes at most; at once
/// with a newer wake.
const AGAIN_AFTER: i64 = 60;
const AGAIN_MOST: i64 = 15 * 60;
/// The most of a text that the digest beside its wakes' facts takes, but for its lines that are never cut.
const BESIDE: usize = 3_000;

/// Facts on their way to the prompt hook of a seat's pane.
pub(crate) struct Offer {
    /// what its receipt names
    pub(super) number: u64,
    pub(super) project: String,
    /// the chapter's: another in the pane is given nothing
    pub(super) conversation: String,
    /// what was typed for them
    pub(super) words: &'static str,
    pub(super) facts: Facts,
    /// the turn whose prompt hook took them: no other prompt has them
    pub(super) handed: Option<String>,
}

impl Offer {
    /// When it was made, in unix milliseconds.
    pub(in crate::boss) fn asked_at(&self) -> i64 {
        self.number as i64
    }
}

/// Whether `prompt` is the words a wake types, whoever pressed Enter on them.
pub(in crate::boss) fn ours(prompt: &str) -> bool {
    same_prompt(WORDS, prompt)
}

/// Whether facts typed for `tries` times, at `typed` the last, may be typed for again.
fn waited(tries: i64, typed: i64, now: i64) -> bool {
    now - typed >= (AGAIN_AFTER * tries).min(AGAIN_MOST) / scale()
}

/// Types a wake into the seat `s` for all of `wakes`, or the look that is due, once its agent stands idle at an empty box:
/// whether it did, or the seat's row changed.
pub(in crate::boss) async fn give(app: &Shared, s: &Seat, server: &Server, pane: &str, wakes: Vec<Wake>) -> Result<bool, String> {
    let ready = s.state == State::On && s.heard && s.owed.is_none();
    let look = looks::due(app, s).await?;
    let woken = ready && wakes.iter().any(|w| waited(w.tries, w.typed, ops::now()));
    if !woken && look.is_none() {
        return Ok(false);
    }
    // asked before the facts are gathered: a draft may stand for hours, and each session's screen is read for them
    let Some(front) = idle_exit::read(server, pane).await else { return Ok(false) };
    let why = idle_exit::not_idle(app, server, pane, &server.key(pane), "claude", &front, &front.command).await;
    if let Some(every) = look && looks::stands(app, s, (server, pane), every, why.as_deref()).await? {
        return Ok(true);
    }
    if let Some(why) = why {
        if woken && why == DRAFT && wakes.iter().filter(|w| !w.kind.owners()).count() > BEHIND_A_DRAFT {
            let project = s.project.clone();
            store(app, move |tx| behind_a_draft(tx, &project, ops::now())).await?;
        }
        return Ok(false);
    }
    let look = ready && look.is_some() && waited(s.looked.0, s.looked.1, ops::now());
    if !woken && !look {
        return Ok(false);
    }
    if !woken && crate::boss::chapters::instead_of_a_look(app, s, server, pane).await? {
        return Ok(true);
    }
    let facts = match if woken { gathered(app, s, wakes, facts::OF_A_PROMPT).await? } else { None } {
        None if look => digest(app, s, true, facts::OF_A_PROMPT).await?,
        Some(facts) => facts,
        None => return Ok(false),
    };
    deliver(app, s, server, pane, facts).await
}

/// The facts of `wakes` and the digest beside them, in at most `most` characters, for the Boss of the seat `s`: none where
/// no wake has any.
pub(super) async fn gathered(app: &Shared, s: &Seat, wakes: Vec<Wake>, most: usize) -> Result<Option<Facts>, String> {
    if wakes.is_empty() {
        return Ok(None);
    }
    let beside = digest(app, s, false, BESIDE).await?;
    Ok(facts::compose(app, &s.project, wakes, most.saturating_sub(facts::size(&beside.text) + 2)).await?.map(|f| f.with(beside)))
}

/// The digest as it stands, a `look`'s or beside wakes.
async fn digest(app: &Shared, s: &Seat, look: bool, most: usize) -> Result<Facts, String> {
    let (text, shown) = looks::digest(app, s).await?.text(look, most);
    Ok(Facts { text, told: Told { digest: Some(shown), ..Told::default() } })
}

/// Types the words of a wake or a look into the seat `s`, `facts` waiting for the prompt hook they start: whether it did.
async fn deliver(app: &Shared, s: &Seat, server: &Server, pane: &str, facts: Facts) -> Result<bool, String> {
    // a Turn off waits for this, and nothing is typed after it
    let _still = typing::still(app).await;
    let (key, told) = (server.key(pane), facts.told.clone());
    let (words, component) = if told.look() { (looks::WORDS, "boss.look") } else { (WORDS, "boss.wake") };
    let go = async {
        let (was, told) = (s.clone(), told.clone());
        crate::boss::lives::caught_up(app).await?;
        let conversation = store(app, move |tx| typed(tx, &was, &told, ops::now())).await?;
        // another number for each, over a restart too
        let offer = Offer { number: crate::inputs::now_ms() as u64, project: s.project.clone(), conversation, words, facts, handed: None };
        app.boss.offers.lock().insert(key.clone(), offer);
        Ok(())
    };
    let done = crate::dispatcher::type_into_seat(app, server, pane, (start::MARK, s.mark.as_deref().unwrap_or("")), words, component, Keys::Come, go).await;
    match &done {
        Ok(()) => tracing::info!(event = component, project = %s.project, wakes = told.wakes.len(), "typed"),
        Err(Miss { why, took: None }) => tracing::debug!(event = component, project = %s.project, why, "not yet"),
        Err(Miss { why, took }) => {
            tracing::warn!(event = component, project = %s.project, why, took);
            // the words may stand in the box: whoever sends them there sends them with their facts
            if *took == Some(false) {
                app.boss.offers.lock().remove(&key);
                let project = s.project.clone();
                store(app, move |tx| not_typed(tx, &project, &told)).await?;
            }
        }
    }
    Ok(done.is_ok())
}

/// The words are about to be typed: one try more for each wake of `told`, or for the look, while the seat stands as it `was`
/// and each has its cause still, or what was gathered may be of another project by now. The conversation they go to.
pub(super) fn typed(tx: &rusqlite::Transaction, was: &Seat, told: &Told, at: i64) -> Result<String, String> {
    if !seat::still(tx, was)?.is_some_and(|s| s.heard && s.again.is_none() && s.owed.is_none() && s.pane == was.pane) {
        return Err("the seat changed meanwhile".into());
    }
    if !stand(tx, &was.project, told)? {
        return Err("what one of the wakes tells has changed".into());
    }
    for id in &told.wakes {
        tx.execute("UPDATE boss_wakes SET tries = tries + 1, typed_at = ?2 WHERE id = ?1", (id, at)).map_err(sql)?;
    }
    if told.look() {
        tx.execute("UPDATE boss_seats SET look_tries = look_tries + 1, look_typed_at = ?2 WHERE project = ?1", (&was.project, at)).map_err(sql)?;
    }
    seat::talk(tx, &was.project)?.ok_or("no conversation of the seat goes on".into())
}

/// Nothing of the words reached the pane: the tries they took are given back.
pub(super) fn not_typed(tx: &rusqlite::Transaction, project: &str, told: &Told) -> Result<(), String> {
    for id in &told.wakes {
        tx.execute("UPDATE boss_wakes SET tries = max(tries - 1, 0) WHERE id = ?1", [id]).map_err(sql)?;
    }
    if told.look() {
        tx.execute("UPDATE boss_seats SET look_tries = max(look_tries - 1, 0) WHERE project = ?1", [project]).map_err(sql)?;
    }
    Ok(())
}

/// The facts of `told` were printed in turn `turn` of `conversation`: they are owed no more, unless that conversation was
/// over by then. Then the next is told them.
pub(super) fn printed(tx: &rusqlite::Transaction, project: &str, told: &Told, (conversation, turn): (&str, &str), at: i64) -> Result<(), String> {
    if seat::talk(tx, project)?.as_deref() != Some(conversation) {
        return Ok(());
    }
    given(tx, project, told, "Given to the Boss with a prompt.", at)?;
    if told.look() { looks::begun(tx, project, (conversation, turn), at) } else { Ok(()) }
}

/// The facts for the prompt hook `ev` of the seat's pane `key`, and the number its receipt says: once, and only where the
/// prompt is terminumd's words, by its record of typing them (AC-333), in the conversation they were typed for. Another prompt there has none, and ends the offer.
pub(crate) fn handed(app: &Shared, key: &str, ev: &Value) -> Option<(String, u64)> {
    let mut offers = app.boss.offers.lock();
    let offer = offers.get_mut(key).filter(|o| o.handed.is_none())?;
    if !app.boss.turns.ours(key) || !ev["prompt"].as_str().is_some_and(|prompt| same_prompt(offer.words, prompt)) || ev["session"].as_str() != Some(offer.conversation.as_str()) {
        offers.remove(key);
        return None;
    }
    offer.handed = Some(ev["turn"].as_str().unwrap_or_default().to_string());
    Some((offer.facts.text.clone(), offer.number))
}

/// The hook of the seat's pane `key` printed the facts of `number`: whether they were a wake's or a look's, which are owed
/// no more.
pub(crate) fn heard(app: &Shared, key: &str, number: u64) -> bool {
    let mut offers = app.boss.offers.lock();
    if !offers.get(key).is_some_and(|o| o.handed.is_some() && o.number == number) {
        return false;
    }
    let Some(Offer { project, facts, conversation, handed: Some(turn), .. }) = offers.remove(key) else { return false };
    let app = app.clone();
    tokio::spawn(async move {
        let told: Told = facts.told;
        let kept = store(&app, move |tx| printed(tx, &project, &told, (&conversation, &turn), ops::now())).await;
        match kept {
            Ok(()) => app.boss.soon(),                 // the row says no more that none was taken
            Err(error) => tracing::error!(event = "boss.wake", %error),      // they wait on, and come again
        }
    });
    true
}
