//! Samples: a row a minute of each source, for 7 days.

use sqlx::{Connection as _, Row};

use super::{Result, Store, IMMEDIATE};
use crate::attempts::DAY_MS;
use crate::samples::{Figures, Minute, Source, Span};

/// How long a sample is kept.
const KEPT_FOR_MS: i64 = 7 * DAY_MS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SourceKind {
    Game,
    Machine,
    Server,
}

impl SourceKind {
    fn word(self) -> &'static str {
        match self {
            SourceKind::Game => "game",
            SourceKind::Machine => "machine",
            SourceKind::Server => "server",
        }
    }
}

/// What samples are of, as the file has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Known {
    pub id: i64,
    /// A machine's name, or a server's number.
    pub name: String,
    pub started_ms: i64,
}

fn key(source: &Source) -> (SourceKind, String, i64) {
    match source {
        Source::Game => (SourceKind::Game, String::new(), 0),
        Source::Machine(name) => (SourceKind::Machine, name.clone(), 0),
        Source::Server { number, started_ms } => {
            (SourceKind::Server, number.to_string(), *started_ms)
        }
    }
}

impl Store {
    /// Writes a minute, in place of what there is of the same.
    pub(crate) async fn add_minute(&self, minute: &Minute) -> Result<()> {
        let mut file = self.file().await;
        let mut writing = file.begin_with(IMMEDIATE).await?;
        for (source, figures) in &minute.of {
            let (kind, name, started_ms) = key(source);
            sqlx::query("INSERT OR IGNORE INTO sources (kind, name, started_ms) VALUES (?, ?, ?)")
                .bind(kind.word())
                .bind(&name)
                .bind(started_ms)
                .execute(&mut *writing)
                .await?;
            sqlx::query(
                "INSERT OR REPLACE INTO samples
                 (source, ms, players, processor, memory, received, sent, steps, slowest)
                 SELECT id, ?, ?, ?, ?, ?, ?, ?, ? FROM sources
                 WHERE kind = ? AND name = ? AND started_ms = ?",
            )
            .bind(minute.ms)
            .bind(figures.players)
            .bind(figures.processor)
            .bind(figures.memory)
            .bind(figures.received)
            .bind(figures.sent)
            .bind(figures.steps)
            .bind(figures.slowest)
            .bind(kind.word())
            .bind(&name)
            .bind(started_ms)
            .execute(&mut *writing)
            .await?;
        }
        writing.commit().await
    }

    /// What there are samples of since a time, those that used the processor most first.
    pub(crate) async fn sources(&self, kind: SourceKind, since: i64) -> Result<Vec<Known>> {
        let rows = sqlx::query(
            "SELECT id, name, started_ms, AVG(processor) AS used
             FROM sources JOIN samples ON source = id AND ms >= ?
             WHERE kind = ? GROUP BY id ORDER BY used DESC, id DESC",
        )
        .bind(since)
        .bind(kind.word())
        .fetch_all(&mut *self.file().await)
        .await?;
        let known = rows.iter().map(|row| {
            Ok(Known {
                id: row.try_get("id")?,
                name: row.try_get("name")?,
                started_ms: row.try_get("started_ms")?,
            })
        });
        known.collect()
    }

    /// A source's figures in each step of a span. In a step of several minutes the players
    /// and the slowest step are the most of any, and the rest the mean.
    pub(crate) async fn figures(&self, source: i64, span: &Span) -> Result<Vec<Figures>> {
        let rows = sqlx::query(
            "SELECT (ms - ?1) / ?2 AS step, MAX(players) AS players,
             AVG(processor) AS processor, AVG(memory) AS memory, AVG(received) AS received,
             AVG(sent) AS sent, AVG(steps) AS steps, MAX(slowest) AS slowest
             FROM samples WHERE source = ?3 AND ms >= ?1 GROUP BY step",
        )
        .bind(span.from)
        .bind(span.step)
        .bind(source)
        .fetch_all(&mut *self.file().await)
        .await?;
        let mut all = vec![Figures::default(); span.count];
        for row in &rows {
            let step: i64 = row.try_get("step")?;
            // One after the end is of a clock that was put back.
            let Some(figures) = usize::try_from(step).ok().and_then(|at| all.get_mut(at)) else {
                continue;
            };
            *figures = Figures {
                players: row.try_get("players")?,
                processor: row.try_get("processor")?,
                memory: row.try_get("memory")?,
                received: row.try_get("received")?,
                sent: row.try_get("sent")?,
                steps: row.try_get("steps")?,
                slowest: row.try_get("slowest")?,
            };
        }
        Ok(all)
    }

    /// Lets go of samples kept long enough, and of what there are none of any more.
    pub(crate) async fn forget_samples(&self, now: i64) -> Result<()> {
        let mut file = self.file().await;
        sqlx::query("DELETE FROM samples WHERE source IN (SELECT id FROM sources) AND ms < ?")
            .bind(now - KEPT_FOR_MS)
            .execute(&mut *file)
            .await?;
        sqlx::query(
            "DELETE FROM sources
             WHERE NOT EXISTS (SELECT 1 FROM samples WHERE source = id)",
        )
        .execute(&mut *file)
        .await
        .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::MINUTE_MS;

    fn minute(ms: i64, of: Vec<(Source, Figures)>) -> Minute {
        Minute { ms, of }
    }

    fn players(players: f64) -> Figures {
        Figures {
            players: Some(players),
            ..Figures::default()
        }
    }

    #[test]
    fn a_days_chart_is_there_after_a_restart_with_its_gaps() {
        let folder =
            std::env::temp_dir().join(format!("placewright-admin-day-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(async {
            let now = 20_000 * DAY_MS + 5;
            let span = Span::hours(24, now);
            let store = Store::open(&folder).await.unwrap();
            for at in (4..1440).step_by(5) {
                // Nothing ran for the third hour.
                if (120..180).contains(&at) {
                    continue;
                }
                let of = vec![(Source::Game, players(at as f64))];
                store
                    .add_minute(&minute(span.from + at * MINUTE_MS, of))
                    .await
                    .unwrap();
            }
            store.close().await;
            let store = Store::open(&folder).await.unwrap();
            let game = store.sources(SourceKind::Game, span.from).await.unwrap();
            assert_eq!(game.len(), 1);
            let figures = store.figures(game[0].id, &span).await.unwrap();
            let values: Vec<_> = figures.iter().map(|figures| figures.players).collect();
            assert_eq!(values.len(), 144);
            assert_eq!(values[0], Some(9.0));
            assert_eq!(values[11], Some(119.0));
            assert_eq!(values[12..18], [None; 6]);
            assert_eq!(values[143], Some(1439.0));
            store.close().await;
        });
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_server_of_the_same_number_after_a_restart_is_another() {
        super::super::tests::with_store("sources", |store| async move {
            let server = |started_ms| Source::Server {
                number: 1,
                started_ms,
            };
            let busy = |processor| Figures {
                processor: Some(processor),
                ..Figures::default()
            };
            let of = vec![(server(5), busy(0.1)), (server(9), busy(0.3))];
            store.add_minute(&minute(MINUTE_MS, of)).await.unwrap();
            // The same minute again takes the place of what there was.
            let of = vec![(server(5), busy(0.2))];
            store.add_minute(&minute(MINUTE_MS, of)).await.unwrap();
            let known = store.sources(SourceKind::Server, 0).await.unwrap();
            let started: Vec<_> = known.iter().map(|known| known.started_ms).collect();
            assert_eq!(started, [9, 5]);
            let span = Span::hours(1, MINUTE_MS);
            let figures = store.figures(known[1].id, &span).await.unwrap();
            let given: Vec<_> = figures.iter().filter_map(|f| f.processor).collect();
            assert_eq!(given, [0.2]);
            assert!(store
                .sources(SourceKind::Machine, 0)
                .await
                .unwrap()
                .is_empty());
            // A week later there is nothing of them.
            store.forget_samples(MINUTE_MS + KEPT_FOR_MS).await.unwrap();
            assert_eq!(store.sources(SourceKind::Server, 0).await.unwrap().len(), 2);
            store
                .forget_samples(MINUTE_MS + KEPT_FOR_MS + 1)
                .await
                .unwrap();
            assert!(store
                .sources(SourceKind::Server, 0)
                .await
                .unwrap()
                .is_empty());
        });
    }
}
