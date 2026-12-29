// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What the client of a project's Boss sends: every act, one it could refuse itself too, for its row of the journal
//! (terminum-boss.md AC-321).

use super::*;

/// The calls execute_tool made of `calls` in one pane whose role is `role`, first asked at the first of them; and the
/// last answer's text.
fn sent(role: &str, calls: &[(&str, Value)]) -> (Vec<Value>, String) {
    let (got, env) = (RefCell::new(Vec::new()), env(Some(TMUX), Some("%3"), None));
    let forward = |b: &Value| {
        if b["tool"] == "probe" {
            return Ok((200, Some(json!({"text": "terminum knows this pane.", "error": false, "role": role}))));
        }
        got.borrow_mut().push(b.clone());
        Ok((200, Some(json!({"text": "The Boss is off.", "error": true, "role": role}))))
    };
    let mut last = String::new();
    for (name, args) in calls {
        let line = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "execute_tool", "arguments": {"name": name, "arguments": args}}}).to_string();
        let out: Value = serde_json::from_str(&answer(&line, &env, &forward).unwrap()).unwrap();
        assert_eq!(out["result"]["isError"], true);
        last = out["result"]["content"][0]["text"].as_str().unwrap().to_string();
    }
    (got.into_inner(), last)
}

#[test]
fn ac321_the_boss_s_client_sends_each_act_terminumd_would_refuse() {
    let (got, last) = sent("boss", &[
        ("add_comment", json!({"id": "API-1", "text": "x"})),
        ("add_comment", json!("no object")),
        ("add_comment", json!({"id": 5, "nope": "x"})),
        ("stop_task", json!("no object")),
        ("stop_task", json!({"id": "API-1"})),
    ]);
    let args: Vec<&Value> = got.iter().map(|b| &b["args"]).collect();
    assert_eq!(args, [&json!({"id": "API-1", "text": "x"}), &json!("no object"), &json!({"id": 5, "nope": "x"}), &json!("no object"), &json!({"id": "API-1"})]);
    assert!(last.contains("The Boss is off."), "{last}");
}

#[test]
fn ac321_another_role_s_client_refuses_them_itself() {
    let (got, last) = sent("worker", &[("add_comment", json!("no object"))]);
    assert!(got.is_empty() && last.starts_with("arguments must be an object"), "{last}: {got:?}");
}
