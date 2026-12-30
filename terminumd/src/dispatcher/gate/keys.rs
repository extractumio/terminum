// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Whether a human is at a pane's keys (`terminum-dispatcher.md` AC-285): in the page, as terminumd saw it, or in a tmux
//! client attached by hand, as its server says.

use std::time::Duration;

use crate::app::Shared;
use crate::tmux::Server;

/// Each tmux client: whether it is a control client, the pane it shows, and when its last key came (its server's
/// clock, in seconds).
const CLIENTS: &str = "list-clients -F '#{client_control_mode}\t#{pane_id}\t#{client_activity}'";

/// Whether a human pressed a key within `quiet` in a tmux client attached to `pane` by hand: `clients` as `CLIENTS`
/// lists them, `now` that server's clock in seconds. terminumd's own clients are control clients.
fn at_the_keys(clients: &[String], now: i64, pane: &str, quiet: Duration) -> bool {
    clients.iter().filter_map(|line| line.strip_prefix("0\t")?.split_once('\t'))
        .any(|(shown, active)| shown == pane && active.parse::<i64>().is_ok_and(|at| now - at < quiet.as_secs() as i64))
}

/// Whether a human was at `pane`'s keys within `quiet` (AC-285's kept answer): in the page or by an agent's prompt
/// there, as terminumd saw it, or in a tmux client attached by hand, as its server says.
pub(crate) async fn human_at(app: &Shared, server: &Server, pane: &str, quiet: Duration) -> Result<bool, String> {
    if std::time::Instant::now().checked_sub(quiet).is_none_or(|since| app.inputs.human_since(&server.key(pane), since)) {
        return Ok(true);
    }
    by_hand(server, pane, quiet).await
}

/// Whether a human pressed a key within `quiet` in a tmux client attached to `pane` by hand: no page's keys.
pub(super) async fn by_hand(server: &Server, pane: &str, quiet: Duration) -> Result<bool, String> {
    let (now, clients) = by_its_clock(server, CLIENTS.to_string()).await?;
    Ok(at_the_keys(&clients, now, pane, quiet))
}

/// `server`'s clock, in seconds, and the lines `list` answers.
pub(super) async fn by_its_clock(server: &Server, list: String) -> Result<(i64, Vec<String>), String> {
    let [now, lines]: [_; 2] = server.run_all(vec!["display -p '%s'".to_string(), list]).await
        .try_into().map_err(|_| "tmux did not answer both")?;
    Ok((now?.first().and_then(|line| line.trim().parse().ok()).ok_or("tmux did not say its time")?, lines?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac285_a_key_in_a_client_attached_by_hand_counts_as_a_human_at_the_pane() {
        let clients = ["0\t%3\t1000".to_string(), "1\t%3\t1059".into(), "0\t%4\t1059".into(), "0\t%3\t".into()];
        let minute = Duration::from_secs(60);
        assert!(at_the_keys(&clients, 1059, "%3", minute), "a key 59 s ago");
        assert!(!at_the_keys(&clients, 1060, "%3", minute), "a minute of quiet");
        assert!(!at_the_keys(&clients[1..], 1060, "%3", minute), "terminumd's own control client, another pane's client, one of no time");
    }
}
