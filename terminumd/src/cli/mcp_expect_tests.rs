// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
use super::*;
use crate::cli::{mcp, mcp_catalog, mcp_meta};
use crate::roles::{boss, Role};
use crate::supervisor::Level;

#[test]
fn ac332_a_session_and_the_boss_find_expect_a_token_and_a_supervisor_do_not() {
    let takes = |role| mcp_catalog::definition_for(role, EXPECT).map(|d| d["inputSchema"]["properties"].as_object().unwrap().keys().cloned().collect::<Vec<_>>());
    for role in [Role::Worker, Role::Manager] {
        let mut its = takes(role).unwrap();
        its.sort();
        assert_eq!(its, ["mark", "pids", "remove", "until", "what"], "{role:?}: whose is no question");
    }
    let mut bosses = takes(Role::Boss).unwrap();
    bosses.sort();
    assert_eq!(bosses, ["mark", "pids", "remove", "session", "until", "what", boss::WHY]);
    for role in [Role::Token { manager: true }, Role::Token { manager: false }, Role::Supervisor(None), Role::Supervisor(Some(Level::Operator))] {
        assert!(takes(role).is_none(), "{role:?}");
    }
    assert!(mcp_meta::listed(Role::Worker).iter().all(|d| d["name"] != EXPECT), "found, not listed");
    for role in [Role::Worker, Role::Boss] {
        let card = mcp_catalog::card(EXPECT).unwrap();
        let example: Value = serde_json::from_str(mcp_catalog::example(role, card)).unwrap();
        mcp::checked(EXPECT, &example).unwrap_or_else(|e| panic!("{role:?}: {e}"));
        let found = mcp_meta::search(&json!({"query": "I leave a long training run in the background"}), role).unwrap();
        assert!(found.contains("expect("), "{role:?}: {found}");
    }
}

#[test]
fn ac332_every_session_s_agent_is_told_when_to_call_it() {
    assert!(LEAVES.contains(" Leaving a process to run after your turn (a long job, a server you were asked to keep)? Call expect: what it is, until when."));
    assert!(LEAVES.ends_with("execute_tool(\"expect\", {what, until})."), "it is in no list of tools");
}

#[test]
fn ac332_pids_and_a_mark_come_as_numbers_or_digits() {
    let given = json!({"what": "a run", "until": "18:00", "pids": [4312, "77"], "mark": 3});
    assert_eq!(mcp::checked(EXPECT, &given).unwrap(), json!({"what": "a run", "until": "18:00", "pids": [4312, "77"], "mark": "3"}));
    for wrong in [json!(4312), json!(["x"]), json!([-1]), json!([[1]])] {
        assert_eq!(mcp::checked(EXPECT, &json!({"what": "a run", "until": "18:00", "pids": wrong})).unwrap_err(), "pids must be an array of process numbers");
    }
    assert!(mcp::checked(EXPECT, &json!({"what": "a run", "for": "6h"})).unwrap_err().contains("\"for\" is no argument of expect"));
}
