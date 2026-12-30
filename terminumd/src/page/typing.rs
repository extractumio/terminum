// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Typing and pasting into the shown pane (AC-03). Text goes as `send-keys -l`, special keys
//! by tmux's names (tmux encodes them for the pane's mode), never raw control characters.
//! Keys that arrive while earlier ones are on their way go together in the next round
//! trip, in order: a held key comes out at its repeat rate. Mouse reports (AC-06) share the
//! queue, so a trackpad's wheel on a far host is one `send-keys -H` a round trip, in order
//! with the keys, and never holds up the page's next messages. A bracketed paste goes through
//! a tmux buffer (`paste-buffer -p`), so a program that asked for it gets its markers.

use std::sync::Arc;
use std::time::Instant;

mod lanes;

pub use self::lanes::Queue;
use self::lanes::Way;
use super::client::error;
use super::Page;
use crate::app::Shared;
use crate::boss::chapters::late;
use crate::tmux::control::Control;
use crate::tmux::keys::{PASTE_END, PASTE_START};
use crate::tmux::server::OnCopy;
use crate::tmux::{args, keys, Server};

/// Largest paste (AC-03 limits).
pub(crate) const PASTE_MAX: usize = 1 << 20;
/// Most bytes of one set-buffer command (a host's paste).
const BUFFER_PART: usize = 64 << 10;
/// How long the part of a long run of keys waits for the pane to print before the next goes.
const PART_WAIT: std::time::Duration = std::time::Duration::from_millis(250);
/// Most bytes and items typed but not yet handed to tmux (a slow host): more is refused, loud.
const QUEUE_BYTES: usize = 4 << 20;
const QUEUE_ITEMS: usize = 10_000;
const PASTE_TOO_LARGE: &str = "Paste is larger than 1 MB";
pub const OVERLOAD: &str = "tmux is not keeping up: more than 4 MB of typing waits for it — this input was not sent";

/// Typed data not yet handed to tmux.
pub struct Typed {
    server: Arc<Server>,
    pane: String,
    key: String,
    data: String,
    /// a mouse report's bytes (`data` empty)
    mouse: Vec<u8>,
    /// a release to a full-screen program: from when it goes to tmux, what the program copies is this page's (AC-06)
    arm: bool,
    /// keys the user typed at this view: they size the pane's window (AC-13); never Ask's quote, put in while the user reads (AC-37)
    sizes: bool,
    k: Option<super::trace::KeyRec>,
    /// the page that typed it, in the lane of a Boss's seat, which is no page's own
    page: Option<Arc<Page>>,
    /// when it came from the page
    at: Instant,
}

impl Typed {
    fn size(&self) -> usize {
        self.data.len() + self.mouse.len()
    }
}

/// The page typed `data` into its shown pane; `sizes`: as keys that size its window (AC-13).
pub fn typed(app: &Shared, page: &Arc<Page>, data: String, k: Option<u64>, sizes: bool) {
    let st = page.state.lock();
    let Some(s) = &st.shown else {
        drop(st);
        error(page, "Open a session first.", None);
        return;
    };
    let (server, pane, key) = (s.server.clone(), s.pane.clone(), s.key.clone());
    drop(st);
    let k = super::timing::arrived(page, k);
    queue(app, page, Typed { server, pane, key, data, mouse: Vec::new(), arm: false, sizes, k, page: None, at: Instant::now() });
}

/// Mouse report bytes for the shown pane `pane` (state key `key`) of `server` (AC-06); `arm`:
/// a release to a full-screen program, whose copy this page gets from when its `send-keys` goes.
pub fn mouse(app: &Shared, page: &Arc<Page>, server: Arc<Server>, pane: String, key: String, bytes: Vec<u8>, arm: bool) {
    queue(app, page, Typed { server, pane, key, data: String::new(), mouse: bytes, arm, sizes: false, k: None, page: None, at: Instant::now() });
}

/// Where what the program of `key` copies goes: this page, as `copied` (AC-06).
fn copied_to(page: &Arc<Page>, key: &str) -> OnCopy {
    let (to, sid) = (Arc::downgrade(page), key.to_string());
    Arc::new(move |text: String| {
        if let Some(p) = to.upgrade() {
            p.send_json(&serde_json::json!({"t": "copied", "sid": sid, "text": text}));
        }
    })
}

fn queue(app: &Shared, page: &Arc<Page>, mut item: Typed) {
    if page.is_closed() {
        return;
    }
    let key = item.key.clone();
    let way = Way::new(&item, app.boss.seat_of(&key));
    if item.mouse.is_empty() {
        app.inputs.human(&key);                        // before they wait for the pane: no act goes in first
    }
    let taken = if way.seat.is_some() {
        item.page = Some(page.clone());
        app.boss.lanes.lock().push(&way, item)
    } else {
        page.state.lock().queue.push(&way, item)
    };
    match taken {
        None => error(page, OVERLOAD, Some(&key)),
        Some(true) => drop(tokio::spawn(run(app.clone(), page.clone(), way))),
        Some(false) => {}
    }
}

/// A paste the page sent as such (`paste` message).
pub fn paste(app: &Shared, page: &Arc<Page>, data: String, bracket: bool) {
    if data.len() > PASTE_MAX {
        error(page, PASTE_TOO_LARGE, None);       // refused before it is copied or queued
        return;
    }
    let wrapped = if bracket { format!("{PASTE_START}{data}{PASTE_END}") } else { data };
    typed(app, page, wrapped, None, true);
}

/// The lane `way`'s next batch; none: it is over.
fn next(app: &Shared, page: &Page, way: &Way) -> Option<Vec<Typed>> {
    if way.seat.is_some() {
        return app.boss.lanes.lock().batch(way);
    }
    let mut st = page.state.lock();
    if page.is_closed() {
        st.queue.leave(way);                           // nobody to type for: what waits is dropped
    }
    st.queue.batch(way)
}

async fn run(app: Shared, page: Arc<Page>, way: Way) {
    let server = way.server.clone();
    while let Some(batch) = next(&app, &page, &way) {
        let page = batch[0].page.clone().unwrap_or_else(|| page.clone());
        let (pane, key) = (batch[0].pane.clone(), batch[0].key.clone());
        let keys = batch.iter().any(|t| t.mouse.is_empty());
        let sizes = batch.iter().any(|t| t.sizes);   // one key the user typed among Ask's is enough
        let at = batch[0].at;
        // before their turn comes: a server that has the pane's ID by then may be another, started anew
        let client = server.client(&pane);
        let held = if keys { app.inputs.human_queue(&server, &pane, &key).await } else { server.typing(&pane).lock_owned().await };
        if way.seat.is_none() && page.is_closed() {
            continue; // the page closed while waiting for the pane
        }
        // the owner's words for a Boss's seat that waited for its new conversation (terminum-boss.md AC-325)
        let late = way.seat.as_deref().filter(|project| late::is_late(&app, project, at.elapsed()));
        let mut logged = Vec::new();                   // for the input log, once the lock is let go (AC-147)
        let result = match late {
            // looked at again, they go to the server there is
            Some(project) => match late::may_go(&app, project, &server, &pane).await {
                Ok(()) => hand(&app, &page, &server, server.client(&pane), (&pane, &key), batch, &mut logged).await,
                Err(why) => {
                    logged.extend(batch.into_iter().filter(|t| t.mouse.is_empty()).map(|t| (t.data, Some(why.clone()))));
                    Err(why)
                }
            },
            None => hand(&app, &page, &server, client, (&pane, &key), batch, &mut logged).await,
        };
        let late = late.filter(|_| keys && result.is_err());
        let behind = if late.is_some() { app.boss.lanes.lock().rest(&way) } else { Vec::new() };
        drop(held);
        for (data, error) in logged {
            crate::inputs::typed(&app, &page, &server, &pane, &key, &data, error.as_deref());
        }
        if let Err(e) = result {
            if let Some(project) = late {
                late::lost(&app, project, at.elapsed()).await;
                refused(&app, page, behind, &e);
            } else {
                error(&page, e, Some(&key));
            }
            continue;
        }
        // its screen woken, if its pane is still the one shown
        let still_shown = page.state.lock().shown.as_ref().filter(|s| s.key == key && Arc::ptr_eq(&s.server, &server))
            .map(|s| s.ctl.wake.notify_one()).is_some();
        if sizes && still_shown {
            super::sizing::typed(&app, &page).await;
        }
    }
}

/// Words that waited for a seat did not go, for `why`, and nothing typed `behind` them goes in without them: the input log
/// has it all, and each page that typed any says so, whatever pane it shows by now.
fn refused(app: &Shared, page: Arc<Page>, behind: Vec<Typed>, why: &str) {
    let mut pages = vec![page];
    for t in behind.into_iter().filter(|t| t.mouse.is_empty()) {
        let Some(page) = t.page else { continue };
        crate::inputs::typed(app, &page, &t.server, &t.pane, &t.key, &t.data, Some(why));
        if !pages.iter().any(|p| p.id == page.id) {
            pages.push(page);
        }
    }
    pages.iter().for_each(|page| error(page, why, None));
}

/// Hands `batch` to tmux for the pane, its typing queue held: what went and what did not, in `logged`.
async fn hand(app: &Shared, page: &Arc<Page>, server: &Arc<Server>, client: Option<Arc<Control>>, (pane, key): (&str, &str), batch: Vec<Typed>, logged: &mut Vec<(String, Option<String>)>) -> Result<(), String> {
    let keys = batch.iter().any(|t| t.mouse.is_empty());
    let Some(client) = client else {
        let what = if keys { "the keys were not sent" } else { "the mouse event was not sent" };
        return Err(format!("Not connected: tmux on {} does not answer — {what}", server.label()));
    };
    if batch.iter().any(|t| t.arm) {
        // armed as the release goes (never while it waits behind a paste): what the program
        // copies once it has it is this page's (AC-06)
        server.arm_copy(pane, copied_to(page, key));
    }
    if keys {
        app.dispatcher.touched(key, true);
    }
    for run in runs(batch) {
        match run {
            Run::Keys(data, mut rec) => {
                let sent = send(app, page, &client, server, pane, &data, &mut rec).await;
                logged.push((data, sent.as_ref().err().cloned()));
                sent?;
            }
            Run::Mouse(bytes) => client.run(mouse_line(pane, &bytes)).await.map(drop).map_err(|e| format!("Mouse event not sent: {e}"))?,
        }
    }
    Ok(())
}

/// A batch in order as runs of one kind: keys joined, mouse reports joined; a run is a round
/// trip of its own (typing while scrolling on a host: one each, rare and short).
enum Run {
    Keys(String, Vec<super::trace::KeyRec>),
    Mouse(Vec<u8>),
}

fn runs(batch: Vec<Typed>) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    for t in batch {
        match (out.last_mut(), t.mouse.is_empty()) {
            (Some(Run::Keys(d, recs)), true) => {
                d.push_str(&t.data);
                recs.extend(t.k);
            },
            (Some(Run::Mouse(b)), false) => b.extend_from_slice(&t.mouse),
            (_, true) => out.push(Run::Keys(t.data, t.k.into_iter().collect())),
            (_, false) => out.push(Run::Mouse(t.mouse)),
        }
    }
    out
}

/// Mouse reports as one tmux command: their bytes in hex.
fn mouse_line(pane: &str, bytes: &[u8]) -> String {
    let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("send-keys -t {pane} -H {}", hex.join(" "))
}

/// Hands `data` to tmux: bracketed pastes through a buffer, the rest as keys.
async fn send(app: &Shared, page: &Page, client: &crate::tmux::control::Control, server: &Server, pane: &str, data: &str, rec: &mut Vec<super::trace::KeyRec>) -> Result<(), String> {
    let mut rest = data;
    while !rest.is_empty() {
        let (before, pasted, after) = match rest.find(PASTE_START) {
            Some(i) => {
                let inner = &rest[i + PASTE_START.len()..];
                match inner.find(PASTE_END) {
                    Some(j) => (&rest[..i], Some(&inner[..j]), &inner[j + PASTE_END.len()..]),
                    None => (&rest[..i], Some(inner), ""),
                }
            }
            None => (rest, None, ""),
        };
        if !before.is_empty() {
            let parts = keys::parts(before);
            let extended = !keys::needs_extended(&parts) || server.extended_keys(client).await;
            // more than a part (moves by lines, held; a long quote typed): a part once the pane
            // printed since the last (the program read it), or PART_WAIT (keys.rs PART_BYTES)
            let cmds = keys::in_parts(pane, &parts, extended);
            let n = cmds.len();
            for (i, part) in cmds.into_iter().enumerate() {
                let seen = server.printed(pane);
                // marked before it goes: its prompt's hook may come before tmux's answer (terminum-boss.md AC-333)
                let enter = part.iter().any(|c| keys::enters(c)).then(|| server.key(pane)).filter(|key| app.boss.holds(key))
                    .map(|key| app.boss.turns.entered(&key, Instant::now()));
                for a in super::timing::submit(page, client, rec, part).await {
                    a.map_err(|e| format!("tmux did not take the keys: {e}"))?;
                }
                if let Some(enter) = enter { enter.went(); }
                let until = tokio::time::Instant::now() + PART_WAIT;
                while i + 1 < n && server.printed(pane) == seen && tokio::time::Instant::now() < until {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
            }
        }
        if let Some(text) = pasted {
            let wake = server.wake(pane);
            paste_buffer_with_trace(app, client, server, pane, text, Some((page, &mut *rec))).await?;
            let agent = || super::marks::find_item(&app.layout.read(), &server.key(pane)).is_some_and(|it| it["agent"] == "claude");
            if super::pastefold::folds(text) && agent() && super::pastefold::unfolds(client, pane, text, wake).await {
                paste_buffer(app, client, server, pane, text).await?;
            }
        }
        rest = after;
    }
    Ok(())
}

/// A paste through a tmux buffer: a 0600 file and `load-buffer` on this Mac, `set-buffer`
/// in parts on a host; then `paste-buffer -p` (bracketed, the buffer deleted).
pub(crate) async fn paste_buffer(app: &Shared, client: &crate::tmux::control::Control, server: &Server, pane: &str, text: &str) -> Result<(), String> {
    paste_buffer_with_trace(app, client, server, pane, text, None).await
}

async fn paste_buffer_with_trace(app: &Shared, client: &crate::tmux::control::Control, server: &Server, pane: &str, text: &str,
    trace: Option<(&Page, &mut Vec<super::trace::KeyRec>)>) -> Result<(), String>
{
    if text.is_empty() {
        return Ok(());                                 // tmux makes no buffer of nothing ("no buffer tm-…")
    }
    let name = load_buffer(app, client, server, text).await?;
    let lines = vec![format!("paste-buffer -p -d -b {name} -t {pane}")];
    let answers = match trace {
        Some((page, rec)) => super::timing::submit(page, client, rec, lines).await,
        None => client.run_all(lines).await,
    };
    for answer in answers {
        answer.map_err(|e| format!("tmux did not take the paste: {e}"))?;
    }
    Ok(())
}

/// `text` in a tmux buffer of its own: its name.
pub(crate) async fn load_buffer(app: &Shared, client: &crate::tmux::control::Control, server: &Server, text: &str) -> Result<String, String> {
    if text.len() > PASTE_MAX {
        return Err(PASTE_TOO_LARGE.into());
    }
    if text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r')) {
        return Err("The text holds control characters and was not sent".into());
    }
    let name = format!("tm-{}", crate::auth::crypto::random_hex::<6>());
    if server.is_local() {
        let path = app.cfg.dir.join(format!("paste-{name}"));
        crate::config::write_private(&path, text.as_bytes()).map_err(|e| format!("Paste not sent: {e}"))?;
        let loaded = client.run(format!("load-buffer -b {name} {}", args::quote(&path.display().to_string()))).await;
        let _ = std::fs::remove_file(&path);
        loaded.map_err(|e| format!("tmux did not take the paste: {e}"))?;
    } else {
        let mut first = true;
        for part in keys::pieces(text, BUFFER_PART) {
            let append = if first { "" } else { "-a " };
            first = false;
            // `--`: a part that starts with "-" is text, not a flag (tmux stops at the first word)
            client.run(format!("set-buffer {append}-b {name} -- {}", double_quoted(part))).await.map_err(|e| format!("tmux did not take the paste: {e}"))?;
        }
    }
    Ok(name)
}

/// Text in tmux's double quotes, where `\n`, `\t`, `\r` escape and `$` would expand.
pub fn double_quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '$' => out.push_str("\\$"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The owner types `data` for `pane` of `server` in `page`.
    pub(crate) fn types(app: &Shared, page: &Arc<Page>, server: &Arc<Server>, pane: &str, data: &str) {
        queue(app, page, Typed { server: server.clone(), pane: pane.into(), key: server.key(pane), ..item(data, b"") });
    }

    pub(super) fn item(data: &str, mouse: &[u8]) -> Typed {
        let link = crate::tmux::server::Link::Local { tmux: "tmux".into(), socket: "tm-test".into(), conf: "/dev/null".into() };
        let server = Server::new("local", "tm-test", link, Arc::new(tokio::sync::Notify::new()));
        Typed { server, pane: "%1".into(), key: String::new(), data: data.into(), mouse: mouse.to_vec(), arm: false, sizes: mouse.is_empty(), k: None, page: None, at: Instant::now() }
    }

    #[test]
    fn a_batch_keeps_its_order_and_joins_each_kind() {
        let batch = vec![item("a", b""), item("b", b""), item("", b"\x1b[<64;1;1M"), item("", b"\x1b[<64;1;1M"), item("c", b"")];
        let got: Vec<String> = runs(batch).into_iter().map(|r| match r {
            Run::Keys(d, _) => format!("keys:{d}"),
            Run::Mouse(b) => format!("mouse:{}", String::from_utf8_lossy(&b)),
        }).collect();
        assert_eq!(got, ["keys:ab", "mouse:\x1b[<64;1;1M\x1b[<64;1;1M", "keys:c"]);
        assert_eq!(mouse_line("%3", b"\x1b["), "send-keys -t %3 -H 1b 5b");
    }

    #[test]
    fn traced_keys_still_coalesce_but_do_not_cross_mouse_reports() {
        let rec = super::super::trace::Recorder::new(crate::testutil::temp_root().join("trace-no-file"));
        let mut tracer = super::super::trace::Tracer::new(rec);
        tracer.handle(&serde_json::json!({"stages": true}), "test");
        let mut a = item("a", b"");
        a.k = tracer.key(Some(1));
        let mut b = item("b", b"");
        b.k = tracer.key(Some(2));
        let runs = runs(vec![item("plain", b""), a, b, item("", b"mouse"), item("tail", b"")]);
        assert_eq!(runs.len(), 3, "AC-03, AC-38: traced repeats still share one round trip");
        assert!(matches!(&runs[0], Run::Keys(data, recs) if data == "plainab" && recs.len() == 2));
        assert!(matches!(&runs[1], Run::Mouse(bytes) if bytes == b"mouse"));
        assert!(matches!(&runs[2], Run::Keys(data, recs) if data == "tail" && recs.is_empty()));
    }

    /// terminum-boss.md AC-322: a key that waits behind a paste holds back what terminumd would type there.
    #[tokio::test]
    async fn ac322_a_key_counts_as_the_human_s_from_the_moment_it_waits() {
        let (root, app) = crate::testutil::app("typing-waits");
        let (page, _rx) = crate::page::Pages::default().add(Default::default(), String::new(), super::super::trace::Recorder::new(root.join("trace"))).unwrap();
        let before = std::time::Instant::now();
        let of = |key: &str, data: &str, mouse: &[u8]| { let mut t = item(data, mouse); t.key = key.into(); t };
        // one thread: no lane's runner has begun yet
        queue(&app, &page, of("k1", "a", b""));
        queue(&app, &page, of("k2", "", b"mouse"));
        assert!(app.inputs.human_since("k1", before) && !app.inputs.human_since("k2", before), "a key, not a wheel");
        drop(app);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn double_quotes_escape_what_tmux_would_read() {
        assert_eq!(double_quoted("a\nb $HOME \"q\" \\ \t"), r#""a\nb \$HOME \"q\" \\ \t""#);
    }
}
