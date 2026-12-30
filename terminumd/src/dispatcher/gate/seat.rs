// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What terminumd types into a Boss's seat (`terminum-boss.md` AC-320, §9 "Typing"): its own fixed words, by the gate's
//! paste and Enter, each refused by tmux itself once the pane no longer carries the seat's mark.

use std::time::{Duration, Instant};

use super::{by_hand, human_at, other, paste_and_enter, Target};
use crate::app::Shared;
use crate::inputs::Who;
use crate::tmux::Server;

/// A human's key this short a time before the queue was taken may not show in the box yet; tmux says in whole seconds when
/// one came at a terminal attached by hand, so one second would pass over most of them.
const JUST: Duration = Duration::from_secs(2);
const TYPED: &str = "the owner typed there";
const SILENT: &str = "tmux does not answer";

/// Why the words did not go, or got no Enter; `took`: whether tmux took them into the box, or did not say; none where they
/// were not sent.
pub(crate) struct Miss {
    pub why: String,
    pub took: Option<bool>,
}

impl From<String> for Miss {
    fn from(why: String) -> Miss {
        Miss { why, took: None }
    }
}

/// Whether a human pressed a key since `at` in a tmux client attached to `pane` by hand: one in the first of tmux's whole
/// seconds counts too.
pub(crate) async fn by_hand_since(server: &Server, pane: &str, at: Instant) -> Result<bool, String> {
    by_hand(server, pane, at.elapsed() + JUST).await
}

/// Whether a key came since `at` from a terminal attached by hand to a tmux session that holds `pane`, though it detached
/// since or shows another window by then: the session's own clock keeps its last key (AC-333). terminumd's own keys do not
/// move it, but a client of any kind attaching does: that counts as a key too.
pub(crate) async fn hand_since(server: &Server, pane: &str, at: Instant) -> Result<bool, String> {
    let quiet = i64::try_from((at.elapsed() + JUST).as_secs()).unwrap_or(i64::MAX);
    let [now, sessions]: [_; 2] = server.run_all(vec!["display -p '%s'".to_string(), format!("list-panes -a -f '#{{==:#{{pane_id}},{pane}}}' -F '#{{session_activity}}'")]).await
        .try_into().map_err(|_| "tmux did not answer both")?;
    let of = |line: &String| line.trim().parse::<i64>().map_err(|_| "tmux did not say its time".to_string());
    let now = of(now?.first().ok_or("tmux did not say its time")?)?;
    let last = sessions?.iter().map(of).collect::<Result<Vec<_>, _>>()?.into_iter().max().ok_or("tmux has no such pane")?;
    Ok(now - last < quiet)
}

/// Whether a human typed into `pane` since `at`, in the page or there; one who may have is one. The page is asked last: a
/// key it sent while tmux was asked counts.
pub(crate) async fn human_since(app: &Shared, server: &Server, pane: &str, at: Instant) -> bool {
    by_hand_since(server, pane, at).await.unwrap_or(true) || app.inputs.human_since(&server.key(pane), at)
}

/// The owner's keys from a page while the words go: they are counted from the moment the page sent them, and wait in the
/// pane's typing queue.
#[derive(Clone, Copy)]
pub(crate) enum Keys {
    /// the queue is taken here, and a key sent just before keeps the words from going
    Come,
    /// the caller holds the queue, for these words and what follows them (boss/chapters); a key since then keeps them from
    /// going, none given: every key waits for them
    Held(Option<Instant>),
}

/// Types `text` into the seat's `pane`, which carries `mark` (a tmux option and its value), while its agent is idle in
/// front and its box empty. `go` is asked last before the paste: whether the words still go. A page's key that comes behind
/// the paste goes in after the Enter; one at a terminal attached by hand, which waits for nothing, always keeps the words,
/// and then the Enter, from going.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn type_into(app: &Shared, server: &Server, pane: &str, mark: (&str, &str), text: &str, component: &'static str, keys: Keys, go: impl Future<Output = Result<(), String>> + Send) -> Result<(), Miss> {
    let key = server.key(pane);
    let _queue = if matches!(keys, Keys::Come) { Some(server.typing(pane).lock_owned().await) } else { None };
    let began = Instant::now();
    let nobody = |pasted: bool| async move {
        let quiet = began.elapsed() + JUST;
        let there = match keys {
            _ if pasted => by_hand(server, pane, quiet).await,
            Keys::Come => human_at(app, server, pane, quiet).await,
            Keys::Held(Some(at)) => Ok(human_since(app, server, pane, at).await),
            Keys::Held(None) => by_hand(server, pane, quiet).await,
        };
        match there {
            Ok(false) => Ok(()),
            Ok(true) => Err(other(TYPED)),
            Err(e) => Err(other(e)),
        }
    };
    nobody(false).await.map_err(|miss| miss.to_string())?;
    let front = crate::idle_exit::read(server, pane).await.ok_or_else(|| SILENT.to_string())?;
    if let Some(why) = crate::idle_exit::not_idle(app, server, pane, &key, "claude", &front, &front.command).await {
        return Err(why.into());
    }
    if app.hooks.compacted_within(&key) {
        return Err("its agent compacted its conversation, and its turn goes on".to_string().into());
    }
    let client = server.client(pane).ok_or_else(|| SILENT.to_string())?;
    go.await?;
    let to = Target { pane, client: &client, mark, agent_live: true, command: Some(&front.command), kind: "claude", first: true, turn: None };
    let who = Who { sender: crate::tasks::store::DISPATCHER, component, ..Default::default() };
    app.boss.turns.types(&key, text);
    let (entered, took) = paste_and_enter(app, server, text, to, who, nobody).await;
    if !took { app.boss.turns.untyped(&key); }
    entered.map_err(|miss| Miss { why: miss.to_string(), took: Some(took) })
}
