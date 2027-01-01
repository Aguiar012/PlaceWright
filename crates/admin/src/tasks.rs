//! Doing something to the game: the coordinator is asked, what truly came of it is waited for,
//! and that is written down.

use placewright_roles::TaskOutcome;

use crate::ask::{Ask, Order};
use crate::guard::Admin;
use crate::panel::Shared;
use crate::refusal::Refusal;

/// Has the coordinator do `order`, and writes it down as `words`, with why if it failed. It goes
/// on to its end though the page that asked goes away. What no server did is refused with the
/// reason; what some did is an outcome with the failures of the others.
pub(crate) async fn run(
    panel: &Shared,
    admin: &Admin,
    order: Order,
    words: String,
) -> Result<TaskOutcome, Refusal> {
    let (panel, admin) = (panel.clone(), admin.clone());
    let doing = tokio::spawn(async move {
        let outcome = match order_of(&panel, order).await {
            Ok(outcome) => outcome,
            Err(stopping) => {
                let words = format!("{words}, as the game was stopping");
                panel.record(&admin, words).await?;
                return Err(stopping);
            }
        };
        let words = match why_not(&outcome) {
            Some(why) => format!("{words}, which failed: {why}"),
            None => words,
        };
        panel.record(&admin, words).await?;
        match outcome.done.is_empty().then(|| why_not(&outcome)).flatten() {
            Some(why) => Err(Refusal::wrong(sentence(&why))),
            None => Ok(outcome),
        }
    });
    doing.await.map_err(Refusal::failed)?
}

/// Has the coordinator do `order`, with nothing written down.
pub(crate) async fn order_of(panel: &Shared, order: Order) -> Result<TaskOutcome, Refusal> {
    panel.ask(|reply| Ask::Order { order, reply }).await
}

/// Why what was not done was not, if anything was.
pub(crate) fn why_not(outcome: &TaskOutcome) -> Option<String> {
    let several = outcome.done.len() + outcome.failed.len() > 1;
    let each = outcome.failed.iter().map(|(server, why)| match server {
        Some(server) if several => format!("game server {server}: {why}"),
        _ => why.clone(),
    });
    let each: Vec<_> = each.collect();
    (!each.is_empty()).then(|| each.join("; "))
}

/// Words of the coordinator as a sentence for the page.
pub(crate) fn sentence(words: &str) -> String {
    let mut letters = words.chars();
    let first = letters.next().map(char::to_uppercase);
    let first: String = first.into_iter().flatten().collect();
    let end = if words.ends_with('.') { "" } else { "." };
    format!("{first}{}{end}", letters.as_str())
}

#[cfg(test)]
mod tests {
    use placewright_roles::{ServerId, TaskId};

    use super::*;

    #[test]
    fn a_failure_names_its_server_where_there_were_several() {
        let outcome = |done: &[u64], failed: &[(Option<u64>, &str)]| TaskOutcome {
            task: TaskId(1),
            done: done.iter().copied().map(ServerId).collect(),
            failed: failed
                .iter()
                .map(|(server, why)| (server.map(ServerId), (*why).to_owned()))
                .collect(),
        };
        assert_eq!(why_not(&outcome(&[1], &[])), None);
        let alone = why_not(&outcome(&[], &[(Some(2), "it is gone")])).unwrap();
        assert_eq!(sentence(&alone), "It is gone.");
        let some = why_not(&outcome(&[1], &[(Some(2), "it is gone")]));
        assert_eq!(some.unwrap(), "game server 2: it is gone");
    }
}
