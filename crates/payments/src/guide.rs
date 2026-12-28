//! How a developer sets up a service they need: the steps, each with the page it is done on.

use crate::Settings;

/// One thing to do.
pub struct Step {
    /// What to do, in a few plain words. A page's own buttons are named as its public
    /// documentation names them, and what must be found or given exactly is between
    /// backticks.
    pub say: &'static str,
    /// The page it is done on: what the button that opens it says, and its address.
    pub page: Option<(&'static str, &'static str)>,
    /// Only for those who gave a field this answer, by the field's key.
    pub when: Option<(&'static str, &'static str)>,
}

impl Step {
    pub const fn plain(say: &'static str) -> Step {
        Step {
            say,
            page: None,
            when: None,
        }
    }

    pub const fn on(say: &'static str, page: &'static str, address: &'static str) -> Step {
        Step {
            say,
            page: Some((page, address)),
            when: None,
        }
    }

    pub const fn when(mut self, key: &'static str, answer: &'static str) -> Step {
        self.when = Some((key, answer));
        self
    }

    /// Whether it is for someone who gave these answers.
    pub fn is_for(&self, settings: &Settings) -> bool {
        let answered = |(key, answer): (&str, &str)| {
            let given = settings.get(key);
            given.is_some_and(|given| given == answer)
        };
        self.when.is_none_or(answered)
    }
}
