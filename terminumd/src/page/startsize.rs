// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The size a window a human's press makes starts at (AC-13): the grid of the page that pressed,
//! so its program never prints at tmux's own size first and again, re-wrapped, at the page's.
//! tmux gives a new window its session's `default-size`: set before the window and unset after it
//! in the same write, so no later window gets it; a session keeps its "-x -y" as that option,
//! unset the same way. A tmux that refuses the option still makes the window.

use crate::tmux::control::Answer;
use crate::tmux::{args, Server};

/// Columns and rows; none: tmux's own size.
pub type Grid = Option<(usize, usize)>;

/// The grid a request names, within a page's bounds; none when it names none.
pub fn named(cols: u64, rows: u64) -> Grid {
    super::sizing::named(cols, rows).map(|(cols, rows)| (cols as usize, rows as usize))
}

/// `grid` for a window in `session`: none in the user's own tmux, whose options stay the user's (AC-89).
pub fn allowed(grid: Grid, server: &Server, session: &str) -> Grid {
    grid.filter(|_| !super::sizing_users::users_session(server, session))
}

/// A window made by `line` (a `new-window`) in the session of `at` ("-t @2", "-t '=main:'"), at `grid`: tmux's answer to `line`.
pub async fn window(server: &Server, grid: Grid, at: &str, line: String) -> Answer {
    let Some((cols, rows)) = grid else { return server.run(line).await };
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
