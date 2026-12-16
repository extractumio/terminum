// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-314. Check the reviewed item again before sending a single provider write.
use serde::Deserialize;
use serde_json::Value;
use super::Repo;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind { Merge, Reject, Cancel, Retry }

#[derive(Deserialize)]
pub(super) struct Action {
    pub repo: Repo,
    action: Kind,
    id: u64,
    sha: String,
    target: Option<String>,
    status: Option<String>,
    attempt: Option<u64>,
}

pub(super) struct Write {
    method: &'static str,
    path: String,
    field: Option<String>,
    kind: Kind,
}

const STALE: &str = "This item changed. Refresh and review it again.";

impl Action {
    fn path(&self) -> String {
        let collection = match (self.action, self.repo.github()) {
            (Kind::Merge | Kind::Reject, true) => "pulls",
            (Kind::Merge | Kind::Reject, false) => "merge_requests",
            (_, true) => "actions/runs",
            (_, false) => "pipelines",
        };
        format!("/{collection}/{}", self.id)
    }

    pub(super) async fn prepare(&self) -> Result<Write, String> {
        let path = self.path();
        let (_, item) = tokio::try_join!(self.repo.verify(), self.repo.call("GET", &path, None))?;
        self.review(&item)
    }

    fn review(&self, item: &Value) -> Result<Write, String> {
        let gh = self.repo.github();
        let path = self.path();
        let kind = self.action;
        match kind {
            Kind::Merge | Kind::Reject => {
                let request = self.repo.request(item)?;
                let target = if gh { &item["base"]["ref"] } else { &item["target_branch"] };
                if request["id"] != self.id || request["sha"] != self.sha || target.as_str().is_none()
                    || target.as_str() != self.target.as_deref() || item["state"] != if gh { "open" } else { "opened" } {
                    return Err(STALE.into());
                }
                if matches!(kind, Kind::Reject) {
                    let (method, field) = if gh { ("PATCH", "state=closed") } else { ("PUT", "state_event=close") };
                    return Ok(Write { method, path, field: Some(field.into()), kind });
                }
                if request["draft"] == true {
                    return Err("A draft cannot be merged.".into());
                }
                Ok(Write { method: "PUT", path: format!("{path}/merge"), field: Some(format!("sha={}", self.sha)), kind })
            }
            Kind::Cancel | Kind::Retry => {
                let run = self.repo.run(item)?;
                if run["id"] != self.id || run["sha"] != self.sha || run["status"].as_str() != self.status.as_deref()
                    || run["attempt"].as_u64() != self.attempt {
                    return Err(STALE.into());
                }
                let verb = match (kind, self.status.as_deref()) {
                    (Kind::Cancel, Some("running" | "pending" | "in_progress" | "queued" | "waiting")) => "cancel",
                    (Kind::Retry, Some("failed" | "failure" | "cancelled" | "canceled" | "timed_out")) => if gh { "rerun" } else { "retry" },
                    _ => return Err(STALE.into()),
                };
                Ok(Write { method: "POST", path: format!("{path}/{verb}"), field: None, kind })
            }
        }
    }
}

impl Write {
    pub(super) async fn send(self, repo: &Repo) -> Result<(), String> {
        let result = repo.call(self.method, &self.path, self.field.as_deref()).await
            .map_err(|why| format!("{why} Refresh to check the outcome before trying again."))?;
        self.confirm(repo.github(), &result)
    }

    fn confirm(&self, gh: bool, result: &Value) -> Result<(), String> {
        let ok = match self.kind {
            Kind::Merge if gh => result["merged"] == true,
            Kind::Merge => result["state"] == "merged",
            Kind::Reject => result["state"] == "closed",
            Kind::Cancel | Kind::Retry if gh => result.is_null() || result.as_object().is_some_and(|o| o.is_empty()),
            Kind::Cancel | Kind::Retry => result["id"].is_u64() && result["status"].is_string(),
        };
        if !ok {
            return Err("The provider did not confirm the action. Refresh and check its status.".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ac314_decisions_require_open_unchanged_requests_and_a_confirmed_result() {
        for gh in [true, false] {
            let hash = "b".repeat(40);
            let mut item = if gh {
                json!({"number":42, "head":{"sha":hash}, "base":{"ref":"main"}, "state":"open"})
            } else {
                json!({"iid":42, "sha":hash, "target_branch":"main", "state":"opened"})
            };
            let mut a = Action { repo: super::super::tests::repo(gh), action: Kind::Merge, id:42, sha: hash, target: Some("main".into()), status: None, attempt: None };
            let w = a.review(&item).unwrap();
            assert!(w.path.ends_with("/42/merge"));
            assert_eq!(w.field.as_deref().unwrap(), format!("sha={}", a.sha));
            assert!(w.confirm(gh, &json!({"merged":false})).is_err());
            assert!(w.confirm(gh, &json!({"merged":true,"state":"merged"})).is_ok());
            item["draft"] = true.into();
            assert!(a.review(&item).is_err());
            a.action = Kind::Reject;
            let w = a.review(&item).unwrap();
            assert_eq!(w.method, if gh { "PATCH" } else { "PUT" });
            assert_eq!(w.field.as_deref(), Some(if gh { "state=closed" } else { "state_event=close" }));
            a.target = Some("other".into());
            assert!(a.review(&item).is_err());
            a.target = Some("main".into());
            a.sha = "c".repeat(40);
            assert!(a.review(&item).is_err());
            a.sha = "b".repeat(40);
            item["state"] = "closed".into();
            assert!(a.review(&item).is_err());
        }
    }

    #[test]
    fn ac314_pipeline_actions_follow_status_and_attempt() {
        for gh in [true, false] {
            let hash = "e".repeat(40);
            let mut run = json!({"id":7,"sha":hash,"head_sha":hash,"status":"running","run_attempt":2});
            let mut a = Action { repo: super::super::tests::repo(gh), action: Kind::Cancel, id:7, sha: hash, target: None, status: Some("running".into()), attempt: Some(2) };
            assert!(a.review(&run).unwrap().path.ends_with("/7/cancel"));
            run["run_attempt"] = 3.into();
            assert!(a.review(&run).is_err());
            a.attempt = Some(3);
            a.action = Kind::Retry;
            assert!(a.review(&run).is_err());
            a.status = Some("failed".into());
            run["status"] = "failed".into();
            assert!(a.review(&run).unwrap().path.ends_with(if gh { "/7/rerun" } else { "/7/retry" }));
        }
    }
}
