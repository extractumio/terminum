// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What sessions spent (`terminum-dispatcher.md` AC-129, AC-143): a hook reports its session's totals, each
//! model's apart, the store keeps what grew of each, counted once; a task shows its sessions' sum, an agent
//! its last 7 and 30 days. Dollars are worked out when shown, so a corrected price corrects every row.

use std::collections::{BTreeMap, HashMap};

use rusqlite::Transaction;
use serde_json::{json, Value};

use crate::tasks::ops::{rows, sql};

/// What a session reports: its totals so far.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Totals {
    pub input: i64,
    pub output: i64,
    pub cache_write: i64,
    /// of `cache_write`, what is kept an hour: priced higher
    pub cache_write_1h: i64,
    pub cache_read: i64,
}

/// Past this a number is no count of tokens: SQLite's integers hold it, a made-up hook's cannot overflow.
const MOST: u64 = 1 << 52;

/// The longest model name kept: the hook's and the store's.
pub const MOST_MODEL: usize = 60;

/// The most models one report says apart; past them a made-up hook's are not kept.
const MOST_MODELS: usize = 16;

/// A model's name as a hook may say it: kept only in this shape.
fn good_model(m: &str) -> bool {
    !m.is_empty() && m.len() <= MOST_MODEL && m.chars().all(|c| c.is_ascii_alphanumeric() || "-._[]".contains(c))
}

/// Each model's totals of a hook's report, `""` for none named; `None` when its whole is not known. A report
/// that says no models, as an older terminum's hook, is one model's: the one it names.
pub fn by_model(t: &Value) -> Option<Models> {
    let whole = Totals::of(t)?;
    let name = |v: &Value| v["model"].as_str().filter(|m| good_model(m)).unwrap_or_default().to_string();
    let Some(models) = t["models"].as_array() else { return Some(BTreeMap::from([(name(t), whole)])) };
    let mut out = Models::new();
    for (m, n) in models.iter().take(MOST_MODELS).filter_map(|v| Some((name(v), Totals::of(v)?))) {
        let sum = out.entry(m).or_default();
        *sum = *sum + n;
    }
    Some(out)
}

/// Each model's totals, `""` for none named.
pub type Models = BTreeMap<String, Totals>;

impl Totals {
    /// A hook's numbers; `None` when one is missing.
    pub fn of(t: &Value) -> Option<Totals> {
        let n = |k: &str| t[k].as_u64().map(|v| v.min(MOST) as i64);
        let cache_write = n("cache_write").unwrap_or(0);
        Some(Totals { input: n("input")?, output: n("output")?, cache_write, cache_write_1h: n("cache_write_1h").unwrap_or(0).min(cache_write), cache_read: n("cache_read")? })
    }

    fn fields(&self) -> [i64; 5] {
        [self.input, self.output, self.cache_write, self.cache_write_1h, self.cache_read]
    }

    fn from_fields([input, output, cache_write, cache_write_1h, cache_read]: [i64; 5]) -> Totals {
        Totals { input, output, cache_write, cache_write_1h, cache_read }
    }

    /// Tokens that count against a limit: cache reads are not (AC-143).
    pub fn counted(&self) -> i64 {
        self.input + self.output + self.cache_write
    }

    /// As the hook says them.
    pub fn json(&self) -> Value {
        json!({"input": self.input, "output": self.output, "cache_write": self.cache_write, "cache_write_1h": self.cache_write_1h, "cache_read": self.cache_read})
    }

    /// As the board shows them: with the tokens that count, so the Page adds nothing up.
    pub fn shown(&self) -> Value {
        let mut v = self.json();
        v["counted"] = json!(self.counted());
        v
    }
}

/// Whether `used` tokens reach a `limit`, which is in millions of them.
pub(crate) fn over(used: i64, limit: Option<f64>) -> bool {
    limit.is_some_and(|most| used as f64 >= most * 1e6)
}

impl std::iter::Sum for Totals {
    fn sum<I: Iterator<Item = Totals>>(all: I) -> Totals {
        all.fold(Totals::default(), |a, t| a + t)
    }
}

impl std::ops::Add for Totals {
    type Output = Totals;
    fn add(self, o: Totals) -> Totals {
        let (a, b) = (self.fields(), o.fields());
        Totals::from_fields(std::array::from_fn(|i| a[i].saturating_add(b[i])))
    }
}

/// Whether a total fell since `seen`: a /clear began anew.
pub(crate) fn fell(seen: Totals, now: Totals) -> bool {
    now.fields().iter().zip(seen.fields()).any(|(n, s)| *n < s)
}

/// What grew since `seen`; all of `now` when a total fell, nothing when nothing grew.
pub(crate) fn grown(seen: Totals, now: Totals) -> Totals {
    if fell(seen, now) {
        return now;
    }
    let (s, n) = (seen.fields(), now.fields());
    Totals::from_fields(std::array::from_fn(|i| n[i] - s[i]))
}

pub(crate) const TOTALS: &str = "input, output, cache_write, cache_write_1h, cache_read";

pub(crate) fn totals_at(r: &rusqlite::Row, i: usize) -> rusqlite::Result<Totals> {
    Ok(Totals::from_fields([r.get(i)?, r.get(i + 1)?, r.get(i + 2)?, r.get(i + 3)?, r.get(i + 4)?]))
}

/// A report of run `run`, each model's totals: what grew of each is kept, and the run remembers what it has
/// heard. When the whole fell (a /clear), each model's whole is new and what it heard before goes; `same`:
/// whether the report is of the agent's session the last one counted was (None: not known), and a fall
/// within one session is an older read come late, which counts nothing (D17).
pub fn heard(tx: &Transaction, run: &str, agent: &str, now: &Models, at: i64, same: Option<bool>) -> Result<(), String> {
    let seen = seen_models(tx, run)?;
    heard_from(tx, run, agent, now, at, same, seen)
}

fn seen_models(tx: &Transaction, run: &str) -> Result<Models, String> {
    Ok(rows(tx, &format!("SELECT model, {TOTALS} FROM run_seen WHERE run = ?1"), [run],
        |r| Ok((r.get(0)?, totals_at(r, 1)?)))?.into_iter().collect())
}

fn sum(of: &Models) -> Totals { of.values().copied().sum() }

/// A round has one confirmed conversation. Return whether the reading grew; an older one is ignored.
/// Codex names the current model beside a conversation-wide total, so a model change can attribute
/// only the newly reported tokens to the new model. Claude reports separate totals per model.
pub(super) fn heard_round(tx: &Transaction, run: &str, agent: &str, mut now: Models, at: i64, codex: bool) -> Result<Option<bool>, String> {
    let seen = seen_models(tx, run)?;
    let (before, after) = (sum(&seen), sum(&now));
    if fell(before, after) { return Ok(None); }
    if before == after { return Ok(Some(false)); }
    if codex && now.len() == 1 {
        let (model, _) = now.pop_first().expect("one model");
        now.clone_from(&seen);
        let assigned = now.entry(model).or_default();
        *assigned = *assigned + grown(before, after);
    } else if seen.iter().any(|(model, old)| fell(*old, now.get(model).copied().unwrap_or_default())) {
        return Ok(None);
    }
    heard_from(tx, run, agent, &now, at, Some(true), seen)?;
    Ok(Some(true))
}

fn heard_from(tx: &Transaction, run: &str, agent: &str, now: &Models, at: i64, same: Option<bool>, seen: Models) -> Result<(), String> {
    let anew = fell(sum(&seen), sum(now));
    if anew && same == Some(true) {
        return Ok(());
    }
    let grew: Vec<(&String, Totals, Totals)> = now.iter()
        .map(|(m, t)| (m, *t, grown(if anew { Totals::default() } else { seen.get(m).copied().unwrap_or_default() }, *t)))
        .filter(|(.., d)| *d != Totals::default()).collect();
    if anew {
        tx.execute("DELETE FROM run_seen WHERE run = ?1", [run]).map_err(sql)?;
    }
    let mut add = tx.prepare_cached(&format!("INSERT INTO usage (run, agent_id, at, model, {TOTALS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)")).map_err(sql)?;
    let mut keep = tx.prepare_cached(&format!("INSERT OR REPLACE INTO run_seen (run, model, {TOTALS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)")).map_err(sql)?;
    for (model, t, d) in grew {
        add.execute(rusqlite::params![run, agent, at, (!model.is_empty()).then_some(model), d.input, d.output, d.cache_write, d.cache_write_1h, d.cache_read]).map_err(sql)?;
        keep.execute(rusqlite::params![run, model, t.input, t.output, t.cache_write, t.cache_write_1h, t.cache_read]).map_err(sql)?;
    }
    Ok(())
}

/// A run going on from `from` in the same conversation has heard what it had heard (AC-122): `to` is new.
pub fn carry(tx: &Transaction, from: &str, to: &str) -> Result<(), String> {
    tx.execute(&format!("INSERT INTO run_seen (run, model, {TOTALS}) SELECT ?2, model, {TOTALS} FROM run_seen WHERE run = ?1"), (from, to)).map(drop).map_err(sql)
}

/// List prices in dollars per million tokens: input, output, cache read. Anthropic's (cached 2026-10-06): a cache
/// write is 1.25 times input, 2 times for one kept an hour. OpenAI's standard ones up to 272K input tokens (cached
/// 2026-11-09), for Codex. The longest id that begins the model's name is its, where a dash, a bracket or the
/// name's end follows it: gpt-5.7-sol is not gpt-5.
const PRICES: &[(&str, f64, f64, f64)] = &[
    ("claude-fable-5-1", 10.0, 50.0, 0.25),
    ("claude-mythos-5-1", 10.0, 50.0, 0.25),
    ("claude-fable-5", 10.0, 50.0, 1.0),
    ("claude-opus-5-5", 4.0, 20.0, 0.20),
    ("claude-opus-5", 5.0, 25.0, 0.50),
    ("claude-opus-4-8", 5.0, 25.0, 0.50),
    ("claude-opus-4-7", 5.0, 25.0, 0.50),
    ("claude-opus-4-6", 5.0, 25.0, 0.50),
    ("claude-sonnet-5-5", 2.0, 10.0, 0.20),
    ("claude-sonnet-5", 2.0, 10.0, 0.20),
    ("claude-sonnet-4-6", 3.0, 15.0, 0.30),
    ("claude-haiku-5-5", 0.10, 0.50, 0.01),
    ("claude-haiku-4-5", 1.0, 5.0, 0.10),
    ("gpt-6-astra", 10.0, 50.0, 1.0),
    ("gpt-6.1-sol", 2.0, 10.0, 0.10),
    ("gpt-6.1-terra", 1.0, 5.0, 0.05),
    ("gpt-6-sol", 2.0, 10.0, 0.20),
    ("gpt-6-luna", 0.10, 0.50, 0.01),
    ("gpt-5.6-sol", 4.0, 20.0, 0.40),
    ("gpt-5.6-terra", 2.0, 12.0, 0.20),
    ("gpt-5.6-luna", 0.20, 1.20, 0.02),
    ("gpt-5.5", 5.0, 30.0, 0.50),
    ("gpt-5.4", 2.50, 15.0, 0.25),
    ("gpt-5.4-mini", 0.75, 4.50, 0.075),
    ("gpt-5.3-codex", 1.75, 14.0, 0.175),
    ("gpt-5.2", 1.75, 14.0, 0.175),
    ("gpt-5.1", 1.25, 10.0, 0.125),
];

/// An estimate at list prices, when the model is one terminum knows.
pub fn dollars(t: &Totals, model: &str) -> Option<f64> {
    let named = |id: &str| model.strip_prefix(id).is_some_and(|rest| rest.is_empty() || rest.starts_with(['-', '[']));
    let (_, input, output, read) = PRICES.iter().filter(|(id, ..)| named(id)).max_by_key(|(id, ..)| id.len())?;
    let (short, hour) = ((t.cache_write - t.cache_write_1h) as f64, t.cache_write_1h as f64);
    Some((t.input as f64 * input + t.output as f64 * output + (short * 1.25 + hour * 2.0) * input + t.cache_read as f64 * read) / 1e6)
}

/// What each of `keys` spent in every session it was in: the sums, dollars when every model's price is known, and
/// the other tasks it shared a session with (AC-129).
pub fn of_tasks(tx: &Transaction, keys: &[&str]) -> Result<HashMap<String, Value>, String> {
    let listed = super::runs::listed_keys(keys);
    let by: Vec<(String, Option<String>, Totals)> = rows(tx, "SELECT m.task, u.model, sum(u.input), sum(u.output), sum(u.cache_write), sum(u.cache_write_1h), sum(u.cache_read)
        FROM run_tasks m JOIN usage u ON u.run = m.run WHERE m.task IN (SELECT value FROM json_each(?1)) GROUP BY m.task, u.model",
        [&listed], |r| Ok((r.get(0)?, r.get(1)?, totals_at(r, 2)?)))?;
    let mut out: HashMap<String, (Totals, Option<f64>)> = HashMap::new();
    for (task, model, t) in by {
        let usd = model.as_deref().and_then(|m| dollars(&t, m));
        let (sum, cost) = out.entry(task).or_insert((Totals::default(), Some(0.0)));
        *sum = *sum + t;
        *cost = cost.zip(usd).map(|(a, b)| a + b);
    }
    let shared: Vec<(String, String)> = rows(tx, "SELECT DISTINCT m.task, x.slug, x.number FROM run_tasks m JOIN run_tasks o ON o.run = m.run AND o.task != m.task
        JOIN tasks x ON x.id = o.task WHERE m.task IN (SELECT value FROM json_each(?1)) AND EXISTS (SELECT 1 FROM usage u WHERE u.run = m.run) ORDER BY x.number",
        [&listed], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let mut with: HashMap<String, Vec<String>> = HashMap::new();
    for (task, number) in shared {
        with.entry(task).or_default().push(number);
    }
    Ok(out.into_iter().map(|(task, (t, usd))| {
        let mut v = t.shown();
        v["usd"] = json!(usd);
        v["with"] = json!(with.remove(&task).unwrap_or_default());
        (task, v)
    }).collect())
}

/// What each agent spent in the last 7 and 30 days, of every project: tokens that count (AC-143).
pub fn of_agents(tx: &Transaction, now: i64) -> Result<HashMap<String, (i64, i64)>, String> {
    let (week, month) = (now - 7 * 86_400, now - 30 * 86_400);
    Ok(rows(tx, "SELECT agent_id, sum(CASE WHEN at >= ?1 THEN input + output + cache_write ELSE 0 END), sum(input + output + cache_write) FROM usage WHERE at >= ?2 GROUP BY agent_id",
            (week, month), |r| Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?))))?.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatcher::runs::{self, Run};
    use crate::tasks::ops::{self, NewTask};
    use crate::tasks::store::{Store, HUMAN};

    fn t(input: i64, output: i64, cache_write: i64, cache_read: i64) -> Totals {
        Totals { input, output, cache_write, cache_read, ..Totals::default() }
    }

    /// One model's report, or none named.
    fn one(model: Option<&str>, t: Totals) -> Models {
        Models::from([(model.unwrap_or_default().to_string(), t)])
    }

    fn run_of(tx: &Transaction, agent: &str, tasks: &[String]) -> String {
        runs::add(tx, &Run { agent_id: agent.into(), kind: "claude".into(), command: "claude".into(), folder: "/srv".into(), project: "default".into(), ..Default::default() }, tasks, Default::default(), 1).unwrap()
    }

    #[test]
    fn ac129_what_grew_is_counted_once() {
        let s = Store::open(crate::testutil::fresh_dir("usage-once").join("kanban.sqlite"));
        s.with(|tx| {
            let task = ops::create(tx, HUMAN, NewTask { title: "t".into(), ..Default::default() }, 1)?;
            let r = run_of(tx, "a", std::slice::from_ref(&task.key));
            heard(tx, &r, "a", &one(Some("claude-opus-5-5"), t(1000, 100, 50, 5000)), 10, None)?;
            heard(tx, &r, "a", &one(Some("claude-opus-5-5"), t(1000, 100, 50, 5000)), 11, None)?;
            heard(tx, &r, "a", &one(Some("claude-opus-5-5"), t(1500, 120, 50, 6000)), 12, None)?;
            let spent = &of_tasks(tx, &[task.key.as_str()])?[&task.key];
            assert_eq!((spent["input"].as_i64(), spent["output"].as_i64(), spent["cache_read"].as_i64()), (Some(1500), Some(120), Some(6000)), "a Stop and a SessionEnd of one total add nothing");
            assert_eq!(spent["counted"], 1500 + 120 + 50, "cache reads do not count");
            heard(tx, &r, "a", &one(None, t(200, 10, 0, 0)), 13, None)?;
            assert_eq!(of_tasks(tx, &[task.key.as_str()])?[&task.key]["input"], 1700, "a total that fell, after a /clear: all of it");
            Ok(())
        }).unwrap();
    }

    /// AC-129 (D17): a lower total of the session counted last is an older read come late: nothing; one
    /// of another session (a /clear began one) counts whole.
    #[test]
    fn ac129_a_late_lower_read_of_one_session_counts_nothing() {
        let s = Store::open(crate::testutil::fresh_dir("usage-late").join("kanban.sqlite"));
        s.with(|tx| {
            let task = ops::create(tx, HUMAN, NewTask { title: "t".into(), ..Default::default() }, 1)?;
            let r = run_of(tx, "a", std::slice::from_ref(&task.key));
            heard(tx, &r, "a", &one(None, t(1500, 120, 0, 0)), 10, None)?;
            heard(tx, &r, "a", &one(None, t(1000, 100, 0, 0)), 11, Some(true))?;
            heard(tx, &r, "a", &one(None, t(1600, 130, 0, 0)), 12, Some(true))?;
            assert_eq!(of_tasks(tx, &[task.key.as_str()])?[&task.key]["input"], 1600, "the late read added nothing; what grew after it, once");
            heard(tx, &r, "a", &one(None, t(300, 10, 0, 0)), 13, Some(false))?;
            assert_eq!(of_tasks(tx, &[task.key.as_str()])?[&task.key]["input"], 1900, "another session's: all of it");
            Ok(())
        }).unwrap();
    }

    #[test]
    fn ac129_a_resumed_conversation_adds_only_what_grew() {
        let s = Store::open(crate::testutil::fresh_dir("usage-resume").join("kanban.sqlite"));
        s.with(|tx| {
            let task = ops::create(tx, HUMAN, NewTask { title: "t".into(), ..Default::default() }, 1)?;
            let first = run_of(tx, "a", std::slice::from_ref(&task.key));
            heard(tx, &first, "a", &one(None, t(1000, 100, 0, 0)), 10, None)?;
            let next = run_of(tx, "a", std::slice::from_ref(&task.key));
            carry(tx, &first, &next)?;
            heard(tx, &next, "a", &one(None, t(1300, 130, 0, 0)), 20, None)?;
            assert_eq!(of_tasks(tx, &[task.key.as_str()])?[&task.key]["input"], 1300);
            Ok(())
        }).unwrap();
    }

    #[test]
    fn ac129_several_tasks_say_the_session_s_whole_and_whom_with() {
        let s = Store::open(crate::testutil::fresh_dir("usage-shared").join("kanban.sqlite"));
        s.with(|tx| {
            let a = ops::create(tx, HUMAN, NewTask { title: "a".into(), ..Default::default() }, 1)?;
            let b = ops::create(tx, HUMAN, NewTask { title: "b".into(), ..Default::default() }, 1)?;
            let r = run_of(tx, "x", &[a.key.clone(), b.key.clone()]);
            heard(tx, &r, "x", &one(Some("claude-opus-5-5"), t(40_000, 8_000, 2_000, 90_000)), 10, None)?;
            let spent = of_tasks(tx, &[a.key.as_str(), b.key.as_str()])?;
            assert_eq!(spent[&a.key]["input"], spent[&b.key]["input"]);
            assert_eq!(spent[&a.key]["with"], json!([b.id]));
            let usd = spent[&a.key]["usd"].as_f64().unwrap();
            assert!((usd - (40_000.0 * 4.0 + 8_000.0 * 20.0 + 2_000.0 * 5.0 + 90_000.0 * 0.2) / 1e6).abs() < 1e-9, "{usd}");
            Ok(())
        }).unwrap();
    }

    #[test]
    fn ac129_a_price_it_does_not_know_gives_no_dollars() {
        assert_eq!(dollars(&t(1_000_000, 0, 0, 0), "gpt-7-nova"), None);
        assert_eq!(dollars(&t(1_000_000, 0, 0, 0), "gpt-5.7-sol"), None, "not gpt-5.x's nearest: a new one is not known");
        assert_eq!(dollars(&t(1_000_000, 1_000_000, 0, 1_000_000), "gpt-6.1-sol"), Some(12.10), "Codex's model, OpenAI's prices");
        assert_eq!(dollars(&t(0, 1_000_000, 0, 0), "claude-opus-5-5[1m]"), Some(20.0));
        let codex = dollars(&t(600_000, 100_000, 0, 400_000), "gpt-6.1-sol").unwrap();
        assert!((codex - 2.24).abs() < 1e-9, "the spec's Codex session: {codex}");
        assert_eq!(dollars(&t(1_000_000, 0, 0, 0), "claude-opus-5-5"), Some(4.0), "Opus 5.5, not Opus 5");
        assert_eq!(dollars(&t(0, 1_000_000, 0, 0), "claude-opus-5-20260101"), Some(25.0));
        assert_eq!(Totals::of(&json!({"input": 1u64 << 60, "output": 1, "cache_read": 0})).unwrap().input, 1 << 52, "a made-up number is capped");
        assert_eq!(Totals::of(&json!({"input": 1})), None);
    }

    #[test]
    fn ac129_each_answer_is_priced_at_its_own_model() {
        let s = Store::open(crate::testutil::fresh_dir("usage-models").join("kanban.sqlite"));
        s.with(|tx| {
            let task = ops::create(tx, HUMAN, NewTask { title: "t".into(), ..Default::default() }, 1)?;
            let r = run_of(tx, "a", std::slice::from_ref(&task.key));
            heard(tx, &r, "a", &one(Some("claude-opus-5-5"), t(0, 1_000_000, 0, 0)), 10, None)?;
            // after /model: opus's total stands, haiku's grows
            heard(tx, &r, "a", &Models::from([("claude-opus-5-5".into(), t(0, 1_000_000, 0, 0)), ("claude-haiku-5-5".into(), t(0, 1_000_000, 0, 0))]), 11, None)?;
            let spent = &of_tasks(tx, &[task.key.as_str()])?[&task.key];
            assert_eq!(spent["output"], 2_000_000);
            assert!((spent["usd"].as_f64().unwrap() - 20.5).abs() < 1e-9, "not twice either price: {spent}");
            // a /clear: the whole fell, each model's whole is new, and opus's is heard no more
            heard(tx, &r, "a", &one(Some("claude-haiku-5-5"), t(0, 1_000, 0, 0)), 12, None)?;
            assert_eq!(of_tasks(tx, &[task.key.as_str()])?[&task.key]["output"], 2_001_000);
            heard(tx, &r, "a", &Models::from([("claude-opus-5-5".into(), t(0, 500, 0, 0)), ("claude-haiku-5-5".into(), t(0, 1_000, 0, 0))]), 13, None)?;
            assert_eq!(of_tasks(tx, &[task.key.as_str()])?[&task.key]["output"], 2_001_500, "opus anew after the /clear: only its 500");
            Ok(())
        }).unwrap();
    }

    #[test]
    fn ac129_a_cache_write_kept_an_hour_is_priced_at_twice_input() {
        let w = Totals { cache_write: 1_000_000, cache_write_1h: 400_000, ..Totals::default() };
        assert!((dollars(&w, "claude-opus-5-5").unwrap() - 6.2).abs() < 1e-9, "600,000 at 1.25 times 4.00, 400,000 at 2 times");
        let said = Totals::of(&json!({"input": 0, "output": 0, "cache_write": 10, "cache_write_1h": 99, "cache_read": 0})).unwrap();
        assert_eq!(said.cache_write_1h, 10, "never more than all the writes");
    }

    #[test]
    fn ac129_a_report_says_each_model_or_is_one_model_s() {
        let old = json!({"input": 5, "output": 1, "cache_read": 0, "model": "claude-opus-5-5"});
        assert_eq!(by_model(&old), Some(one(Some("claude-opus-5-5"), t(5, 1, 0, 0))), "an older hook's: the one it names");
        let new = json!({"input": 9, "output": 3, "cache_read": 0, "model": "claude-haiku-5-5", "models": [
            {"model": "claude-opus-5-5", "input": 5, "output": 1, "cache_read": 0},
            {"model": "$(rm -rf /)", "input": 1, "output": 1, "cache_read": 0},
            {"model": null, "input": 1, "output": 0, "cache_read": 0},
            {"model": "claude-opus-5-5", "input": 2, "output": 1, "cache_read": 0},
            {"model": "claude-haiku-5-5", "output": 1}]});
        assert_eq!(by_model(&new), Some(Models::from([("claude-opus-5-5".into(), t(7, 2, 0, 0)), (String::new(), t(2, 1, 0, 0))])),
                   "a bad name is none named; one twice is summed; one without its numbers is not kept");
        let many: Vec<Value> = (0..20).map(|i| json!({"model": format!("m{i}"), "input": 1, "output": 0, "cache_read": 0})).collect();
        assert_eq!(by_model(&json!({"input": 20, "output": 0, "cache_read": 0, "models": many})).unwrap().len(), MOST_MODELS);
        assert_eq!(by_model(&json!({"input": 1, "models": []})), None, "no whole: not known");
    }

    #[test]
    fn ac143_an_agent_s_week_and_month_count_every_project() {
        let s = Store::open(crate::testutil::fresh_dir("usage-agent").join("kanban.sqlite"));
        s.with(|tx| {
            let now = 100 * 86_400;
            let r = run_of(tx, "a", &[]);
            heard(tx, &r, "a", &one(None, t(100, 10, 5, 999)), now - 20 * 86_400, None)?;
            heard(tx, &r, "a", &one(None, t(300, 30, 5, 999)), now - 86_400, None)?;
            heard(tx, &r, "a", &one(None, t(400, 30, 5, 999)), now - 40 * 86_400, None)?;
            let (week, month) = of_agents(tx, now)?["a"];
            assert_eq!((week, month), (220, 335), "reads of the cache not counted; a report 40 days old out of the month");
            Ok(())
        }).unwrap();
    }
}
