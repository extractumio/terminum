// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Whose a turn of the seat's is (terminum-boss.md AC-333), by a clock the test moves; with tmux, a page and a seat:
//! scripts/e2e_boss_turn.py.

use serde_json::json;

use super::*;
use crate::boss::looks::WORDS;
use crate::boss::wakes::tests::{billing, SEAT};
use crate::dispatcher::{type_into_seat, Keys};
use crate::idle_exit::tests::Stage;
use crate::page::typing::tests::types;
use crate::page::{trace::Recorder, Page, Pages};
use crate::tasks::store::DISPATCHER;

/// The seat's turns, idle, its last turn "t0"; and the moment of the test, long after the machine's start.
fn idle() -> (Turns, Instant) {
    let (turns, now) = (Turns::default(), Instant::now() + Duration::from_secs(3600));
    turns.heard(SEAT, &json!({"event": "SessionStart", "source": "startup"}), HUMAN, now);
    prompted(&turns, "t0", DISPATCHER, now);
    ended(&turns, "t0", now);
    (turns, now)
}

fn prompted(turns: &Turns, turn: &str, sender: &str, now: Instant) -> Option<Judge> {
    turns.heard(SEAT, &json!({"event": "UserPromptSubmit", "turn": turn, "prompt": "x"}), sender, now)
}

fn ended(turns: &Turns, turn: &str, now: Instant) {
    assert!(turns.heard(SEAT, &json!({"event": "Stop", "turn": turn}), HUMAN, now).is_none());
}

/// Whose the turn that runs is, `judge` told that no key came by hand.
async fn whose(turns: &Turns, judge: Option<Judge>) -> Whose {
    if let Some(judge) = judge {
        judge.says(Some(false)).await;
    }
    turns.now(SEAT).whose().await
}

const S: Duration = Duration::from_secs(1);

#[tokio::test]
async fn ac333_a_page_s_enter_makes_the_next_prompt_s_turn_the_owner_s_until_it_ends() {
    let (turns, now) = idle();
    assert_eq!(whose(&turns, None).await, Whose::Terminumd, "no turn runs");
    turns.entered(SEAT, now);
    assert_eq!(whose(&turns, None).await, Whose::Terminumd, "the Enter alone is no turn");
    let judge = prompted(&turns, "t1", HUMAN, now + S).expect("asked of tmux");
    assert_eq!(judge.since, now, "keys by hand since the Enter");
    assert_eq!(whose(&turns, Some(judge)).await, Whose::Owner);
    ended(&turns, "t0", now + S * 2);
    assert_eq!(whose(&turns, None).await, Whose::Owner, "an older turn's end that comes late is not this one's");
    ended(&turns, "t1", now + S * 3);
    assert_eq!(whose(&turns, None).await, Whose::Terminumd, "it ends with the turn");
    // taken once
    let judge = prompted(&turns, "t2", HUMAN, now + S * 4);
    assert!(judge.is_none());
    assert_eq!(whose(&turns, judge).await, Whose::Outside, "no other Enter, no other turn");
    // every end that a hook says
    for (n, event) in ["StopFailure", "Interrupt", "SessionEnd"].into_iter().enumerate() {
        let turn = format!("e{n}");
        turns.entered(SEAT, now);
        assert_eq!(whose(&turns, prompted(&turns, &turn, HUMAN, now)).await, Whose::Owner);
        turns.heard(SEAT, &json!({"event": event, "turn": turn}), HUMAN, now);
        assert_eq!(whose(&turns, None).await, Whose::Terminumd, "{event}");
    }
}

#[tokio::test]
async fn ac333_a_prompt_of_terminumd_s_or_the_agent_s_own_neither_is_the_owner_s_nor_takes_his_mark() {
    let (turns, now) = idle();
    // the page's Enter waited behind terminumd's words: both hooks come after both Enters
    turns.entered(SEAT, now);
    assert_eq!(whose(&turns, prompted(&turns, "t1", DISPATCHER, now)).await, Whose::Terminumd);
    ended(&turns, "t1", now + S * 600);
    let own = turns.heard(SEAT, &json!({"event": "UserPromptSubmit", "turn": "t2", "own": true}), HUMAN, now + S * 601);
    assert_eq!(whose(&turns, own).await, Whose::Terminumd, "a background task's end, another session's message");
    ended(&turns, "t2", now + S * 602);
    // ten seconds, counted from the end of the turn that ran
    assert_eq!(whose(&turns, prompted(&turns, "t3", HUMAN, now + S * 612)).await, Whose::Owner);
    for sender in [crate::inputs::BOSS, crate::inputs::MANAGER] {
        ended(&turns, "t3", now);
        turns.entered(SEAT, now);
        assert_eq!(whose(&turns, prompted(&turns, sender, sender, now)).await, Whose::Terminumd, "{sender}");
    }
}

#[tokio::test]
async fn ac333_an_enter_that_submitted_nothing_is_dropped_after_ten_seconds() {
    let (turns, now) = idle();
    turns.entered(SEAT, now);
    assert_eq!(whose(&turns, prompted(&turns, "t1", HUMAN, now + S * 11)).await, Whose::Outside);
    ended(&turns, "t1", now + S * 12);
    // pressed while terminumd's turn runs: counted from its end
    prompted(&turns, "t2", DISPATCHER, now + S * 13);
    turns.entered(SEAT, now + S * 14);
    ended(&turns, "t2", now + S * 300);
    assert_eq!(whose(&turns, prompted(&turns, "t3", HUMAN, now + S * 311)).await, Whose::Outside);
    // one that had passed before a turn began does not come back with its end
    ended(&turns, "t3", now + S * 312);
    turns.entered(SEAT, now + S * 313);
    prompted(&turns, "t4", DISPATCHER, now + S * 330);
    ended(&turns, "t4", now + S * 331);
    assert_eq!(whose(&turns, prompted(&turns, "t5", HUMAN, now + S * 332)).await, Whose::Outside);
}

#[tokio::test]
async fn ac333_a_key_by_hand_another_enter_or_no_answer_of_tmux_s_drops_it() {
    for (by_hand, is) in [(Some(true), Whose::Outside), (None, Whose::Terminumd)] {
        let (turns, now) = idle();
        turns.entered(SEAT, now);
        prompted(&turns, "t1", HUMAN, now).unwrap().says(by_hand).await;
        assert_eq!(whose(&turns, None).await, is, "{by_hand:?}");
    }
    let (turns, now) = idle();
    turns.entered(SEAT, now);
    drop(prompted(&turns, "t1", HUMAN, now));
    assert_eq!(whose(&turns, None).await, Whose::Terminumd, "never answered");
    // another Enter of a page's takes the first one's place; terminumd's own, or one that did not go, ends it
    let (turns, now) = idle();
    turns.entered(SEAT, now);
    turns.entered(SEAT, now + S * 5);
    let judge = prompted(&turns, "t1", HUMAN, now + S * 12).expect("the second lives");
    assert_eq!(judge.since, now + S * 5);
    ended(&turns, "t1", now + S * 13);
    turns.entered(SEAT, now + S * 14);
    turns.drops(SEAT);
    assert_eq!(whose(&turns, prompted(&turns, "t2", HUMAN, now + S * 14)).await, Whose::Outside);
}

#[tokio::test]
async fn ac333_a_new_conversation_drops_it_and_a_compaction_does_not() {
    for (event, source, is) in [("SessionStart", "startup", Whose::Outside), ("SessionStart", "resume", Whose::Outside), ("SessionStart", "clear", Whose::Outside), ("SessionEnd", "", Whose::Outside), ("SessionStart", "compact", Whose::Owner)] {
        let (turns, now) = idle();
        turns.entered(SEAT, now);
        turns.heard(SEAT, &json!({"event": event, "source": source}), HUMAN, now);
        assert_eq!(whose(&turns, prompted(&turns, "t1", HUMAN, now)).await, is, "{event} {source}");
        turns.heard(SEAT, &json!({"event": event, "source": source}), HUMAN, now);
        assert_eq!(whose(&turns, None).await, if source == "compact" { Whose::Owner } else { Whose::Terminumd }, "{event} {source} within the turn");
    }
}

#[tokio::test]
async fn ac333_words_that_join_a_turn_never_make_it_the_owner_s() {
    let (turns, now) = idle();
    prompted(&turns, "t1", DISPATCHER, now);
    turns.entered(SEAT, now);
    assert_eq!(whose(&turns, prompted(&turns, "t1", HUMAN, now)).await, Whose::Terminumd, "the owner's, in terminumd's");
    // they took the mark: nothing is left for a later prompt
    ended(&turns, "t1", now + S);
    assert_eq!(whose(&turns, prompted(&turns, "t2", HUMAN, now + S * 2)).await, Whose::Outside);
    // the turn that ended last, named again
    ended(&turns, "t2", now + S * 3);
    turns.entered(SEAT, now + S * 3);
    assert_eq!(whose(&turns, prompted(&turns, "t2", HUMAN, now + S * 3)).await, Whose::Terminumd);
}

#[tokio::test]
async fn ac333_an_owner_s_turn_stays_his_while_only_his_page_s_words_join_it() {
    let begun = || async {
        let (turns, now) = idle();
        turns.entered(SEAT, now);
        assert_eq!(whose(&turns, prompted(&turns, "t1", HUMAN, now)).await, Whose::Owner);
        (turns, now)
    };
    // two Enters pressed before the first one's hook: the second's prompt finds no mark
    let (turns, now) = begun().await;
    let judge = prompted(&turns, "t1", HUMAN, now + S * 60).unwrap();
    assert_eq!(judge.since, now, "keys by hand since the turn's own Enter");
    assert_eq!(whose(&turns, Some(judge)).await, Whose::Owner);
    prompted(&turns, "t1", HUMAN, now + S * 61).unwrap().says(Some(true)).await;
    assert_eq!(whose(&turns, None).await, Whose::Outside, "words from a terminal attached by hand");
    assert_eq!(whose(&turns, prompted(&turns, "t1", HUMAN, now + S * 62)).await, Whose::Outside, "and the page's do not bring it back");
    for (sender, own) in [(DISPATCHER, false), (HUMAN, true)] {
        let (turns, now) = begun().await;
        assert!(turns.heard(SEAT, &json!({"event": "UserPromptSubmit", "turn": "t1", "own": own}), sender, now).is_none());
        assert_eq!(whose(&turns, None).await, Whose::Terminumd, "{sender} own {own}");
    }
}

/// Words that joined a turn while its last answer was written open the next one, and no prompt's hook says so: the
/// owner's that join that one come with a turn's ID not heard before.
#[tokio::test]
async fn ac333_a_turn_that_others_words_opened_unheard_is_not_made_the_owner_s() {
    // typed by hand: tmux is asked for keys since then
    let (turns, now) = idle();
    prompted(&turns, "t1", DISPATCHER, now);
    prompted(&turns, "t1", HUMAN, now + S * 30);
    ended(&turns, "t1", now + S * 31);
    turns.entered(SEAT, now + S * 90);
    let judge = prompted(&turns, "t2", HUMAN, now + S * 90).unwrap();
    assert_eq!(judge.since, now + S * 20);
    // another session's: nothing to ask
    let (turns, now) = idle();
    prompted(&turns, "t1", DISPATCHER, now);
    turns.heard(SEAT, &json!({"event": "UserPromptSubmit", "turn": "t1", "own": true}), HUMAN, now);
    prompted(&turns, "t1", HUMAN, now + S);
    ended(&turns, "t1", now + S * 2);
    turns.entered(SEAT, now + S * 3);
    assert_eq!(whose(&turns, prompted(&turns, "t2", HUMAN, now + S * 3)).await, Whose::Terminumd);
    // the turn they opened ended, as its Stop says: the next is judged by its own Enter
    ended(&turns, "t2", now + S * 4);
    prompted(&turns, "t3", DISPATCHER, now + S * 5);
    turns.heard(SEAT, &json!({"event": "UserPromptSubmit", "turn": "t3", "own": true}), HUMAN, now + S * 5);
    ended(&turns, "t3", now + S * 6);
    ended(&turns, "t4", now + S * 7);
    turns.entered(SEAT, now + S * 8);
    assert_eq!(whose(&turns, prompted(&turns, "t5", HUMAN, now + S * 8)).await, Whose::Owner);
}

#[tokio::test]
async fn ac333_a_turn_without_a_name_is_terminumd_s() {
    let (turns, now) = idle();
    turns.entered(SEAT, now);
    assert!(prompted(&turns, "", HUMAN, now).is_none());
    assert_eq!(whose(&turns, None).await, Whose::Terminumd);
}

#[tokio::test]
async fn ac333_after_terminumd_s_restart_a_turn_that_may_have_run_through_it_is_not_the_owner_s() {
    let now = Instant::now();
    let of = |over| PaneMark { agent: "claude", session: "s".into(), turn: "t1".into(), over, asks: false };
    // the pane not read yet
    let turns = Turns::default();
    turns.entered(SEAT, now);
    assert_eq!(whose(&turns, prompted(&turns, "t1", HUMAN, now)).await, Whose::Terminumd);
    ended(&turns, "t1", now);
    turns.entered(SEAT, now);
    assert_eq!(whose(&turns, prompted(&turns, "t2", HUMAN, now)).await, Whose::Owner, "the next one is heard whole");
    // the pane's own mark says what ran
    for (over, turn, is) in [(false, "t1", Whose::Terminumd), (true, "t2", Whose::Owner), (true, "t1", Whose::Terminumd)] {
        let turns = Turns::default();
        turns.read(SEAT, &of(over));
        turns.entered(SEAT, now);
        assert_eq!(whose(&turns, prompted(&turns, turn, HUMAN, now)).await, is, "over {over}, then {turn}");
    }
    // a mark read late says nothing over what the hooks said
    let (turns, now) = idle();
    turns.entered(SEAT, now);
    let judge = prompted(&turns, "t9", HUMAN, now);
    turns.read(SEAT, &of(true));
    assert_eq!(whose(&turns, judge).await, Whose::Owner);
}

#[tokio::test]
async fn ac333_an_interrupted_turn_ends_as_its_screen_shows() {
    let (turns, now) = idle();
    turns.entered(SEAT, now);
    assert_eq!(whose(&turns, prompted(&turns, "t1", HUMAN, now)).await, Whose::Owner);
    turns.settled(SEAT, now + S * 9);
    assert_eq!(whose(&turns, None).await, Whose::Owner, "the screen showed the end of the turn before");
    turns.entered(SEAT, now + S * 20);
    turns.settled(SEAT, now + S * 30);
    assert_eq!(whose(&turns, None).await, Whose::Terminumd);
    assert_eq!(whose(&turns, prompted(&turns, "t2", HUMAN, now + S * 41)).await, Whose::Outside, "the Enter's ten seconds count from there");
}

#[tokio::test]
async fn ac333_a_call_waits_for_the_judgement_and_keeps_the_turn_it_came_in() {
    let (turns, now) = idle();
    turns.entered(SEAT, now);
    let judge = prompted(&turns, "t1", HUMAN, now).unwrap();
    let call = tokio::spawn(turns.now(SEAT).whose());
    tokio::task::yield_now().await;
    assert!(!call.is_finished());
    // the turn ends and another begins before tmux answers
    ended(&turns, "t1", now);
    prompted(&turns, "t2", DISPATCHER, now);
    judge.says(Some(false)).await;
    assert_eq!(call.await.unwrap(), Whose::Owner);
    assert_eq!(whose(&turns, None).await, Whose::Terminumd);
}

#[tokio::test]
async fn ac333_only_a_seat_s_panes_are_kept() {
    let app = billing("turns-seats");
    settled(&app, &[SEAT.into()]);
    hook(&app, &app.tmux.local.clone(), &json!({"pane": "%7", "event": "SessionStart", "source": "startup"}), HUMAN);
    assert!(app.boss.turns.0.lock().is_empty(), "no seat is on");
}

/// A seat's pane in a private tmux, a stand-in of the agent in front, and a page, open while its receiver lives.
async fn seated(tag: &str) -> Option<(Stage, Arc<Page>, impl Sized)> {
    let stage = Stage::new(tag, "claude", "stuck", "").await?;
    stage.app.boss.holds_pane(&stage.key, "b");
    stage.app.boss.turns.of(&stage.key, |s| s.last = Some(Default::default()));
    let (page, open) = Pages::default().add(Default::default(), String::new(), Recorder::new(stage.tm.dir.join("trace"))).unwrap();
    Some((stage, page, open))
}

fn marked(stage: &Stage) -> bool {
    stage.app.boss.turns.of(&stage.key, |s| s.mark.is_some())
}

/// The page types `data`, and it went, or tmux refused it.
async fn typed(stage: &Stage, page: &Arc<Page>, data: &str) {
    types(&stage.app, page, &stage.server, &stage.pane, data);
    tokio::time::sleep(Duration::from_millis(50)).await;
    drop(stage.server.typing(&stage.pane).lock().await);
}

#[tokio::test]
async fn ac333_a_page_s_enter_marks_its_seat_alone_and_nothing_else_it_types_does() {
    let Some((stage, page, _open)) = seated("turns-page").await else { return };
    for data in ["go on", "\x1b[13;2u", "\x1b[200~one\rtwo\r\x1b[201~", "\n", "\x1b"] {
        typed(&stage, &page, data).await;
        assert!(!marked(&stage), "{data:?}");
    }
    typed(&stage, &page, "\r").await;
    assert!(marked(&stage));
    // one that did not go: its pane is gone
    stage.tm.read(&["kill-pane", "-t", &stage.pane]);
    typed(&stage, &page, "\r").await;
    assert!(!marked(&stage), "tmux took none");
    stage.app.boss.panes.lock().clear();
    typed(&stage, &page, "\r").await;
    assert!(!marked(&stage), "no seat's pane");
}

#[tokio::test]
async fn ac333_terminumd_s_own_enter_drops_the_page_s() {
    let Some((stage, ..)) = seated("turns-ours").await else { return };
    stage.tm.read(&["set-option", "-p", "-t", &stage.pane, "@m", "m"]);
    stage.app.boss.turns.entered(&stage.key, Instant::now());
    let go = async { Err("not now".to_string()) };
    let _ = type_into_seat(&stage.app, &stage.server, &stage.pane, ("@m", "m"), WORDS, "boss.wake", Keys::Come, go).await;
    assert!(marked(&stage), "it typed nothing");
    // an exit's mark spares the wait for the stand-in to show the words, which it never does
    let (app, server, pane) = (stage.app.clone(), stage.server.clone(), stage.pane.clone());
    let types = tokio::spawn(async move { type_into_seat(&app, &server, &pane, ("@m", "m"), WORDS, "boss.wake", Keys::Come, async { Ok(()) }).await.is_ok() });
    for _ in 0..200 {
        if !marked(&stage) { break; }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    stage.tm.read(&["set-option", "-p", "-t", &stage.pane, "@terminum-exit", "0"]);
    let _ = types.await;
    assert!(!marked(&stage));
}

/// The whole way but the agent: the page's Enter, the prompt's hook on the socket, tmux's word on keys by hand.
#[tokio::test]
async fn ac333_a_key_at_a_terminal_attached_by_hand_makes_it_no_owner_s_turn() {
    use std::io::Write;
    let Some((stage, page, _open)) = seated("turns-hand").await else { return };
    let prompt = |turn: &str| hook(&stage.app, &stage.server, &json!({"pane": stage.pane, "event": "UserPromptSubmit", "turn": turn, "prompt": "x"}), HUMAN);
    let whose = || stage.app.boss.turns.now(&stage.key).whose();
    typed(&stage, &page, "go\r").await;
    prompt("t1");
    assert_eq!(whose().await, Whose::Owner);
    let mut client = stage.by_hand().await;
    tokio::time::sleep(Duration::from_secs(4)).await;      // attaching counts as its key, and tmux counts whole seconds
    typed(&stage, &page, "on\r").await;
    prompt("t2");
    let watched = whose().await;
    typed(&stage, &page, "and\r").await;
    let _ = client.stdin.as_mut().unwrap().write_all(b"x");
    tokio::time::sleep(Duration::from_millis(200)).await;
    prompt("t3");
    let typed_there = whose().await;
    let _ = client.kill();
    let _ = client.wait();
    assert_eq!((watched, typed_there), (Whose::Owner, Whose::Outside), "a terminal that only shows it changes nothing");
}
