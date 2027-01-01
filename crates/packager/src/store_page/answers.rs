//! What to answer where Google Play asks about a game, as it follows from what the game does.
//! Google's API takes none of it from us, so the developer clicks it, question by question.
//!
//! <https://support.google.com/googleplay/android-developer/answer/10787469>
//! <https://support.google.com/googleplay/android-developer/answer/9898843>
//! <https://support.google.com/googleplay/android-developer/answer/9867159>

use super::{policy, Uses};

/// Which of a game's two apps is asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    /// The single-player game.
    Alone,
    /// The client of a hosted game.
    Online,
}

/// One question, in short, and what to choose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub question: &'static str,
    pub answer: String,
    /// Why, or what else to know; empty where it says itself.
    pub why: &'static str,
}

fn answer(question: &'static str, answer: impl Into<String>, why: &'static str) -> Answer {
    Answer {
        question,
        answer: answer.into(),
        why,
    }
}

/// The questions that take a click each: all of App content but the three below.
pub fn short_ones(uses: &Uses, of: Of) -> Vec<Answer> {
    let needs_login = of == Of::Online && !uses.logins.guest;
    vec![
        match uses.asks {
            false => answer("Ads", "No, my app does not contain ads", ""),
            true => answer(
                "Ads",
                "No, my app does not contain ads",
                "Unless your scripts show any: PlaceWright puts none in a game.",
            ),
        },
        match needs_login {
            false => answer(
                "App access",
                "All functionality is available without special access",
                "",
            ),
            true => answer(
                "App access",
                "All or some functionality is restricted",
                "Make an account in your game for Google's testers, and give its login there.",
            ),
        },
        answer("Government apps", "No", ""),
        answer(
            "Financial features",
            "My app doesn't provide any financial features",
            "Selling things in the game is not one.",
        ),
        answer("Health", "My app does not have any health features", ""),
        answer("Advertising ID", "No", "PlaceWright does not read it."),
    ]
}

/// The form Data safety. `address` is the privacy policy's.
pub fn data_safety(uses: &Uses, of: Of, address: Option<&str>) -> Vec<Answer> {
    let collects = "Does your app collect or share any of the required user data types?";
    if of == Of::Alone && !uses.asks {
        return vec![answer(
            collects,
            "No",
            "The game keeps everything on the phone. Payments go to Google Play itself, which \
             need not be said here. Google does not say what its own billing library reports; if \
             you want to be on the safe side answer Yes, and tick App info and performance: \
             Diagnostics.",
        )];
    }
    let mut all = vec![
        answer(collects, "Yes", ""),
        match uses.plain && of == Of::Online {
            false => answer(
                "Is all of the user data collected by your app encrypted in transit?",
                "Yes",
                match uses.asks {
                    false => "",
                    true => "If every address that your scripts send to begins with https.",
                },
            ),
            true => answer(
                "Is all of the user data collected by your app encrypted in transit?",
                "No",
                "Your players join at an address that begins with http. Give the game one with \
                 https, and the answer is Yes.",
            ),
        },
    ];
    if of == Of::Alone {
        all.push(answer(
            "Which data types?",
            "What your scripts send to other services",
            "The game itself sends nothing, so only your scripts know. Tick for each thing that \
             they send what it is: an id, a name, what was done in the game.",
        ));
        return all;
    }
    let (password, other) = (uses.logins.email, uses.logins.steam || uses.logins.google);
    let ways = match (password, other) {
        (true, true) => "Username and password, and OAuth",
        (true, false) => "Username and password",
        (false, true) => "OAuth",
        (false, false) => "My app does not allow users to create an account",
    };
    all.push(answer(
        "Which methods of account creation does your app support?",
        ways,
        match uses.has_accounts() {
            true => "",
            false => "A guest makes no account: the phone is known by a key.",
        },
    ));
    // Google opens it, so it is an address that a browser opens safely.
    let page = uses.deletion_page().filter(|_| uses.has_accounts());
    let page = page.filter(|page| page.starts_with("https://"));
    let why = match page.is_some() {
        true => {
            "Players log in there and delete their account themselves. Google opens the page, so \
             your server has to run with the newest build of the game."
        }
        false => "The policy says there how a player deletes their account.",
    };
    let in_policy = || match address {
        Some(address) => format!("{}{}", address.trim(), policy::DELETION),
        None => format!(
            "The address of your privacy policy, with {} after it",
            policy::DELETION
        ),
    };
    let deletes = page.unwrap_or_else(in_policy);
    all.push(answer("Delete account URL", deletes, why));
    all.push(answer(
        "Is there a way for users to request that their data is deleted?",
        "Yes",
        "",
    ));
    all.push(answer("Which data types?", kinds(uses).join("\n"), ""));
    all.push(answer(
        "For each of them: collected, shared or both?",
        "Collected, and not shared",
        match uses.asks {
            false => "Other players see a name, which Google does not count as sharing.",
            true => "Unless your scripts give it to others. Add what they send, too.",
        },
    ));
    all.push(answer(
        "... processed ephemerally?",
        match uses.chat {
            true => "No. For Other in-app messages: Yes",
            false => "No",
        },
        "",
    ));
    all.push(answer(
        "... required, or can users choose?",
        "Data collection is required",
        "",
    ));
    all.push(answer(
        "... why is it collected?",
        "App functionality and Account management. For Device or other IDs also Fraud prevention, \
         security and compliance",
        "",
    ));
    all
}

/// The kinds of data a hosted game's server is given, by Google's headings.
fn kinds(uses: &Uses) -> Vec<String> {
    let all = [
        (true, "Personal info: Name"),
        (uses.logins.email, "Personal info: Email address"),
        (true, "Personal info: User IDs"),
        (
            !uses.paid_online.is_empty(),
            "Financial info: Purchase history",
        ),
        (uses.chat, "Messages: Other in-app messages"),
        (true, "App activity: Other actions"),
        (true, "Device or other IDs: Device or other IDs"),
    ];
    let all = all.into_iter().filter(|(is, _)| *is);
    all.map(|(_, name)| name.to_owned()).collect()
}

/// The questionnaire Content rating, of which the game's own half is the developer's.
pub fn content_rating(uses: &Uses, of: Of) -> Vec<Answer> {
    let (online, sells) = match of {
        Of::Alone => (false, !uses.paid_alone.is_empty()),
        Of::Online => (true, !uses.paid_online.is_empty()),
    };
    let yes = |is: bool| if is { "Yes" } else { "No" };
    vec![
        answer("Category", "Game", ""),
        answer(
            "Violence, fear, bad language, gambling and the like",
            "As it is in your game",
            "Only you know. Answer for the worst that a player can see.",
        ),
        answer(
            "Can users interact or exchange content with each other?",
            yes(online && uses.chat),
            match (online, uses.chat) {
                (true, true) => "The game has a chat.",
                (true, false) => {
                    "The game has no chat. If your own scripts pass on texts or \
                                  pictures of players, it is Yes."
                }
                _ => "",
            },
        ),
        answer(
            "Does it share the user's physical location with other users?",
            "No",
            "",
        ),
        answer(
            "Can users buy digital goods?",
            yes(sells),
            match sells {
                true => {
                    "If something bought is drawn by chance, as from an egg or a box, say so \
                         where it asks for random items."
                }
                false => "",
            },
        ),
    ]
}

/// The page Target audience and content.
pub fn audience(uses: &Uses, of: Of) -> Vec<Answer> {
    vec![
        answer(
            "Target age",
            "13-15, 16-17, and 18 and over",
            match of == Of::Online && uses.chat {
                true => {
                    "If you tick an age under 13, Google's Families policy holds for the \
                         game. It is much stricter, on a chat with strangers above all."
                }
                false => {
                    "If you tick an age under 13, Google's Families policy holds for the \
                          game, which is much stricter."
                }
            },
        ),
        answer(
            "Could your store listing unintentionally appeal to children?",
            "As it is",
            "Yes, if the icon and the pictures look like a game for children. It is then marked \
             as not made for them.",
        ),
    ]
}
