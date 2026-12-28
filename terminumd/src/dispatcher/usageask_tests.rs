// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
use super::*;
use crate::dispatcher::subscriptions::{FIVE_HOURS, WEEK};

#[test]
fn ac168_when_a_kind_is_asked() {
    assert!(due(None, 1000, false, false), "at start: at once");
    assert!(!due(Some(1000), 1000 + IDLE_EVERY - 1, false, false), "idle: within the hour, not again");
    assert!(due(Some(1000), 1000 + IDLE_EVERY, false, false), "idle: hourly");
    assert!(!due(Some(1000), 1000 + RUNNING_EVERY - 1, true, false));
    assert!(due(Some(1000), 1000 + RUNNING_EVERY, true, false), "a run working: every ten minutes");
    assert!(due(Some(1000), 1000 + LEAST_GAP, false, true), "a task ended: soon after");
    assert!(!due(Some(1000), 1000 + LEAST_GAP - 1, true, true), "tasks ending one after another: one ask");
}

fn open(v: &[(&str, usize)]) -> HashMap<String, usize> {
    v.iter().map(|(k, n)| (k.to_string(), *n)).collect()
}

#[test]
fn ac168_a_task_ended_when_a_run_has_fewer_open_or_is_gone() {
    let m = open;
    assert!(!ended(&m(&[]), &m(&[("r1", 1)])), "a run started");
    assert!(!ended(&m(&[("r1", 1)]), &m(&[("r1", 1)])));
    assert!(!ended(&m(&[("r1", 1)]), &m(&[("r1", 2)])), "a task added");
    assert!(ended(&m(&[("r1", 2)]), &m(&[("r1", 1)])), "one of two finished");
    assert!(ended(&m(&[("r1", 1)]), &m(&[])), "its run closed");
    assert!(!ended(&m(&[("r0", 0)]), &m(&[])), "a session with no task closed: no task ended");
}

/// AC-292: a kind is asked where a pool agent of it starts or the list shows a session of it, on this Mac and on a host.
#[test]
fn ac292_a_kind_is_asked_where_the_pool_or_the_list_has_it() {
    let layout = json!([
        {"id": "local/main", "items": [{"id": "tmux:local:terminum:%1", "host": null, "agent": "claude"}, {"id": "tmux:local:terminum:%2", "host": null, "agent": null, "shell": true}]},
        {"id": "devbox/main", "items": [{"id": "tmux:devbox:default:%1", "host": "devbox", "agent": "codex"}, {"id": "tmux:devbox:default:%2", "host": "devbox", "agent": "codex"},
                                         {"id": "tmux:devbox:default:%3", "host": "devbox", "agent": "gemini"}]},
    ]);
    let pair = |host: &str, kind: &str| (host.to_string(), kind.to_string());
    assert_eq!(where_asked(Vec::new(), &layout), BTreeMap::from([(pair("", "claude"), false), (pair("devbox", "codex"), false)]),
               "each machine's kinds once; a shell and a program terminum does not know: none");
    assert_eq!(where_asked(vec![pair("devbox", "codex"), pair("build", "claude")], &layout), BTreeMap::from([(pair("", "claude"), false), (pair("build", "claude"), true), (pair("devbox", "codex"), true)]),
               "a pool agent's machine with no session listed; one in both is asked once, as the pool's");
    assert!(where_asked(Vec::new(), &json!(null)).is_empty(), "a list not read yet: no session's machine");
}

/// AC-292: a failure where the list alone says a kind is asked waits the hour; where a pool agent starts, ten minutes.
#[test]
fn ac292_a_failed_ask_with_no_pool_agent_there_waits_the_hour() {
    let (mut listed, mut pool, line) = (Kind::default(), Kind::default(), Some("u"));
    assert!(listed.step(open(&[]), line, Last::Read, false, 0) && pool.step(open(&[]), line, Last::Read, true, 0), "both at the first beat");
    done(&mut listed);
    done(&mut pool);
    assert!(pool.step(open(&[]), line, Last::Failed, true, RUNNING_EVERY), "a pool agent's: ten minutes after its failure");
    assert!(!listed.step(open(&[]), line, Last::Failed, false, RUNNING_EVERY), "the list's alone: not yet");
    assert!(!listed.step(open(&[]), line, Last::Failed, false, IDLE_EVERY - 1));
    assert!(listed.step(open(&[]), line, Last::Failed, false, IDLE_EVERY), "an hour after it");
}

/// An ask that ended, as Busy's drop says it.
fn done(k: &mut Kind) {
    k.busy = false;
}

#[test]
fn ac168_a_task_ending_too_soon_after_an_ask_is_asked_for_later() {
    let (mut k, line) = (Kind::default(), Some("u"));
    assert!(k.step(open(&[("r1", 1)]), line, Last::Read, true, 0), "the first beat asks");
    assert!(!k.step(open(&[("r1", 1)]), line, Last::Read, true, 10), "busy");
    done(&mut k);
    assert!(!k.step(open(&[("r1", 0)]), line, Last::Read, true, 30), "its task ended 30 s after the ask: not yet");
    assert!(!k.step(open(&[("r1", 0)]), line, Last::Read, true, 45));
    assert!(k.step(open(&[("r1", 0)]), line, Last::Read, true, 60), "a minute after the ask: that end is asked for");
    done(&mut k);
    assert!(!k.step(open(&[("r1", 0)]), line, Last::Read, true, 200), "then idle: hourly");
    assert!(k.step(open(&[]), line, Last::Read, true, 60 + IDLE_EVERY));
}

#[test]
fn ac168_a_task_ending_during_an_ask_is_asked_for_after_it() {
    let (mut k, line) = (Kind::default(), Some("u"));
    assert!(k.step(open(&[("r1", 2)]), line, Last::Read, true, 0));
    assert!(!k.step(open(&[("r1", 1)]), line, Last::Read, true, 70), "a task ended while it is asked: busy");
    done(&mut k);
    assert!(k.step(open(&[("r1", 1)]), line, Last::Read, true, 100), "asked once that ask is over");
}

#[test]
fn ac168_a_failed_ask_is_tried_again_in_ten_minutes_and_a_changed_line_at_once() {
    let mut k = Kind::default();
    assert!(k.step(open(&[]), Some("u"), Last::Read, true, 0));
    done(&mut k);
    assert!(!k.step(open(&[]), Some("u"), Last::Failed, true, RUNNING_EVERY - 1));
    assert!(k.step(open(&[]), Some("u"), Last::Failed, true, RUNNING_EVERY), "failed: as often as while working");
    done(&mut k);
    assert!(k.step(open(&[]), Some("v"), Last::Read, true, RUNNING_EVERY + 5), "its line changed: at once");
    done(&mut k);
    assert!(!k.step(open(&[("r1", 1)]), None, Last::Read, true, IDLE_EVERY * 9), "no line: never");
}

#[test]
fn ac168_an_account_with_no_limits_is_asked_hourly_at_most() {
    let mut k = Kind::default();
    assert!(k.step(open(&[("r1", 1)]), Some("u"), Last::Read, true, 0));
    done(&mut k);
    assert!(!k.step(open(&[("r1", 1)]), Some("u"), Last::NoLimits, true, RUNNING_EVERY), "a run working: not every ten minutes");
    assert!(!k.step(open(&[("r1", 0)]), Some("u"), Last::NoLimits, true, LEAST_GAP + 5), "a task ended: not soon after");
    assert!(!k.step(open(&[("r1", 0)]), Some("u"), Last::NoLimits, true, IDLE_EVERY - 1));
    assert!(k.step(open(&[("r1", 0)]), Some("u"), Last::NoLimits, true, IDLE_EVERY), "hourly");
    done(&mut k);
    assert!(k.step(open(&[("r1", 1)]), Some("u"), Last::Failed, true, IDLE_EVERY + RUNNING_EVERY), "a failure after it: ten minutes again");
    done(&mut k);
    assert!(k.step(open(&[]), Some("v"), Last::NoLimits, true, IDLE_EVERY + RUNNING_EVERY + 1), "its line changed: at once, whatever it said");
}

#[tokio::test]
async fn ac168_a_command_answering_no_limits_gives_no_windows_and_no_failure() {
    let line = "echo '[{\"type\":\"result\",\"result\":\"API key\",\"total_cost_usd\":0.01}]'";
    assert_eq!(ask("claude", line, &dir("nolimits"), Duration::from_secs(10)).await, Ok(Vec::new()));
}

#[tokio::test]
async fn ac168_no_limits_is_no_state_when_the_command_ended_in_failure() {
    let line = "echo '[{\"type\":\"result\",\"result\":\"API key\"}]'; echo 'boom' >&2; exit 1";
    let why = ask("claude", line, &dir("nolimitsfail"), Duration::from_secs(10)).await.unwrap_err();
    assert_eq!(why, "it ended with exit 1: boom", "a failure keeps its ten minutes");
    let cut = "echo '[{\"type\":\"system\",\"subtype\":\"init\"}]'";
    assert_eq!(ask("claude", cut, &dir("nolimitscut"), Duration::from_secs(10)).await.unwrap_err(), "its answer has no result");
}

/// A folder of its own for one test's command.
fn dir(name: &str) -> std::path::PathBuf {
    crate::testutil::temp_root().join(format!("usage-{name}"))
}

/// A shell word: `s` in single quotes.
fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

#[tokio::test]
async fn ac168_claude_s_command_s_output_is_read() {
    let out = json!([{"type": "system", "subtype": "init"}, {"type": "assistant", "usage_report": {"rate_limits": {"limits": [
        {"kind": "session", "percent": 34, "resets_at": "2026-11-12T14:00:00Z", "scope": null},
        {"kind": "weekly_all", "percent": 52, "resets_at": null, "scope": null}]}}}, {"type": "result", "total_cost_usd": 0}]).to_string();
    let got = ask("claude", &format!("printf '%s' {}", quoted(&out)), &dir("claude"), Duration::from_secs(10)).await.unwrap();
    assert_eq!(got, vec![Window { minutes: FIVE_HOURS, used: 34.0, resets_at: Some(1794492000) }, Window { minutes: WEEK, used: 52.0, resets_at: None }]);
}

#[tokio::test]
async fn ac168_codex_s_app_server_is_asked_and_its_input_closed() {
    // a stand-in app-server: the three lines asked for, its answers, then it waits for its input's end
    let answer = json!({"id": 2, "result": {"rateLimits": {"primary": {"usedPercent": 21, "windowDurationMins": 10080, "resetsAt": 1795078866}, "secondary": null}}}).to_string();
    let line = format!("read a; read b; read c; case \"$c\" in *account/rateLimits/read*) ;; *) exit 9;; esac; echo '{{\"id\":1,\"result\":{{}}}}'; echo {}; cat >/dev/null", quoted(&answer));
    let started = std::time::Instant::now();
    let got = ask("codex", &line, &dir("codex"), Duration::from_secs(10)).await.unwrap();
    assert_eq!(got, vec![Window { minutes: WEEK, used: 21.0, resets_at: Some(1795078866) }]);
    assert!(started.elapsed() < Duration::from_secs(5), "its input closed once it answered: {:?}", started.elapsed());
}

#[tokio::test]
async fn ac168_a_failing_command_says_why() {
    let d = dir("fails");
    let why = |line: &'static str| { let d = d.clone(); async move { ask("claude", line, &d, Duration::from_secs(10)).await.unwrap_err() } };
    assert!(why("no-such-program-tm168 -p /usage").await.contains("not found on terminumd's PATH"));
    assert_eq!(why("echo 'Error: not logged in' >&2; exit 1").await, "it ended with exit 1: Error: not logged in");
    assert_eq!(why("echo '[{\"type\":\"result\",\"is_error\":true,\"result\":\"Not logged in\"}]'").await, "its answer was an error: Not logged in");
    // AC-168: EOF after the request, rather than a race with the request's write.
    let codex = ask("codex", "read -r a && read -r b && read -r c", &d, Duration::from_secs(10)).await.unwrap_err();
    assert_eq!(codex, "it ended without an answer");
}

/// AC-292: a host's command missing there is said with the host's name, on that host's reading alone.
#[tokio::test]
async fn ac292_a_command_missing_on_a_host_names_the_host() {
    let mut cmd = tokio::process::Command::new("/bin/sh");
    cmd.arg("-c").arg("exit 127");
    let why = asked("claude", cmd, Duration::from_secs(10), "devbox's login PATH").await.unwrap_err();
    assert_eq!(why, "its program was not found on devbox's login PATH: set dispatcher.usageCommands with its full path");
}

#[tokio::test]
async fn ac168_codex_s_input_closing_before_the_request_says_why() {
    // AC-168: force the other ordering of the exit-only stand-in and the request's write.
    let mut child = tokio::process::Command::new("/bin/sh")
        .args(["-c", "exit 0"]).current_dir(crate::testutil::temp_root())
        .stdin(Stdio::piped()).stdout(Stdio::piped()).kill_on_drop(true).spawn().unwrap();
    let (mut input, out) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
    assert!(tokio::time::timeout(Duration::from_secs(10), child.wait()).await.unwrap().unwrap().success());
    let why = codex_answer(&mut input, out).await.unwrap_err();
    assert_eq!(why, format!("its input closed: {}", std::io::Error::from_raw_os_error(libc::EPIPE)));
}

#[tokio::test]
async fn ac168_a_command_saying_much_on_its_error_output_still_answers() {
    let out = json!([{"usage_report": {"rate_limits": {"limits": [{"kind": "weekly_all", "percent": 7, "resets_at": null, "scope": null}]}}}]).to_string();
    let line = format!("head -c 300000 /dev/zero | tr '\\0' x >&2; printf '%s' {}", quoted(&out));
    let got = ask("claude", &line, &dir("loud"), Duration::from_secs(10)).await.unwrap();
    assert_eq!(got[0].used, 7.0);
}

#[tokio::test]
async fn ac168_what_a_command_leaves_running_ends_with_its_group() {
    let d = dir("leaves");
    let pidfile = d.join("left.pid");
    let out = json!([{"usage_report": {"rate_limits": {"limits": [{"kind": "weekly_all", "percent": 7, "resets_at": null, "scope": null}]}}}]).to_string();
    let line = format!("sh -c 'trap \"\" TERM; sleep 30' </dev/null >/dev/null 2>&1 & echo $! > {}; printf '%s' {}", quoted(&pidfile.display().to_string()), quoted(&out));
    assert!(ask("claude", &line, &d, Duration::from_secs(10)).await.is_ok());
    let pid: i32 = std::fs::read_to_string(&pidfile).unwrap().trim().parse().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    // SAFETY: signal 0 only asks whether the pid is there
    assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "one that ignores SIGTERM ends too");
}

#[tokio::test]
async fn ac168_a_command_that_hangs_is_ended_with_what_it_started() {
    let d = dir("hangs");
    let pidfile = d.join("child.pid");
    let line = format!("sleep 30 & echo $! > {}; wait", quoted(&pidfile.display().to_string()));
    let started = std::time::Instant::now();
    assert_eq!(ask("claude", &line, &d, Duration::from_millis(500)).await.unwrap_err(), "no answer in 0.5 s");
    assert!(started.elapsed() < Duration::from_secs(4));
    let pid: i32 = std::fs::read_to_string(&pidfile).unwrap().trim().parse().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    // SAFETY: signal 0 only asks whether the pid is there
    assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "its child ended with its group");
}

#[test]
fn ac168_the_path_finds_the_agents_installers_folders() {
    let p = path();
    assert!(p.split(':').any(|d| d.ends_with("/.local/bin")) && p.split(':').any(|d| d == "/opt/homebrew/bin"), "{p}");
}
