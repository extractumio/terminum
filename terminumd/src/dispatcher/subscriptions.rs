// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A subscription's windows (`terminum-dispatcher.md` AC-168): how much of each, five hours and a week,
//! its agent's account has used, as a session of that kind last read them. Claude Code says them only to a
//! status line command (`terminum statusline`), Codex in its log's token counts (`terminum hook`); both send
//! numbers alone, as a `Limits` event. Each kind's usage command also says them (usageask.rs). Kept per kind,
//! in the store: a restart shows the last reading, faded once old.

use std::collections::BTreeMap;

use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{json, Value};

/// The most windows one reading holds; past them a made-up event is not kept.
const MOST_WINDOWS: usize = 4;
/// The longest window a reading may name: a month of 31 days, in minutes.
const LONGEST: u64 = 31 * 24 * 60;
/// The two windows the plans have, in minutes.
pub const FIVE_HOURS: u64 = 5 * 60;
pub const WEEK: u64 = 7 * 24 * 60;
/// A reading of the same numbers moves its time no oftener: a status line redraws far more often.
const FRESH: i64 = 600;
/// Two reads of one reset time differ by no more: Codex says it a second apart.
const SAME_RESET: i64 = 60;

/// One window of a reading: its length, the percent used, when it starts anew (Unix seconds).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Window {
    pub minutes: u64,
    pub used: f64,
    pub resets_at: Option<i64>,
}

/// A window's name by its length, as the board says it: 5h, week, 1d.
pub fn label(minutes: u64) -> String {
    if minutes == WEEK { "week".into() } else if minutes.is_multiple_of(1440) { format!("{}d", minutes / 1440) } else { format!("{}h", (minutes as f64 / 60.0).round()) }
}

/// A time as Unix seconds, as both agents say it; a number past 10^11 is taken for milliseconds.
fn seconds(v: &Value) -> Option<i64> {
    let n = v.as_f64()?;
    let n = if n > 1e11 { n / 1000.0 } else { n };
    (n.is_finite() && n > 0.0 && n < 1e10).then_some(n as i64)
}

/// A window as an event says it; None when any number is out of its range.
pub(super) fn window(minutes: Option<u64>, used: Option<f64>, resets: &Value) -> Option<Window> {
    let (minutes, used) = (minutes.filter(|m| (1..=LONGEST).contains(m))?, used.filter(|u| u.is_finite() && (0.0..=100.0).contains(u))?);
    let resets_at = if resets.is_null() { None } else { Some(seconds(resets)?) };
    Some(Window { minutes, used, resets_at })
}

/// The windows of a `Limits` event (`[{minutes, used, resets_at}]`); None when it holds none, too many, or one out of range:
/// the whole event is dropped then.
pub fn of_event(ev: &Value) -> Option<Vec<Window>> {
    let list = ev["windows"].as_array().filter(|l| !l.is_empty() && l.len() <= MOST_WINDOWS)?;
    list.iter().map(|w| window(w["minutes"].as_u64(), w["used"].as_f64(), &w["resets_at"])).collect()
}

/// Those of `found` that are windows; None when none is.
fn some(found: impl Iterator<Item = Option<Window>>) -> Option<Vec<Window>> {
    let found: Vec<Window> = found.flatten().collect();
    (!found.is_empty()).then_some(found)
}

/// Claude Code's status line input: `rate_limits.five_hour` and `seven_day`, each `used_percentage` and `resets_at`.
/// None when it has neither (an API key, Bedrock, Vertex, before its first answer).
pub fn of_claude(input: &Value) -> Option<Vec<Window>> {
    let limits = &input["rate_limits"];
    some([("five_hour", FIVE_HOURS), ("seven_day", WEEK)].iter().map(|(k, minutes)| window(Some(*minutes), limits[*k]["used_percentage"].as_f64(), &limits[*k]["resets_at"])))
}

/// Codex's `rate_limits` of a token count: `primary` and `secondary`, each `used_percent`, `window_minutes`, `resets_at`.
pub fn of_codex(limits: &Value) -> Option<Vec<Window>> {
    some(["primary", "secondary"].iter().map(|k| window(limits[*k]["window_minutes"].as_u64(), limits[*k]["used_percent"].as_f64(), &limits[*k]["resets_at"])))
}

/// What said a reading: a session (its status line, its hook) or its kind's usage command.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    Session,
    Usage,
}

/// How a kind's last usage ask ended (`Readings::last`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Last {
    /// it read windows, or was not asked yet
    Read,
    /// it failed (AC-168)
    Failed,
    /// its account has no subscription limits: a lasting state, asked hourly at most
    NoLimits,
}

/// One kind's last reading, when it came and what said it; when and why its usage command last failed; and when its
/// usage command last said the account has no subscription limits (an API key): a lasting state, not a failure.
#[derive(Default)]
struct Entry {
    reading: Option<Reading>,
    failed: Option<(i64, String)>,
    no_limits: Option<i64>,
}

/// What is known of each kind's windows, by machine: `(host, kind)`, "" for this Mac (AC-168, AC-292).
#[derive(Default)]
pub struct Readings(Mutex<BTreeMap<(String, String), Entry>>);

/// A reading: when it came, its windows, what said it.
type Reading = (i64, Vec<Window>, Via);

/// Whether two readings are of one account (AC-292): their longest window is the same and resets at the same time,
/// and so does a shorter one both name, unless the older reading's had started anew when the newer was read. Nothing
/// an agent says names its account; a window's reset time is the account's own. A window one of them lacks, or
/// one with no reset time, says nothing.
fn one_account(a: &Reading, b: &Reading) -> bool {
    let (older, newer) = if a.0 <= b.0 { (a, b) } else { (b, a) };
    let longest = |r: &Reading| r.1.iter().map(|w| w.minutes).max();
    let (Some(long), true) = (longest(a), longest(a) == longest(b)) else { return false };
    older.1.iter().all(|w| {
        let Some(o) = newer.1.iter().find(|o| o.minutes == w.minutes) else { return true };
        match (w.resets_at, o.resets_at) {
            (Some(x), Some(y)) => (x - y).abs() <= SAME_RESET || (w.minutes != long && x <= newer.0),
            _ => w.minutes != long,
        }
    })
}

/// The reading machine `host` shows for `kind`: the newest of its account's, read on whichever machine (AC-292),
/// and that machine; its `own` when no other machine's is of the same account and newer.
fn newest<'a>(all: &'a BTreeMap<(String, String), Entry>, host: &'a str, kind: &str, own: &'a Reading) -> (&'a str, &'a Reading) {
    all.iter().filter(|((_, k), _)| k == kind).filter_map(|((h, _), e)| Some((h.as_str(), e.shown()?)))
        .filter(|(_, r)| r.0 > own.0 && one_account(r, own))
        .max_by_key(|(_, r)| r.0).unwrap_or((host, own))
}

impl Entry {
    /// Its reading as pages have it: none over an account that has no subscription limits.
    fn shown(&self) -> Option<&Reading> {
        self.reading.as_ref().filter(|_| self.no_limits.is_none())
    }
}

/// A reading as pages and the store have it.
fn row(at: i64, windows: &[Window], via: Via) -> Value {
    json!({"at": at, "windows": windows, "via": via})
}

/// `{kind: …}` for this Mac's, with `hosts: {host: {kind: …}}` for each host's: the shape the store and pages keep.
fn nested(rows: impl Iterator<Item = ((String, String), Value)>) -> Value {
    let mut out = json!({});
    for ((host, kind), v) in rows {
        // an index into null makes the object it names
        if host.is_empty() { out[kind.as_str()] = v } else { out["hosts"][host.as_str()][kind.as_str()] = v }
    }
    out
}

impl Readings {
    /// A reading of `kind` on `host` ("" for this Mac) came at `at` from `via`: it replaces the last when its numbers
    /// differ or the last is `FRESH` old. Whether it did: pages are told then. A reading also ends the account's
    /// having no limits, and a usage command's its failure: both are news.
    pub fn heard(&self, host: &str, kind: &str, windows: Vec<Window>, at: i64, via: Via) -> bool {
        let mut all = self.0.lock();
        let e = all.entry((host.to_string(), kind.to_string())).or_default();
        let ended_no_limits = e.no_limits.take().is_some();
        let ended_failure = via == Via::Usage && e.failed.take().is_some();
        let cleared = ended_no_limits || ended_failure;
        if e.reading.as_ref().is_some_and(|(was_at, was, _)| *was == windows && at - was_at < FRESH) {
            return cleared;
        }
        e.reading = Some((at, windows, via));
        true
    }

    /// `kind`'s usage command on `host` failed at `at`, for `why`: the last reading stands, and its window says why.
    /// What it said of the account's limits before is not known now.
    pub fn failed(&self, host: &str, kind: &str, why: String, at: i64) {
        let mut all = self.0.lock();
        let e = all.entry((host.to_string(), kind.to_string())).or_default();
        (e.failed, e.no_limits) = (Some((at, why)), None);
    }

    /// `kind`'s usage command on `host` said at `at` that the account has no subscription limits: a state that
    /// ends the failure and shows over any older reading. Whether it began now: pages and the log are told then.
    /// Not so while a session's reading is under a week old: the account has limits, its usage command only
    /// cannot read them (Claude Code signed in by a long-lived token answers a cost line), and the reading stands.
    pub fn no_limits(&self, host: &str, kind: &str, at: i64) -> bool {
        let mut all = self.0.lock();
        let e = all.entry((host.to_string(), kind.to_string())).or_default();
        if e.reading.as_ref().is_some_and(|(was_at, _, via)| *via == Via::Session && at - was_at < WEEK as i64 * 60) {
            e.failed = None;
            return false;
        }
        let began = e.no_limits.is_none() || e.failed.is_some();
        (e.no_limits, e.failed) = (Some(at), None);
        began
    }

    /// How `kind`'s last usage ask on `host` ended, as the next ask's timing needs it: a failure, or the account's having no
    /// subscription limits, else neither (the two never stand together).
    pub fn last(&self, host: &str, kind: &str) -> Last {
        match self.0.lock().get(&(host.to_string(), kind.to_string())) {
            Some(e) if e.failed.is_some() => Last::Failed,
            Some(e) if e.no_limits.is_some() => Last::NoLimits,
            _ => Last::Read,
        }
    }

    /// One kind's last validated windows on this Mac, for consumers inside terminumd.
    pub(crate) fn latest(&self, kind: &str) -> Option<(i64, Vec<Window>)> {
        let all = self.0.lock();
        let (at, windows, _) = all.get(&(String::new(), kind.to_string()))?.reading.as_ref()?;
        Some((*at, windows.clone()))
    }

    /// The readings as the store keeps them, by kind `{at, windows, via}`, a host's under `hosts`: failures are not kept.
    pub fn kept(&self) -> Value {
        let all = self.0.lock();
        nested(all.iter().filter_map(|(k, e)| e.reading.as_ref().map(|(at, w, via)| (k.clone(), row(*at, w, *via)))))
    }

    /// As pages show them: `kept`'s shape, with `{failed: {at, why}}` where a usage command failed and
    /// `{no_limits: {at}}` alone, over any older reading, where the account has no subscription limits. Machines of
    /// one account show its newest reading, `from` naming the other machine that read it ("" for this Mac).
    pub fn shown(&self) -> Value {
        let all = self.0.lock();
        nested(all.iter().map(|(k, e)| {
            let mut v = e.shown().map_or_else(|| json!({}), |own| {
                let (from, (at, w, via)) = newest(&all, &k.0, &k.1, own);
                let mut v = row(*at, w, *via);
                if from != k.0 {
                    v["from"] = json!(from);
                }
                v
            });
            if let Some((at, why)) = &e.failed {
                v["failed"] = json!({"at": at, "why": why});
            }
            if let Some(at) = e.no_limits {
                v["no_limits"] = json!({"at": at});
            }
            (k.clone(), v)
        }))
    }

    /// The readings the store kept (`kept`), each judged as an event's: one out of range, or of a kind terminum
    /// does not know, is left out; a reading heard since stands.
    pub fn load(&self, kept: &Value) {
        let Some(all) = kept.as_object() else { return };
        let mut entries = self.0.lock();
        let hosts = all.get("hosts").and_then(Value::as_object).into_iter().flatten()
            .filter_map(|(h, kinds)| kinds.as_object().map(|k| (h.clone(), k)));
        for (host, kinds) in std::iter::once((String::new(), all)).chain(hosts) {
            for (kind, r) in kinds.iter().filter(|(k, _)| crate::tmux::hookstate::agent(k).is_some()) {
                let (Some(at), Some(windows)) = (r["at"].as_i64().filter(|a| *a > 0), of_event(r)) else { continue };
                let via = if r["via"] == "usage" { Via::Usage } else { Via::Session };
                entries.entry((host.clone(), kind.clone())).or_default().reading.get_or_insert((at, windows, via));
            }
        }
    }
}

#[cfg(test)]
mod tests {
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
}
