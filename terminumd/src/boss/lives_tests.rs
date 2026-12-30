// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Whose time a pane's and a conversation's is (terminum-boss.md AC-330), as the projects are written and hooks heard.

use super::*;
use crate::page::projects::Project;
use crate::tasks::projects::write;
use crate::tasks::store::Store;

const PANE: &str = "tmux:local:t:%3";
const OTHER: &str = "tmux:local:t:%5";
const SERVER: &str = "tmux:local:t:";
const DAY: i64 = 86_400_000;
const FOREVER: i64 = i64::MAX;

fn store_of(tag: &str) -> Store {
    Store::open(crate::testutil::fresh_store_path(&format!("lives-{tag}")))
}

/// Projects b and w with these members, on a server of this identity.
fn saved(b: &[&str], w: &[&str], identity: &str) -> Saved {
    let project = |id: &str, members: &[&str]| Project { id: id.into(), name: id.into(), color: 0, host: None, dir: "/w".into(), members: members.iter().map(|m| (*m).to_string()).collect() };
    Saved { list: vec![project("b", b), project("w", w)], servers: [(SERVER.to_string(), identity.to_string())].into(), ..Saved::default() }
}

/// As `projects::write` does it, at a time of the test's own.
fn put(s: &Store, saved: &Saved, now: i64) {
    s.with(|tx| {
        panes_moved(tx, saved)?;
        for p in &saved.list {
            tx.execute("INSERT OR IGNORE INTO projects (id, name, color, dir, place) VALUES (?1, ?1, 0, '/w', (SELECT count(*) FROM projects))", [&p.id]).map_err(sql)?;
        }
        for (start, id) in &saved.servers {
            tx.execute("INSERT INTO servers (start, terminum_id) VALUES (?1, ?2) ON CONFLICT DO UPDATE SET terminum_id = ?2", (start, id)).map_err(sql)?;
        }
        settled(tx, saved, now)
    }).unwrap();
}

fn hears(s: &Store, key: &str, session: &str, began: Began, at: i64) {
    heard_as(s, key, session, began, Some((format!("p{at}"), "human".into())), at);
}

fn heard_as(s: &Store, key: &str, session: &str, began: Began, turn: Option<(String, String)>, at: i64) {
    let h = Heard { key: key.into(), agent: "claude".into(), session: session.into(), path: format!("/t/{session}.jsonl"), began, turn, at };
    s.with(|tx| heard(tx, &h)).unwrap();
}

/// A session: its key, whether open, and each conversation with its time.
type Known = (String, bool, Vec<(String, Vec<(i64, i64)>)>);

/// A project's sessions.
fn of(s: &Store, project: &str) -> Vec<Known> {
    s.with(|tx| sessions(tx, project, 0)).unwrap().into_iter()
        .map(|s| (s.key, s.open, s.talks.into_iter().map(|t| (t.session, t.spans)).collect())).collect()
}

fn one(key: &str, open: bool, talks: &[(&str, &[(i64, i64)])]) -> Known {
    (key.into(), open, talks.iter().map(|(t, spans)| ((*t).into(), spans.to_vec())).collect())
}

#[test]
fn ac330_a_session_that_moved_is_each_projects_for_its_own_time() {
    let s = store_of("moved");
    put(&s, &saved(&[PANE], &[], "i"), 10_000);
    hears(&s, PANE, "one", Began::Anew, 11_000);
    assert_eq!(of(&s, "b"), [one(PANE, true, &[("one", &[(8000, FOREVER)])])], "a new pane's agent may speak before its project is written");
    s.with(|tx| {
        let life = sessions(tx, "b", 0)?[0].life;
        tx.execute("INSERT INTO boss_reads VALUES ('b', ?1, 1, '{}', 5, 5)", [life]).map_err(sql)?;
        tx.execute("INSERT INTO boss_sessions (project, life, card, card_at) VALUES ('b', ?1, 'its card', 5)", [life]).map(drop).map_err(sql)
    }).unwrap();
    let kept = || s.with(|tx| tx.query_row("SELECT (SELECT count(*) FROM boss_reads) + (SELECT count(*) FROM boss_sessions)", [], |r| r.get::<_, i64>(0)).map_err(sql)).unwrap();
    put(&s, &saved(&[PANE], &[], "i"), 15_000);
    assert_eq!(kept(), 2, "nothing moved, nothing goes");
    put(&s, &saved(&[], &[PANE], "i"), 20_000);
    assert_eq!(of(&s, "b"), [one(PANE, false, &[("one", &[(8000, 20_000)])])]);
    assert_eq!(of(&s, "w"), [one(PANE, true, &[("one", &[(20_000, FOREVER)])])], "of what it did before the move nothing");
    assert_eq!(kept(), 0, "the cursor and the card go from the project it left");
    // back again, by way of no project
    put(&s, &saved(&[], &[], "i"), 30_000);
    put(&s, &saved(&[PANE], &[], "i"), 40_000);
    assert_eq!(of(&s, "b"), [one(PANE, true, &[("one", &[(8000, 20_000), (40_000, FOREVER)])])]);
    assert_eq!(of(&s, "w"), [one(PANE, false, &[("one", &[(20_000, 30_000)])])]);
}

#[test]
fn ac330_a_server_made_again_keeps_each_session_its_own_under_new_numbers() {
    let s = store_of("restored");
    put(&s, &saved(&[PANE], &[OTHER], "i"), 10_000);
    hears(&s, PANE, "one", Began::Anew, 11_000);
    hears(&s, OTHER, "two", Began::Anew, 11_000);
    // %3 is made again as %5, and %5 as %7: the numbers overlap
    let mut again = saved(&["tmux:local:t:%5"], &["tmux:local:t:%7"], "i2");
    again.restored = vec![(SERVER.into(), vec![("%3".into(), "%5".into()), ("%5".into(), "%7".into())])];
    s.with(|tx| tx.execute("DELETE FROM servers", []).map(drop).map_err(sql)).unwrap();
    put(&s, &again, 20_000);
    assert_eq!(of(&s, "b"), [one("tmux:local:t:%5", true, &[("one", &[(8000, FOREVER)])])]);
    assert_eq!(of(&s, "w"), [one("tmux:local:t:%7", true, &[("two", &[(8000, FOREVER)])])]);
    // one not made again is closed, and its number is another's from here on
    let mut third = saved(&["tmux:local:t:%5"], &[], "i3");
    third.restored = vec![(SERVER.into(), vec![("%7".into(), "%5".into())])];
    s.with(|tx| tx.execute("DELETE FROM servers", []).map(drop).map_err(sql)).unwrap();
    put(&s, &third, 30_000);
    assert_eq!(of(&s, "b"), [one("tmux:local:t:%5", false, &[("one", &[(8000, 30_000)])]), one("tmux:local:t:%5", true, &[("two", &[(30_000, FOREVER)])])], "w's session is b's from the restore on");
    assert_eq!(of(&s, "w"), [one("tmux:local:t:%5", false, &[("two", &[(8000, 30_000)])])]);
    // what was typed in a pane is kept under the key it had then
    let stays = s.with(|tx| sessions(tx, "w", 0)).unwrap().remove(0).stays;
    assert_eq!(stays.iter().map(|s| (s.key.as_str(), s.from, s.to)).collect::<Vec<_>>(), [("tmux:local:t:%5", 8000, 20_000), ("tmux:local:t:%7", 20_000, 30_000)]);
    // b's own under a new number came from nowhere; w's came to b
    let lives: Vec<i64> = s.with(|tx| sessions(tx, "b", 0)).unwrap().iter().map(|s| s.life).collect();
    assert_eq!(lives.iter().map(|l| s.with(|tx| came_at(tx, "b", *l)).unwrap()).collect::<Vec<_>>(), [None, Some(30_000)]);
}

#[test]
fn ac330_a_server_started_anew_gives_its_numbers_to_other_sessions() {
    let s = store_of("anew");
    put(&s, &saved(&[PANE], &[], "i"), 10_000);
    hears(&s, PANE, "one", Began::Anew, 11_000);
    // the same number in the same project, on a server of another identity
    let mut anew = saved(&[PANE], &[], "i2");
    anew.restored = vec![(SERVER.into(), Vec::new())];
    put(&s, &anew, 20_000);
    hears(&s, PANE, "two", Began::Anew, 21_000);
    assert_eq!(of(&s, "b"), [one(PANE, false, &[("one", &[(8000, 20_000)])]), one(PANE, true, &[("two", &[(18_000, FOREVER)])])]);
}

#[test]
fn ac330_a_conversation_is_where_it_was_heard_last() {
    let s = store_of("talks");
    put(&s, &saved(&[PANE], &[OTHER], "i"), 10_000);
    hears(&s, PANE, "one", Began::Anew, 11_000);
    hears(&s, PANE, "one", Began::Before, 12_000);
    // a clear: the pane's second conversation
    hears(&s, PANE, "two", Began::Anew, 13_000);
    assert_eq!(of(&s, "b")[0].2.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(), ["one", "two"], "in the order they came");
    // the first is resumed in the other project's pane: what it does there is that project's alone
    hears(&s, OTHER, "one", Began::Before, 20_000);
    assert_eq!(of(&s, "b"), [one(PANE, true, &[("one", &[(8000, 18_000)]), ("two", &[(8000, FOREVER)])])]);
    assert_eq!(of(&s, "w"), [one(OTHER, true, &[("one", &[(18_000, FOREVER)])])], "nor is what it did before");
    // resumed in a pane of no project: nobody's
    hears(&s, "tmux:local:t:%8", "one", Began::Before, 30_000);
    assert_eq!(of(&s, "w"), [one(OTHER, true, &[("one", &[(18_000, 28_000)])])]);
    // one that ran already when it was first heard of: nobody knows where it did what it holds from before
    hears(&s, OTHER, "three", Began::Before, 40_000);
    assert_eq!(of(&s, "w")[0].2[1], ("three".to_string(), vec![(38_000, FOREVER)]));
    // a pane of no project alone is not kept
    hears(&s, "tmux:local:t:%8", "stranger", Began::Anew, 41_000);
    assert_eq!(s.with(|tx| tx.query_row("SELECT count(*) FROM conversations", [], |r| r.get::<_, i64>(0)).map_err(sql)).unwrap(), 3);
    assert_eq!(s.with(|tx| senders(tx, &[(1, vec!["p11000".into(), "p99".into()])])).unwrap()[&1], [("p11000".to_string(), "human".to_string())].into());
}

#[test]
fn ac330_what_is_known_of_a_session_goes_thirty_days_after_it_closed() {
    let s = store_of("kept");
    put(&s, &saved(&[PANE, OTHER], &[], "i"), 10_000);
    hears(&s, PANE, "one", Began::Anew, 11_000);
    hears(&s, OTHER, "two", Began::Anew, 11_000);
    put(&s, &saved(&[OTHER], &[], "i"), DAY);
    assert_eq!(s.with(|tx| sessions(tx, "b", DAY + 1)).unwrap().len(), 1, "asked for those closed later");
    let count = |table: &str| s.with(|tx| tx.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get::<_, i64>(0)).map_err(sql)).unwrap();
    put(&s, &saved(&[OTHER, "tmux:local:t:%9"], &[], "i"), DAY + KEPT_MS);
    assert_eq!((count("session_lives"), count("conversations"), count("conversation_turns")), (3, 2, 2), "thirty days, no less");
    // the seat's own chapter outlives its pane
    s.with(|tx| {
        tx.execute("INSERT INTO boss_chapters (project, session, cause, began_at) VALUES ('b', 'two', 'turned on', 1)", []).map(drop).map_err(sql)
    }).unwrap();
    put(&s, &saved(&[], &[], "i"), DAY + KEPT_MS + 1);
    put(&s, &saved(&["tmux:local:t:%4"], &[], "i"), DAY + 2 * KEPT_MS + 2);
    assert_eq!((count("session_lives"), count("conversations"), count("conversation_turns")), (2, 1, 1), "its pane too, whose cursors they are");
    let (chapter, all) = s.with(|tx| chapter(tx, "b", 1)).unwrap();
    let chapter = chapter.unwrap().talks.remove(0);
    assert_eq!((chapter.session.as_str(), all, chapter.spans), ("two", 1, vec![(8000, DAY + KEPT_MS + 1)]), "while it was the chapter, and ran in the project's pane");
    assert_eq!(s.with(|tx| Ok(super::chapter(tx, "b", 2)?.0)).unwrap(), None);
}

#[test]
fn ac330_the_projects_written_carry_their_panes_stays() {
    let s = store_of("written");
    s.with(|tx| write(tx, &saved(&[PANE], &[OTHER], "i"))).unwrap();
    let mut again = saved(&[OTHER], &[], "i2");
    again.restored = vec![(SERVER.into(), vec![("%3".into(), "%5".into())])];
    s.with(|tx| write(tx, &again)).unwrap();
    assert_eq!(of(&s, "b").iter().map(|s| (s.0.as_str(), s.1)).collect::<Vec<_>>(), [(OTHER, true)], "one session, made again under another number");
    // its project deleted, a session is nobody's
    let mut left = saved(&[], &[], "i2");
    left.list.remove(0);
    s.with(|tx| write(tx, &left)).unwrap();
    assert_eq!(s.with(|tx| tx.query_row("SELECT (SELECT count(*) FROM session_stays WHERE project = 'b'), (SELECT count(*) FROM session_lives)", [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).map_err(sql)).unwrap().0, 0);
}

#[test]
fn ac330_a_session_older_than_what_is_kept_of_it_is_read_from_its_next_prompt_on() {
    let s = store_of("filled");
    put(&s, &saved(&[PANE], &[OTHER], "i"), 10_000);
    // a store as the schema before left it, filled
    let fill = include_str!("../tasks/schema83.sql").split("-- The sessions of today.").nth(1).unwrap();
    s.with(|tx| tx.execute_batch(&format!("DELETE FROM session_lives; INSERT INTO project_members (project, pane_key, place) VALUES ('b', '{PANE}', 0), ('w', '{OTHER}', 0); -- {fill}")).map_err(sql)).unwrap();
    assert_eq!(of(&s, "b"), [one(PANE, true, &[])]);
    // its conversation ran before, nobody knows in whose project's pane
    hears(&s, PANE, "one", Began::Before, 50_000);
    assert_eq!(of(&s, "b"), [one(PANE, true, &[("one", &[(48_000, FOREVER)])])]);
    // one that begins there is its own from the start
    hears(&s, PANE, "two", Began::Anew, 60_000);
    assert_eq!(of(&s, "b")[0].2[1], ("two".to_string(), vec![(0, FOREVER)]));
    assert!(of(&s, "w")[0].2.is_empty());
}

#[test]
fn ac330_a_conversation_resumed_in_another_pane_is_there_from_the_moment_its_agent_says_so() {
    let s = store_of("resumed");
    put(&s, &saved(&[PANE], &[OTHER], "i"), 10_000);
    hears(&s, PANE, "one", Began::Anew, 11_000);
    // its start is heard before its first prompt: nothing of the second before it is the other project's
    heard_as(&s, OTHER, "one", Began::Before, None, 20_000);
    assert_eq!(of(&s, "b"), [one(PANE, true, &[("one", &[(8000, 20_000)])])]);
    assert_eq!(of(&s, "w"), [one(OTHER, true, &[("one", &[(20_000, FOREVER)])])]);
}

#[test]
fn ac330_a_session_came_from_another_project_though_that_one_is_deleted() {
    let s = store_of("deleted");
    s.with(|tx| write(tx, &saved(&[OTHER], &[PANE], "i"))).unwrap();
    s.with(|tx| write(tx, &saved(&[OTHER, PANE], &[], "i"))).unwrap();
    let came = |key: &str| s.with(|tx| {
        let life = sessions(tx, "b", 0)?.into_iter().find(|s| s.key == key).unwrap().life;
        came_at(tx, "b", life)
    }).unwrap();
    assert!(came(PANE).is_some() && came(OTHER).is_none());
    let mut left = saved(&[OTHER, PANE], &[], "i");
    left.list.remove(1);
    s.with(|tx| write(tx, &left)).unwrap();
    assert!(came(PANE).is_some() && came(OTHER).is_none(), "its screen may still hold what it did there");
}

#[test]
fn ac330_a_conversation_named_alone_is_all_its_time_in_the_projects_panes() {
    let s = store_of("alone");
    put(&s, &saved(&[PANE], &[OTHER], "i"), 10_000);
    hears(&s, PANE, "one", Began::Anew, 11_000);
    hears(&s, OTHER, "one", Began::Before, 20_000);
    put(&s, &saved(&["tmux:local:t:%9"], &[OTHER], "i"), 30_000);
    hears(&s, "tmux:local:t:%9", "one", Began::Before, 40_000);
    let held = holding(s.with(|tx| sessions(tx, "b", 0)).unwrap(), |t| t.session == "one").unwrap();
    assert_eq!((held.key.as_str(), held.talks.len(), &held.talks[0].spans), ("tmux:local:t:%9", 1, &vec![(8000, 18_000), (38_000, FOREVER)]), "never the other project's between");
    assert!(holding(s.with(|tx| sessions(tx, "b", 0)).unwrap(), |t| t.session == "none").is_none());
}

#[test]
fn ac330_a_chapters_conversation_taken_up_in_another_pane_is_no_chapters_there() {
    let s = store_of("chapter-gone");
    put(&s, &saved(&[PANE], &[OTHER], "i"), 10_000);
    hears(&s, PANE, "seat", Began::Anew, 11_000);
    s.with(|tx| tx.execute("INSERT INTO boss_chapters (project, session, cause, began_at) VALUES ('b', 'seat', 'turned on', 11)", []).map(drop).map_err(sql)).unwrap();
    let spans = || s.with(|tx| Ok(chapter(tx, "b", 1)?.0)).unwrap().map(|c| c.talks[0].spans.clone());
    assert_eq!(spans(), Some(vec![(9000, FOREVER)]));
    // the chapter is still open as another project's pane resumes its conversation
    hears(&s, OTHER, "seat", Began::Before, 20_000);
    assert_eq!(spans(), Some(vec![(9000, 18_000)]));
}

#[tokio::test]
async fn ac330_a_hook_the_store_could_not_keep_is_kept_by_the_next() {
    let (app, _) = crate::roles::tests::app("lives-unkept");
    let h = |session: &str| Said::Heard(Heard { key: "tmux:local:t:%1".into(), agent: "claude".into(), session: session.into(), path: "/t".into(), began: Began::Anew, turn: None, at: 1 });
    app.boss.talks.lock().push(h("first"));
    let renamed = |from: &str, to: &str| app.tasks.with(|tx| tx.execute_batch(&format!("ALTER TABLE {from} RENAME TO {to}")).map_err(sql)).unwrap();
    renamed("conversations", "elsewhere");
    assert!(caught_up(&app).await.is_err());
    app.boss.talks.lock().push(h("second"));
    assert_eq!(app.boss.talks.lock().iter().map(|s| match s { Said::Heard(h) => h.session.clone(), Said::Over(o) => o.session.clone(), Said::Paused(_, session, _) => session.clone(), Said::Prompted(session, ..) => session.clone(), Said::Seat(h) => h.session.clone() }).collect::<Vec<_>>(), ["first", "second"]);
    renamed("elsewhere", "conversations");
    assert!(caught_up(&app).await.is_ok() && app.boss.talks.lock().is_empty());
}
