//! How the game, its machines and its game servers did over the last week: a sample a
//! minute of each, kept in the panel's file. `crates/server/src/commands/samples.rs` takes
//! them, on the coordinator's thread, and hands each minute's to
//! [`Panel::sample`](crate::Panel::sample), whose thread writes them.

use std::path::Path;

use serde::Serialize;

use crate::panel::Shared;
use crate::refusal::Refusal;
use crate::set::on_file;
use crate::store::SourceKind;
use crate::wall_clock;

pub const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;

/// What a sample is of.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Source {
    Game,
    /// By its name, which is empty for the coordinator's own.
    Machine(String),
    /// By its number, which starts again with the coordinator, and when it started.
    Server {
        number: u64,
        started_ms: i64,
    },
}

/// What is measured. What is not known is None.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Figures {
    /// The most at once.
    pub players: Option<f64>,
    /// The share of the whole machine that is in use, from 0 to 1.
    pub processor: Option<f64>,
    /// In bytes.
    pub memory: Option<f64>,
    /// In bytes a second.
    pub received: Option<f64>,
    pub sent: Option<f64>,
    /// Simulation steps a second. Of a game, the server's that had the fewest.
    pub steps: Option<f64>,
    /// How long the slowest step took, in milliseconds.
    pub slowest: Option<f64>,
}

/// A minute of everything.
#[derive(Clone, Debug, PartialEq)]
pub struct Minute {
    /// When it began, in milliseconds since 1970.
    pub ms: i64,
    pub of: Vec<(Source, Figures)>,
}

/// How a machine or a game server is doing now.
#[derive(Clone, Debug, PartialEq)]
pub struct Now {
    pub source: Source,
    pub figures: Figures,
    /// In bytes, of a machine.
    pub memory_total: Option<u64>,
    pub disk_free: Option<u64>,
}

/// Writes minutes in the panel's file of a save folder, as if they had been: for tests.
#[doc(hidden)]
pub fn fill(save: &Path, minutes: &[Minute]) -> Result<(), String> {
    on_file(save, async |store| {
        for minute in minutes {
            store.add_minute(minute).await?;
        }
        Ok(())
    })
}

/// A time that is looked back over, and the steps it is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    /// When the first step begins, in milliseconds since 1970.
    pub from: i64,
    pub step: i64,
    pub count: usize,
}

impl Span {
    /// The last so many hours, in 60 to 168 steps, the last of which has now in it.
    pub fn hours(hours: i64, now: i64) -> Span {
        let hours = hours.clamp(1, 7 * 24);
        let step = match hours {
            1..=2 => MINUTE_MS,
            3..=24 => 10 * MINUTE_MS,
            _ => HOUR_MS,
        };
        let count = hours * HOUR_MS / step;
        let end = (now.div_euclid(step) + 1) * step;
        Span {
            from: end - count * step,
            step,
            count: count as usize,
        }
    }
}

/// One line of a chart: its value in each step, null where there is none.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[allow(dead_code, reason = "it is for the Overview screen")]
pub(crate) struct Chart {
    /// When the first step begins, in milliseconds since 1970, and how long each is.
    pub from: i64,
    pub step: i64,
    pub values: Vec<Option<f64>>,
}

/// The most players there were at once in each step of the last so many hours, 168 at most:
/// what `web/chart.js` draws.
#[allow(dead_code, reason = "it is for the Overview screen")]
pub(crate) async fn players_over(panel: &Shared, hours: i64) -> Result<Chart, Refusal> {
    let span = Span::hours(hours, wall_clock());
    let store = panel.store();
    let game = store.sources(SourceKind::Game, span.from).await?;
    let mut values = vec![None; span.count];
    if let Some(game) = game.first() {
        let figures = store.figures(game.id, &span).await?;
        values = figures.iter().map(|figures| figures.players).collect();
    }
    Ok(Chart {
        from: span.from,
        step: span.step,
        values,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_span_ends_with_the_step_that_is_now() {
        let now = 1_000 * HOUR_MS + 7 * MINUTE_MS + 5;
        for (hours, count, step) in [
            (1, 60, MINUTE_MS),
            (24, 144, 10 * MINUTE_MS),
            (168, 168, HOUR_MS),
            (9_999, 168, HOUR_MS),
        ] {
            let span = Span::hours(hours, now);
            assert_eq!((span.count, span.step), (count, step));
            let end = span.from + span.step * span.count as i64;
            assert!(end > now && end - now <= span.step);
        }
    }
}
