// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-03: one runner per pane per page. AC-325: one per Boss's seat across all pages.
//! Each runner keeps its lane while waiting for the pane's typing lock.

use std::collections::VecDeque;
use std::sync::Arc;

use super::{Typed, QUEUE_BYTES, QUEUE_ITEMS};
use crate::tmux::Server;

/// Server identity separates a replacement server even if tmux reuses a pane number (AC-132).
#[derive(Clone)]
pub(super) struct Way {
    pub(super) server: Arc<Server>,
    pane: String,
    /// the project whose Boss's seat it is: what waits for it holds up no other pane, and goes in though its page closed
    pub(super) seat: Option<String>,
}

impl Way {
    pub(super) fn new(t: &Typed, seat: Option<String>) -> Self {
        Self { server: t.server.clone(), pane: t.pane.clone(), seat }
    }

    fn is(&self, other: &Way) -> bool {
        Arc::ptr_eq(&self.server, &other.server) && self.seat == other.seat && (self.seat.is_some() || self.pane == other.pane)
    }
}

#[derive(Default)]
struct Load {
    count: usize,
    bytes: usize,
}

#[derive(Default)]
pub struct Queue {
    lanes: Vec<Lane>,
    /// All ordinary lanes on this page, including what their runners still hold.
    page: Load,
}

struct Lane {
    way: Way,
    items: VecDeque<Typed>,
    bytes: usize,
    active: Load,
}

impl Queue {
    /// None when full. Some(true) starts the only runner of a new lane.
    pub(super) fn push(&mut self, way: &Way, item: Typed) -> Option<bool> {
        let lane = self.lanes.iter_mut().find(|l| l.way.is(way));
        let size = item.size();
        if way.seat.is_none() {
            if self.page.count >= QUEUE_ITEMS || self.page.bytes + size > QUEUE_BYTES {
                return None;
            }
            self.page.count += 1;
            self.page.bytes += size;
        } else if size > QUEUE_BYTES || lane.as_ref().is_some_and(|l| l.items.len() >= QUEUE_ITEMS || l.bytes + size > QUEUE_BYTES) {
            return None;
        }
        if let Some(lane) = lane {
            lane.bytes += size;
            lane.items.push_back(item);
            return Some(false);
        }
        self.lanes.push(Lane { way: way.clone(), items: VecDeque::from([item]), bytes: size, active: Load::default() });
        Some(true)
    }

    /// Drops a lane with what waits in it (its page closed).
    pub(super) fn leave(&mut self, way: &Way) {
        if let Some(at) = self.lanes.iter().position(|l| l.way.is(way)) {
            let lane = self.lanes.swap_remove(at);
            if way.seat.is_none() {
                self.page.bytes -= lane.bytes + lane.active.bytes;
                self.page.count -= lane.items.len() + lane.active.count;
            }
        }
    }

    /// Takes what waits in a lane whose runner goes on.
    pub(super) fn rest(&mut self, way: &Way) -> Vec<Typed> {
        self.lanes.iter_mut().find(|l| l.way.is(way)).map(|l| { l.bytes = 0; l.items.drain(..).collect() }).unwrap_or_default()
    }

    /// Whether anything typed for the seat of `project` waits, or is on its way.
    pub(crate) fn seats(&self, project: &str) -> bool {
        self.lanes.iter().any(|l| l.way.seat.as_deref() == Some(project))
    }

    /// The first of a lane's items and those of the same pane and page right behind it; none left: the lane ends with its runner.
    pub(super) fn batch(&mut self, way: &Way) -> Option<Vec<Typed>> {
        let at = self.lanes.iter().position(|l| l.way.is(way))?;
        let lane = &mut self.lanes[at];
        // The runner comes back only after handing off (or refusing) the preceding batch.
        self.page.bytes -= lane.active.bytes;
        self.page.count -= lane.active.count;
        let Some((key, page)) = lane.items.front().map(|t| (t.key.clone(), t.page.as_ref().map(|p| p.id))) else {
            self.lanes.swap_remove(at);
            return None;
        };
        let before = lane.bytes;
        let mut out = Vec::new();
        while lane.items.front().is_some_and(|t| t.key == key && t.page.as_ref().map(|p| p.id) == page) {
            let t = lane.items.pop_front().expect("checked");
            lane.bytes -= t.size();
            out.push(t);
        }
        if way.seat.is_none() {
            lane.active = Load { count: out.len(), bytes: before - lane.bytes };
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::item;
    use super::super::{OVERLOAD, PASTE_MAX, PASTE_TOO_LARGE};
    use super::*;

    /// AC-03: a held typing lock must not delay a second pane on the very same server and page.
    #[tokio::test]
    async fn a_held_pane_does_not_hold_another_panes_keys() {
        use crate::page::{trace, Pages};
        use crate::testutil::{self, Tmux};
        use super::super::tests::types;
        use tokio::time::{sleep, timeout, Duration};

        let tm = Tmux::start("typing-panes", (80, 10), "cat").expect("tmux required");
        let a = tm.read(&["display", "-p", "#{pane_id}"]).trim().to_owned();
        let b = tm.read(&["new-window", "-dP", "-F", "#{pane_id}", "cat"]).trim().to_owned();
        let link = crate::tmux::server::Link::Local {
            tmux: "tmux".into(), socket: tm.socket.clone(), conf: "/dev/null".into(),
        };
        let (root, app) = testutil::app_linked("typing-panes", link);
        let server = app.tmux.local.clone();
        server.sync_clients(&["main".into()]).unwrap();
        let (page, _rx) = Pages::default().add(Default::default(), String::new(), trace::Recorder::new(root.join("trace"))).unwrap();
        async fn wait(ready: impl Fn() -> bool) -> Result<(), tokio::time::error::Elapsed> {
            timeout(Duration::from_secs(5), async {
                while !ready() { sleep(Duration::from_millis(20)).await; }
            }).await
        }
        wait(|| server.attached()).await.expect("tmux attached");
        let screen = |pane: &str| tm.read(&["capture-pane", "-p", "-t", pane]).trim().to_owned();
        let held = server.typing(&a).lock_owned().await;
        let waiting = || page.state.lock().queue.lanes.iter().any(|l| l.active.count == 1);
        types(&app, &page, &server, &a, "one");
        wait(waiting).await.expect("the first batch is waiting for its lock");
        types(&app, &page, &server, &b, "free");
        types(&app, &page, &server, &a, "two");
        wait(|| screen(&b) == "free").await.expect("the second pane took its keys while the first was held");
        assert_eq!(screen(&a), "");
        drop(held);
        wait(|| screen(&a) == "onetwo").await.expect("the first pane kept its order");
        wait(|| page.state.lock().queue.lanes.is_empty()).await.unwrap();

        let held = server.typing(&a).lock_owned().await;
        types(&app, &page, &server, &a, "stale");
        wait(waiting).await.unwrap();
        page.close();
        drop(held);
        wait(|| page.state.lock().queue.lanes.is_empty()).await.unwrap();
        assert_eq!(screen(&a), "onetwo", "a closed page drops the keys still waiting for a pane");
        server.disconnect();
        drop(app);
        std::fs::remove_dir_all(root).unwrap();
    }

    fn way(server: &Arc<Server>) -> Way {
        Way { server: server.clone(), pane: "%1".into(), seat: None }
    }

    /// `t`, into its pane's lane.
    fn push(q: &mut Queue, t: Typed) -> Option<bool> {
        q.push(&Way::new(&t, None), t)
    }

    #[test]
    fn queued_typing_keeps_servers_and_replacement_generations_separate() {
        let mut first = item("a", b"");
        first.key = "tmux:local:tm-test:%1".into();
        let mut same = item("b", b"");
        same.key = first.key.clone();
        same.server = first.server.clone();
        let mut remote = item("remote", b"");
        remote.key = "tmux:devbox:default:%1".into();
        let mut replacement = item("replacement", b"");
        replacement.key = first.key.clone();
        let mut mouse = item("", b"mouse");
        mouse.key = remote.key.clone();
        mouse.server = remote.server.clone();
        let (local, host, other) = (first.server.clone(), remote.server.clone(), replacement.server.clone());
        let mut q = Queue::default();
        for t in [first, same, remote, replacement, mouse] {
            assert!(push(&mut q, t).is_some());
        }
        // AC-132: each server's own, in order, whatever waits on another
        assert_eq!(q.batch(&way(&host)).unwrap().len(), 2, "the host's, not stopped by the local items before them");
        assert_eq!(q.batch(&way(&local)).unwrap().len(), 2, "same key in a row: one batch");
        assert_eq!(q.batch(&way(&other)).unwrap().len(), 1, "the same key on another server stays its own");
        assert!(q.batch(&way(&local)).is_none() && q.batch(&way(&host)).is_none() && q.batch(&way(&other)).is_none());
        assert!(q.lanes.is_empty(), "each lane ended with its runner");
    }

    #[test]
    fn a_flood_past_the_bound_is_refused_and_memory_stays_bounded() {
        let mut q = Queue::default();
        let paste = "x".repeat(PASTE_MAX);
        let host = item("", b"").server;
        let on_host = |data: &str| { let mut t = item(data, b""); t.server = host.clone(); t };
        let mut taken = 0;
        for _ in 0..100 {
            taken += usize::from(push(&mut q, on_host(&paste)).is_some());
        }
        assert_eq!(taken, QUEUE_BYTES / PASTE_MAX, "a few pastes wait; the rest are refused");
        assert!(push(&mut q, on_host("a")).is_none(), "full: even a key is refused until tmux takes some");
        assert_eq!(push(&mut q, item("a", b"")), None, "the page's bound holds even across servers");
        assert_eq!(q.batch(&way(&host)).unwrap().len(), taken, "one pane's in a row: handed to tmux");
        let mut other = on_host("a");
        other.pane = "%2".into();
        assert_eq!(push(&mut q, other), None, "an active batch still counts across panes");
        assert_eq!(q.lanes.len(), 1, "a refusal creates no runner");
        assert!(q.batch(&way(&host)).is_none());
        assert_eq!(push(&mut q, on_host("a")), Some(true), "drained: typing goes again");
        // the words say the limits the code holds
        assert!(OVERLOAD.contains(&format!("{} MB", QUEUE_BYTES >> 20)) && PASTE_TOO_LARGE.contains(&format!("{} MB", PASTE_MAX >> 20)));
    }

    #[test]
    fn many_small_items_are_bounded_by_count_and_a_closed_page_drops_them() {
        let mut q = Queue::default();
        let host = item("", b"").server;
        let taken = (0..QUEUE_ITEMS + 5).filter(|_| { let mut t = item("", b"m"); t.server = host.clone(); push(&mut q, t).is_some() }).count();
        assert_eq!(taken, QUEUE_ITEMS);
        assert_eq!(q.batch(&way(&host)).unwrap().len(), taken);
        let mut other = item("", b"m");
        other.pane = "%2".into();
        other.server = host.clone();
        assert_eq!(push(&mut q, other), None);
        q.leave(&way(&host));
        assert_eq!((q.page.count, q.page.bytes), (0, 0));
        assert!(q.lanes.is_empty());
    }

    /// terminum-boss.md AC-325: what waits for a seat's new conversation holds up no other pane's keys, and a page that
    /// closes drops its other lanes alone.
    #[test]
    fn ac325_a_seat_s_keys_have_a_lane_of_their_own() {
        let mut q = Queue::default();
        let server = item("", b"").server;
        let seat = Way { seat: Some("seat".into()), ..way(&server) };
        let of = |data: &str| { let mut t = item(data, b""); t.server = server.clone(); t };
        assert_eq!((q.push(&seat, of("a")), q.push(&way(&server), of("b")), q.push(&seat, of("c"))), (Some(true), Some(true), Some(false)));
        let data = |all: Vec<Typed>| all.into_iter().map(|t| t.data).collect::<String>();
        assert_eq!(q.batch(&way(&server)).map(data).as_deref(), Some("b"));
        q.leave(&way(&server));
        assert_eq!(q.batch(&seat).map(data).as_deref(), Some("ac"));
        q.push(&seat, of("d"));
        assert_eq!((data(q.rest(&seat)).as_str(), q.seats("seat")), ("d", true), "its runner goes on");
        assert!(q.batch(&seat).is_none() && !q.seats("seat"));
    }
}
