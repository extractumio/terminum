// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The owner's keys at the moments a chapter's end depends on them (terminum-boss.md AC-325), in a private tmux with a
//! stand-in's box: each comes first, or stays where he typed it. The whole way: scripts/e2e_boss_chapters.py.

use std::io::Write;
use std::process::{Command, Stdio};

use super::tests::{now, rows, says};
use super::*;
use crate::boss::wakes::tests::{billing, NOW};
use crate::idle_exit::tests::Stage;
use crate::tasks::ops::sql;

/// Billing's Boss with a pane of its own in front of an idle stand-in, `draft` in its box. Its pool has no agent, so
/// that a start fails before anything runs, and says so.
async fn seated(tag: &str, draft: &str) -> Option<(Stage, Shared)> {
    let stage = Stage::new(tag, "claude", "stuck", draft).await?;
    stage.tm.read(&["set-option", "-p", "-t", &stage.pane, MARK, "mark"]);
    let app = billing(tag);
    app.layout.write().clone_from(&stage.app.layout.read());
    app.tasks.with(|tx| tx.execute("DELETE FROM agents", []).map(drop).map_err(sql)).unwrap();
    Some((stage, app))
}

/// The seat was asked for its chapter's note, and its turn is over.
fn noted_by(app: &Shared) -> Asked {
    let asked = Asked { why: Why::Long, at: Instant::now(), turn: Some("p1".into()) };
    let seat = now(app);
    app.tasks.with(|tx| kept::asks(tx, &seat, "x", NOW)).unwrap();
    app.boss.chapters.asked.lock().insert("b".into(), asked.clone());
    asked
}

#[tokio::test]
async fn ac325_a_key_that_waits_as_clear_is_due_goes_in_and_nothing_is_cleared() {
    let Some((stage, app)) = seated("chapters-key-waits", "").await else { return };
    let asked = noted_by(&app);
    // his page has the pane's queue, and one more key of his waits behind it
    let his = stage.server.typing(&stage.pane).lock_owned().await;
    let (a, server, pane) = (app.clone(), stage.server.clone(), stage.pane.clone());
    let clears = tokio::spawn(async move { clear(&a, &now(&a), &server, &pane, &asked).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    app.inputs.human(&stage.server.key(&stage.pane));
    drop(his);
    assert!(clears.await.unwrap().unwrap());
    assert_eq!(rows(&app)[0].2, "Called off: the owner typed there.");
    assert!(!held(&app, "b") && now(&app).begins.is_none() && stage.server.typing(&stage.pane).try_lock().is_ok(), "his next key waits for nothing");
    assert!(!may(&app, &now(&app), "") && app.boss.chapters.asked.lock().is_empty(), "for ten minutes");
}

#[tokio::test]
async fn ac325_his_keys_go_in_behind_no_clear_that_stands_in_the_box() {
    let Some((stage, app)) = seated("chapters-key-held", "").await else { return };
    let asked = noted_by(&app);
    // this stand-in shows nothing of what is pasted, so no Enter goes; an exit's mark spares the wait for it to show
    let (a, server, pane) = (app.clone(), stage.server.clone(), stage.pane.clone());
    let clears = tokio::spawn(async move { clear(&a, &now(&a), &server, &pane, &asked).await });
    while now(&app).begins.is_none_or(|b| !b.cleared) && !clears.is_finished() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    stage.tm.read(&["set-option", "-p", "-t", &stage.pane, "@terminum-exit", "0"]);
    assert!(clears.await.unwrap().unwrap());
    assert!(held(&app, "b") && stage.server.typing(&stage.pane).try_lock().is_err(), "they wait");
    assert_eq!((says(&app).as_str(), app.boss.chapters.asked.lock().is_empty()), ("Starting a new chapter…", true));
    // and once no conversation came of it, its agent is started anew, which ends the box with it
    let ended = back(&app, &now(&app), &stage.server, &stage.pane, Instant::now()).await;
    assert!(started_anew(&ended), "{ended:?}");
}

/// The seat's agent was to start anew: its pool has none, which the start says.
fn started_anew(ended: &Result<bool, String>) -> bool {
    ended.as_ref().is_err_and(|e| e.contains("choose one that runs Claude Code"))
}

#[tokio::test]
async fn ac325_a_clear_that_stands_in_the_box_is_no_word_of_his() {
    let Some((stage, app)) = seated("chapters-key-clear", "/clear").await else { return };
    clearing(&app, &stage).await;
    let ended = back(&app, &now(&app), &stage.server, &stage.pane, Instant::now()).await;
    assert!(started_anew(&ended), "nothing came of it: {ended:?}");
    let Some((stage, app)) = seated("chapters-key-cut", "/clear").await else { return };
    let seat = now(&app);
    app.tasks.with(|tx| { kept::asks(tx, &seat, "x", NOW)?; kept::clears(tx, &seat, "x", NOW) }).unwrap();
    let place = (stage.server.clone(), stage.pane.clone());
    let ended = watch(&app, &now(&app), Seen::Here { exit: None }, Some(&place), true).await;
    assert!(started_anew(&ended), "terminumd ended before its Enter: {ended:?}");
}

/// `/clear` was typed into the seat, his keys waiting.
async fn clearing(app: &Shared, stage: &Stage) {
    let seat = now(app);
    app.tasks.with(|tx| { kept::asks(tx, &seat, "x", NOW)?; kept::clears(tx, &seat, "x", NOW) }).unwrap();
    keep(app, "b", stage.server.typing(&stage.pane).lock_owned().await, seat.chapter.map(|c| c.id));
}

#[tokio::test]
async fn ac325_a_key_at_a_terminal_attached_by_hand_keeps_the_words_from_going() {
    let Some((stage, app)) = seated("chapters-key-hand", "").await else { return };
    stage.tm.read(&["select-window", "-t", &stage.pane]);
    let tmux = crate::config::find_program("tmux", "TM_TMUX").expect("tmux on PATH");
    let attach = [tmux.to_str().unwrap(), "-L", &stage.tm.socket, "attach", "-t", "main"];
    let mut script = Command::new("script");
    script.env("TERM", "xterm-256color");
    if cfg!(target_os = "macos") { script.args(["-q", "/dev/null"]).args(attach) } else { script.args(["-qec", &attach.join(" "), "/dev/null"]) };
    let mut client = script.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    let clients = || stage.tm.read(&["list-clients", "-F", "#{client_control_mode} #{pane_id}"]).contains(&format!("0 {}", stage.pane));
    for _ in 0..100 {
        if clients() { break; }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let (there, at) = (clients(), Instant::now());
    let _ = client.stdin.as_mut().unwrap().write_all(b"x");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let goes = async { Ok(()) };
    let went = type_into_seat(&app, &stage.server, &stage.pane, (MARK, "mark"), CLEAR, "boss.chapter", true, goes).await;
    clearing(&app, &stage).await;
    let ended = back(&app, &now(&app), &stage.server, &stage.pane, at).await;
    let _ = client.kill();
    let _ = client.wait();
    assert!(there, "a terminal shows the pane");
    assert_eq!(went.err().map(|miss| (miss.why, miss.took)), Some(("a human typed in it".to_string(), None)), "his keys there wait on no queue");
    assert!(ended.unwrap() && !held(&app, "b"), "nor is its agent ended over what they did");
    assert_eq!(rows(&app)[0].2, "Called off: no new conversation came of /clear, and the owner typed there.");
}

#[tokio::test]
async fn ac325_words_in_the_box_stay_when_no_conversation_comes_of_clear() {
    let Some((stage, app)) = seated("chapters-key-words", "Pay it").await else { return };
    clearing(&app, &stage).await;
    assert!(back(&app, &now(&app), &stage.server, &stage.pane, Instant::now()).await.unwrap());
    assert_eq!(rows(&app)[0].2, "Called off: no new conversation came of /clear, and words stand in the box.");
    assert!(!held(&app, "b") && now(&app).again.is_none() && now(&app).cause.is_none(), "its agent goes on");
}

#[tokio::test]
async fn ac325_a_restarted_terminumd_starts_no_agent_over_what_he_typed_since() {
    let Some((stage, app)) = seated("chapters-key-restart", "").await else { return };
    let seat = now(&app);
    app.tasks.with(|tx| { kept::asks(tx, &seat, "x", NOW)?; kept::clears(tx, &seat, "x", NOW) }).unwrap();
    app.inputs.human(&stage.server.key(&stage.pane));
    let place = (stage.server.clone(), stage.pane.clone());
    assert!(watch(&app, &now(&app), Seen::Here { exit: None }, Some(&place), true).await.unwrap());
    let after = now(&app);
    assert_eq!((after.cut, after.begins, after.again.is_none(), after.cause), (Some(NOW), None, true, None), "it is said, and its agent goes on");
    assert!(says(&app).starts_with("A new chapter was cut short"));
}
