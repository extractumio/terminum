// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-314. Validate the project link before any provider call.
use super::*;

pub(super) fn repo(gh: bool) -> Repo {
    let (provider, path) = if gh { ("github", "org/service") } else { ("gitlab", "org/group/service") };
    Repo { provider: provider.into(), path: path.into() }
}

#[test]
fn ac314_repository_paths_and_project_isolation() {
    Repo { provider: "github".into(), path: "org/.github".into() }.validate().unwrap();
    for gh in [true, false] {
        let mut r = repo(gh);
        r.validate().unwrap();
        for path in ["org", "../x", "org/.", "org//repo", "org/%2e", "org/a?b", "org/-b", "org/a\nb", "a/{repo}", "https://gitlab.com/group/name"] {
            r.path = path.into();
            assert!(r.validate().is_err(), "{path}");
        }
    }
    let store = crate::tasks::store::Store::open(crate::testutil::fresh_dir("project-ci").join("kanban.sqlite"));
    store.with(|tx| {
        tx.execute("INSERT INTO projects (id, name, color, dir, place) VALUES ('api', 'api', 0, '/srv/api', 0)", []).map_err(sql)?;
        save(tx, "api", Change { previous: None, repo: Some(repo(true)) })?;
        assert!(linked(tx, "default")?.is_none());
        assert_eq!(save(tx, "api", Change { previous: Some(repo(false)), repo: None }).unwrap_err(), CHANGED);
        assert_eq!(linked(tx, "api")?, Some(repo(true)));
        save(tx, "api", Change { previous: Some(repo(true)), repo: None })?;
        assert!(linked(tx, "api")?.is_none());
        assert!(linked(tx, "gone").is_err());
        Ok(())
    }).unwrap();
}
