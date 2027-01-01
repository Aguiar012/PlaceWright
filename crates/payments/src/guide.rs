//! How a developer sets up a service they need: the steps, each with the page it is done on.

use crate::{Settings, Use};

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
    /// The ways of playing it is needed for; empty for every one.
    pub needed: &'static [Use],
    /// Whether it is of the app in the provider's store and not of the provider's account with
    /// the game: the wizard's Android step leads through those apart.
    pub of_store: bool,
    /// The field that what it gives is for, by the field's key: one that is best filled in
    /// right after it.
    pub gives: Option<&'static str>,
    /// Whether it wants the name of the account that the key given is of.
    pub names_account: bool,
}

impl Step {
    pub const fn plain(say: &'static str) -> Step {
        Step {
            say,
            page: None,
            when: None,
            needed: &[],
            of_store: false,
            gives: None,
            names_account: false,
        }
    }

    pub const fn on(say: &'static str, page: &'static str, address: &'static str) -> Step {
        Step {
            say,
            page: Some((page, address)),
            when: None,
            needed: &[],
            of_store: false,
            gives: None,
            names_account: false,
        }
    }

    pub const fn when(mut self, key: &'static str, answer: &'static str) -> Step {
        self.when = Some((key, answer));
        self
    }

    pub const fn needed_for(mut self, uses: &'static [Use]) -> Step {
        self.needed = uses;
        self
    }

    pub const fn of_store(mut self) -> Step {
        self.of_store = true;
        self
    }

    pub const fn gives(mut self, key: &'static str) -> Step {
        self.gives = Some(key);
        self
    }

    pub const fn names_account(mut self) -> Step {
        self.names_account = true;
        self
    }

    /// Whether it is for a game played in one of these ways.
    pub fn is_for_use(&self, uses: &[Use]) -> bool {
        self.needed.is_empty() || self.needed.iter().any(|one| uses.contains(one))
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
