// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Progressive disclosure (terminum-agents.md AC-155): tools/list carries search_tools,
//! get_tool_info, execute_tool and the few tools an agent needs without asking (DIRECT); the
//! rest of the catalog is found by search, described on demand and run through execute_tool,
//! so the catalog grows without a session paying for every schema at its start.

use serde_json::{json, Value};

use super::mcp_catalog as catalog;
use crate::roles::{boss, Role};

pub const META: [&str; 3] = ["search_tools", "get_tool_info", "execute_tool"];
/// Listed in full: the plan, sent at every step with a schema the client checks. Every other tool
/// terminum's own words name is written there as its call, `execute_tool("finish_task", {id, result})`
/// (mcp_meta_tests.rs checks each against the tool's schema).
pub const DIRECT: [&str; 1] = ["update_session_plan"];
const LIMIT: usize = 5;
const LIMIT_MOST: usize = 10;
const QUERY_MOST: usize = 500;
const NAMES_MOST: usize = 5;
/// The most characters of an answer Claude Code lets a tool ask it to show.
const ANSWER_MOST: usize = 500_000;

/// The areas, for search_tools' description; with their tools' names for an empty search.
fn areas(names: bool, role: Role) -> String {
    catalog::areas(role).map(|(area, what)| {
        let tools: Vec<&str> = catalog::cards(role).filter(|c| c.area == area).map(|c| c.name).collect();
        if names { format!("{area} ({what}): {}", tools.join(", ")) } else { format!("{area} ({what})") }
    }).collect::<Vec<_>>().join("; ")
}

/// The meta tools' definitions, their areas a role's own.
pub fn definitions(role: Role) -> Vec<Value> {
    let read = super::mcp::hints(true, true);
    vec![
        json!({"name": "search_tools", "title": "Search terminum's tools",
            "description": format!("Find tools by action in English, such as \"change a task's priority\" or \"attach a screenshot.\" Results give the arguments for execute_tool. Areas: {}.", areas(false, role)),
            "annotations": read,
            "inputSchema": {"type": "object", "required": ["query"], "properties": {
                "query": {"type": "string", "maxLength": QUERY_MOST, "description": "The action: verb and object, e.g. \"move a task under another task\"."},
                "limit": {"type": "integer", "minimum": 1, "maximum": LIMIT_MOST, "description": format!("At most this many tools (default {LIMIT}).")}}}}),
        json!({"name": "get_tool_info", "title": "Describe terminum's tools",
            "description": "Get schemas for 1–5 tools by name, with examples for execute_tool.",
            "annotations": read,
            "inputSchema": {"type": "object", "required": ["names"], "properties": {
                "names": {"type": "array", "minItems": 1, "maxItems": NAMES_MOST, "items": {"type": "string"}}}}}),
        json!({"name": "execute_tool", "title": "Run a terminum tool",
            "description": "Runs one of terminum's tools, found with search_tools, with its arguments as get_tool_info describes them; answers that tool's own result or error.",
            "annotations": super::mcp::hints(false, false),
            "inputSchema": {"type": "object", "required": ["name"], "properties": {
                "name": {"type": "string", "description": "The tool, e.g. update_task."},
                "arguments": {"type": "object", "description": "Its arguments, e.g. {\"id\": \"TERM-12\", \"severity\": \"P1\"}."}}}}),
    ]
}

/// tools/list: the meta tools, then the direct ones.
pub fn listed(role: Role) -> Vec<Value> {
    let mut all = definitions(role);
    if role == Role::Boss {
        // Claude Code writes a longer answer than its default into a file, which the seat has no tool to read: a brief
        // comes whole (terminum-boss.md AC-320)
        for d in all.iter_mut().filter(|d| d["name"] == "execute_tool") {
            d["_meta"] = json!({"anthropic/maxResultSizeChars": ANSWER_MOST});
        }
    }
    all.extend(DIRECT.iter().filter_map(|n| catalog::definition_for(role, n).cloned()));
    all
}

/// An argument's shape in a signature: `name?` when optional, its values when they are few.
fn argument(name: &str, schema: &Value, required: bool) -> String {
    let opt = if required { "" } else { "?" };
    match schema.get("enum").and_then(Value::as_array) {
        Some(e) => format!("{name}{opt}: {}", e.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("|")),
        None if schema["type"] == "array" => format!("{name}{opt}: [...]"),
        None => format!("{name}{opt}"),
    }
}

/// A hit's line: its signature, its area, its description's first sentence: enough to call
/// execute_tool for most tools without get_tool_info.
fn summary(d: &Value) -> String {
    let name = d["name"].as_str().unwrap_or("");
    let description = d["description"].as_str().unwrap_or("");
    let first = description.split_inclusive(". ").next().unwrap_or(description).trim_end();
    let area = catalog::card(name).map_or("", |c| c.area);
    format!("{} [{area}]: {first}", signature(d))
}

/// `name(arg, arg?: a|b, …)`.
fn signature(d: &Value) -> String {
    let required: Vec<&str> = d["inputSchema"]["required"].as_array().map(|r| r.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let args: Vec<String> = d["inputSchema"]["properties"].as_object()
        .map(|p| p.iter().map(|(k, v)| argument(k, v, required.contains(&k.as_str()))).collect()).unwrap_or_default();
    format!("{}({})", d["name"].as_str().unwrap_or(""), args.join(", "))
}

/// Said under a tool's first refusal in a session that has not read its card (AC-155): its
/// signature, whole description and example call, the words get_tool_info gives, so the next call
/// can follow them without another round.
pub fn card_text(role: Role, name: &str) -> Option<String> {
    let (d, c) = (catalog::definition_for(role, name)?, catalog::card(name)?);
    Some(format!("How to call it: {}: {}\nExample: execute_tool({})", signature(d), d["description"].as_str().unwrap_or(""), example_call(role, c)))
}

/// A card's example as execute_tool's arguments.
fn example_call(role: Role, c: &catalog::Card) -> Value {
    let mut arguments = serde_json::from_str::<Value>(catalog::example(role, c)).unwrap_or(Value::Null);
    if role == Role::Boss && boss::says_why(c.name) && arguments[boss::WHY].is_null() {
        arguments[boss::WHY] = json!("The owner asked for it today.");
    }
    json!({"name": c.name, "arguments": arguments})
}

/// get_tool_info's answer for one tool: its definition, area and an example call.
fn info(role: Role, d: &Value) -> Value {
    let mut out = d.clone();
    if let Some(c) = d["name"].as_str().and_then(catalog::card) {
        out["area"] = json!(c.area);
        out["example"] = json!({"name": "execute_tool", "arguments": example_call(role, c)});
    }
    out
}

/// A name that is no tool of this role: why, and the nearest by search. A manager's tool is no tool to a worker.
fn unknown(name: &str, role: Role) -> String {
    let near = catalog::index(role).search(name, 3);
    let near = if near.is_empty() { String::new() } else { format!(" Nearest: {}.", near.join(", ")) };
    format!("No tool is named {name:?}.{near} search_tools finds a tool by what it does.")
}

/// search_tools: Ok(text) or Err(why).
pub fn search(args: &Value, role: Role) -> Result<String, String> {
    let query = args.get("query").and_then(Value::as_str).map(str::trim).filter(|q| !q.is_empty())
        .ok_or("query is required: the action as a verb and its object, e.g. \"change a task's priority\"")?;
    if query.chars().count() > QUERY_MOST {
        return Err(format!("query is over {QUERY_MOST} characters: one action a query"));
    }
    let limit = match args.get("limit") {
        None | Some(Value::Null) => LIMIT,
        Some(v) => match v.as_u64() {
            Some(n @ 1..) if n as usize <= LIMIT_MOST => n as usize,
            _ => return Err(format!("limit {v} is not a whole number from 1 to {LIMIT_MOST}")),
        },
    };
    let hits = catalog::index(role).search(query, limit);
    if hits.is_empty() {
        return Ok(format!("No tool matches {query:?}. Ask again with the action as a verb and its object in English, \
e.g. \"create a task\". The tools by area: {}.", areas(true, role)));
    }
    let lines: Vec<String> = hits.iter().filter_map(|n| catalog::definition_for(role, n)).enumerate().map(|(i, d)| format!("{}. {}", i + 1, summary(d))).collect();
    Ok(format!("Tools for {query:?}, best first (? optional):\n{}\nRun one: execute_tool {{name, arguments}}; get_tool_info {{names}} gives its whole description, schema and an example.", lines.join("\n")))
}

/// The names get_tool_info is asked for: `names`, a list or one name; `name` is taken as well, as agents often send it.
pub fn names(args: &Value) -> Option<Vec<&str>> {
    match args.get("names").filter(|n| !n.is_null()).or_else(|| args.get("name")) {
        Some(Value::String(n)) => Some(vec![n]),
        Some(Value::Array(a)) if !a.is_empty() && a.len() <= NAMES_MOST => a.iter().map(Value::as_str).collect(),
        _ => None,
    }
}

/// get_tool_info: its text and the tools it described, or why not. A name that is no tool is said under the others'
/// answer; with none known it is the error.
pub fn describe(args: &Value, role: Role) -> Result<(String, Vec<&'static str>), String> {
    let names = names(args).ok_or_else(|| format!("names is required: 1–{NAMES_MOST} tool names from search_tools, e.g. {{\"names\": [\"create_task\"]}}"))?;
    let public = std::cell::OnceCell::new();
    let (mut out, mut described, mut wrong) = (Vec::new(), Vec::new(), Vec::new());
    for n in names {
        match catalog::definition_for(role, n) {
            Some(d) => {
                out.push(info(role, d));
                described.extend(catalog::card(n).map(|c| c.name));
            }
            None if META.contains(&n) => out.extend(public.get_or_init(|| definitions(role)).iter().filter(|d| d["name"] == n).cloned()),
            None => wrong.push(unknown(n, role)),
        }
    }
    if out.is_empty() {
        return Err(wrong.join("\n"));
    }
    let under: String = wrong.iter().map(|w| format!("\n{w}")).collect();
    Ok((format!("{}{under}", Value::Array(out)), described))
}

/// A meta tool called through execute_tool, as its own call: search_tools and get_tool_info answer either way.
pub fn unwrapped<'a>(name: &'a str, args: &'a Value) -> (&'a str, &'a Value) {
    const NONE: &Value = &Value::Null;
    match (name, args.get("name").and_then(Value::as_str)) {
        ("execute_tool", Some(inner @ ("search_tools" | "get_tool_info"))) => (inner, args.get("arguments").unwrap_or(NONE)),
        _ => (name, args),
    }
}

/// `checked` (the tool's own check of `given`) with the arguments `tool` does not have refused by name beside its
/// faults, so one retry mends them all: dropped in silence, the call would do something else than asked (AC-155).
/// A fault of the tool's own that names such an argument says it better and stands alone; an intent goes beside any
/// call's arguments (AC-301).
pub fn with_unknown(tool: &str, given: &serde_json::Map<String, Value>, checked: Result<Value, String>) -> Result<Value, String> {
    let Some(d) = catalog::definition(tool) else { return checked };
    let own = d["inputSchema"]["properties"].as_object();
    let faults = checked.as_ref().err().map_or("", String::as_str);
    let said = |k: &str| faults.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|w| w == k);
    let wrong: Vec<String> = given.keys().filter(|k| *k != crate::feedback::intents::FIELD && !own.is_some_and(|p| p.contains_key(*k)) && !said(k))
        .map(|k| format!("{k:?}")).collect();
    let unknown = match wrong.len() {
        0 => return checked,
        1 => format!("{} is no argument of {}", wrong[0], signature(d)),
        _ => format!("{} are no arguments of {}", wrong.join(", "), signature(d)),
    };
    Err(if faults.is_empty() { unknown } else { format!("{faults}\n{unknown}") })
}

/// execute_tool: the catalog tool to run and its arguments as given (mcp.rs `checked` judges them), or why not.
pub fn target(args: &Value, role: Role) -> Result<(&'static str, Value), String> {
    let name = args.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()).ok_or("name is required: a tool from search_tools")?;
    if META.contains(&name) {
        return Err(format!("{name} is called directly, not through execute_tool."));
    }
    let card = catalog::card(name).ok_or_else(|| unknown(name, role))?;
    if !role.allows(name) {
        return Err(if role.is_supervisor() { role.refusal(name) } else { unknown(name, role) });
    }
    Ok((card.name, args.get("arguments").filter(|a| !a.is_null()).cloned().unwrap_or_else(|| json!({}))))
}

#[cfg(test)]
#[path = "mcp_meta_tests.rs"]
mod tests;
