//! What the frames of play are summed up as.

use std::time::{Duration, Instant};

use placewright_render::Beside;

use crate::dev::timings::{Timings, DRAWING, PLAYING, SCREENSHOT};

const MS: fn(u64) -> Duration = Duration::from_millis;

/// A line of a summary: its name, and its mean, median, 95th percentile and worst.
fn row<'a>(summary: &'a [String], name: &str) -> Vec<&'a str> {
    let named = |line: &&String| line.trim().starts_with(&format!("{name}  "));
    let line = summary.iter().find(named);
    let line = line.unwrap_or_else(|| panic!("no `{name}` in {summary:#?}"));
    line.trim()[name.len()..].split_whitespace().collect()
}

/// The frames of play are summed up by part, a frame without a part counting none of
/// it, and the frames before play are left out.
#[test]
fn the_frames_of_play_are_summed_up_by_part() {
    let mut timings = Timings::new(true);
    let mut at = Instant::now();
    timings.took("draw", MS(500));
    timings.frame(at, at + MS(500), "loading");
    assert!(timings.take_summary("early").is_empty());
    for n in 1..=20 {
        timings.took("client", MS(n));
        if n % 2 == 0 {
            timings.took("graphics", MS(1));
        }
        timings.frame(at, at + MS(n + 1), PLAYING);
        at += MS(n + 1);
    }
    let summary = timings.take_summary("the lobby");
    assert!(
        summary[0].starts_with("the lobby: 20 frames of play"),
        "{summary:#?}"
    );
    // 2 to 21 ms.
    assert_eq!(row(&summary, "frame"), ["11.50", "11.00", "20.00", "21.00"]);
    assert_eq!(
        row(&summary, "client"),
        ["10.50", "10.00", "19.00", "20.00"]
    );
    assert_eq!(row(&summary, "graphics"), ["0.50", "0.00", "1.00", "1.00"]);
    // What no part tells of: a millisecond of each frame with no graphics.
    assert_eq!(
        row(&summary, "in no part"),
        ["0.50", "0.00", "1.00", "1.00"]
    );
    // The next summary starts afresh.
    assert!(timings.take_summary("again").is_empty());
}

/// Work is told from waiting, frames a second are those handed to the display, and the
/// pictures a check takes count as neither.
#[test]
fn work_is_told_from_waiting() {
    let mut timings = Timings::new(true);
    let start = Instant::now();
    for n in 0..11 {
        // A frame begins every 40 ms: 5 ms of work, 15 more in the last, and a wait
        // of 12 for the last to be drawn; then 20 ms asleep, and what is left goes to the window's events.
        let last = n == 10;
        let began = start + MS(40 * n);
        timings.took("client", MS(if last { 20 } else { 5 }));
        timings.took(DRAWING, MS(12));
        let picture = MS(if last { 300 } else { 0 });
        timings.took(SCREENSHOT, picture);
        // One frame could not be shown.
        if n != 4 {
            timings.shown();
        }
        let took = MS(if last { 32 } else { 17 }) + picture;
        timings.frame(began, began + took, PLAYING);
        timings.paced(MS(20));
        timings.waited(MS(1));
    }
    let summary = timings.take_summary("the world");
    // Ten frames came after another, nine of them shown, over 415 ms.
    assert_eq!(
        summary[0],
        "the world: 11 frames of play in 0.4 s, 21.7 shown a second"
    );
    assert_eq!(
        summary[1],
        "over 16 ms: 11 frames, 1 by work alone; over 33 ms: 0, 0 by work alone"
    );
    assert_eq!(row(&summary, "frame")[3], "32.00");
    assert_eq!(row(&summary, "work")[1..], ["5.00", "20.00", "20.00"]);
    assert_eq!(row(&summary, "wait: the last drawing")[0], "12.00");
    assert_eq!(row(&summary, "from frame to frame")[1], "40.00");
    assert_eq!(row(&summary, "wait: pace")[1], "20.00");
    assert_eq!(row(&summary, "wait: picture")[1], "1.00");
    assert_eq!(row(&summary, "between frames")[1], "2.00");
}

/// What the renderer's own thread and the device do is told apart from the frame, over the
/// frames each was told of.
#[test]
fn what_is_done_beside_the_frame_is_summed_up_apart() {
    let mut timings = Timings::new(true);
    let mut at = Instant::now();
    for n in 1..=10 {
        timings.took("client", MS(5));
        // The first is told of a frame later.
        if n > 1 {
            timings.beside(Some(Beside {
                work: vec![("readying", 0.001), ("draw", 0.001 * f64::from(n))],
                waited: 0.004,
            }));
            let passes = vec![vec![("grass", 1.0), ("sky", 2.0)]];
            timings.device(Some(0.003), passes);
        }
        timings.frame(at, at + MS(5), PLAYING);
        at += MS(5);
    }
    let summary = timings.take_summary("the world");
    assert_eq!(
        summary[1],
        "over 16 ms: 0 frames, 0 by work alone, 0 of drawing; over 33 ms: 0, 0 by work alone, 0 of drawing"
    );
    assert_eq!(row(&summary, "work")[3], "5.00");
    let drawing = row(&summary, "drawing, on its own thread");
    assert_eq!(drawing, ["7.00", "7.00", "11.00", "11.00"]);
    assert_eq!(row(&summary, "draw")[0], "6.00");
    assert_eq!(row(&summary, "wait: display")[0], "4.00");
    assert_eq!(row(&summary, "on the device")[0], "3.00");
    assert_eq!(row(&summary, "sky")[0], "2.00");
}
