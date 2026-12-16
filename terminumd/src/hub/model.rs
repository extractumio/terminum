// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-308, AC-309. Typed immutable payloads shared by HTTP and MCP.
use super::{Result, ensure};
use serde::{Deserialize, Serialize};

fn standard() -> u8 {
    1
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Event {
    pub event_id: String,
    pub thread_key: Option<String>,
    pub title: String,
    pub text: String,
    pub author: Option<String>,
    pub target: Option<String>,
    #[serde(default = "standard")]
    pub impact: u8,
    #[serde(default = "standard")]
    pub severity: u8,
    #[serde(default = "standard")]
    pub urgency: u8,
    #[serde(default)]
    pub critical: bool,
    pub due_at: Option<i64>,
    pub expires_at: Option<i64>,
    #[serde(default)]
    pub response: Request,
    pub file: Option<File>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct File {
    name: String,
    text: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Choice {
    pub id: String,
    label: String,
}

#[derive(Deserialize, Serialize, Default)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum Request {
    #[default]
    None,
    Text,
    Choice {
        choices: Vec<Choice>,
    },
}

pub(super) fn line(s: &str, n: usize) -> bool {
    !s.trim().is_empty() && s.len() <= n && !s.chars().any(crate::termtext::stray)
}

impl Event {
    pub fn validate(&self) -> Result<()> {
        ensure(line(&self.event_id, 256) && line(&self.title, 512) && !self.text.trim().is_empty())?;
        for s in [&self.author, &self.target, &self.thread_key].into_iter().flatten() {
            ensure(line(s, 512))?;
        }
        ensure(self.severity <= 3 && self.urgency <= 3 && self.impact <= 3)?;
        for ts in [self.due_at, self.expires_at].into_iter().flatten() {
            ensure((1..=253402300799).contains(&ts))?;
        }
        if let Some(f) = &self.file {
            ensure(line(&f.name, 255) && !f.name.contains(['/', '\\']))?;
        }
        if let Request::Choice { choices } = &self.response {
            ensure((2..=8).contains(&choices.len()))?;
            for (i, c) in choices.iter().enumerate() {
                ensure(
                    line(&c.id, 64)
                        && line(&c.label, 128)
                        && !choices[..i].iter().any(|other| other.id == c.id || other.label == c.label),
                )?;
            }
        }
        ensure(self.expires_at.is_none() || !matches!(self.response, Request::None))
    }
}

pub(super) fn urgency(base: u8, due: Option<i64>, now: i64) -> u8 {
    match due.map(|d| d - now) {
        Some(t) if t <= 1800 => 3,
        Some(t) if t <= 14400 => base.max(2),
        _ => base,
    }
}
pub(super) fn priority(impact: u8, severity: u8, urgency: u8, critical: bool, pending: bool) -> u8 {
    let total = impact + severity + urgency;
    if critical && impact >= 2 && severity == 3 && urgency == 3 {
        0
    } else if total >= 7 || severity == 3 || (pending && urgency == 3) {
        1
    } else if total >= 4 || pending {
        2
    } else {
        3
    }
}
