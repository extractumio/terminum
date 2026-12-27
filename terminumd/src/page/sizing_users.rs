// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The user's own tmux gets its sizes back (AC-89): a window terminumd sized there (sizing.rs) is
//! marked, and goes back to tmux's own size when terminumd lets go of it or finds it left behind.

use std::sync::Arc;

use crate::app::Shared;
use crate::tmux::Server;

/// The window option marking a window of the user's that terminumd sized (AC-89).
pub(super) const SIZED: &str = "@tm-sized";

/// Whether `session` is the user's own: `server` is their tmux, or it is attached by name (AC-89).
pub(super) fn users_session(server: &Server, session: &str) -> bool {
    server.is_users() || server.users(session)
}

/// The commands that give `window` tmux's own size back.
pub(super) fn own_size(window: &str) -> Vec<String> {
    vec![format!("set-option -w -u -t {window} window-size"), format!("set-option -w -u -t {window} {SIZED}")]
}

/// terminumd lets go of windows of the user's own tmux (a session detached, the server dropped,
/// terminumd stopping, AC-89): those it gave `window-size manual` go back to tmux's own size,
/// so the user's terminal is never left at a browser's size. `session`: only its windows.
pub async fn release(app: &Shared, server: &Server, session: Option<&str>) {
    let windows: Option<Vec<String>> = match session {
        Some(s) => match server.run(format!("list-windows -t {} -F '#{{window_id}}'", crate::tmux::args::quote(&format!("={s}")))).await {
            Ok(w) => Some(w),
            Err(_) => return,
        },
        None => None,
    };
    let id = server.id();
    let mine: Vec<String> = {
        let mut g = app.sizes.0.lock();
        let keys: Vec<(String, String)> = g.keys().filter(|(s, w)| *s == id && windows.as_ref().is_none_or(|ws| ws.contains(w))).cloned().collect();
        keys.into_iter().filter_map(|k| g.remove(&k).filter(|w| w.manual).map(|_| k.1)).collect()
    };
    for w in mine {
        let _ = server.run_all(own_size(&w)).await;
    }
}

/// `reclaim` once per connection (generation) of a server holding the user's sessions.
pub fn reclaim_once(app: &Shared, server: &Arc<Server>) {
    let has = server.is_users() || server.only.lock().as_ref().is_some_and(|o| !o.is_empty());
    if !has || !server.connected() || !crate::tmux::first_on_link("reclaim", server) {
        return;
    }
    let (app, server) = (app.clone(), server.clone());
    tokio::spawn(async move { reclaim(&app, &server).await });
}

/// The user's windows terminumd sized (marked `@tm-sized`) that no page sizes now get tmux's
/// own size back: after terminumd or a host's link ended without `release` (AC-89). Once per
/// connection of a server that has the user's sessions.
pub async fn reclaim(app: &Shared, server: &Server) {
    let Ok(lines) = server.run(format!("list-windows -a -F '#{{window_id}}\t#{{session_name}}\t#{{{SIZED}}}'")).await else { return };
    let id = server.id();
    let held: Vec<String> = app.sizes.0.lock().keys().filter(|(s, _)| *s == id).map(|(_, w)| w.clone()).collect();
    let mut cmds = Vec::new();
    for l in lines {
        let f: Vec<&str> = l.split('\t').collect();
        if let [w, session, "1"] = f[..] && users_session(server, session) && !held.iter().any(|h| h == w) {
            cmds.extend(own_size(w));
        }
    }
    if !cmds.is_empty() {
        tracing::info!(event = "sizing.reclaim", server = %id, windows = cmds.len() / 2);
        let _ = server.run_all(cmds).await;
    }
}
