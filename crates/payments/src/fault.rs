//! What went wrong with a service, as a developer who sets it up is told.

/// A fault: its name, to be read at a glance, and the whole of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    /// A few plain words with no full stop, as `Token refused`. What is to be found or
    /// copied exactly is between backticks, here and in `why`.
    pub short: String,
    /// What is wrong and what to do about it, in sentences.
    pub why: String,
    /// Whether it is the service's or the connection's, and says nothing against what the
    /// developer gave.
    pub passes: bool,
    /// Whether it holds nothing up: it is only a matter of time, as until Google goes by a
    /// permission, or it works and is not as it should be.
    pub warns: bool,
}

impl Fault {
    pub fn new(short: impl Into<String>, why: impl Into<String>) -> Fault {
        Fault {
            short: short.into(),
            why: why.into(),
            passes: false,
            warns: false,
        }
    }

    /// One that is not of what the developer gave.
    pub(crate) fn passing(short: impl Into<String>, why: impl Into<String>) -> Fault {
        Fault {
            passes: true,
            ..Fault::new(short, why)
        }
    }

    /// One that holds nothing up.
    pub(crate) fn warning(short: impl Into<String>, why: impl Into<String>) -> Fault {
        Fault {
            warns: true,
            ..Fault::new(short, why)
        }
    }

    /// A service did not answer at all.
    pub(crate) fn not_reached(title: &str, why: &str) -> Fault {
        let why = why.trim_end_matches('.');
        Fault::passing(
            format!("{title} not reached"),
            format!("{title} could not be reached: {why}. Check the connection and try again."),
        )
    }
}
