// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
use super::*;

#[test]
fn platforms_with_a_helper() {
    assert_eq!(platform("Darwin", "arm64"), Some("macos-aarch64"));
    assert_eq!(platform("Linux", "aarch64"), Some("linux-aarch64"));
    assert_eq!(platform("FreeBSD", "amd64"), None);
}

#[test]
fn ac84_build_identity_and_files_compatibility_are_separate() {
    assert!(compatible(crate::agent::AGENT_ID, false));
    assert!(compatible("0123456789ab", true));
    assert!(!compatible("0123456789ab", false));
    for id in ["", "legacy", "2999000cdbc1"] {
        assert!(!compatible(id, true), "{id}");
    }
    assert!(current(crate::agent::AGENT_ID));
    assert!(!current("0123456789ab"), "another build");
    assert!(!current(""), "no helper on the host");
}

#[test]
fn the_helper_answer_is_the_last_non_empty_line() {
    assert_eq!(answer("Welcome to devbox\nlast login: today\n0123456789ab\n"), "0123456789ab", "rc noise before");
    assert_eq!(answer("noise\n0123456789ab\n\n  \n"), "0123456789ab", "a trailing blank line");
    assert_eq!(answer("noise\r\n0123456789ab\r\n\r\n"), "0123456789ab", "CRLF");
    assert_eq!(answer(""), "");
}

#[tokio::test]
async fn a_forward_counts_only_when_the_helper_answers() {
    let dir = crate::testutil::temp_root().join(format!("tm-fw-{}", crate::auth::crypto::random_hex::<4>()));
    std::fs::create_dir_all(&dir).unwrap();
    let (up, refused) = (dir.join("up.sock"), dir.join("no.sock"));
    let (l1, l2) = (tokio::net::UnixListener::bind(&up).unwrap(), tokio::net::UnixListener::bind(&refused).unwrap());
    tokio::spawn(async move {
        let (mut s, _) = l1.accept().await.unwrap();
        let mut b = [0u8; 64];
        let _ = s.read(&mut b).await;
        let _ = s.write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n").await;
    });
    // an sshd refusing the channel: ssh accepted on the Mac, then closes it
    tokio::spawn(async move { drop(l2.accept().await.unwrap()) });
    assert_eq!(answers(tokio::net::UnixStream::connect(&up).await.unwrap()).await, Ok(()));
    assert!(answers(tokio::net::UnixStream::connect(&refused).await.unwrap()).await.is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Issue #8 (AC-83): what reaches the host's login shell, run by zsh as sshd does (`$SHELL -c`):
/// the helper's removal with no old helper to match, which zsh's nomatch aborted.
#[test]
fn a_zsh_login_shell_runs_the_helpers_scripts_as_sh() {
    if std::process::Command::new("zsh").arg("-c").arg("true").output().is_err() {
        return eprintln!("skipped: zsh is not on PATH");
    }
    let home = crate::testutil::fresh_dir("zsh-host");
    std::fs::create_dir_all(home.join(".terminum/bin")).unwrap();
    std::fs::write(home.join(".terminum/bin/terminumd-agent-0123abcd"), "x").unwrap();
    let mut c = Command::new("ssh");
    with_command(&mut c, &["alex@devbox.example".to_string()], &remove_script());
    let remote = c.as_std().get_args().last().unwrap().to_str().unwrap().to_string();
    assert!(remote.starts_with("exec /bin/sh -c '"), "{remote}");
    let out = std::process::Command::new("zsh").arg("-c").arg(&remote).env("HOME", &home).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(!home.join(".terminum").exists(), "the helper and its folders went");
    // as it was: the script itself in zsh stops at the first glob that matches nothing
    std::fs::create_dir_all(home.join(".terminum/bin")).unwrap();
    let old = std::process::Command::new("zsh").arg("-c").arg(remove_script()).env("HOME", &home).output().unwrap();
    assert!(String::from_utf8_lossy(&old.stderr).contains("no matches found"), "{old:?}");
    let _ = std::fs::remove_dir_all(&home);
}

/// An app with host `devbox` in `status`, its record `rec`; no link is started.
fn with_host(tag: &str, rec: serde_json::Value, status: crate::tmux::server::Status) -> (std::path::PathBuf, Shared) {
    let (root, app) = crate::testutil::app(tag);
    app.looks.settings.write().hosts.insert("devbox".into(), rec);
    let link = crate::tmux::server::Link::Ssh { ssh: "unused".into(), args: vec!["alex@devbox.example".into()] };
    let host = crate::tmux::server::Server::new("devbox", "default", link, app.changed.clone());
    *host.status.lock() = status;
    app.tmux.add_host(host);
    (root, app)
}

#[tokio::test]
async fn ac83_files_wait_for_consent_and_a_failure_or_a_no_is_said() {
    use crate::tmux::server::Status;
    let state = |app: &Shared| crate::hosts::offer(app, "devbox")["state"].as_str().unwrap().to_string();
    let (root, app) = with_host("offer-new", serde_json::json!({"ssh": ["alex@devbox.example"]}), Status::Connecting);
    assert_eq!(state(&app), "ask", "no decision yet, no setup");
    let stale = crate::hosts::action(&app, "devbox", "enable", Some("previous")).await;
    assert!(stale.unwrap_err().contains("destination changed"));
    assert!(app.tunnels.0.lock().is_empty());
    set(&app, "devbox", "failed", "the host has no helper for its platform");
    app.tunnels.0.lock().get_mut("devbox").unwrap().failed_at = Some(Instant::now());
    let failed = crate::hosts::offer(&app, "devbox");
    assert_eq!((failed["state"].as_str(), failed["why"].as_str()), (Some("ask"), Some("the host has no helper for its platform")), "a failed setup says why and offers to try again");
    app.looks.settings.write().hosts["devbox"]["files"] = "declined".into();
    app.looks.settings.write().hosts["devbox"]["agents"] = "off".into();   // nothing here reaches ssh
    assert_eq!(state(&app), "dismissed", "the user's No thanks or Remove: nothing is set up");
    assert_eq!(crate::hosts::deployment::shown(&app, "devbox")["status"], "absent");
    // the next attach tries a failed setup again; a host the user declined starts nothing
    attached(&app, "devbox");
    assert!(!failed_none(&app), "a link that drops and comes back does not try a fresh failure again");
    retry(&app, "devbox", true);
    assert!(failed_none(&app), "the user adding the host again does");
    let (root2, old) = with_host("offer-old", serde_json::json!({"ssh": ["alex@devbox.example"], "helper": "0123456789ab"}), Status::Attached);
    assert_eq!(state(&old), "dismissed", "a helper's build and no state: the user removed it before removals were recorded");
    drop(old);
    std::fs::remove_dir_all(root2).unwrap();
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
    let (root, app) = with_host("offer-off", serde_json::json!({"ssh": ["alex@devbox.example"]}), Status::Off);
    assert_eq!(state(&app), "ask", "a host that is off is not being set up");
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

fn failed_none(app: &Shared) -> bool {
    failed(app, "devbox").is_none()
}

#[tokio::test]
async fn ac99_hooks_wait_for_a_current_approved_helper() {
    let (root, app) = crate::testutil::app("auto-agents");
    for (files, agents, state, eligible) in [
        (None, None, "up", false),
        (Some("declined"), None, "up", false),
        (Some("enabled"), Some("off"), "up", false),
        (Some("enabled"), Some("enabled"), "up", false),
        (Some("enabled"), None, "missing", false),
        (Some("enabled"), None, "outdated", false),
        (Some("enabled"), None, "up", true),
    ] {
        app.looks.settings.write().hosts.insert("devbox".into(), serde_json::json!({"files": files, "agents": agents}));
        set(&app, "devbox", state, "");
        assert_eq!(super::super::agents::eligible(&app, "devbox"), eligible, "{files:?} {agents:?} {state}");
    }
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

/// AC-196: files-remove removes the clock metadata as well as all log segments.
#[test]
fn ac196_helper_removal_includes_rotation_metadata() {
    let script = remove_script();
    assert!(script.contains("$d/logs/.agent.log.since"));
    assert!(script.contains("$d/logs/agent.log"));
}

#[test]
fn ac86_only_the_dedicated_helper_can_be_sent() {
    let dir = crate::testutil::fresh_dir("helper-path");
    let here = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    std::fs::write(dir.join("terminumd"), "server").unwrap();
    assert!(helper_at(&dir, &here).is_err());
    let local = dir.join("terminumd-agent");
    std::fs::write(&local, "cargo helper").unwrap();
    assert_eq!(helper_at(&dir, &here).unwrap(), local);
    assert!(helper_at(&dir, "other").is_err());
    let folder = dir.join("agents").join(&here);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("terminumd"), "packaged server").unwrap();
    assert_eq!(helper_at(&dir, &here).unwrap_err(), format!("no helper for {here} in this build"));
    let packaged = folder.join("terminumd-agent");
    std::fs::write(&packaged, "packaged helper").unwrap();
    assert_eq!(helper_at(&dir, &here).unwrap(), packaged);
    std::fs::remove_dir_all(dir).unwrap();
}
