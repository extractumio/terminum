// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! How the wakes that wait reach the Boss (`terminum-boss.md` AC-323): fixed words typed into its seat by the gate, and
//! their facts, never typed, handed to the prompt hook those words start. The facts are owed until that hook says it
//! printed them.

use serde_json::Value;

use super::facts::{self, Facts};
use super::{behind_a_draft, given, stand, Told, Wake, BEHIND_A_DRAFT};
use crate::app::Shared;
use crate::boss::seat::{self, Seat, State};
use crate::boss::{start, typing};
use crate::dispatcher::{same_prompt, scale, SeatMiss as Miss};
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

/// Facts on their way to the prompt hook of a seat's pane.
pub(crate) struct Offer {
    /// what its receipt names
    pub(super) number: u64,
    pub(super) project: String,
    /// the chapter's: another in the pane is given nothing
    pub(super) conversation: String,
    pub(super) facts: Facts,
    /// a hook took them: no other prompt has them
    pub(super) handed: bool,
}

/// Whether `prompt` is the words a wake types, whoever pressed Enter on them.
pub(in crate::boss) fn ours(prompt: &str) -> bool {
    same_prompt(WORDS, prompt)
}

fn due(wake: &Wake, now: i64) -> bool {
    now - wake.typed >= (AGAIN_AFTER * wake.tries).min(AGAIN_MOST) / scale()
}

/// Types a wake into the seat `s` for all of `wakes`, once its agent stands idle at an empty box: whether it did.
pub(in crate::boss) async fn give(app: &Shared, s: &Seat, server: &Server, pane: &str, wakes: Vec<Wake>) -> Result<bool, String> {
    let ready = s.state == State::On && s.heard && s.owed.is_none();
    if !ready || !wakes.iter().any(|w| due(w, ops::now())) {
        return Ok(false);
    }
    // asked before the facts are gathered: a draft may stand for hours, and each session's screen is read for them
    let Some(front) = idle_exit::read(server, pane).await else { return Ok(false) };
    if let Some(why) = idle_exit::not_idle(app, server, pane, &server.key(pane), "claude", &front, &front.command).await {
        if why == DRAFT && wakes.iter().filter(|w| !w.kind.owners()).count() > BEHIND_A_DRAFT {
            let project = s.project.clone();
            store(app, move |tx| behind_a_draft(tx, &project, ops::now())).await?;
        }
        return Ok(false);
    }
    match facts::compose(app, &s.project, wakes, facts::OF_A_PROMPT).await? {
        Some(facts) => deliver(app, s, server, pane, facts).await,
        None => Ok(false),
    }
}

/// Types the wake's words into the seat `s`, `facts` waiting for the prompt hook they start: whether it did.
async fn deliver(app: &Shared, s: &Seat, server: &Server, pane: &str, facts: Facts) -> Result<bool, String> {
    // a Turn off waits for this, and nothing is typed after it
    let _still = typing::still(app).await;
    let (key, told) = (server.key(pane), facts.told.clone());
    let go = async {
        let (was, told) = (s.clone(), told.clone());
        crate::boss::lives::caught_up(app).await?;
        let conversation = store(app, move |tx| typed(tx, &was, &told, ops::now())).await?;
        // another number for each, over a restart too
        let offer = Offer { number: crate::inputs::now_ms() as u64, project: s.project.clone(), conversation, facts, handed: false };
        app.boss.offers.lock().insert(key.clone(), offer);
        Ok(())
    };
    let done = crate::dispatcher::type_into_seat(app, server, pane, (start::MARK, s.mark.as_deref().unwrap_or("")), WORDS, "boss.wake", go).await;
    match &done {
        Ok(()) => tracing::info!(event = "boss.wake", project = %s.project, wakes = told.wakes.len(), "typed"),
        Err(Miss { why, took: None }) => tracing::debug!(event = "boss.wake", project = %s.project, why, "not yet"),
        Err(Miss { why, took }) => {
            tracing::warn!(event = "boss.wake", project = %s.project, why, took);
            // the words may stand in the box: whoever sends them there sends them with their facts
            if *took == Some(false) {
                app.boss.offers.lock().remove(&key);
                store(app, move |tx| not_typed(tx, &told.wakes)).await?;
            }
        }
    }
    Ok(done.is_ok())
}

/// The words are about to be typed: one try more for each wake of `told`, while the seat stands as it `was` and each has
/// its cause still, or what was gathered may be of another project by now. The conversation they go to.
fn typed(tx: &rusqlite::Transaction, was: &Seat, told: &Told, at: i64) -> Result<String, String> {
    let stands = seat::of(tx, &was.project)?.is_some_and(|s| s.state == State::On && s.heard && s.again.is_none() && s.owed.is_none() && s.pane == was.pane && s.started == was.started);
    if !stands {
        return Err("the seat changed meanwhile".into());
    }
    if !stand(tx, &was.project, told)? {
        return Err("what one of the wakes tells has changed".into());
    }
    for id in &told.wakes {
        tx.execute("UPDATE boss_wakes SET tries = tries + 1, typed_at = ?2 WHERE id = ?1", (id, at)).map_err(sql)?;
    }
    tx.query_row("SELECT session FROM boss_chapters WHERE project = ?1 AND ended_at IS NULL", [&was.project], |r| r.get(0)).map_err(sql)
}

/// Nothing of the words reached the pane: the tries they took are given back.
fn not_typed(tx: &rusqlite::Transaction, wakes: &[i64]) -> Result<(), String> {
    for id in wakes {
        tx.execute("UPDATE boss_wakes SET tries = max(tries - 1, 0) WHERE id = ?1", [id]).map_err(sql)?;
    }
    Ok(())
}

/// The facts for the prompt hook `ev` of the seat's pane `key`, and the number its receipt says: once, and only where the
/// prompt is terminumd's words in the conversation they were typed for. Another prompt there has none, and ends the offer.
pub(crate) fn handed(app: &Shared, key: &str, ev: &Value) -> Option<(String, u64)> {
    let mut offers = app.boss.offers.lock();
    let offer = offers.get_mut(key).filter(|o| !o.handed)?;
    if !ev["prompt"].as_str().is_some_and(ours) || ev["session"].as_str() != Some(offer.conversation.as_str()) {
        offers.remove(key);
        return None;
    }
    offer.handed = true;
    Some((offer.facts.text.clone(), offer.number))
}

/// The hook of the seat's pane `key` printed the facts of `number`: whether they were a wake's, which are owed no more.
pub(crate) fn heard(app: &Shared, key: &str, number: u64) -> bool {
    let mut offers = app.boss.offers.lock();
    if !offers.get(key).is_some_and(|o| o.handed && o.number == number) {
        return false;
    }
    let Some(Offer { project, facts, .. }) = offers.remove(key) else { return false };
    let app = app.clone();
    tokio::spawn(async move {
        let told: Told = facts.told;
        if let Err(error) = store(&app, move |tx| given(tx, &project, &told, "Given to the Boss with a prompt.", ops::now())).await {
            tracing::error!(event = "boss.wake", %error);      // they wait on, and come again
        }
    });
    true
}
