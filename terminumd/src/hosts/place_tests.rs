// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A host's folder and project (terminum-remote.md AC-290) and a pool agent on it (terminum-dispatcher.md AC-291).
use super::*;

/// An app with host devbox (turned off: no ssh starts) and project api, whose id it answers.
fn with_host(tag: &str) -> (std::path::PathBuf, Shared, String) {
    let (root, app) = crate::testutil::app_with_tasks(tag);
    let path = app.cfg.home.join("settings.json");
    std::fs::write(&path, r#"{"hosts": {"devbox": {"ssh": ["alex@devbox.example"], "off": true}}}"#).unwrap();
    *app.looks.settings.write() = crate::settings::load(&path).0;
    let id = app.projects.lock().create("api", None, "/Users/alex/api".into()).unwrap();
    (root, app, id)
}

#[tokio::test]
async fn ac290_a_hosts_folder_and_project_are_kept_and_its_panes_reach_the_project() {
    let (root, app, api) = with_host("place-set");
    let key = "tmux:devbox:default:%3";
    assert_eq!(project_of_key(&app, key), None, "an unmapped host's pane is in no project");
    set(&app, "devbox", " /srv/api ", &api).unwrap();
    assert_eq!(of(&app, "devbox"), Place { dir: "/srv/api".into(), project: api.clone() });
    assert_eq!(project_of_key(&app, key), Some((api.clone(), "api".into())));
    assert!(reach(&app, key).is_some_and(|(.., by_host)| by_host), "a mapped host's pane is a worker by its host alone");
    assert_eq!(project_of_key(&app, "tmux:local:tm-test-place-set:%3"), None, "this Mac's panes are not the host's");
    let text = std::fs::read_to_string(app.cfg.home.join("settings.json")).unwrap();
    assert!(text.contains("\"dir\": \"/srv/api\"") || text.contains("\"dir\":\"/srv/api\""), "{text}");

    set(&app, "devbox", "", "").unwrap();
    assert_eq!(of(&app, "devbox"), Place::default(), "cleared fields go from the record");
    assert_eq!(project_of_key(&app, key), None);
    std::fs::remove_dir_all(root).ok();
}

#[tokio::test]
async fn ac290_a_member_keeps_its_own_project_and_a_deleted_project_maps_nothing() {
    let (root, app, api) = with_host("place-member");
    let other = app.projects.lock().create("web", None, "/Users/alex/web".into()).unwrap();
    set(&app, "devbox", "/srv/api", &api).unwrap();
    let key = "tmux:devbox:default:%4";
    app.projects.lock().add_to(key, &other, None).unwrap();
    assert_eq!(project_of_key(&app, key).map(|p| p.0), Some(other.clone()), "a member's own project wins");
    assert!(!reach(&app, key).is_some_and(|(.., by_host)| by_host));
    app.projects.lock().remove(key).ok();
    app.projects.lock().delete(&api).ok();
    assert_eq!(of(&app, "devbox").project, "", "a deleted project maps nothing");
    assert_eq!(project_of_key(&app, "tmux:devbox:default:%5"), None);
    std::fs::remove_dir_all(root).ok();
}

#[tokio::test]
async fn ac290_refused_a_relative_folder_a_gone_project_and_an_unknown_host() {
    let (root, app, api) = with_host("place-refused");
    assert_eq!(set(&app, "devbox", "srv/api", &api), Err("A folder starts with / or ~.".into()));
    assert_eq!(set(&app, "devbox", "/srv", "nope"), Err("That project is gone: choose another.".into()));
    assert_eq!(set(&app, "other", "/srv", ""), Err("no host named other".into()));
    assert_eq!(of(&app, "devbox"), Place::default(), "nothing kept on a refusal");
    std::fs::remove_dir_all(root).ok();
}

/// A pool agent of `project` on `host`, as the store would give it.
fn agent_on(project: &str, host: Option<&str>) -> crate::tasks::agents::Agent {
    crate::tasks::agents::Agent { id: "a1".into(), project: project.into(), name: "Fixer".into(), kind: "claude".into(), command: "claude".into(),
        effort: String::new(), color: 0, at_once: 1, week_limit: None, month_limit: None, line: "claude".into(), host: host.map(str::to_string) }
}

#[tokio::test]
async fn ac291_a_pool_agent_on_a_host_starts_in_its_folder_while_the_host_is_its_projects() {
    let (root, app, api) = with_host("place-agent");
    let on_host = agent_on(&api, Some("devbox"));
    let at = |a: &crate::tasks::agents::Agent| agent_place(&all(&app), a, &api, (None, "/Users/alex/api".into()));
    assert_eq!(at(&agent_on(&api, None)), Ok((None, "/Users/alex/api".into())), "no host: the project's place");
    assert_eq!(at(&on_host), Err("Fixer starts on devbox, which is not this project's host: set its project in the host's menu, or choose another server for Fixer.".into()));
    set(&app, "devbox", "", &api).unwrap();
    assert_eq!(at(&on_host), Err("devbox has no folder: set it in the host's menu.".into()));
    set(&app, "devbox", "~/api", &api).unwrap();
    assert_eq!(at(&on_host), Ok((Some("devbox".into()), "~/api".into())));
    assert_eq!(mapped(&app).get("devbox"), Some(&api), "the hosts an agent of api may name");
    std::fs::remove_dir_all(root).ok();
}
