// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a seat's row in the session list says (`terminum-boss.md` AC-318).

use serde_json::{json, Value};

use super::chapters::Begins;
use super::looks;
use super::seat::{Seat, State};
use crate::tasks::ops;

/// A conversation too long to go on, whose row offers a Restart (AC-325).
const LONG: &str = "The Boss's conversation is long";

/// The seat's row: its state, its pane and terminumd's words (AC-318). `stopped`: on, but its agent does not start;
/// `draft`: the owner's draft holds its look back; `long`: its conversation is, and is not rotated (AC-325).
pub(super) fn row(s: &Seat, asks: bool, draft: bool, long: bool) -> Value {
    let (state, says) = match (s.state, &s.cause) {
        (State::Off, _) => ("off", "Boss is off".to_string()),
        (State::Ending, _) => ("ending", "Boss is off · its agent is ending".into()),
        (State::On, Some(cause)) => ("stopped", format!("The Boss does not start: {cause}")),
        (State::On, None) if asks && !s.heard => ("on", "The Boss's agent asks something before it starts: answer in its terminal".into()),
        (State::On, None) if s.begins.is_some_and(|b| b == Begins::Cleared || s.heard) => ("on", "Starting a new chapter…".into()),
        (State::On, None) if s.cut.is_some() => ("on", format!("A new chapter was cut short: what you typed around {} may not have reached the Boss.", looks::clock(s.cut.unwrap_or(0), ops::now()))),
        (State::On, None) if !s.heard || s.again.is_some() => ("on", "The Boss is starting".into()),
        (State::On, None) if s.owed.as_ref().is_some_and(|o| o.unread(ops::now())) => ("on", "The Boss has not read its brief: press Restart".into()),
        (State::On, None) if long => ("on", LONG.into()),
        (State::On, None) => ("on", String::new()),
    };
    // the press its words offer, where the state alone does not say it
    let press = (says == LONG).then_some("restart");
    json!({"state": state, "key": s.pane, "says": looks::said(s, draft, says), "press": press})
}
