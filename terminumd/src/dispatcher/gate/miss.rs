// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Why the typing gate typed nothing, or no Enter (`terminum-dispatcher.md` §9), and how a press says it.

/// What missed.
#[derive(Debug, PartialEq)]
pub enum Miss {
    /// the box holds a draft, or a question stands there
    NotEmpty(&'static str),
    Other(String),
}

impl std::fmt::Display for Miss {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Miss::NotEmpty(why) => f.write_str(why),
            Miss::Other(why) => f.write_str(why),
        }
    }
}

impl Miss {
    /// Whether the words may be in the session all the same.
    pub(in crate::dispatcher) fn stands(&self) -> bool {
        matches!(self, Miss::Other(why) if why.ends_with(super::MAY_STAND))
    }

    /// What a human's press says of it (RUN's, an answer's).
    pub(in crate::dispatcher) fn said(&self) -> String {
        match self {
            Miss::NotEmpty(_) => "The session is not at an empty input box: answer there first".to_string(),
            Miss::Other(why) => format!("Not delivered: {why}"),
        }
    }
}
