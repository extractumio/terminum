// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The owner's words that waited for a seat's new conversation (`terminum-boss.md` AC-325), once they may go in: looked at
//! again, for the pane they were typed for may be another's by then, and said in the seat's row where they did not go.

use std::time::{Duration, Instant};

use super::{hold, kept, CLEAR, MARK};
use crate::app::Shared;
use crate::boss::seat;
use crate::dispatcher::read_screen;
use crate::dispatcher::screen::Screen;
use crate::tasks::api::store;
use crate::tasks::ops;
use crate::tmux::titles::is_shell;
use crate::tmux::Server;

/// Words that waited this long, or while a new conversation was on its way, are late.
const LATE: Duration = Duration::from_secs(1);
/// How long the end of a hold waits for tmux to take what waited in it; after that the beat sees to it.
const DRAINS: Duration = Duration::from_secs(5);

pub(crate) fn is_late(app: &Shared, project: &str, waited: Duration) -> bool {
    waited >= LATE || hold::held(app, project)
}

/// Why late words may not go into `pane`: another's pane by now, a shell in front of it, as after a restore whose agent did
/// not start, or `/clear` in the box, which they would send or be read with; a box that cannot be read may hold it.
pub(crate) async fn may_go(app: &Shared, project: &str, server: &Server, pane: &str) -> Result<(), String> {
    let id = project.to_string();
    let seat = store(app, move |tx| seat::of(tx, &id)).await?.filter(|s| s.pane.as_deref() == Some(server.key(pane).as_str()));
    let shown = server.run(format!("display -p -t {pane} '#{{{MARK}}}\t#{{@terminum-exit}}\t#{{pane_current_command}}'")).await?;
    let runs = |mark: &str| shown.first().and_then(|l| l.strip_prefix(&format!("{mark}\t\t"))).is_some_and(|front| !front.is_empty() && !is_shell(front));
    if !seat.and_then(|s| s.mark).is_some_and(|mark| runs(&mark)) {
        return Err("The keys were not sent: the Boss's agent is no more in that pane".into());
    }
    match read_screen(server, pane, "claude").await {
        Ok(Screen::Holds(text)) if text == CLEAR => Err("The keys were not sent: /clear stands in the Boss's box".into()),
        Ok(_) => Ok(()),
        Err(why) => Err(format!("The keys were not sent: the Boss's box cannot be read: {why}")),
    }
}

/// Late words, the first typed `waited` ago, did not reach the seat: its row says so until the owner types there again.
pub(crate) async fn lost(app: &Shared, project: &str, waited: Duration) {
    app.boss.chapters.cuts.lock().insert(project.to_string(), Instant::now());
    let (id, at) = (project.to_string(), ops::now() - waited.as_secs() as i64);
    if let Err(error) = store(app, move |tx| kept::lost(tx, &id, at)).await {
        tracing::warn!(event = "boss.chapter", project, %error, "keys were lost, and the row does not say it");
    }
    app.boss.soon();
}

/// Whether some of `project`'s words are still on their way to tmux.
pub(super) fn coming(app: &Shared, project: &str) -> bool {
    app.boss.lanes.lock().seats(project)
}

/// Waits until they went, `DRAINS` at most: whether they did. Only then may the store forget that they waited.
pub(super) async fn went(app: &Shared, project: &str) -> bool {
    let since = Instant::now();
    while coming(app, project) {
        if since.elapsed() >= DRAINS {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    true
}
