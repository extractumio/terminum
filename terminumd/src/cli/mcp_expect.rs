// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! expect (terminum-boss.md AC-332): how every session's agent and its project's Boss are told of it. A session marks what
//! it leaves running itself; the Boss names the session.

use std::sync::OnceLock;

use serde_json::{json, Value};

use super::mcp_catalog::Card;
use super::mcp_tasks::Tool;
use crate::boss::expected::EXPECT;

/// What every agent that has it is told, whichever way it leaves a process.
pub const LEAVES: &str = " Leaving a process to run after your turn (a long job, a server you were asked to keep)? Call expect: what it is, until \
when. execute_tool(\"expect\", {what, until}).";

/// `session` is the Boss's alone: `own` leaves it out.
const TOOLS: [Tool; 1] = [Tool { name: EXPECT, read_only: false, description: "You leave a process running after your turn: a long job, a server you were asked to keep. Say so before the turn ends, and the project's Boss waits for it with you: it hears when the process ended or its time came, not that your turn did. what: what runs, one line, 200 characters. until: when it should be over, \"18:00\" or \"2027-01-04 12:00\", at most 30 days ahead. The answer gives the mark's number and the processes it holds: all you left that no other mark holds, or those pids names, one you detached among them; a job in a container or on another machine is kept by its time alone. mark (its number) with until moves it, with remove \"yes\" removes it. It starts and stops nothing.",
    fields: &[("what", false, 2000), ("until", false, 40), ("mark", false, 19), ("remove", false, 3), ("session", false, 200)] }];

const BY_THE_BOSS: &str = "Marks what a session of your project left running as expected until a time: the turn that left it wakes you no more, and you hear when the process ended or its time came. For a turn's end that names processes still running and a session whose words say why. session: whose. what: what runs, one line, 200 characters. until: when it should be over, \"18:00\" or \"2027-01-04 12:00\", at most 30 days ahead. The answer gives the mark's number and the processes it holds: all that session left that no other mark holds, or those of them pids names. mark (its number) with until moves a mark, with remove \"yes\" removes it, the session's own too. It starts and stops nothing.";

pub const CARDS: [Card; 1] = [Card { name: EXPECT, area: "plan", keywords: "leave a process running, a background job goes on after my turn, long job, training run, keep a server up, wait for a build, do not alert, expected until, tell when the process ends, move or remove a mark",
    example: r#"{"what": "training run 14, about 6 days", "until": "2027-01-04 12:00"}"# }];

pub const BOSS_EXAMPLE: &str = r#"{"session": "%7", "what": "training run 14", "until": "2027-01-04 12:00"}"#;

pub fn tools() -> Vec<Value> {
    let mut all = super::mcp_tasks::listed(&TOOLS);
    for tool in &mut all {
        tool["inputSchema"]["properties"]["pids"] = json!({"type": "array", "maxItems": 50, "items": {"type": ["integer", "string"]}, "description": "The processes the mark holds, by number, with what runs under each."});
    }
    all
}

/// Its definition as a session's agent has it.
pub fn own(whole: &Value) -> &'static Value {
    static OWN: OnceLock<Value> = OnceLock::new();
    OWN.get_or_init(|| {
        let mut own = whole.clone();
        own["inputSchema"]["properties"].as_object_mut().map(|takes| takes.remove("session"));
        own
    })
}

/// Its definition as the Boss has it, but `why`.
pub fn told(mut whole: Value) -> Value {
    whole["description"] = json!(BY_THE_BOSS);
    whole
}

/// The arguments terminumd gets, or every reason they are refused.
pub fn checked(tool: &str, args: &Value) -> Result<Value, String> {
    let mut faults = Vec::new();
    let mut out = super::mcp_tasks::fields_of(&TOOLS, tool, args, &mut faults);
    match args.get("pids") {
        None | Some(Value::Null) => {}
        Some(pids) if pids.as_array().is_some_and(|all| all.iter().all(|pid| pid.is_u64() || pid.as_str().is_some_and(|pid| pid.parse::<u32>().is_ok()))) => { out.insert("pids".into(), pids.clone()); }
        Some(_) => faults.push("pids must be an array of process numbers".into()),
    }
    super::mcp_tasks::unless(out, faults)
}

#[cfg(test)]
#[path = "mcp_expect_tests.rs"]
mod tests;
