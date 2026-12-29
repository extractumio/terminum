// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-240: the Supervisor's own names in words for its owner. A detector is "the check" for what it watches; its
//! limit is a number with its unit; what only terminum reads never reaches a card.

use crate::supervisor::{Rule, Threshold, catalog::UNAVAILABLE, problem_text::number};

impl Rule {
    /// What the check watches, and what its limit counts.
    fn plainly(self) -> (&'static str, &'static str) {
        match self {
            Self::WaitHuman => ("tasks that wait for you longer than usual", "minutes of waiting"),
            Self::FailedWithoutReason => ("failed tasks that give no reason", "failures"),
            Self::FailedRepeat => ("a task that fails again and again", "failed runs of one task"),
            Self::RerunAfterDone => ("tasks run again after they were done", "runs after done"),
            Self::Starved => ("urgent tasks nobody starts while an agent is free", "minutes in the to-do column"),
            Self::Stuck => ("tasks in progress that nobody works on", "minutes without work"),
            Self::LeadTime => ("how long a task takes from its start to done", "minutes"),
            Self::BacklogGrowth => ("more tasks added than finished, week after week", "weeks in a row"),
            Self::CostOutlier => ("runs that cost far more than others of their kind", "dollars"),
            Self::ScheduleHealth => ("scheduled work that is skipped or fails", "missed or failed starts"),
            Self::AskRate => ("agents that ask you more questions than usual", "questions a task"),
            Self::AgentScorecard => ("agents that fail, ask or cost more than the others", "as its rate of failed runs, questions a task or dollars a run"),
            Self::Involvement => ("how much gets finished for an hour of your time", "features an hour"),
            Self::Operations => ("how many actions of yours one finished task needs", "actions a task"),
            Self::GuardBroken => ("a number that improves while a more important one gets worse", "points between the weeks"),
            Self::Allocation => ("effort that strays from the split you set", "of the effort, as a share of 1"),
            Self::UserBugAge => ("serious bugs left open too long", "minutes open"),
            Self::AnswerLatency => ("how long questions wait for your answer", "minutes"),
            Self::PriorityChurn => ("priorities changed back and forth", "changes"),
            Self::OwnerLoad => ("how much you switch between sessions and work late", "switches an hour, sessions at once or share of late work"),
            Self::Returned => ("finished work that comes back from the integration queue", "returned tasks or failed batches"),
            Self::VerifyRed => ("work whose own checks fail before it lands", "failed checks, or their share for one agent"),
            Self::DiffOutlier => ("changes far larger than others of their kind", "changed lines"),
            Self::MainRed => ("a main branch whose checks fail", "failing branches"),
            Self::SurfaceTouched => ("tasks that change files other parts rely on", "as the level of the change"),
            Self::ReviewMissing => ("changes that landed without the review they needed", "changes"),
            Self::RubberStamp => ("questions where you always take the recommended answer", "answers in a row"),
            Self::Misrouted => ("work given to an agent too weak or too strong for it", "tasks"),
            Self::Flaky => ("checks that fail once and pass when run again", "repeated checks or failed nightly runs"),
            Self::Hotspot => ("large files that are changed and fixed all the time", "points of change, size and fixes"),
            Self::Dependency => ("new outside packages the code depends on", "packages"),
            Self::MigrationEdited => ("edits to a database migration that has already run", "edits"),
            Self::BugCluster => ("folders where bugs keep coming back", "fixes"),
            Self::ReleaseTime => ("how long a finished task waits for a release", "days"),
            Self::Releases => ("how often the project is released", "releases a month or quick repair releases"),
            Self::External => ("numbers from outside the project that get worse", "points between the months"),
            Self::FeedbackAge => ("messages from users left without an answer", "minutes without an answer"),
            Self::ProbeFailed => ("the Supervisor's own readings of the project that fail", "failed readings"),
            Self::QueueGrowth => ("a queue of tasks that only grows", "more tasks in the queue"),
            Self::LimitNear => ("a subscription about to run out", "percent of the subscription"),
            Self::StalePlan => ("a session whose time left only grows", "more minutes left"),
            Self::Loop => ("sessions that repeat the same step or keep failing it", "failed steps, repeated steps or shortened conversations a day"),
            Self::Subagents => ("sessions that start far more helper agents than others", "helper agents a day"),
            Self::CollectorDead => ("the Supervisor itself no longer looking", "missed looks"),
            Self::LineDead => ("alerts that cannot be sent", "failed sends"),
            Self::ReportCritical => ("critical reports you have not read", "reports"),
            Self::UnreadReports => ("reports you have not read for long", "minutes unread"),
            Self::FollowUps => ("your replies to a report that no agent answered", "minutes without an answer"),
        }
    }

    /// The check in a sentence: `the check for "tasks that wait for you longer than usual"`.
    pub(in crate::supervisor) fn check(self) -> String {
        format!("the check for “{}”", self.plainly().0)
    }

    pub(in crate::supervisor) fn watches(self) -> &'static str { self.plainly().0 }

    /// `n` as the check counts it, with its unit: "4 hours of waiting".
    pub(super) fn counted(self, n: f64) -> String {
        let unit = self.plainly().1;
        match unit.strip_prefix("minutes") {
            Some(rest) if n >= 120.0 => format!("{} hours{rest}", number(n / 60.0)),
            _ => format!("{} {unit}", number(n)),
        }
    }

    /// Its limit in words. Some checks report at it, others only past it: these words hold for both.
    pub(super) fn limit(self, threshold: Threshold) -> String {
        match threshold {
            Threshold::Absolute(n) => self.counted(n),
            Threshold::Baseline { percentile, floor } =>
                format!("{}, and what {percentile} of 100 earlier cases stayed under", self.counted(floor)),
            Threshold::Change { by } => format!("a change of {} from the weeks before", self.counted(by)),
        }
    }
}

/// `text`, an agent's or the owner's, inside Markdown of terminum's: read as it was written, no link or mark of its own.
pub(in crate::supervisor) fn literally(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "\\`*_[]<>#|~!&".contains(c) { out.push('\\'); }
        out.push(c);
    }
    out
}

/// Markdown as a reader sees it: a link by its words, not its address.
fn shown(text: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(text.len()), text);
    while let Some(at) = rest.find("](") {
        let (before, after) = rest.split_at(at + 1);
        out.push_str(before);
        rest = after.split_once(')').map_or("", |(_, rest)| rest);
    }
    out + rest
}

/// Refuses a round's words, shown as they are written, that hold what only terminum reads, naming it (AC-240).
pub(in crate::supervisor) fn check(texts: &[&str]) -> Result<(), String> {
    refuse(texts.iter().find_map(|text| unplain(text)))
}

/// `check` of a round's Markdown, whose links stand there by their words.
pub(in crate::supervisor) fn check_markdown(text: &str) -> Result<(), String> {
    refuse(unplain(&shown(text)))
}

fn refuse(found: Option<String>) -> Result<(), String> {
    match found {
        Some(what) => Err(format!("A newcomer reads this once and decides: say in words what it is, or leave out {what}.")),
        None => Ok(()),
    }
}

/// What in `text` only terminum reads, if anything: its owner's cards leave it out or say it in words (AC-240).
pub(in crate::supervisor) fn unplain(text: &str) -> Option<String> {
    if ["{\"", "[{", "\":"].iter().any(|mark| text.contains(mark)) { return Some("JSON".into()); }
    let known = Rule::ALL.iter().map(|rule| rule.id()).chain(UNAVAILABLE.iter().map(|(name, _)| *name)).chain(["self.round_failed"]);
    if let Some(name) = known.into_iter().find(|name| text.contains(name)) { return Some(format!("the detector name {name}")); }
    let words = || text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    if words().any(|word| word.to_ascii_lowercase().starts_with("fingerprint")) { return Some("the word fingerprint".into()); }
    if let Some(code) = words().find(|word| matches!(word.as_bytes(), [b'R', b'0'..=b'5'])) { return Some(format!("the response code {code}")); }
    let digits = |word: &str| word.bytes().all(|b| b.is_ascii_digit());
    if let Some(time) = words().find(|word| digits(word) && matches!(word.len(), 10 | 13) && word.starts_with(['1', '2'])) {
        return Some(format!("the Unix time {time}"));
    }
    words().find(|word| word.len() >= 16 && word.bytes().all(|b| b.is_ascii_hexdigit()) && !digits(word))
        .map(|hash| format!("the hash {}…", &hash[..8]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac240_a_check_is_named_by_what_it_watches() {
        for rule in Rule::ALL {
            let words = format!("{} {}", rule.check(), rule.limit(rule.defaults()));
            assert_eq!(unplain(&words), None, "{}: {words}", rule.id());
            assert!(!words.contains('_') && !words.contains(rule.id()), "{words}");
        }
        assert_eq!(Rule::WaitHuman.limit(Threshold::Absolute(240.0)), "4 hours of waiting");
    }

    #[test]
    fn ac240_what_only_terminum_reads_is_not_plain() {
        for (text, what) in [("Change 8. {\"detector\":1}", "JSON"), ("Paused for flow.failed_repeat now", "flow.failed_repeat"),
            ("Signal 0123456789abcdef0123", "hash 01234567"), ("Its fingerprints differ", "fingerprint"),
            ("Replayed 1793269275–1795711963 UTC", "Unix time 1793269275"), ("the rule / R4 is paused", "R4")]
        {
            assert!(unplain(text).is_some_and(|found| found.contains(what)), "{text}");
        }
        for text in ["TERM-12 cost 95.57 dollars, over 26.26",
            "Session 0b1c2d3e-1111-4222-8333-444455556666", "Version 2026-12-29, 5 of 10 runs", "RAID5 and R2D2"]
        {
            assert_eq!(unplain(text), None, "{text}");
        }
        let link = "[TERM-12](/supervisor/?signal=0123456789abcdef0123)";
        assert!(check(&[link]).is_err() && check_markdown(link).is_ok(), "an address hides only where a link is drawn");
        assert!(check(&["[Keep](flow.failed_repeat)"]).is_err(), "a key's label is shown as it is written");
    }

    #[test]
    fn ac240_an_agents_words_draw_no_link_or_mark() {
        assert_eq!(literally("See [the task](https://evil.example) *now* `x` <b> a\\b"),
            "See \\[the task\\](https://evil.example) \\*now\\* \\`x\\` \\<b\\> a\\\\b");
        assert_eq!(literally("Split it, 2 of 3 (soon)."), "Split it, 2 of 3 (soon).");
    }
}
