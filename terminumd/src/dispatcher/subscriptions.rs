// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A subscription's windows (`terminum-dispatcher.md` AC-168): how much of each, five hours and a week,
//! its agent's account has used, as a session of that kind last read them. Claude Code says them only to a
//! status line command (`terminum statusline`), Codex in its log's token counts (`terminum hook`); both send
//! numbers alone, as a `Limits` event. Each kind's usage command also says them (usageask.rs). Kept per kind,
//! in the store: a restart shows the last reading, faded once old. Whether an account has limits at all also tells
//! the Supervisor if a run's list price is ever paid (`Readings::limited`, terminum-supervisor.md AC-213).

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
    /// the last known of the account: windows read end it, a failure since only hides it (`Entry::no_limits`)
    unlimited: Option<i64>,
    /// nothing asks its kind on its machine any more (`Readings::asked`); not said yet: asked
    unasked: bool,
}

/// What is known of each kind's windows, by machine: `(host, kind)`, "" for this Mac (AC-168, AC-292).
#[derive(Default)]
pub struct Readings(Mutex<BTreeMap<(String, String), Entry>>);

/// A reading: when it came, its windows, what said it.
type Reading = (i64, Vec<Window>, Via);

/// Whether two readings are of one account (AC-292): their longest window is the same and resets at the same time,
/// and so does a shorter one both name, unless the older reading's had started anew when the newer was read. Nothing
/// an agent says names its account; a window's reset time is the account's own. A window one of them lacks, or
/// one with no reset time, says nothing. Of two of the same second `b` is the newer.
fn one_account(a: &Reading, b: &Reading) -> bool {
    let (older, newer) = if a.0 <= b.0 { (a, b) } else { (b, a) };
    let longest = |r: &Reading| r.1.iter().map(|w| w.minutes).max();
    let Some(long) = longest(a).filter(|m| longest(b) == Some(*m)) else { return false };
    older.1.iter().all(|w| {
        let Some(o) = newer.1.iter().find(|o| o.minutes == w.minutes) else { return true };
        match (w.resets_at, o.resets_at) {
            (Some(x), Some(y)) => (x - y).abs() <= SAME_RESET || (w.minutes != long && x <= newer.0),
            _ => w.minutes != long,
        }
    })
}

/// A reading of `kind` newer than `host`'s `own` and of the same account (AC-292), the newest, with the machine
/// that read it; none: its own is what it shows. Of readings of the same second the last machine's by name is the
/// newer, so they too show one number. One that lacks a window `own` names, still under way when it came, is not
/// taken: a window the account has would go unsaid.
fn newer<'a>(all: &'a BTreeMap<(String, String), Entry>, (host, kind): &(String, String), own: &Reading) -> Option<(&'a str, &'a Reading)> {
    let names_all = |r: &Reading| own.1.iter().all(|w| w.resets_at.is_some_and(|x| x <= r.0) || r.1.iter().any(|o| o.minutes == w.minutes));
    all.iter().filter(|((_, k), _)| k == kind).filter_map(|((h, _), e)| Some((h.as_str(), e.shown()?)))
        .filter(|(h, r)| (r.0, *h) > (own.0, host.as_str()) && one_account(own, r) && names_all(r))
        .max_by_key(|(h, r)| (r.0, *h))
}

impl Entry {
    /// Its reading as pages have it: none over an account that has no subscription limits.
    fn shown(&self) -> Option<&Reading> {
        self.reading.as_ref().filter(|_| self.no_limits().is_none())
    }

    /// When its usage command last said the account has none, unless an ask failed since.
    fn no_limits(&self) -> Option<i64> {
        self.unlimited.filter(|_| self.failed.is_none())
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
        let ended_no_limits = e.unlimited.take().is_some();
        let ended_failure = via == Via::Usage && e.failed.take().is_some();
        let cleared = ended_no_limits || ended_failure;
        if e.reading.as_ref().is_some_and(|(was_at, was, _)| *was == windows && at - was_at < FRESH) {
            return cleared;
        }
        e.reading = Some((at, windows, via));
        true
    }

    /// `kind`'s usage command on `host` failed at `at`, for `why`: the last reading stands, and its window says why.
    /// What it said of the account's limits before is not shown until it says it again.
    pub fn failed(&self, host: &str, kind: &str, why: String, at: i64) {
        self.0.lock().entry((host.to_string(), kind.to_string())).or_default().failed = Some((at, why));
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
        let began = e.no_limits().is_none();
        (e.unlimited, e.failed) = (Some(at), None);
        began
    }

    /// Where each kind is asked now (usageask.rs's beat, AC-292): of the machines whose session list is `read`, an
    /// entry is asked when `asked` says so of its machine and kind; of another machine it stays as it was. Whether
    /// any changed: pages are told then.
    pub fn asked(&self, read: impl Fn(&str) -> bool, asked: impl Fn(&(String, String)) -> bool) -> bool {
        let mut changed = false;
        for (k, e) in self.0.lock().iter_mut().filter(|(k, _)| read(&k.0)) {
            let unasked = !asked(k);
            changed |= e.unasked != unasked;
            e.unasked = unasked;
        }
        changed
    }

    /// How `kind`'s last usage ask on `host` ended, as the next ask's timing needs it: a failure, or the account's having no
    /// subscription limits, else neither (the two never stand together).
    pub fn last(&self, host: &str, kind: &str) -> Last {
        match self.0.lock().get(&(host.to_string(), kind.to_string())) {
            Some(e) if e.failed.is_some() => Last::Failed,
            Some(e) if e.no_limits().is_some() => Last::NoLimits,
            _ => Last::Read,
        }
    }

    /// One kind's last validated windows on this Mac, for consumers inside terminumd.
    pub(crate) fn latest(&self, kind: &str) -> Option<(i64, Vec<Window>)> {
        let all = self.0.lock();
        let (at, windows, _) = all.get(&(String::new(), kind.to_string()))?.reading.as_ref()?;
        Some((*at, windows.clone()))
    }

    /// Whether the account of `kind` on `host` ("" for this Mac) has subscription limits, as its sessions or its usage
    /// command last said, however long ago; None when nothing ever said.
    pub(crate) fn limited(&self, host: &str, kind: &str) -> Option<bool> {
        let all = self.0.lock();
        let e = all.get(&(host.to_string(), kind.to_string()))?;
        if e.unlimited.is_some() { Some(false) } else { e.reading.as_ref().map(|_| true) }
    }

    /// Whether any account known here has subscription limits.
    pub(crate) fn any_limited(&self) -> bool {
        self.0.lock().values().any(|e| e.unlimited.is_none() && e.reading.is_some())
    }

    /// The readings as the store keeps them, by kind `{at, windows, via}`, a host's under `hosts`, with
    /// `no_limits: {at}` where the account was last said to have none: failures are not kept.
    pub fn kept(&self) -> Value {
        let all = self.0.lock();
        nested(all.iter().filter(|(_, e)| e.reading.is_some() || e.unlimited.is_some()).map(|(k, e)| {
            let mut v = e.reading.as_ref().map_or_else(|| json!({}), |(at, w, via)| row(*at, w, *via));
            if let Some(at) = e.unlimited {
                v["no_limits"] = json!({"at": at});
            }
            (k.clone(), v)
        }))
    }

    /// As pages show them: `kept`'s shape, with `{failed: {at, why}}` where a usage command failed and
    /// `{no_limits: {at}}` alone, over any older reading, where the account has no subscription limits. Machines of
    /// one account show its newest reading, `from` naming the other machine that read it ("" for this Mac). A kind
    /// no longer asked on its machine says so (`asked: false`) with its own last reading alone: what its usage
    /// command last said there, a failure or no limits, says nothing of now.
    pub fn shown(&self) -> Value {
        let all = self.0.lock();
        nested(all.iter().map(|(k, e)| {
            let mut v = e.shown().map_or_else(|| json!({}), |own| {
                let lent = newer(&all, k, own).filter(|_| !e.unasked);
                let (at, w, via) = lent.map_or(own, |(_, r)| r);
                let mut v = row(*at, w, *via);
                if let Some((from, _)) = lent {
                    v["from"] = json!(from);
                }
                v
            });
            if e.unasked {
                v["asked"] = json!(false);
                return (k.clone(), v);
            }
            if let Some((at, why)) = &e.failed {
                v["failed"] = json!({"at": at, "why": why});
            }
            if let Some(at) = e.no_limits() {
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
                let time = |v: &Value| v["at"].as_i64().filter(|a| *a > 0);
                let via = if r["via"] == "usage" { Via::Usage } else { Via::Session };
                let (reading, unlimited) = (time(r).zip(of_event(r)).map(|(at, windows)| (at, windows, via)), time(&r["no_limits"]));
                if reading.is_none() && unlimited.is_none() { continue }
                let e = entries.entry((host.clone(), kind.clone())).or_default();
                if e.reading.is_none() && e.unlimited.is_none() {
                    e.unlimited = unlimited;
                }
                if e.reading.is_none() { e.reading = reading; }
            }
        }
    }
}

#[cfg(test)]
#[path = "subscriptions_tests.rs"]
mod tests;
