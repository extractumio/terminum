// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The size a window a human's press makes starts at (AC-13): the grid of the page that pressed,
//! so its program never prints at tmux's own size first and again, re-wrapped, at the page's.
//! tmux gives a new window its session's `default-size`: set before the window and unset after it
//! right behind it, so no later window gets it; a session keeps its "-x -y" as that option,
//! unset the same way. A tmux that refuses the option still makes the window.

use crate::tmux::control::Answer;
use crate::tmux::{args, Server};

/// Columns and rows; none: tmux's own size.
pub type Grid = Option<(usize, usize)>;

/// The grid a request names, within a page's bounds; none when it names none.
pub fn named(cols: u64, rows: u64) -> Grid {
    super::sizing::named(cols, rows).map(|(cols, rows)| (cols as usize, rows as usize))
}

/// `grid` for a window in `session`: only in a session the list shows as terminum's own. None in the
/// user's own tmux, whose options stay the user's (AC-89), nor in a session not known to be terminum's:
/// one just detached, a pane no list has named yet.
pub fn allowed(grid: Grid, server: &Server, session: &str) -> Grid {
    grid.filter(|_| server.shows(session) && !super::sizing_users::users_session(server, session))
}

/// `grid` for a window beside `pane`'s: `allowed` in its session, as of the last list.
pub fn allowed_at(grid: Grid, server: &Server, pane: &str) -> Grid {
    allowed(grid, server, &server.session_of(pane).unwrap_or_default())
}

/// A window made by "new-window <target> <rest>" (`target`: "-a -t @2", right after it; "-t '=main:'"), at `grid`:
/// tmux's answer to it.
pub async fn window(server: &Server, grid: Grid, target: &str, rest: &str) -> Answer {
    let line = format!("new-window {target} {rest}");
    let Some((cols, rows)) = grid else { return server.run(line).await };
    let at = target.trim_start_matches("-a ");
    server.run_all(vec![format!("set-option {at} default-size {cols}x{rows}"), line, format!("set-option -u {at} default-size")]).await.swap_remove(1)
}

/// Session `name` made by "new-session -d -s <name> <rest>", its window at `grid`: tmux's answer to it.
pub async fn session(server: &Server, grid: Grid, name: &str, rest: &str) -> Answer {
    let size = grid.map_or(String::new(), |(cols, rows)| format!("-x {cols} -y {rows} "));
    let mut lines = vec![format!("new-session -d {size}-s {} {rest}", args::format_arg(name))];
    if grid.is_some() {
        lines.push(format!("set-option -u -t {} default-size", args::quote(&format!("={name}:"))));
    }
    server.run_all(lines).await.swap_remove(0)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tokio::sync::Notify;

    use super::*;
    use crate::tmux::server::{Link, HOST_SESSION};

    /// AC-89, AC-13: on a host only terminum's own session gets a grid: never a session the user
    /// attached, one just detached, or a pane's whose session no list has named yet.
    #[test]
    fn a_grid_goes_only_to_a_session_terminum_shows_as_its_own() {
        let grid = Some((97, 33));
        let host = Server::new("devbox", "default", Link::Ssh { ssh: "ssh".into(), args: vec![] }, Arc::new(Notify::new()));
        *host.only.lock() = Some(vec!["work".into()]);
        assert_eq!(allowed(grid, &host, HOST_SESSION), grid);
        assert_eq!(allowed(grid, &host, "work"), None);
        assert_eq!(allowed(grid, &host, ""), None);
        assert_eq!(allowed(grid, &host, "detached"), None);
        let private = Server::new("local", "terminum", Link::Local { tmux: "tmux".into(), socket: "terminum".into(), conf: "/dev/null".into() }, Arc::new(Notify::new()));
        assert_eq!(allowed(grid, &private, "notes"), grid);
        let users = Server::new("local", "default", Link::Local { tmux: "tmux".into(), socket: "default".into(), conf: "/dev/null".into() }, Arc::new(Notify::new()));
        *users.only.lock() = Some(vec!["work".into()]);
        assert_eq!(allowed(grid, &users, "work"), None);
        assert_eq!(allowed(None, &private, "notes"), None);
    }
}
