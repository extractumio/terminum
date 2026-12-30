// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What was typed and tmux does not have yet, in lanes: a page's for each server, and one for each Boss's seat
//! (terminum-boss.md AC-325), whose keys may wait there for its new conversation, whichever page typed them.

use std::collections::VecDeque;
use std::sync::Arc;

use super::{Typed, QUEUE_BYTES, QUEUE_ITEMS};
use crate::tmux::Server;

/// Which lane: a lane lives while its runner does, so a hung server holds up only its own keys, and its pastes refuse
/// only its own (AC-132).
#[derive(Clone)]
pub(super) struct Way {
    pub(super) server: Arc<Server>,
    /// the project whose Boss's seat it is: what waits for it holds up no other pane, and goes in though its page closed
    pub(super) seat: Option<String>,
}

impl Way {
    fn is(&self, other: &Way) -> bool {
        Arc::ptr_eq(&self.server, &other.server) && self.seat == other.seat
    }
}

/// What waits, by lane.
#[derive(Default)]
pub struct Queue {
    lanes: Vec<Lane>,
}

struct Lane {
    way: Way,
    items: VecDeque<Typed>,
    /// bytes of `items`
    bytes: usize,
}

impl Queue {
    /// Takes `item` unless its lane is full (QUEUE_BYTES, QUEUE_ITEMS): None. Some(true): its lane is new, and needs a runner.
    pub(super) fn push(&mut self, way: &Way, item: Typed) -> Option<bool> {
        let (at, new) = match self.lanes.iter().position(|l| l.way.is(way)) {
            Some(at) => (at, false),
            None => {
                self.lanes.push(Lane { way: way.clone(), items: VecDeque::new(), bytes: 0 });
                (self.lanes.len() - 1, true)
            }
        };
        let lane = &mut self.lanes[at];
        if lane.items.len() >= QUEUE_ITEMS || lane.bytes + item.size() > QUEUE_BYTES {
            return None;                               // a new lane is never full
        }
        lane.bytes += item.size();
        lane.items.push_back(item);
        Some(new)
    }

    /// Drops a lane with what waits in it (its page closed).
    pub(super) fn leave(&mut self, way: &Way) {
        self.lanes.retain(|l| !l.way.is(way));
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
        let Some((key, page)) = lane.items.front().map(|t| (t.key.clone(), t.page.as_ref().map(|p| p.id))) else {
            self.lanes.remove(at);
            return None;
        };
        let mut out = Vec::new();
        while lane.items.front().is_some_and(|t| t.key == key && t.page.as_ref().map(|p| p.id) == page) {
            let t = lane.items.pop_front().expect("checked");
            lane.bytes -= t.size();
            out.push(t);
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::item;
    use super::super::{OVERLOAD, PASTE_MAX, PASTE_TOO_LARGE};
    use super::*;

    fn way(server: &Arc<Server>) -> Way {
        Way { server: server.clone(), seat: None }
    }

    /// `t`, into its server's lane.
    fn push(q: &mut Queue, t: Typed) -> Option<bool> {
        q.push(&way(&t.server.clone()), t)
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
        assert_eq!(push(&mut q, item("a", b"")), Some(true), "AC-132: another server's keys are not; its lane is new");
        assert_eq!(q.batch(&way(&host)).unwrap().len(), taken, "one pane's in a row: handed to tmux");
        assert_eq!(push(&mut q, on_host("a")), Some(false), "drained: typing goes again, its runner still there");
        // the words say the limits the code holds
        assert!(OVERLOAD.contains(&format!("{} MB", QUEUE_BYTES >> 20)) && PASTE_TOO_LARGE.contains(&format!("{} MB", PASTE_MAX >> 20)));
    }

    #[test]
    fn many_small_items_are_bounded_by_count_and_a_closed_page_drops_them() {
        let mut q = Queue::default();
        let host = item("", b"").server;
        let taken = (0..QUEUE_ITEMS + 5).filter(|_| { let mut t = item("", b"m"); t.server = host.clone(); push(&mut q, t).is_some() }).count();
        assert_eq!(taken, QUEUE_ITEMS);
        q.leave(&way(&host));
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
