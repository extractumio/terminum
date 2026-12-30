// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The owner's words that waited for a seat's new conversation, as they go in (terminum-boss.md AC-325): in a private tmux
//! with a stand-in that keeps what it was typed.

use std::process::Command;

use serde_json::json;

use super::tests::{hook, now, rows, says};
use super::*;
use crate::boss::wakes::tests::{billing, NOW};
use crate::idle_exit::tests::Stage;
use crate::page::typing::tests::types;
use crate::page::{Page, Pages};
use crate::tasks::ops::sql;

/// A seat whose stand-in keeps what it was typed and shows it in its box, and a page of the owner's.
struct Late {
    stage: Stage,
    app: Shared,
    page: Arc<Page>,
    told: tokio::sync::mpsc::Receiver<String>,
    pages: Pages,
}

fn page(pages: &Pages) -> (Arc<Page>, tokio::sync::mpsc::Receiver<String>) {
    let recorder = crate::page::trace::Recorder::new(crate::testutil::temp_root().join("trace-not-written"));
    pages.add(Default::default(), String::new(), recorder).unwrap()
}

impl Late {
    async fn new(tag: &str, draft: &str) -> Option<Late> {
        let script = r#"system("stty raw -echo"); $|=1; $t="DRAFT"; $r="\xe2\x94\x80" x 3; open($f, ">>", "{dir}/typed"); while (1) { ($s = $t) =~ s/\r//g; print "\e[2J\e[H$r\r\n\xe2\x9d\xaf $s\r\n$r\r\n"; sysread(STDIN, $b, 4096) or select(undef, undef, undef, 0.1); syswrite($f, $b); $t .= $b }"#;
        let program = format!("perl -e {}", crate::tmux::args::quote(&script.replace("DRAFT", draft)));
        let stage = Stage::with(tag, "claude", (60, 12), &program, |_| true, Duration::from_secs(5)).await?;
        stage.tm.read(&["set-option", "-p", "-t", &stage.pane, MARK, "mark"]);
        let app = billing(tag);
        app.layout.write().clone_from(&stage.app.layout.read());
        app.tasks.with(|tx| tx.execute("UPDATE boss_seats SET pane_key = ?1", [&stage.key]).map(drop).map_err(sql)).unwrap();
        app.boss.took(&[now(&app)], &Default::default());
        let pages = Pages::default();
        let (page, told) = page(&pages);
        Some(Late { stage, app, page, told, pages })
    }

    /// `/clear` was typed into the seat: the owner's keys wait.
    async fn clearing(&self) {
        let seat = now(&self.app);
        self.app.tasks.with(|tx| { kept::asks(tx, &seat, "x", NOW)?; kept::clears(tx, &seat, "x", NOW) }).unwrap();
        keep(&self.app, "b", self.stage.key.clone(), self.stage.server.typing(&self.stage.pane).lock_owned().await, seat.chapter.map(|c| c.id));
    }

    /// The owner types `data` in `page`, and terminumd turns to it.
    async fn types(&self, page: &Arc<Page>, data: &str) {
        types(&self.app, page, &self.stage.server, &self.stage.pane, data);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    /// What the seat was typed, once nothing is on its way.
    async fn typed(&self) -> String {
        for _ in 0..150 {
            if !late::coming(&self.app, "b") { break; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(!late::coming(&self.app, "b"), "nothing holds them any more");
        tokio::time::sleep(Duration::from_millis(150)).await;
        std::fs::read_to_string(self.stage.tm.dir.join("typed")).unwrap_or_default()
    }

    async fn watched(&self, seen: Seen) -> bool {
        watch(&self.app, &now(&self.app), seen, None, false).await.unwrap()
    }
}

const HERE: Seen = Seen::Here { exit: None };
const LOST: &str = "A new chapter was cut short: what you typed around";

#[tokio::test]
async fn ac325_words_that_waited_reach_no_other_program() {
    for (case, draft, no) in [
        ("elsewhere", "", "the Boss's agent is no more in that pane"),
        ("anothers", "", "the Boss's agent is no more in that pane"),
        ("ended", "", "the Boss's agent is no more in that pane"),
        ("restored", "", "the Boss's agent is no more in that pane"),
        ("closed", "", ""),
        ("unsent", "/clear", "/clear stands in the Boss's box"),
    ] {
        let Some(mut l) = Late::new(&format!("late-{case}"), draft).await else { return };
        l.clearing().await;
        l.types(&l.page, "rm it\r").await;
        let pane = l.stage.pane.clone();
        match case {
            "elsewhere" => l.app.tasks.with(|tx| tx.execute("UPDATE boss_seats SET pane_key = 'tmux:local:t:%99'", []).map(drop).map_err(sql)).unwrap(),
            "anothers" => drop(l.stage.tm.read(&["set-option", "-p", "-t", &pane, MARK, "other"])),
            "ended" => drop(l.stage.tm.read(&["set-option", "-p", "-t", &pane, "@terminum-exit", "0"])),
            // its mark on it, but its agent did not start
            "restored" => {
                l.stage.tm.read(&["respawn-pane", "-k", "-t", &pane, "/bin/sh"]);
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            "closed" => drop(l.stage.tm.read(&["kill-pane", "-t", &pane])),
            _ => {}
        }
        let_go(&l.app, "b", Outcome::Refused, "x".into()).await.unwrap();
        assert_eq!(l.typed().await, "", "{case}: they are not sent");
        assert!(says(&l.app).starts_with(LOST), "{case}: the row says it: {}", says(&l.app));
        let told = l.told.try_recv().unwrap_or_default();
        let told: serde_json::Value = serde_json::from_str(&told).unwrap();
        assert!(told["msg"].as_str().unwrap().contains(no) && told["sid"].is_null(), "{case}: so does the page that typed them, whatever it shows by now: {told}");
        assert!(case != "restored" || !l.stage.screen().contains("rm it"), "{}", l.stage.screen());
    }
}

#[tokio::test]
async fn ac325_words_that_waited_go_in_whole_and_in_their_order_from_two_pages() {
    let Some(l) = Late::new("late-order", "").await else { return };
    l.clearing().await;
    let (next, _told) = page(&l.pages);
    l.types(&l.page, "What ").await;
    l.types(&l.page, "of ").await;
    l.page.close();
    l.types(&next, "BILL-40?\r").await;
    let_go(&l.app, "b", Outcome::Done, "x".into()).await.unwrap();
    assert_eq!(l.typed().await, "What of BILL-40?\r");
    assert_eq!(says(&l.app), "", "none was lost");
}

#[tokio::test]
async fn ac325_the_store_knows_that_words_wait_until_they_went() {
    let Some(l) = Late::new("late-crash", "").await else { return };
    let brief = |l: &Late| {
        hook(&l.app, &l.stage.key, "SessionStart", "next", json!({"source": "clear"}));
        let l = (l.app.clone(), l.stage.key.clone());
        async move {
            lives::caught_up(&l.0).await.unwrap();
            let id = now(&l.0).chapter.unwrap().id;
            hook(&l.0, &l.1, "UserPromptSubmit", "next", json!({"prompt": format!("Your brief is brief_{id}. Read it whole with it")}));
            lives::caught_up(&l.0).await.unwrap();
        }
    };
    l.clearing().await;
    // another act of terminumd's has the pane's turn before them
    let lock = l.stage.server.typing(&l.stage.pane);
    let act = tokio::spawn(lock.lock_owned());
    tokio::task::yield_now().await;
    l.types(&l.page, "Pay it\r").await;
    brief(&l).await;
    let act = act.await.unwrap();
    assert!(!l.watched(HERE).await && now(&l.app).begins == Some(Begins::Started), "they are on their way");
    // a terminumd that ends here: the next one says it, and starts nothing over
    let place = (l.stage.server.clone(), l.stage.pane.clone());
    let holds = std::mem::take(&mut *l.app.boss.chapters.holds.lock());
    assert!(watch(&l.app, &now(&l.app), HERE, Some(&place), true).await.unwrap());
    assert!(says(&l.app).starts_with(LOST) && now(&l.app).again.is_none() && !held(&l.app, "b"), "{}", says(&l.app));
    assert_eq!(rows(&l.app)[0].1, "done", "the rotation itself was through");
    // and in one that goes on they go in, then it forgets them
    l.app.tasks.with(|tx| { kept::typed_again(tx, "b")?; tx.execute("UPDATE boss_seats SET begins_at = 1", []).map(drop).map_err(sql) }).unwrap();
    *l.app.boss.chapters.holds.lock() = holds;
    drop(act);
    assert_eq!(l.typed().await, "Pay it\r");
    assert!(l.watched(HERE).await && now(&l.app).begins.is_none() && !held(&l.app, "b"));
    assert_eq!(says(&l.app), "", "nothing was lost");
}

#[tokio::test]
async fn ac325_the_hold_is_that_of_the_pane_the_seat_has() {
    let Some(l) = Late::new("late-moved", "").await else { return };
    l.clearing().await;
    let free = |pane: &str| l.stage.server.typing(pane).try_lock().is_ok();
    assert!(!l.watched(HERE).await && !free(&l.stage.pane));
    // its pane is gone: what waits there waits for nothing, whatever comes next
    assert!(!l.watched(Seen::Gone).await && free(&l.stage.pane));
    // a start in a new pane holds that one's
    starts(&l.app, "b", &l.stage.server, "%77").await;
    assert!(!free("%77") && queued(&l.app, "b"));
    // the hook of the conversation that goes, late: its brief lets go of nothing, before that start or after it
    taken(&l.app, "b", 1);
    begun(&l.app, "b", 1);
    taken(&l.app, "b", 1);
    assert!(queued(&l.app, "b"));
    // started again before the second one had its brief: its prompt's hook, late, is the outgoing one's by now
    starts(&l.app, "b", &l.stage.server, "%77").await;
    taken(&l.app, "b", 2);
    begun(&l.app, "b", 2);
    taken(&l.app, "b", 2);
    assert!(queued(&l.app, "b"));
    taken(&l.app, "b", 3);
    assert!(free("%77") && held(&l.app, "b"));
    starts(&l.app, "b", &l.stage.server, "%77").await;
    // one that stands for a pane the seat has no more, though its agent runs in another, lets go too
    assert!(!l.watched(HERE).await && free("%77"));
    starts(&l.app, "b", &l.stage.server, &l.stage.pane).await;
    starts(&l.app, "b", &l.stage.server, "%77").await;
    assert!(free(&l.stage.pane) && !free("%77"), "the next start's pane, not the last one's");
}

#[tokio::test]
async fn ac325_a_seat_that_is_off_holds_no_pane() {
    let Some(l) = Late::new("late-off", "").await else { return };
    l.clearing().await;
    // turned off, its server restored: no beat saw it in between
    l.app.tasks.with(|tx| tx.execute("UPDATE boss_seats SET state = 'off'", []).map(drop).map_err(sql)).unwrap();
    assert!(!crate::boss::beat(&l.app).await.unwrap(), "nothing is left to look at");
    assert!(l.stage.server.typing(&l.stage.pane).try_lock().is_ok() && !held(&l.app, "b") && now(&l.app).begins.is_none());
    assert_eq!(rows(&l.app)[0].2, "The new conversation has no brief: the Boss is off.");
}

#[tokio::test]
async fn ac325_keys_that_take_long_to_go_in_are_known_until_they_went() {
    let Some(l) = Late::new("late-long", "").await else { return };
    l.clearing().await;
    let act = tokio::spawn(l.stage.server.typing(&l.stage.pane).lock_owned());
    tokio::task::yield_now().await;
    l.types(&l.page, "Pay it").await;
    let_go(&l.app, "b", Outcome::Partly, "x".into()).await.unwrap();
    let act = act.await.unwrap();
    assert_eq!((now(&l.app).begins, rows(&l.app)[0].1.as_str()), (Some(Begins::Started), "partly"), "a terminumd that ends here says it");
    assert!(!l.watched(HERE).await && held(&l.app, "b"));
    drop(act);
    assert_eq!(l.typed().await, "Pay it");
    assert!(l.watched(HERE).await && now(&l.app).begins.is_none() && !held(&l.app, "b"));
}

#[tokio::test]
async fn ac325_nothing_typed_behind_words_that_were_lost_goes_in_without_them() {
    let Some(mut l) = Late::new("late-behind-lost", "").await else { return };
    let (next, mut told) = page(&l.pages);
    l.clearing().await;
    for n in 0..20 {
        types(&l.app, if n % 2 == 0 { &l.page } else { &next }, &l.stage.server, &l.stage.pane, &format!("{n} "));
    }
    l.types(&next, "\r").await;
    l.stage.tm.read(&["set-option", "-p", "-t", &l.stage.pane, MARK, "other"]);
    // the first ones are refused; a moment later the seat is in order
    let (app, sock, pane) = (l.app.clone(), l.stage.tm.socket.clone(), l.stage.pane.clone());
    let mends = std::thread::spawn(move || {
        while !app.boss.chapters.cuts.lock().contains_key("b") { std::thread::yield_now(); }
        let tmux = crate::config::find_program("tmux", "TM_TMUX").unwrap();
        Command::new(tmux).args(["-L", &sock, "set-option", "-p", "-t", &pane, MARK, "mark"]).status().unwrap();
    });
    let_go(&l.app, "b", Outcome::Partly, "x".into()).await.unwrap();
    mends.join().unwrap();
    assert_eq!(l.typed().await, "", "\"nothing\" of \"deploy nothing\" is another order");
    let cut = l.app.boss.chapters.cuts.lock()["b"];
    assert!(says(&l.app).starts_with(LOST) && !l.app.inputs.human_since(&l.stage.key, cut), "and what waited is no word of his since");
    assert!(l.told.try_recv().is_ok() && told.try_recv().is_ok(), "each page that typed some says it");
    assert!(l.told.try_recv().is_err() && told.try_recv().is_err(), "once");
    l.types(&next, "x").await;
    assert_eq!(l.typed().await, "x", "what he types next goes in");
}

#[tokio::test]
async fn ac03_a_key_that_waited_goes_to_no_tmux_server_started_since() {
    let Some(mut l) = Late::new("late-replaced", "").await else { return };
    l.app.boss.took(&[], &Default::default());                                   // a pane like any other
    let turn = l.stage.server.typing(&l.stage.pane).lock_owned().await;
    l.types(&l.page, "rm it\r").await;
    // another server has the socket, and in it a shell in a pane of the same ID
    for args in [&["kill-server"][..], &["new-session", "-d", "-s", "main", "/bin/sh"], &["new-window", "-d", "/bin/sh"]] {
        l.stage.tm.read(args);
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(l.stage.tm.read(&["list-panes", "-a", "-F", "#{pane_id}"]).contains(&l.stage.pane));
    l.stage.server.disconnect();
    l.stage.server.sync_clients(&["main".to_string()]).unwrap();
    for _ in 0..150 {
        if l.stage.server.attached() { break; }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(l.stage.server.client(&l.stage.pane).is_some());
    drop(turn);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!l.stage.screen().contains("rm it"), "{}", l.stage.screen());
    let told = l.told.recv().await.unwrap();
    assert!(told.contains("tmux did not take the keys"), "{told}");
}

#[tokio::test]
async fn ac325_a_compacted_chapter_is_asked_for_its_note_between_two_turns_and_in_none() {
    let Some(l) = Late::new("late-compacted", "").await else { return };
    let hooked = |event: &str, more: serde_json::Value| {
        let mut ev = json!({"agent": "claude", "session": "boss", "event": event});
        ev.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        l.app.hooks.apply(&l.stage.key, &ev, Instant::now());
    };
    let compacts = || hooked("SessionStart", json!({"source": "compact"}));
    l.app.tasks.with(|tx| tx.execute("UPDATE boss_chapters SET compacted = 1", []).map(drop).map_err(sql)).unwrap();
    hooked("UserPromptSubmit", json!({"turn": "p1"}));
    compacts();
    let seat = now(&l.app);
    assert_eq!(step(&l.app, &seat, &l.stage.server, &l.stage.pane).await.unwrap(), None, "that turn goes on");
    assert_eq!(typing_into(&l, "Look.", Keys::Come).await.unwrap_err(), "its agent compacted its conversation, and its turn goes on");
    hooked("Stop", json!({"turn": "p1"}));
    compacts();
    // this small stand-in shows too little of the request for its Enter: its row of the journal is enough
    let (app, server, pane) = (l.app.clone(), l.stage.server.clone(), l.stage.pane.clone());
    let steps = tokio::spawn(async move { step(&app, &seat, &server, &pane).await });
    while rows(&l.app).is_empty() && !steps.is_finished() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    l.stage.tm.read(&["set-option", "-p", "-t", &l.stage.pane, "@terminum-exit", "0"]);
    assert_eq!(steps.await.unwrap().unwrap(), Some(true));
    assert_eq!(rows(&l.app)[0].0, "its agent compacted the conversation");
}

/// Types `text` into the seat as the gate does, `keys` said of the owner's.
async fn typing_into(l: &Late, text: &str, keys: Keys) -> Result<String, String> {
    match type_into_seat(&l.app, &l.stage.server, &l.stage.pane, (MARK, "mark"), text, "boss.note", keys, async { Ok(()) }).await {
        Ok(()) => Ok(l.typed().await),
        Err(miss) => Err(miss.why),
    }
}

#[tokio::test]
async fn ac325_a_key_from_a_page_goes_in_behind_the_words_that_go_already() {
    let Some(l) = Late::new("late-behind", "").await else { return };
    // it comes once they stand in the box: with no Enter it would go in right behind them there
    let (app, key, typed) = (l.app.clone(), l.stage.key.clone(), l.stage.tm.dir.join("typed"));
    let presses = tokio::spawn(async move {
        while std::fs::metadata(&typed).map_or(0, |m| m.len()) == 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        app.inputs.human(&key);
        std::fs::read_to_string(&typed).unwrap()
    });
    assert_eq!(typing_into(&l, "Look.", Keys::Come).await.as_deref(), Ok("Look.\r"));
    assert_eq!(presses.await.unwrap(), "Look.", "before the Enter");
}

#[tokio::test]
async fn ac325_a_key_that_came_before_clear_keeps_it_from_going() {
    let Some(l) = Late::new("late-before", "").await else { return };
    let asked = Instant::now();
    // his page sends it while tmux is asked for his keys at a terminal of his own
    let (theirs, ()) = tokio::join!(human_since(&l.app, &l.stage.server, &l.stage.pane, asked), async { l.app.inputs.human(&l.stage.key) });
    assert!(theirs);
    assert_eq!(typing_into(&l, CLEAR, Keys::Held(Some(asked))).await.unwrap_err(), "the owner typed there");
    assert_eq!(l.typed().await, "");
    assert_eq!(typing_into(&l, "Brief", Keys::Held(None)).await.as_deref(), Ok("Brief\r"), "every key waits for a brief's prompt");
}
