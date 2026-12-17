// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-260: read the closed fields of the local check gate record.

use std::{collections::BTreeMap, fs::OpenOptions, io::{Read, Seek, SeekFrom}, os::unix::fs::OpenOptionsExt, path::Path};

use serde::{Deserialize, Serialize};

use super::{probe_command::Failure, probe_git::common_dir};

pub(super) const BLOCKER: &str = "release.failure";
const LIMIT: u64 = 2 * 1024 * 1024;

#[derive(Deserialize)]
struct GateLine {
    kind: String,
    commit: Option<String>,
    #[serde(default)]
    metrics: BTreeMap<String, f64>,
    #[serde(default)]
    workloads: BTreeMap<String, String>,
    at: String,
    at_unix: Option<i64>,
    by: Option<String>,
    blocking_check: Option<String>,
    result: Option<String>,
    #[serde(default)]
    steps: BTreeMap<String, Step>,
}

#[derive(Deserialize)]
struct Step {
    result: Option<String>,
    seconds: Option<f64>,
    #[serde(default)]
    retried: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Gate {
    pub since: i64,
    pub nightly_since: Option<i64>,
    pub events: Vec<GateEvent>,
    #[serde(default)]
    pub samples: BTreeMap<String, Vec<Sample>>,
    #[serde(default)]
    pub history: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Sample {
    pub at: i64,
    pub commit: String,
    pub value: f64,
    #[serde(default)]
    pub workload: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct GateEvent {
    pub at: i64,
    pub retried: usize,
    pub nightly_red: bool,
}

fn legacy_time(text: &str) -> Option<i64> {
    let [date, time] = text.split(' ').collect::<Vec<_>>().try_into().ok()?;
    let [year, month, day] = date.split('-').map(str::parse::<i32>).collect::<Result<Vec<_>, _>>().ok()?.try_into().ok()?;
    let [hours, minutes] = time.split(':').map(str::parse::<i32>).collect::<Result<Vec<_>, _>>().ok()?.try_into().ok()?;
    if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day)
        || !(0..24).contains(&hours) || !(0..60).contains(&minutes) {
        return None;
    }
    // SAFETY: initialize a civil timestamp in the local timezone used by the legacy writer.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_year = year - 1900;
    tm.tm_mon = month - 1;
    tm.tm_mday = day;
    tm.tm_hour = hours;
    tm.tm_min = minutes;
    tm.tm_isdst = -1;
    let at = unsafe { libc::mktime(&mut tm) };
    (at > 0).then_some(at)
}

pub(super) fn tracked(name: &str) -> bool {
    matches!(name, "test" | "panel" | "page" | "live-chromium" | "live-webkit"
                        | "live-boards-chromium" | "live-boards-webkit" | "e2e_supervisor" | "e2e_core"
                        | "e2e_hooks" | "e2e_isolation" | "e2e_supervisor_probes" | "e2e_supervisor_rounds")
}

/// External CI names identify related nightly checks only.
pub(super) fn related_steps(title:&str) -> Vec<&str> {
    let mut steps=Vec::new();
    for word in title.split(|c:char| !c.is_ascii_alphanumeric() && c!='_' && c!='-') {
        match word {
            "e2e_panel" => steps.push("panel"),
            "e2e_live" => steps.extend(["live-chromium","live-webkit","live-boards-chromium","live-boards-webkit"]),
            _ if tracked(word) => steps.push(word),
            _ => (),
        }
    }
    steps.sort_unstable();
    steps.dedup();
    steps
}

fn read(path: &Path, through: i64) -> Result<Gate, Failure> {
    let mut file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path).map_err(|err| if err.kind() == std::io::ErrorKind::NotFound { Failure::Unavailable } else { Failure::Invalid })?;
    let attrs = file.metadata().map_err(|_| Failure::Invalid)?;
    if !attrs.is_file() { return Err(Failure::Invalid); }
    let offset = attrs.len().saturating_sub(LIMIT);
    file.seek(SeekFrom::Start(offset)).map_err(|_| Failure::Invalid)?;
    let mut bytes = Vec::new();
    file.take(LIMIT).read_to_end(&mut bytes).map_err(|_| Failure::Invalid)?;
    // Ignore the clipped first record and a writer's incomplete final line.
    let mut lines = bytes.split_inclusive(|b| *b == b'\n').skip(usize::from(offset > 0));
    let mut since = None;
    let mut nightly_since = None;
    let mut events = Vec::new();
    let mut samples = BTreeMap::<String, Vec<Sample>>::new();
    for line in lines.by_ref().filter(|line| line.ends_with(b"\n")) {
        let row: GateLine = serde_json::from_slice(line).map_err(|_| Failure::Invalid)?;
        let blocker = match (row.kind.as_str(), row.blocking_check.as_deref()) {
            ("rehearse", Some("fail")) => Some(1.),
            ("rehearse", Some("pass")) => Some(0.),
            ("gate" | "performance", _) => None,
            _ => continue,
        };
        let at = row.at_unix.or_else(|| legacy_time(&row.at)).filter(|t| *t > 0).ok_or(Failure::Invalid)?;
        if at > through { continue; }
        let performance = row.kind == "performance";
        if let Some(sha) = row.commit.filter(|s| crate::integrate::git::is_commit(s)) {
            let mut add = |component: &str, name: String, value: f64| {
                let series = samples.entry(name).or_default();
                if value.is_finite() && value >= 0. && series.last().is_none_or(|last| last.at < at) {
                    let workload = row.workloads.get(component).filter(|id|
                        id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())).cloned().unwrap_or_default();
                    series.push(Sample { at, commit: sha.clone(), value, workload });
                }
            };
            if let Some(value) = blocker {
                add("release", BLOCKER.into(), value);
            } else if performance {
                for (metric, value) in row.metrics {
                    if matches!(metric.as_str(), "echo_ms" | "listing_ms" | "page_ms" | "rss_mb") {
                        add(&metric, metric.clone(), value);
                    }
                }
            } else if row.by.as_deref() == Some("rehearse") {
                for (name, step) in &row.steps {
                    if !tracked(name) { continue; }
                    match step.result.as_deref() {
                        Some("pass") if step.retried.is_empty() => {
                            add(name, format!("{name}.failure"), 0.);
                            if let Some(seconds) = step.seconds { add(name, format!("{name}.seconds"), seconds); }
                        }
                        Some("fail" | "pass") => add(name, format!("{name}.failure"), 1.),
                        _ => (),
                    }
                }
            }
        }
        if performance || blocker.is_some() { continue; }
        since = Some(since.map_or(at, |old: i64| old.min(at)));
        let nightly = row.by.as_deref() == Some("rehearse");
        if nightly { nightly_since = Some(nightly_since.map_or(at, |old: i64| old.min(at))); }
        let nightly_red = nightly && row.result.as_deref() == Some("fail");
        let retried = row.steps.into_values().map(|step| step.retried.len()).sum();
        if nightly_red || retried > 0 {
            events.push(GateEvent { at, retried, nightly_red });
        }
    }
    for series in samples.values_mut() {
        series.drain(..series.len().saturating_sub(32));
    }
    let since = since.or_else(|| samples.values().filter_map(|s| s.first().map(|x| x.at)).min()).ok_or(Failure::Unavailable)?;
    Ok(Gate { since, nightly_since, events, samples, history: vec![] })
}

/// Keep the latest uninterrupted workload, including boundaries on failed runs with no timing.
pub(super) fn trim(series: &mut Vec<Sample>) {
    if let Some(last) = series.last() {
        let start = series.iter().rposition(|s| s.workload != last.workload).map_or(0, |i| i+1);
        series.drain(..start);
    }
}

fn comparable(samples: &mut BTreeMap<String, Vec<Sample>>) {
    for series in samples.values_mut() { trim(series); }
    let starts: Vec<_> = samples.iter().filter_map(|(name,series)| {
        Some((format!("{}.seconds",name.strip_suffix(".failure")?),series.first()?.at))
    }).collect();
    for (name,start) in starts {
        if let Some(series) = samples.get_mut(&name) { series.retain(|s| s.at >= start); }
    }
}

pub(super) async fn path(dir: &Path) -> Result<std::path::PathBuf, Failure> {
    Ok(common_dir(dir).await?.join("terminum-gate.jsonl"))
}

pub(super) async fn collect(dir: &Path, resolved: Option<&Path>, at: i64) -> Result<Gate, Failure> {
    let path = match resolved { Some(p) => p.to_owned(), None => path(dir).await? };
    let mut gate = tokio::task::spawn_blocking(move || read(&path, at)).await.map_err(|_| Failure::Invalid)??;
    if !gate.samples.is_empty() {
        let history = super::probe_git::git(dir, &["rev-list", "--first-parent", "-1024", "HEAD"]).await?;
        gate.history = history.lines().map(String::from).collect();
        let main: std::collections::HashSet<_> = gate.history.iter().collect();
        for series in gate.samples.values_mut() {
            series.retain(|sample| main.contains(&sample.commit));
        }
    }
    comparable(&mut gate.samples);
    Ok(gate)
}
