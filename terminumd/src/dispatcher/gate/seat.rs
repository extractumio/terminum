// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What terminumd types into a Boss's seat (`terminum-boss.md` AC-320, §9 "Typing"): its own fixed words, by the gate's
//! paste and Enter, each refused by tmux itself once the pane no longer carries the seat's mark.

use std::time::Duration;

use super::{human_at, paste_and_enter, Target};
use crate::app::Shared;
use crate::boss::start::MARK;
use crate::inputs::Who;
use crate::tmux::Server;

/// A human's key this short a time before the queue was taken may not show in the box yet.
const JUST: Duration = Duration::from_secs(1);

/// Types `text` into the seat's `pane`, which carries `mark`, while its agent is idle in front and its box empty. `go` is
/// asked last before the paste: whether the words still go. A human's keys from a page wait behind them on the pane's
/// typing queue, so nothing but tmux stops the Enter once they were pasted. Err: why they did not go, or got no Enter.
pub(crate) async fn type_into(app: &Shared, server: &Server, pane: &str, mark: &str, text: &str, component: &'static str, go: impl Future<Output = Result<(), String>> + Send) -> Result<(), String> {
    let key = server.key(pane);
    let _held = server.typing(pane).lock_owned().await;
    if human_at(app, server, pane, JUST).await? {
        return Err("a human typed in it".into());
    }
    let front = crate::idle_exit::read(server, pane).await.ok_or("tmux does not answer")?;
    if let Some(why) = crate::idle_exit::not_idle(app, server, pane, &key, "claude", &front, &front.command).await {
        return Err(why);
    }
    let client = server.client(pane).ok_or("tmux does not answer")?;
    go.await?;
    let to = Target { pane, client: &client, mark: (MARK, mark), agent_live: true, command: Some(&front.command), kind: "claude", first: true, turn: None };
    let who = Who { sender: crate::tasks::store::DISPATCHER, component, ..Default::default() };
    let (entered, _) = paste_and_enter(app, server, text, to, who, |_| std::future::ready(Ok(()))).await;
    entered.map_err(|miss| miss.to_string())
}
