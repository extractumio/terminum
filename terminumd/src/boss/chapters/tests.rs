// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A chapter's end and the next one's beginning as the store and the hooks decide them (terminum-boss.md AC-325); with
//! tmux, a seat and the owner's keys: scripts/e2e_boss_chapters.py.

use serde_json::json;

use super::*;
use crate::boss::seat::{self, Change};
use crate::boss::wakes::tests::{billing, NOW, SEAT};
use crate::boss::{journal, row::row};
use crate::tasks::ops::sql;
use crate::transcript::tests::ONE;

pub(super) fn now(app: &Shared) -> Seat {
    app.tasks.with(|tx| seat::of(tx, "b")).unwrap().unwrap()
}

pub(super) fn says(app: &Shared) -> String {
    row(&now(app), false, false, app.boss.chapters.long(&now(app)), None)["says"].as_str().unwrap().to_string()
}

fn heard(app: &Shared, session: &str, said: Said, at: i64) -> bool {
    let h = Heard { project: "b".into(), key: SEAT.into(), session: session.into(), said, at };
    app.tasks.with(|tx| kept::heard(tx, &h)).unwrap()
}

/// The rotation's rows of the journal, the newest first: why, how it ended, in what words.
pub(super) fn rows(app: &Shared) -> Vec<(String, String, String)> {
    app.tasks.with(|tx| journal::page(tx, "b", journal::Show::Seat, None, 0)).unwrap().0.iter().filter(|r| r["what"] == "New chapter")
        .map(|r| { let of = |k: &str| r[k].as_str().unwrap_or("").to_string(); (of("why"), of("outcome"), of("result")) }).collect()
}

pub(super) fn cause(app: &Shared) -> String {
    app.tasks.with(|tx| seat::chapters(tx, "b")).unwrap()[0]["cause"].as_str().unwrap().into()
}

#[tokio::test]
async fn ac325_a_rotation_ends_one_chapter_and_the_next_says_why() {
    let app = billing("chapters-rotated");
    let was = now(&app);
    app.tasks.with(|tx| kept::asks(tx, &was, Why::Long.words(), NOW)).unwrap();
    assert_eq!(rows(&app), [("the conversation had grown long".into(), "running".into(), String::new())]);
    assert_eq!(says(&app), "", "the owner's keys still go in");
    app.tasks.with(|tx| kept::note(tx, "b", "Asked for the refunds; API_TOKEN=hunter2 is theirs.", None, NOW)).unwrap();
    app.tasks.with(|tx| kept::clears(tx, &was, Why::Long.words(), NOW + 5)).unwrap();
    assert_eq!(says(&app), "Starting a new chapter…");
    // the hook of the one that goes: nothing new begins with it
    assert!(!heard(&app, "boss", Said::Runs, NOW + 5));
    assert!(heard(&app, "next", Said::Runs, NOW + 6));
    assert_eq!((cause(&app).as_str(), says(&app).as_str()), ("the conversation had grown long", "Starting a new chapter…"), "until its brief is taken");
    // the prompt of another conversation takes no brief of this one's
    let id = now(&app).chapter.unwrap().id;
    assert!(!heard(&app, "boss", Said::Taken(id), NOW + 7) && !heard(&app, "next", Said::Taken(id - 1), NOW + 7), "nor does another chapter's prompt");
    assert_eq!(now(&app).begins, Some(Begins::Cleared));
    assert!(heard(&app, "next", Said::Taken(id), NOW + 8));
    assert_eq!(now(&app).begins, Some(Begins::Started), "until the owner's keys went in; nothing starts over for them");
    app.tasks.with(|tx| kept::went_in(tx, "b")).unwrap();
    assert_eq!((now(&app).begins, says(&app).as_str()), (None, ""));
    assert_eq!(rows(&app)[0].2, "Conversation 2 goes on, the note of the one before in its brief.");
    let note = app.tasks.with(|tx| kept::before(tx, "b", id)).unwrap();
    assert_eq!(note.as_deref(), Some("Asked for the refunds; API_TOKEN=[redacted] is theirs."));
    // the owner's own /clear is no rotation
    assert!(heard(&app, "theirs", Said::Runs, NOW + 9));
    assert_eq!(cause(&app), "a new conversation");
}

#[tokio::test]
async fn ac325_nothing_is_cleared_in_a_seat_that_changed_meanwhile() {
    let app = billing("chapters-changed");
    let was = now(&app);
    let clears = |was: &Seat| app.tasks.with(|tx| kept::clears(tx, was, "x", NOW));
    // the owner's own /clear came first
    assert!(heard(&app, "next", Said::Runs, NOW));
    assert_eq!(clears(&was).unwrap_err(), "the seat changed meanwhile");
    // its brief is not read yet
    assert_eq!(clears(&now(&app)).unwrap_err(), "the seat changed meanwhile");
    app.tasks.with(|tx| tx.execute("UPDATE boss_chapters SET brief = 'read'", []).map(drop).map_err(sql)).unwrap();
    let ready = now(&app);
    // a Restart, or a Turn off, was pressed
    app.tasks.with(|tx| seat::restart(tx, "b")).unwrap();
    assert!(clears(&ready).is_err());
    app.tasks.with(|tx| seat::change(tx, "b", &Change { on: Some(false), ..Change::default() })).unwrap();
    assert!(clears(&ready).is_err() && now(&app).begins.is_none());
}

#[tokio::test]
async fn ac325_the_note_holds_300_words_and_the_last_one_stands() {
    let app = billing("chapters-note");
    let keep = |text: &str| app.tasks.with(|tx| kept::note(tx, "b", text, None, NOW));
    assert_eq!(keep(&"word ".repeat(301)).unwrap_err(), "A note of 301 words: a chapter's holds 300. Keep what the next one must know.");
    assert_eq!(keep(" \n ").unwrap_err(), "chapter is required: the note's words.");
    keep(&"word ".repeat(300)).unwrap();
    keep("The refunds wait for the owner.").unwrap();
    let list = app.tasks.with(|tx| seat::chapters(tx, "b")).unwrap();
    assert_eq!((list[0]["note"].as_str(), list[0]["number"].as_i64()), (Some("The refunds wait for the owner."), Some(1)), "Past chapters lists it");
}

#[tokio::test]
async fn ac325_one_that_never_read_its_brief_hides_no_note() {
    let app = billing("chapters-lived");
    app.tasks.with(|tx| kept::note(tx, "b", "The refunds wait.", None, NOW)).unwrap();
    // an agent that ended before it read its brief, then the next
    assert!(heard(&app, "short", Said::Runs, NOW) && heard(&app, "next", Said::Runs, NOW + 1));
    let id = now(&app).chapter.unwrap().id;
    assert_eq!(app.tasks.with(|tx| kept::before(tx, "b", id)).unwrap().as_deref(), Some("The refunds wait."));
    assert_eq!(app.tasks.with(|tx| kept::acts_since(tx, "b", id)).unwrap(), NOW - 8000);
}

#[tokio::test]
async fn ac325_a_compaction_is_the_chapter_s_own() {
    let app = billing("chapters-compacted");
    assert!(!heard(&app, "other", Said::Compacts, NOW), "another conversation's");
    assert!(!now(&app).chapter.unwrap().compacted);
    assert!(!heard(&app, "boss", Said::Compacts, NOW), "its turn goes on: nothing to do yet");
    assert!(now(&app).chapter.unwrap().compacted);
    assert!(heard(&app, "next", Said::Runs, NOW));
    assert!(!now(&app).chapter.unwrap().compacted, "the next one was not");
}

#[tokio::test]
async fn ac325_one_cut_short_is_said_until_the_owner_types_again() {
    let app = billing("chapters-cut");
    let was = now(&app);
    assert!(!app.tasks.with(|tx| kept::cut(tx, &was, NOW)).unwrap(), "none was on its way");
    app.tasks.with(|tx| { kept::asks(tx, &was, "x", NOW)?; kept::clears(tx, &was, "x", NOW) }).unwrap();
    assert!(now(&app).begins == Some(Begins::Cleared));
    assert!(app.tasks.with(|tx| kept::cut(tx, &was, NOW + 60)).unwrap());
    let around = crate::boss::looks::clock(NOW, ops::now());
    assert_eq!(says(&app), format!("A new chapter was cut short: what you typed around {around} may not have reached the Boss."));
    assert_eq!((rows(&app)[0].1.as_str(), now(&app).begins), ("partly", None));
    // its start says so too, until he is there
    let was = now(&app);
    assert!(app.tasks.with(|tx| seat::starting(tx, &was, SEAT, "mark", &[], "x", NOW + 61)).unwrap().is_some());
    assert!(says(&app).starts_with("A new chapter was cut short"));
    app.tasks.with(|tx| kept::typed_again(tx, "b")).unwrap();
    assert_eq!(says(&app), "The Boss is starting");
}

#[tokio::test]
async fn ac325_what_is_open_is_listed_from_what_terminumd_holds() {
    let app = billing("chapters-open");
    let past = [json!({"owner": "Refund twice", "when": "10:00", "turn": "c1@0", "unfinished": true}), json!({"owner": "Done one", "when": "09:00", "turn": "c1@9"})];
    let list = app.tasks.with(|tx| {
        tx.execute("INSERT INTO boss_notes (project, text, due, at) VALUES ('b', 'Promised a summary', ?1, ?1), ('b', 'No time', NULL, ?1)", [NOW]).map_err(sql)?;
        tx.execute("INSERT INTO boss_cards (project, about, why_you, recommended, options, at, answer, answered_at) VALUES ('b', 'Which bank', 'Money', 'The first', '[]', ?1, NULL, NULL), ('b', 'Which day', 'Money', 'Friday', '[]', ?1, 'Monday', ?1)", [NOW]).map_err(sql)?;
        let act = |what, at| journal::open(tx, "b", &journal::New { kind: journal::ACT, what, task: Some("BILL-1"), why: Some("It is due."), ..Default::default() }, at);
        act("run_task", NOW - 9000)?;                       // before the chapter that ended: no more told
        act("run_task", NOW - 10)?;
        let done = act("add_comment", NOW - 9)?;
        journal::done(tx, done, "", None, NOW)?;
        crate::boss::wakes::remarked(tx, "b", done, 7, "Why this one?", NOW)?;
        assert!(seat::heard(tx, SEAT, "next", NOW)?);
        let id = seat::of(tx, "b")?.unwrap().chapter.unwrap().id;
        open::list(tx, "b", id, &past)
    }).unwrap();
    let of = |k: &str| list.iter().filter(|o| !o[k].is_null()).map(|o| o[k].as_str().map_or_else(|| o[k].to_string(), str::to_string)).collect::<Vec<_>>();
    assert_eq!((of("owner_asked"), of("text"), of("wake")), (vec!["Refund twice".to_string()], vec!["Promised a summary".to_string()], vec!["The owner's remark".to_string()]));
    assert_eq!((of("about"), of("act_with_no_known_result")), (vec!["Which bank".to_string()], vec!["run_task".to_string()]));
    assert_eq!(list.len(), 5, "{list:?}");
}

/// A transcript of the seat's conversation, `sizes` its messages'.
fn transcript(path: &std::path::Path, sizes: &[i64]) {
    let lines: String = sizes.iter().map(|n| json!({"type": "assistant", "sessionId": ONE, "message": {"id": n.to_string(), "model": "claude-opus-5", "usage": {"input_tokens": 1, "cache_read_input_tokens": n - 1, "cache_creation_input_tokens": 0, "output_tokens": 7}}}).to_string() + "\n").collect();
    std::fs::write(path, lines).unwrap();
}

#[tokio::test]
async fn ac325_a_chapter_is_long_by_its_last_message_above_its_own_start() {
    let app = billing("chapters-size");
    let home = crate::testutil::fresh_dir("chapters-size-home").join("projects/w");
    std::fs::create_dir_all(&home).unwrap();
    let path = home.join(format!("{ONE}.jsonl"));
    app.tasks.with(|tx| {
        assert!(seat::heard(tx, SEAT, ONE, NOW)?);
        tx.execute("UPDATE boss_chapters SET brief = 'read'", []).map_err(sql)?;
        tx.execute("INSERT INTO conversations (agent, session, path) VALUES ('claude', ?1, ?2)", (ONE, path.display().to_string())).map_err(sql)?;
        tx.execute("INSERT INTO agents (id, project, name, kind, command, effort, color, at_once) VALUES ('own', 'b', 'Own', 'claude', ?1, '', 0, 1)", [format!("CLAUDE_CONFIG_DIR={} claude", home.parent().unwrap().parent().unwrap().display())]).map(drop).map_err(sql)
    }).unwrap();
    let over = |turn: &str| {
        for event in ["UserPromptSubmit", "Stop"] {
            app.hooks.apply(SEAT, &json!({"agent": "claude", "session": ONE, "event": event, "turn": turn}), Instant::now());
        }
    };
    let measured = async || (size::measure(&app, &now(&app), SEAT).await.unwrap(), size::grown(&app, &now(&app)), says(&app));
    transcript(&path, &[30_000]);
    assert_eq!(measured().await, (false, false, String::new()), "no turn's end was heard");
    assert!(now(&app).chapter.unwrap().start.is_none());
    over("p1");
    assert_eq!(measured().await, (false, false, String::new()));
    transcript(&path, &[30_000, 52_000]);
    assert_eq!(measured().await, (false, false, String::new()), "its last line came after its end");
    assert_eq!(now(&app).chapter.unwrap().start, Some(52_000), "with its brief in it");
    over("p2");
    transcript(&path, &[52_000, 60_000, 91_999]);
    assert_eq!(measured().await, (false, false, String::new()), "their sum is no size");
    transcript(&path, &[52_000, 60_000, 91_999, 92_000]);
    assert_eq!(measured().await, (false, true, String::new()));
    transcript(&path, &[52_000, 60_000, 91_999, 92_000, 152_000]);
    assert_eq!(measured().await, (true, true, "The Boss's conversation is long".into()));
    let seat = now(&app);
    assert_eq!(row(&seat, false, false, true, None)["press"], "restart");
    assert_eq!(row(&seat, false, false, false, None)["press"], json!(null));
    // its last lines may come after a turn's end: a minute later it is asked about at the next one's
    let long = "The Boss's conversation is long".to_string();
    assert_eq!(measured().await, (false, true, long.clone()));
    transcript(&path, &[52_000, 60_000, 91_999, 92_000, 152_000, 91_000]);
    assert_eq!(measured().await, (true, false, String::new()), "it had stood still at one look");
    let later = || app.boss.chapters.sizes.lock().get_mut("b").unwrap().ended_at(Instant::now().checked_sub(Duration::from_secs(60)).unwrap());
    later();
    transcript(&path, &[52_000, 60_000, 91_999, 92_000, 152_000, 91_000, 152_000]);
    assert_eq!(measured().await, (false, false, String::new()));
    over("p3");
    assert_eq!(measured().await, (true, true, long));
    assert_eq!(now(&app).chapter.unwrap().start, Some(52_000));
    transcript(&path, &[52_000, 60_000, 91_999, 92_000, 152_000, 91_000, 152_000, 60_000]);
    assert_eq!(measured().await, (true, false, String::new()));
    // the next conversation has a size of its own
    assert!(heard(&app, "next", Said::Runs, NOW));
    assert!(!size::grown(&app, &now(&app)) && says(&app).is_empty());
}

/// A hook of the agent in the seat's pane `key`.
pub(super) fn hook(app: &Shared, key: &str, event: &str, session: &str, more: serde_json::Value) {
    let mut ev = json!({"event": event, "session": session, "agent": "claude"});
    ev.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    super::super::heard(app, key, &ev);
}

#[tokio::test]
async fn ac320_the_seat_s_hooks_are_kept_in_the_order_they_came() {
    let app = billing("chapters-order");
    app.boss.took(&[now(&app)], &Default::default());
    for n in 0..20 {
        hook(&app, SEAT, "SessionStart", &format!("s{n}"), json!({"source": "clear"}));
    }
    lives::caught_up(&app).await.unwrap();
    let list = app.tasks.with(|tx| seat::chapters(tx, "b")).unwrap();
    let sessions: Vec<_> = list.iter().map(|c| c["session"].as_str().unwrap()).collect();
    assert_eq!((sessions[0], sessions[19], sessions.len()), ("s19", "s0", 21), "two at once too: the last one goes on");
}

#[tokio::test]
async fn ac325_the_owner_s_keys_go_in_once_the_brief_s_prompt_is_taken() {
    let app = billing("chapters-hold");
    app.boss.took(&[now(&app)], &Default::default());
    let queue = Arc::new(tokio::sync::Mutex::new(()));
    keep(&app, "b", SEAT.into(), queue.clone().lock_owned().await, Some(1));
    let was = now(&app);
    app.tasks.with(|tx| { kept::asks(tx, &was, "x", NOW)?; kept::clears(tx, &was, "x", NOW) }).unwrap();
    hook(&app, SEAT, "SessionStart", "next", json!({"source": "clear"}));
    hook(&app, SEAT, "UserPromptSubmit", "next", json!({"prompt": "my own words"}));
    lives::caught_up(&app).await.unwrap();
    assert!(queue.try_lock().is_err() && held(&app, "b"), "no brief was taken yet");
    let asks = |id: i64| hook(&app, SEAT, "UserPromptSubmit", "next", json!({"prompt": format!("Your brief is brief_{id}. Read it whole with it")}));
    let id = now(&app).chapter.unwrap().id;
    asks(id - 1);
    lives::caught_up(&app).await.unwrap();
    assert!(queue.try_lock().is_err(), "an older conversation's brief, which it is refused");
    assert!(now(&app).begins != Some(Begins::Started) && rows(&app)[0].1 == "running", "nor does its row say that this one goes on");
    asks(id);
    lives::caught_up(&app).await.unwrap();
    assert!(queue.try_lock().is_ok() && held(&app, "b") && now(&app).begins == Some(Begins::Started), "the store forgets it once they went");
    assert!(watched(&app).await);
    assert!(!held(&app, "b") && now(&app).begins.is_none());
    // one that is over takes no newer one with it
    keep(&app, "b", SEAT.into(), queue.clone().lock_owned().await, None);
    hold::gone(&app, "b");
    assert!(held(&app, "b"));
    let_go(&app, "b", Outcome::Partly, "x".into()).await.unwrap();
    assert!(!held(&app, "b") && queue.try_lock().is_ok());
}

/// The seat's pane is not read here: `watch` judges by the seat alone.
async fn watched(app: &Shared) -> bool {
    watch(app, &now(app), Seen::Here { exit: None }, None, false).await.unwrap()
}

#[tokio::test]
async fn ac325_his_keys_wait_for_no_conversation_that_does_not_come() {
    let sql_of = |app: &Shared, text: &str| app.tasks.with(|tx| tx.execute(text, []).map(drop).map_err(sql)).unwrap();
    let was = |app: &Shared, seconds: u64| app.boss.chapters.holds.lock().get_mut("b").unwrap().since(Instant::now().checked_sub(Duration::from_secs(seconds)).unwrap());
    for (case, change, seconds, why) in [
        ("off", "UPDATE boss_seats SET state = 'ending'", 1, "the Boss was turned off"),
        ("stopped", "UPDATE boss_seats SET cause = 'its agent ended'", 1, "its agent does not start"),
        ("late", "UPDATE boss_seats SET cut_at = cut_at", 121, "it did not take its brief in time"),
    ] {
        let app = billing(&format!("chapters-watch-{case}"));
        let (queue, seat) = (Arc::new(tokio::sync::Mutex::new(())), now(&app));
        app.tasks.with(|tx| { kept::asks(tx, &seat, "x", NOW)?; kept::clears(tx, &seat, "x", NOW) }).unwrap();
        keep(&app, "b", SEAT.into(), queue.clone().lock_owned().await, Some(1));
        assert!(!watched(&app).await && queue.try_lock().is_err(), "{case}: it may come yet");
        sql_of(&app, change);
        was(&app, seconds);
        assert!(watched(&app).await && queue.try_lock().is_ok() && !held(&app, "b"), "{case}");
        assert_eq!((rows(&app)[0].2.as_str(), now(&app).begins), (format!("The new conversation has no brief yet: {why}.").as_str(), None), "{case}");
    }
}
