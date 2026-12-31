// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
use super::*;

#[test]
fn ac168_claude_s_two_windows() {
    let input = json!({"session_id": "s", "cwd": "/Users/alex/api", "model": {"id": "claude-opus-5-5"},
        "rate_limits": {"five_hour": {"used_percentage": 34.5, "resets_at": 1794350000}, "seven_day": {"used_percentage": 21, "resets_at": 1794600000}}});
    let got = of_claude(&input).unwrap();
    assert_eq!(got, vec![Window { minutes: 300, used: 34.5, resets_at: Some(1794350000) }, Window { minutes: 10080, used: 21.0, resets_at: Some(1794600000) }]);
    assert!(!json!(got).to_string().contains("alex"), "numbers alone leave the session");
}

#[test]
fn ac168_claude_without_limits_is_no_reading() {
    assert_eq!(of_claude(&json!({"model": {"id": "x"}})), None, "an API key: nothing");
    assert_eq!(of_claude(&json!({"rate_limits": null})), None);
    assert_eq!(of_claude(&json!({"rate_limits": {"five_hour": null, "seven_day": null}})), None);
    assert_eq!(of_claude(&json!({"rate_limits": {"five_hour": {"used_percentage": 140}}})), None, "out of range");
    let one = of_claude(&json!({"rate_limits": {"seven_day": {"used_percentage": 5, "resets_at": null}}})).unwrap();
    assert_eq!(one, vec![Window { minutes: 10080, used: 5.0, resets_at: None }], "the one it has");
}

#[test]
fn ac168_codex_s_windows_as_its_log_says_them() {
    let limits = json!({"limit_id": "codex", "primary": {"used_percent": 21.0, "window_minutes": 10080, "resets_at": 1794428830}, "secondary": null,
        "credits": {"has_credits": true, "balance": "75000"}, "plan_type": "prolite"});
    assert_eq!(of_codex(&limits).unwrap(), vec![Window { minutes: 10080, used: 21.0, resets_at: Some(1794428830) }], "no five-hour window: one");
    let two = json!({"primary": {"used_percent": 3, "window_minutes": 300, "resets_at": 1794350000}, "secondary": {"used_percent": 40, "window_minutes": 10080, "resets_at": 1794600000}});
    assert_eq!(of_codex(&two).unwrap().len(), 2);
    assert_eq!(of_codex(&json!({"primary": null, "secondary": null})), None);
    assert_eq!(of_codex(&json!({"primary": {"used_percent": 3, "window_minutes": 0}})), None, "a window of no length");
}

#[test]
fn ac168_an_event_out_of_range_is_dropped_whole() {
    let ok = json!({"windows": [{"minutes": 300, "used": 34, "resets_at": 1794350000}, {"minutes": 10080, "used": 21, "resets_at": null}]});
    assert_eq!(of_event(&ok).map(|w| w.len()), Some(2));
    for bad in [json!({"windows": []}), json!({}), json!({"windows": [{"minutes": 300, "used": -1}]}), json!({"windows": [{"minutes": 300, "used": 101}]}),
                json!({"windows": [{"minutes": 99999, "used": 1}]}), json!({"windows": [{"minutes": 300, "used": 1, "resets_at": "soon"}]}),
                json!({"windows": [{"minutes": 300, "used": 1}, {"minutes": 300, "used": 1}, {"minutes": 300, "used": 1}, {"minutes": 300, "used": 1}, {"minutes": 300, "used": 1}]}),
                json!({"windows": [{"minutes": 300, "used": 1}, {"minutes": 300, "used": "x"}]})] {
        assert_eq!(of_event(&bad), None, "{bad}");
    }
}

#[test]
fn ac168_the_same_numbers_move_its_time_only_when_old() {
    let (r, w) = (Readings::default(), vec![Window { minutes: WEEK, used: 1.0, resets_at: None }]);
    assert!(r.heard("", "claude", w.clone(), 1000, Via::Session));
    assert!(!r.heard("", "claude", w.clone(), 1000 + FRESH - 1, Via::Session));
    assert!(r.heard("", "claude", w, 1000 + FRESH, Via::Session), "an old reading's time moves: its stripes do not fade while it is said");
    assert_eq!(r.shown()["claude"]["at"], 1000 + FRESH);
}

#[test]
fn ac168_a_window_s_name() {
    assert_eq!([label(FIVE_HOURS), label(WEEK), label(1440), label(90)], ["5h", "week", "1d", "2h"]);
}

#[test]
fn ac168_reset_times_in_seconds_or_milliseconds() {
    let w = |r: Value| window(Some(300), Some(1.0), &r).map(|w| w.resets_at);
    assert_eq!(w(json!(1794350000)), Some(Some(1794350000)));
    assert_eq!(w(json!(1794350000123u64)), Some(Some(1794350000)), "milliseconds");
    assert_eq!(w(json!("2026-11-11T12:00:00Z")), None, "a text: no reading");
    assert_eq!(w(Value::Null), Some(None), "not said: not known");
    assert_eq!(w(json!(-5)), None);
}

#[test]
fn ac168_the_last_reading_of_each_kind_stands() {
    let r = Readings::default();
    assert!(r.heard("", "claude", vec![Window { minutes: 300, used: 10.0, resets_at: None }], 100, Via::Session), "the first: news");
    assert!(r.heard("", "codex", vec![Window { minutes: 10080, used: 21.0, resets_at: Some(5) }], 110, Via::Usage));
    assert!(!r.heard("", "codex", vec![Window { minutes: 10080, used: 21.0, resets_at: Some(5) }], 115, Via::Usage), "the same numbers soon after: no news");
    assert!(r.heard("", "claude", vec![Window { minutes: 300, used: 12.0, resets_at: None }], 120, Via::Session));
    assert_eq!(r.shown(), json!({"claude": {"at": 120, "windows": [{"minutes": 300, "used": 12.0, "resets_at": null}], "via": "session"},
                                 "codex": {"at": 110, "windows": [{"minutes": 10080, "used": 21.0, "resets_at": 5}], "via": "usage"}}));
}

#[test]
/// AC-292: a host's agents read that host's account.
fn ac292_each_machine_keeps_its_own_reading_and_the_store_brings_them_back() {
    let r = Readings::default();
    let w = |used: f64| vec![Window { minutes: 300, used, resets_at: None }];
    assert!(r.heard("", "claude", w(10.0), 100, Via::Session));
    assert!(r.heard("devbox", "claude", w(70.0), 100, Via::Session), "another machine's account: news of its own");
    r.failed("devbox", "codex", "codex: not found".into(), 120);
    assert!(r.last("devbox", "codex") == Last::Failed && r.last("", "codex") != Last::Failed, "a host's failure is its own");
    assert_eq!(r.latest("claude").map(|(_, w)| w[0].used), Some(10.0), "inside terminumd: this Mac's");
    let shown = r.shown();
    assert_eq!(shown["claude"]["windows"][0]["used"], 10.0);
    assert_eq!(shown["hosts"]["devbox"]["claude"]["windows"][0]["used"], 70.0);
    assert_eq!(shown["hosts"]["devbox"]["codex"]["failed"]["why"], "codex: not found");
    let again = Readings::default();
    again.load(&r.kept());
    assert_eq!(again.kept(), r.kept(), "both machines' readings come back; failures are not kept");
    assert!(again.kept()["hosts"]["devbox"].get("codex").is_none());
}

/// AC-292: machines whose readings name the same windows are on one account, and each shows its newest reading.
#[test]
fn ac292_machines_of_one_account_show_its_newest_reading() {
    let r = Readings::default();
    let week = |used: f64, resets_at: i64| vec![Window { minutes: WEEK, used, resets_at: Some(resets_at) }];
    r.heard("", "codex", week(75.0, 1_799_021_685), 1000, Via::Usage);
    r.heard("devbox", "codex", week(77.0, 1_799_021_686), 2000, Via::Session);
    r.heard("build", "codex", week(100.0, 1_798_929_373), 500, Via::Session);
    r.heard("other", "codex", week(10.0, 1_799_021_686 + SAME_RESET + 1), 3000, Via::Usage);
    r.heard("devbox", "claude", week(5.0, 1_799_021_685), 4000, Via::Session);
    let shown = r.shown();
    assert_eq!(shown["codex"], json!({"at": 2000, "windows": week(77.0, 1_799_021_686), "via": "session", "from": "devbox"}), "this Mac's is older: devbox's, and it says so");
    assert_eq!(shown["hosts"]["devbox"]["codex"], json!({"at": 2000, "windows": week(77.0, 1_799_021_686), "via": "session"}), "the newest is its own");
    assert_eq!(shown["hosts"]["build"]["codex"]["windows"][0]["used"], 100.0, "a week that resets at another time: not known to be that account's");
    assert_eq!(shown["hosts"]["other"]["codex"]["windows"][0]["used"], 10.0, "another account's stays its own");
    assert!(shown["claude"].is_null() && shown["hosts"]["devbox"]["claude"]["from"].is_null(), "another kind's windows are another account's");
    assert_eq!((r.kept()["codex"]["windows"][0]["used"].as_f64(), r.latest("codex").map(|(at, _)| at)), (Some(75.0), Some(1000)), "each machine's own reading is what is kept");
    r.heard("", "codex", week(78.0, 1_799_021_685), 5000, Via::Usage);
    let shown = r.shown();
    assert_eq!((&shown["codex"]["from"], &shown["hosts"]["devbox"]["codex"]["from"]), (&Value::Null, &json!("")), "this Mac read last: devbox shows this Mac's");
    assert_eq!(shown["hosts"]["devbox"]["codex"]["windows"][0]["used"], 78.0);
}

/// AC-292: the week says whose account it is; a shorter window agrees or had started anew; a machine's own state stands.
#[test]
fn ac292_a_reading_is_shared_only_where_the_windows_say_one_account() {
    let w = |minutes: u64, used: f64, resets_at: Option<i64>| Window { minutes, used, resets_at };
    let one = |a: Vec<Window>, at: i64, b: Vec<Window>, bt: i64| one_account(&(at, a.clone(), Via::Usage), &(bt, b.clone(), Via::Session)) && one_account(&(bt, b, Via::Session), &(at, a, Via::Usage));
    let (five, week) = (|r| w(FIVE_HOURS, 10.0, r), |r| w(WEEK, 30.0, r));
    assert!(!one(vec![week(None)], 100, vec![week(None)], 200), "no reset time: nothing says whose it is");
    assert!(one(vec![five(Some(900)), week(Some(5000))], 100, vec![week(Some(5000))], 200), "one says its week alone, as Claude Code's second question may");
    assert!(one(vec![five(Some(900)), week(Some(5000))], 100, vec![five(Some(900)), week(Some(5030))], 200), "both the same");
    assert!(one(vec![five(Some(150)), week(Some(5000))], 100, vec![five(Some(18_150)), week(Some(5000))], 200), "its five hours started anew between the two");
    assert!(one(vec![five(None), week(Some(5000))], 100, vec![five(Some(900)), week(Some(5000))], 200), "five hours with no reset time say nothing");
    assert!(!one(vec![five(Some(900)), week(Some(5000))], 100, vec![five(Some(4500)), week(Some(5000))], 200), "two five hours under way at once: two accounts");
    assert!(!one(vec![five(Some(900))], 100, vec![five(Some(900)), week(Some(5000))], 200), "their longest windows differ");
    assert!(!one(vec![week(Some(5000))], 100, vec![week(Some(5000 + SAME_RESET + 1))], 200), "another week");
    let r = Readings::default();
    r.heard("", "claude", vec![week(Some(5000))], 300, Via::Usage);
    r.heard("devbox", "claude", vec![w(WEEK, 40.0, Some(5000))], 400, Via::Usage);
    r.heard("build", "claude", vec![w(WEEK, 45.0, Some(5000))], 500, Via::Usage);
    let shown = r.shown();
    assert_eq!((&shown["claude"]["from"], &shown["hosts"]["devbox"]["claude"]["from"], &shown["hosts"]["build"]["claude"]["from"]), (&json!("build"), &json!("build"), &Value::Null), "three machines: the newest for each");
    r.failed("", "claude", "timed out".into(), 600);
    let shown = r.shown();
    assert_eq!((shown["claude"]["windows"][0]["used"].as_f64(), shown["claude"]["failed"]["why"].as_str()), (Some(45.0), Some("timed out")), "its own failure is said beside the account's reading");
    assert!(r.no_limits("build", "claude", 700));
    let shown = r.shown();
    assert_eq!(shown["hosts"]["build"]["claude"], json!({"no_limits": {"at": 700}}), "an account with no limits takes no reading");
    assert_eq!((&shown["claude"]["from"], shown["claude"]["windows"][0]["used"].as_f64()), (&json!("devbox"), Some(40.0)), "and lends none");
}

/// AC-292: a newer reading that lacks a window the machine's own names, still under way, is not taken.
#[test]
fn ac292_a_reading_that_would_take_a_known_window_away_is_not_taken() {
    let w = |minutes: u64, used: f64, resets_at: i64| Window { minutes, used, resets_at: Some(resets_at) };
    let r = Readings::default();
    r.heard("", "claude", vec![w(FIVE_HOURS, 60.0, 900), w(WEEK, 30.0, 5000)], 100, Via::Usage);
    r.heard("devbox", "claude", vec![w(WEEK, 31.0, 5000)], 200, Via::Usage);
    let shown = r.shown();
    assert!(shown["claude"]["from"].is_null() && shown["claude"]["windows"].as_array().unwrap().len() == 2, "its five hours, still under way, stay said");
    r.heard("", "claude", vec![w(FIVE_HOURS, 62.0, 900), w(WEEK, 32.0, 5000)], 300, Via::Usage);
    assert_eq!(r.shown()["hosts"]["devbox"]["claude"]["from"], "", "a reading that names more is taken");
    r.heard("devbox", "claude", vec![w(WEEK, 33.0, 5000)], 1000, Via::Usage);
    assert_eq!(r.shown()["claude"]["from"], "devbox", "its five hours had started anew when devbox read: nothing known goes unsaid");
}

/// AC-292: readings of one account that came in the same second show one number too, the last machine's by name.
#[test]
fn ac292_readings_of_the_same_second_show_one_number() {
    let r = Readings::default();
    let week = |used: f64| vec![Window { minutes: WEEK, used, resets_at: Some(5000) }];
    r.heard("", "codex", week(75.0), 200, Via::Usage);
    r.heard("devbox", "codex", week(77.0), 200, Via::Session);
    r.heard("build", "codex", week(76.0), 200, Via::Usage);
    let shown = r.shown();
    let used = |v: &Value| v["windows"][0]["used"].as_f64();
    assert_eq!((used(&shown["codex"]), shown["codex"]["from"].as_str()), (Some(77.0), Some("devbox")));
    assert_eq!((used(&shown["hosts"]["build"]["codex"]), shown["hosts"]["build"]["codex"]["from"].as_str()), (Some(77.0), Some("devbox")));
    assert!(used(&shown["hosts"]["devbox"]["codex"]) == Some(77.0) && shown["hosts"]["devbox"]["codex"]["from"].is_null(), "its own");
    // the newer by that rule is the one whose shorter window may differ: the older's had reset when both came
    let both = |five: i64| vec![Window { minutes: FIVE_HOURS, used: 10.0, resets_at: Some(five) }, Window { minutes: WEEK, used: 30.0, resets_at: Some(900_000) }];
    let r = Readings::default();
    r.heard("", "claude", both(200), 200, Via::Usage);
    r.heard("devbox", "claude", both(18_200), 200, Via::Usage);
    assert_eq!(r.shown()["claude"]["from"], "devbox", "this Mac's five hours had reset: devbox's new ones are the account's");
    let r = Readings::default();
    r.heard("", "claude", both(18_200), 200, Via::Usage);
    r.heard("devbox", "claude", both(200), 200, Via::Usage);
    assert!(r.shown()["claude"]["from"].is_null(), "devbox's five hours had reset while this Mac's run on: not said to be one account");
}

/// AC-292, AC-304: a kind no longer asked on a machine says so, with its own last reading alone.
#[test]
fn ac292_a_kind_no_longer_asked_on_a_machine_says_so() {
    let r = Readings::default();
    let week = |used: f64| vec![Window { minutes: WEEK, used, resets_at: Some(5000) }];
    let pair = |host: &str, kind: &str| (host.to_string(), kind.to_string());
    r.heard("", "codex", week(75.0), 200, Via::Usage);
    r.heard("devbox", "codex", week(70.0), 100, Via::Session);
    r.failed("devbox", "codex", "codex: not found".into(), 150);
    assert!(r.no_limits("build", "claude", 150));
    assert_eq!(r.shown()["hosts"]["devbox"]["codex"]["from"], "", "not said yet: asked, so the account's newest");
    let here = [pair("", "codex")];
    assert!(r.asked(|_| true, |k| here.contains(k)), "devbox's Codex and build's Claude Code are asked no more: news");
    assert!(!r.asked(|_| true, |k| here.contains(k)), "said again: no news");
    let shown = r.shown();
    assert_eq!(shown["hosts"]["devbox"]["codex"], json!({"at": 100, "windows": week(70.0), "via": "session", "asked": false}), "its own reading, no other machine's, its old failure unsaid");
    assert_eq!(shown["hosts"]["build"]["claude"], json!({"asked": false}), "what its usage command last said there says nothing of now");
    assert!(shown["codex"]["asked"].is_null() && shown["codex"]["windows"][0]["used"] == 75.0);
    assert!(!r.asked(|host| host.is_empty(), |_| true), "a machine whose list is not read stays as it was");
    assert_eq!(r.shown()["hosts"]["devbox"]["codex"]["asked"], false);
    assert!(r.asked(|_| true, |_| true), "a Codex session in devbox's list again");
    assert_eq!(r.shown()["hosts"]["devbox"]["codex"]["failed"]["why"], "codex: not found");
    assert!(r.kept()["hosts"]["devbox"]["codex"].get("asked").is_none(), "not kept: said anew by each beat");
}

#[test]
fn ac168_a_failed_usage_command_is_said_and_the_last_reading_stands() {
    let (r, w) = (Readings::default(), vec![Window { minutes: WEEK, used: 52.0, resets_at: None }]);
    assert!(r.last("", "codex") != Last::Failed);
    r.failed("", "codex", "codex: not found".into(), 50);
    assert_eq!(r.shown(), json!({"codex": {"failed": {"at": 50, "why": "codex: not found"}}}), "never a made-up 0%");
    assert!(r.last("", "codex") == Last::Failed);
    assert!(r.heard("", "claude", w.clone(), 100, Via::Usage));
    r.failed("", "claude", "timed out".into(), 200);
    assert_eq!(r.shown()["claude"]["windows"][0]["used"], 52.0, "the last reading stands");
    assert_eq!(r.shown()["claude"]["failed"]["why"], "timed out");
    assert!(r.heard("", "claude", w, 210, Via::Usage), "the same numbers that clear a failure are news");
    assert!(r.shown()["claude"]["failed"].is_null());
    assert_eq!(r.kept().get("codex"), None, "a failure is not kept");
}

#[test]
fn ac168_an_account_with_no_limits_is_a_state_not_a_failure() {
    let (r, w) = (Readings::default(), vec![Window { minutes: WEEK, used: 52.0, resets_at: None }]);
    r.heard("", "claude", w.clone(), 50, Via::Usage);
    assert!(r.no_limits("", "claude", 100), "the first time: news");
    assert_eq!(r.last("", "claude"), Last::NoLimits, "not a failure: its ask is not retried in ten minutes");
    assert!(!r.no_limits("", "claude", 4000), "said again: no news, no second log line");
    assert_eq!(r.shown(), json!({"claude": {"no_limits": {"at": 4000}}}));
    assert_eq!(r.kept()["claude"]["at"], 50, "the last reading is kept, as a failure's is, but not shown over the state");
    assert!(r.heard("", "claude", w.clone(), 4100, Via::Session), "a session's windows end it: news");
    assert_eq!(r.last("", "claude"), Last::Read);
    assert!(r.shown()["claude"]["no_limits"].is_null());
    assert!(!r.no_limits("", "claude", 4200), "a session said windows: its usage command cannot read them, they stand");
    assert_eq!(r.shown()["claude"]["windows"][0]["used"], 52.0);
    let later = 4100 + WEEK as i64 * 60;
    assert!(r.no_limits("", "claude", later), "no session said any for a week: it begins again, news again");
    r.heard("", "claude", w.clone(), later + 50, Via::Usage);
    assert!(r.no_limits("", "claude", later + 100), "a usage command's own reading does not hold it back");
    r.failed("", "claude", "timed out".into(), 4300);
    assert_eq!(r.last("", "claude"), Last::Failed, "a failed ask: not known now, asked in ten minutes");
    assert!(r.no_limits("", "claude", 4400), "its answer ends the failure and is news");
    assert_eq!(r.last("", "claude"), Last::NoLimits);
    assert!(r.no_limits("devbox", "claude", 4400), "a host's is its own");
}

#[test]
fn ac168_the_store_brings_back_the_last_readings() {
    let r = Readings::default();
    r.heard("", "claude", vec![Window { minutes: WEEK, used: 52.0, resets_at: Some(1795000000) }], 100, Via::Usage);
    let again = Readings::default();
    again.load(&r.kept());
    assert_eq!(again.shown(), r.shown());
    let bad = json!({"claude": {"at": 5, "windows": [{"minutes": 300, "used": 140}]}, "gemini": {"at": 5, "windows": [{"minutes": 300, "used": 1}]},
                     "codex": {"at": -1, "windows": [{"minutes": 300, "used": 1}]}});
    let none = Readings::default();
    none.load(&bad);
    none.load(&json!("not an object"));
    assert_eq!(none.shown(), json!({}), "out of range, an unknown kind, no time: left out");
}

#[test]
fn ac168_whether_an_account_has_limits_outlives_a_failure_and_a_restart() {
    let (r, w) = (Readings::default(), vec![Window { minutes: WEEK, used: 52.0, resets_at: None }]);
    let restarted = |r: &Readings| { let again = Readings::default(); again.load(&r.kept()); again };
    let limited = |r: &Readings, host: &str, kind: &str| r.limited().get(&(host.into(), kind.into())).copied();
    r.failed("", "claude", "not found".into(), 50);
    assert_eq!((r.limited().len(), r.kept()), (0, json!({})), "a failure says nothing of the account");
    assert!(r.no_limits("", "claude", 100));
    r.failed("", "claude", "timed out".into(), 200);
    assert_eq!(limited(&r, "", "claude"), Some(false), "the last known stands over a failure");
    let again = restarted(&r);
    assert_eq!((limited(&again, "", "claude"), again.shown()), (Some(false), json!({"claude": {"no_limits": {"at": 100}}})));
    assert!(r.heard("", "claude", w.clone(), 300, Via::Usage), "windows read end it, a failure between or not");
    assert_eq!((limited(&r, "", "claude"), limited(&restarted(&r), "", "claude")), (Some(true), Some(true)));
    r.failed("", "claude", "timed out".into(), 400);
    assert_eq!(limited(&r, "", "claude"), Some(true));
    assert!(r.no_limits("devbox", "claude", 500));
    assert_eq!((limited(&r, "devbox", "claude"), limited(&r, "", "claude"), limited(&r, "", "codex")), (Some(false), Some(true), None), "each machine's and kind's own");
    // A session's windows heard since the start are newer than what the store kept.
    let late = Readings::default();
    late.heard("devbox", "claude", w, 600, Via::Session);
    late.load(&r.kept());
    assert_eq!((limited(&late, "devbox", "claude"), late.last("devbox", "claude")), (Some(true), Last::Read));
}
