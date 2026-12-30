// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What terminumd types into a Boss's seat (`terminum-boss.md` AC-320, §9 "Typing"): its own fixed words, by the gate's
//! paste and Enter, each refused by tmux itself once the pane no longer carries the seat's mark.

use std::time::Duration;

use super::{by_hand, human_at, other, paste_and_enter, Target};
use crate::app::Shared;
use crate::inputs::Who;
use crate::tmux::Server;

/// A human's key this short a time before the queue was taken may not show in the box yet; tmux says in whole seconds when
/// one came at a terminal attached by hand, so one second would pass over most of them.
const JUST: Duration = Duration::from_secs(2);
const TYPED: &str = "a human typed in it";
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
pub(crate) async fn by_hand_since(server: &Server, pane: &str, at: std::time::Instant) -> Result<bool, String> {
    by_hand(server, pane, at.elapsed() + JUST).await
}

/// Whether a human typed into `pane` since `at`, in the page or there; one who may have is one.
pub(crate) async fn human_since(app: &Shared, server: &Server, pane: &str, at: std::time::Instant) -> bool {
    app.inputs.human_since(&server.key(pane), at) || by_hand_since(server, pane, at).await.unwrap_or(true)
}

/// Types `text` into the seat's `pane`, which carries `mark` (a tmux option and its value), while its agent is idle in
/// front and its box empty. `go` is asked last before the paste: whether the words still go. `held`: the caller holds the
/// pane's typing queue, for these words and what follows them (boss/chapters), and a human's keys from a page wait in it;
/// else the queue is taken here, and such a key keeps the paste, and then the Enter, from going, as one at a terminal
/// attached by hand always does.
pub(crate) async fn type_into(app: &Shared, server: &Server, pane: &str, mark: (&str, &str), text: &str, component: &'static str, held: bool, go: impl Future<Output = Result<(), String>> + Send) -> Result<(), Miss> {
    let key = server.key(pane);
    let _queue = if held { None } else { Some(server.typing(pane).lock_owned().await) };
    let began = std::time::Instant::now();
    let nobody = |_| async move {
        let quiet = began.elapsed() + JUST;
        match if held { by_hand(server, pane, quiet).await } else { human_at(app, server, pane, quiet).await } {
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
    let client = server.client(pane).ok_or_else(|| SILENT.to_string())?;
    go.await?;
    let to = Target { pane, client: &client, mark, agent_live: true, command: Some(&front.command), kind: "claude", first: true, turn: None };
    let who = Who { sender: crate::tasks::store::DISPATCHER, component, ..Default::default() };
    let (entered, took) = paste_and_enter(app, server, text, to, who, nobody).await;
    entered.map_err(|miss| Miss { why: miss.to_string(), took: Some(took) })
}
