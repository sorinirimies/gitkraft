//! Starter routines: a click gives a name, kind, schedule and instructions to adjust, instead of a
//! blank form.

use super::Kind;

/// A ready-made routine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Template {
    /// Short name, also the default routine name.
    pub name: &'static str,
    /// One line about what it does.
    pub about: &'static str,
    /// What it does.
    pub kind: Kind,
    /// When it runs.
    pub schedule: &'static str,
    /// The instructions (empty for a CI watch).
    pub prompt: &'static str,
}

/// Every starter.
pub const TEMPLATES: [Template; 4] = [
    Template {
        name: "red-ci",
        about: "Explain every red CI run, each morning",
        kind: Kind::Ci,
        schedule: "weekdays 08:00",
        prompt: "",
    },
    Template {
        name: "morning-digest",
        about: "What merged yesterday and what waits on you",
        kind: Kind::Task,
        schedule: "weekdays 08:15",
        prompt: "Summarise what was merged yesterday in these projects and list the pull requests \
                 and issues that wait on me. Keep it short.",
    },
    Template {
        name: "stale-work",
        about: "Pull requests and issues nobody touched for 2 weeks",
        kind: Kind::Task,
        schedule: "mon 09:00",
        prompt: "List open pull requests and issues with no activity for 14 days, oldest first, \
                 with a one-line suggestion for each (close, ping, merge).",
    },
    Template {
        name: "release-check",
        about: "Is the default branch ready to release?",
        kind: Kind::Task,
        schedule: "fri 15:00",
        prompt: "For each project, say whether the default branch is green and whether unreleased \
                 commits exist since the last tag. Name blockers.",
    },
];

/// The starter named `name`.
#[must_use]
pub fn find(name: &str) -> Option<&'static Template> {
    TEMPLATES.iter().find(|t| t.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_watch::Schedule;

    #[test]
    fn every_starter_has_a_valid_schedule_and_tasks_have_instructions() {
        for t in TEMPLATES {
            assert!(Schedule::parse(t.schedule).is_ok(), "{}", t.name);
            assert_eq!(t.kind == Kind::Task, !t.prompt.is_empty(), "{}", t.name);
        }
        assert!(find("morning-digest").is_some() && find("nope").is_none());
    }
}
