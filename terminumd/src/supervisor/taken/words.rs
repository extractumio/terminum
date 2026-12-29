// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-240: the words of every decision the Supervisor takes without its owner, for a reader who knows nothing of its
//! inside: what happened, what was decided and what that means, what each key does next.

use percent_encoding::utf8_percent_encode;

use crate::supervisor::{Detector, Mode, Rule, breakers::Wanted, config_changes::OwnerTarget, config_replay::Receipt, decisions::Kept, holds::Kind as Hold,
    problem_text::{ENCODED, day, number, task_link, task_url}};

use super::{Act, Card, Key, plain::{literally, unplain}};

/// The key that makes a proposed change, or an engine request a task.
pub(in crate::supervisor) const DO: &str = "do";
/// The key that leads to the paused check.
pub(super) const BREAKER: &str = "breaker";
const IDLE: &str = "Nothing changes if you do nothing.";
/// Who starts a task the Supervisor made (AC-238).
pub(in crate::supervisor) const STARTS: &str = "You or the project's manager starts it; nothing starts it by itself.";

fn settings(project: &str, tab: &str) -> Act {
    Act::Open(format!("/kanban/?settings={}&tab={tab}", utf8_percent_encode(project, ENCODED)))
}

fn found(link: Option<String>) -> Option<Key> {
    link.map(|link| Key::new("found", "See what was found", "Opens the finding this came from, with its numbers.", Act::Open(link)))
}

/// A round's own words in a sentence of code's, left out when they are not plain.
fn said(lead: &str, words: &str) -> String {
    if words.is_empty() || unplain(words).is_some() { String::new() } else { format!(" {lead}: “{}”.", literally(words.trim_end_matches('.'))) }
}

/// One proposed change of a check, by what it would do.
pub(in crate::supervisor) enum Proposed<'a> {
    Limits { before: &'a Detector, after: &'a Detector },
    On,
    Off,
    Quiet { mode: Mode, reason: &'a str, until: i64 },
}

/// What the replay found, for one who asks "would it have been better?".
pub(in crate::supervisor) fn tried(replay: &Receipt) -> String {
    let Some(first) = replay.first.filter(|_| replay.measured()) else {
        return "The project's records cannot show how often it would have reported.".into();
    };
    let (before, after) = (replay.before.firings, replay.after.firings);
    let compared = match (before, after) {
        (0, 0) => "nothing, as now".into(),
        _ if before == after => format!("{}, as often as now", times(after)),
        _ => format!("{} instead of {}", times(after), times(before)),
    };
    format!("Tried on the project's past data, week by week from {} to {}, the check would have reported {compared}.{}", day(first), day(replay.at), quality(replay))
}

/// How often the check reports as it is, where nothing else was tried on it: its reports heard elsewhere, or a setting
/// that is not its own.
fn reports(replay: &Receipt) -> String {
    let Some(first) = replay.first.filter(|_| replay.measured()) else {
        return "The project's records cannot show how often it reports.".into();
    };
    format!("On the project's past data, week by week from {} to {}, the check as it is reports {}.{}", day(first), day(replay.at), times(replay.before.firings), quality(replay))
}

fn times(n: usize) -> String {
    match n { 0 => "nothing".into(), 1 => "once".into(), n => format!("{n} times") }
}

fn quality(replay: &Receipt) -> String {
    match replay.judged() {
        Some((right, wrong)) => format!(" Of its reports then, {right} proved right and {wrong} wrong."),
        None => " Nobody has marked those reports right or wrong, so this says how often, not how well.".into(),
    }
}

/// A change of one check that only the owner makes (AC-253): it was not made.
pub(in crate::supervisor) fn change(rule: Rule, proposed: &Proposed, replay: &Receipt, link: Option<String>, at: i64) -> Card {
    let (check, watches, on) = (rule.check(), rule.watches(), day(at));
    let (title, happened, decided, label, next) = match proposed {
        Proposed::Limits { before, after } => {
            let mut said = Vec::new();
            if before.threshold != after.threshold {
                said.push(format!("its limit is {}; the proposal is {}", rule.limit(before.threshold), rule.limit(after.threshold)));
            }
            if before.window_days != after.window_days {
                said.push(format!("it looks at the last {} days; the proposal is {}", before.window_days, after.window_days));
            }
            (format!("A check keeps its settings: {watches}"),
             format!("On {on}, an investigation proposed other settings for {check}. Today {}. {}", said.join(", and "), tried(replay)),
             "The check keeps its settings.", "Make this change", "The check uses the new settings from its next look.")
        }
        Proposed::On => (format!("A check stays off: {watches}"),
            format!("On {on}, an investigation proposed to switch on {check}. {}", tried(replay)),
            "The check stays off.", "Switch the check on", "The check starts looking. Its findings are only listed on this screen until you press Make live beside it."),
        Proposed::Off => (format!("A check stays on: {watches}"),
            format!("On {on}, an investigation proposed to switch off {check}. {}", tried(replay)),
            "The check stays on and goes on reporting.", "Switch the check off", "The check stops looking and reports nothing more."),
        Proposed::Quiet { mode, reason, until } => {
            let (how, label, next) = match mode {
                Mode::Off => ("would not look at all", "Pause the check until then", "The check does not look until that day, then goes on by itself."),
                Mode::Digest => ("would report only in the daily summary", "Report only in the daily summary", "Until that day its findings are only in the daily summary; after it the check reports as before."),
                _ => ("would keep its findings to this screen", "Show its findings only here", "Until that day its findings are only listed on this screen; after it the check reports as before."),
            };
            (format!("A check keeps reporting: {watches}"),
             format!("On {on}, an investigation proposed to quiet {check} until {}. Until then it {how}.{} {}", day(*until), self::said("Its reason", reason), reports(replay)),
             "The check goes on reporting.", label, next)
        }
    };
    let next = format!("{next} Revert change, under Configuration changes on this screen, takes it back.");
    let mut keys = vec![Key::new(DO, label, &next, Act::Press)];
    keys.extend(found(link));
    Card { title, happened: format!("{happened} Only you can make this change."),
        decided: format!("{decided} {IDLE}"), keys }
}

/// What a change of a check did to its settings, a line each: "Its limit: 2 failed runs of one task → 3 …".
pub(in crate::supervisor) fn made(rule: Rule, before: &Detector, after: &Detector, quiet: Option<(&str, i64)>) -> Vec<String> {
    let works = |mode| match mode {
        Mode::Off => "off", Mode::Live => "on", Mode::Digest => "on, in the daily summary only", Mode::Shadow => "on, its findings listed on this screen only",
    };
    let mut lines = Vec::new();
    if before.mode != after.mode { lines.push(format!("The check: {} → {}", works(before.mode), works(after.mode))); }
    if before.threshold != after.threshold { lines.push(format!("Its limit: {} → {}", rule.limit(before.threshold), rule.limit(after.threshold))); }
    if before.window_days != after.window_days { lines.push(format!("It looks at: the last {} days → the last {}", before.window_days, after.window_days)); }
    lines.extend(quiet.map(|(reason, until)| format!("Quiet until {}.{}", day(until), said("The reason", reason))));
    lines
}

/// The owner's own settings a round asked them to look at again.
pub(in crate::supervisor) fn owned(rule: Rule, project: &str, what: &OwnerTarget, replay: &Receipt, link: Option<String>, at: i64) -> Card {
    let (title, what) = match what {
        OwnerTarget::Page => ("What alerts you at once stays as it is", "which findings alert you at once"),
        OwnerTarget::Charter => ("The project's charter stays as it is", "the project's charter: its goal, priorities and what must never happen"),
        OwnerTarget::SurfaceMap => ("The list of sensitive files stays as it is", "the list of files whose change needs a design review first"),
    };
    let mut keys = vec![Key::new("open", "Open the settings", "Opens the project's settings on the Supervisor tab, where you change it.", settings(project, "supervisor"))];
    keys.extend(found(link));
    Card { title: title.into(),
        happened: format!("On {}, an investigation of {} proposed that you look again at {what}. {} Only you set it.", day(at), rule.check(), reports(replay)),
        decided: format!("It stays as it is. {IDLE}"), keys }
}

/// A request for something the Supervisor cannot do yet, made while no project was chosen to take it; `to`: the name of
/// the one chosen since.
pub(in crate::supervisor) fn engine(rule: Rule, project: &str, to: Option<&str>, needs: &str, link: Option<String>, at: i64) -> Card {
    let (receives, there) = match to {
        Some(name) => (format!("The project “{}” receives such requests.", literally(name)), format!("the project “{name}”")),
        None => ("No project is chosen to receive such requests.".into(), "this project".into()),
    };
    let mut keys = vec![
        Key::new(DO, "Make it a task", &format!("A task to build it goes to TODO in {there}. {STARTS}"), Act::Press),
        Key::new("open", "Choose where such requests go", "Opens the project's settings on the Supervisor tab: with an Engine project chosen, the next such request becomes a task there.", settings(project, "supervisor")),
    ];
    keys.extend(found(link));
    Card { title: format!("A check lacks something it needs: {}", rule.watches()),
        happened: format!("On {}, an investigation found that {} would need {}. {receives}", day(at), rule.check(), literally(needs)),
        decided: format!("No task was made, and the check works as it did. {IDLE}"), keys }
}

/// An action that was not done, its check paused.
pub(in crate::supervisor) struct NotDone<'a> {
    pub wanted: Wanted,
    /// the task it was about, by its ID
    pub task: Option<&'a str>,
    pub rule: Option<Rule>,
    pub breaker: i64,
    /// the owner marked an alert wrong; else two actions proved wrong
    pub marked: bool,
    pub reason: &'a str,
    /// what the check found, and its limit
    pub value: f64,
    pub limit: f64,
    pub found: String,
}

pub(in crate::supervisor) fn not_done(project: &str, n: &NotDone, at: i64) -> Card {
    let task = n.task.unwrap_or("a task that no longer exists");
    let linked = n.task.map_or_else(|| task.to_string(), task_link);
    let watched = n.rule.map_or("one of the Supervisor's checks", Rule::watches);
    let finding = || Key::new("open", "See what was found", "Opens the finding, with its numbers.", Act::Open(n.found.clone()));
    let open = |next: &str| n.task.map_or_else(finding, |id| Key::new("open", &format!("Open {id}"), next, Act::Open(task_url(id))));
    let (title, wanted, decided, key) = match n.wanted {
        Wanted::Hold(Hold::StopRun) => (format!("Not stopped: the run of {task}"), format!("stop the run of {linked}"), "The run was not stopped and goes on.",
            open("Opens the task, where Give up stops its run.")),
        Wanted::Hold(Hold::PauseDispatch) => ("Not paused: Auto-Dispatcher".into(), "pause Auto-Dispatcher, which starts tasks by itself".into(), "It was not paused and goes on starting tasks.",
            Key::new("open", "Open Auto-Dispatch", "Opens the project's settings, where you switch it off.", settings(project, "auto"))),
        Wanted::Hold(Hold::PauseIntegration) => ("Not paused: the integration queue".into(), "pause the queue that merges finished work".into(), "It was not paused and goes on merging.",
            Key::new("open", "Open Integration", "Opens the project's settings, where you pause the queue.", settings(project, "integration"))),
        Wanted::Hold(Hold::TakeOut) => (format!("Still in the integration queue: {task}"), format!("take {linked} out of the queue that merges finished work"), "It stays in the queue and is merged in its turn.",
            open("Opens the task, where you take it out of the queue.")),
        Wanted::Run => (format!("Not started: {task}"), format!("start {linked}"), "It was not started and stays where it is.",
            open("Opens the task, where RUN starts it.")),
        Wanted::Promote => (format!("Not moved to the front of the queue: {task}"), format!("move {linked} to the front of its agent's queue"), "It keeps its place in the queue.",
            open("Opens the task and its place in the queue.")),
        Wanted::ResumeRun => (format!("Not started again: the run of {task}"), format!("start again the run of {linked} it had stopped"), "The run stays stopped.",
            open("Opens the task, where RUN goes on with it.")),
        Wanted::Alert => (format!("No alert sent: {watched}"), "alert you at once".into(), "No alert was sent; the finding stays on this screen.",
            finding()),
    };
    let decided = if n.task.is_none() && !matches!(n.wanted, Wanted::Hold(Hold::PauseDispatch | Hold::PauseIntegration) | Wanted::Alert) { "Nothing was done: that task no longer exists." } else { decided };
    let found = n.rule.map_or_else(|| "one of the Supervisor's checks found something".into(), |rule|
        format!("{} found {}, where its limit is {}", rule.check(), rule.counted(n.value), rule.counted(n.limit)));
    let why = if n.marked { "you marked one of its alerts as wrong" } else { "two of its earlier actions proved wrong" };
    Card { title,
        happened: format!("On {}, {found}. The Supervisor wanted to {wanted}.{} This check may not act by itself now, because {why}.",
            day(at), said("Its reason", n.reason)),
        decided: format!("{decided} {IDLE}"),
        keys: vec![key, Key::new(BREAKER, "Let this check act again",
            "Opens the check on this screen. Change its limit in the settings, see there what the new one would have done, then press Restore autonomy.",
            Act::Open(format!("/supervisor/?project={}#breaker-{}", utf8_percent_encode(project, ENCODED), n.breaker)))] }
}

/// A charter date of the owner's that passed; `field`: priorities or allocation.
pub(in crate::supervisor) fn charter(project: &str, field: &str, due: i64) -> Card {
    let (title, them) = if field == "allocation" { ("The split of effort between kinds of work stays as it is", "how the project's effort is split between kinds of work") }
        else { ("The project's priorities stay as they are", "the project's priorities") };
    Card { title: title.into(),
        happened: format!("You asked to look again at {them} on {}. That day has passed.", day(due)),
        decided: format!("The Supervisor goes on judging the project by what you set. {IDLE}"),
        keys: vec![Key::new("open", "Open the charter", "Opens the project's settings on the Supervisor tab, where you change it and set the next date.", settings(project, "supervisor"))] }
}

/// One session over its limit: its name, the task it works on, its count of what, its limit.
pub(in crate::supervisor) struct Drifting { pub session: String, pub task: Option<String>, pub metric: String, pub value: f64, pub limit: f64 }

/// A session's name in Markdown, as it is.
fn code(name: &str) -> String { format!("`{}`", name.replace('`', "'")) }

pub(in crate::supervisor) fn drift(sessions: &[Drifting], unknown: &[String]) -> Card {
    let lines = sessions.iter().map(|s| {
        let what = match s.metric.as_str() {
            "tool_failures" => "failed steps", "repeated_tools" => "repeats of the same step", "compactions" => "times its conversation was shortened to go on",
            "subagent_starts" => "helper agents started", _ => "unusual steps",
        };
        let on = s.task.as_deref().map(|task| format!(", working on {}", task_link(task))).unwrap_or_default();
        format!("- {}{on}: {} {what} in a day, where the limit is {}", code(&s.session), number(s.value), number(s.limit))
    }).collect::<Vec<_>>().join("\n");
    let left = if unknown.is_empty() { String::new() } else {
        format!("\n\nNot counted, no numbers kept: {}.", unknown.iter().map(|s| code(s)).collect::<Vec<_>>().join(", "))
    };
    let many = sessions.len() != 1;
    let names = sessions.iter().map(|s| s.session.as_str()).collect::<Vec<_>>().join(" ");
    Card { title: if many { format!("Kept under watch: {} sessions that work unlike the others", sessions.len()) } else { "Kept under watch: a session that works unlike the others".into() },
        happened: format!("{} one thing far more often than others in this project:\n{lines}{left}", if many { "These agent sessions did" } else { "This agent session did" }),
        decided: format!("The Supervisor goes on counting. It read no conversation: {} may be going in circles, or have a big job. {IDLE}", if many { "they" } else { "it" }),
        keys: vec![Key::new("copy", "Copy the command that finds the cause",
            "Paste it into a Claude Code session of this project: that agent reads these conversations and says what went wrong.", Act::Copy(format!("/retro {names}")))] }
}

pub(in crate::supervisor) struct Choosing<'a> {
    pub kind: &'a str,
    pub problem: &'a str,
    pub why: &'a str,
    pub kept: &'a Kept,
    /// the problem's open fix task, by its ID
    pub fix: Option<String>,
    /// the question a standing rule would answer for good
    pub question: Option<&'a str>,
    pub link: Option<String>,
}

pub(in crate::supervisor) fn choice(c: &Choosing, at: i64) -> Card {
    let problem = if unplain(c.problem).is_some() { "a problem the Supervisor found" } else { c.problem };
    let title = match c.kind {
        "fix_options" => format!("No way to fix it chosen yet: {problem}"),
        "standing_rule" => "No standing answer chosen for a question you get again and again".into(),
        _ => format!("Nothing chosen yet: {problem}"),
    };
    let question = c.question.map(|q| crate::plans::rules::clean_with(q, false)).map(|q| if unplain(&q).is_some() {
        " The question itself holds terms only agents use, so it is not shown here.".into()
    } else {
        format!(" The question: “{}”.", literally(crate::inputs::text::cut(&q, 200)))
    }).unwrap_or_default();
    let label = c.kept.options.iter().find(|offer| offer.id == c.kept.recommended).map_or("", |offer| offer.label.as_str());
    let advice = if label.is_empty() || unplain(label).is_some() { String::new() } else { format!(" It recommends “{}”.{}", literally(label), said("Why", &c.kept.because)) };
    let stays = c.fix.as_deref().map_or_else(|| "The problem stays open and is measured again.".into(),
        |fix| format!("The problem stays open and is measured again; {}, the task for its fix, stays as it is.", task_link(fix)));
    let mut keys: Vec<Key> = c.kept.options.iter().map(|offer| Key { recommended: offer.id == c.kept.recommended, ..Key::new(&offer.id, &offer.label, &match (offer.work, &c.fix) {
        (Some(true), Some(fix)) => format!("Your choice goes to {fix}, the task for the fix. {STARTS}"),
        (Some(true), None) => format!("A task to do it goes to TODO. {STARTS}"),
        (Some(false), _) => "Your choice is kept with the problem. It leaves nothing to do.".into(),
        (None, _) => "Your choice is kept with the problem. Nothing starts by itself.".into(),
    }, Act::Press) }).collect();
    keys.extend(found(c.link.clone()));
    Card { title,
        happened: format!("On {}, an investigation of “{}” found several ways to go on.{}{question}{advice}", day(at), literally(problem), said("Why it is yours to choose", c.why)),
        decided: format!("Nothing was chosen, so nothing was done. {stays}{}", said("Cost of waiting", &c.kept.waiting)), keys }
}
