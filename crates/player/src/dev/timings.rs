//! A load's timeline on standard error, with `--timings`: when each step of the
//! startup ends, and every frame that takes longer than [`LONG_FRAME`], with what it
//! spent its time on; and what the frames of play cost, summed up at the end of the run
//! and wherever the recorded input asks for it.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use placewright_render::{Beside, PassTimes};
use placewright_view::Meter;

/// A frame longer than this is told of.
pub const LONG_FRAME: Duration = Duration::from_millis(50);

/// The frames of play that go over each of these are counted: what a frame may take to
/// keep 60 a second, and 30.
const OVER: [Duration; 2] = [Duration::from_millis(16), Duration::from_millis(33)];

/// The frame during which the world is shown, whose costs are summed up.
pub const PLAYING: &str = "playing";

/// The part of a frame that waits until the last is drawn, on the renderer's own thread,
/// to hand this one over to it.
pub const DRAWING: &str = "the last drawing";

/// The part that takes pictures for a check, which is no cost of the game's.
pub const SCREENSHOT: &str = "screenshot";

/// The parts that wait for something and so are not the frame's work.
const WAITS: [&str; 1] = [DRAWING];

/// Tells, if asked to, when each step happens, in seconds from the program's start.
pub struct Timings {
    on: bool,
    from: Instant,
    /// The last step told of, so each is told once.
    said: String,
    /// How many frames there have been.
    frames: u64,
    /// What the frame going on has spent its time on so far.
    parts: Vec<(&'static str, Duration)>,
    /// What frames were told of in the one going on to have cost the device, in milliseconds,
    /// and part by part.
    device: Option<f64>,
    passes: Vec<PassTimes>,
    /// What the renderer's own thread told of in it.
    beside: Option<Beside>,
    /// Whether the frame going on was handed to the display.
    shown: bool,
    /// How long the run has slept since the last frame ended, to keep its pace.
    paced: Duration,
    /// How long it has waited since then for a picture to draw to.
    waited: Duration,
    /// When the last frame ended, if it was one of play.
    last: Option<Instant>,
    /// The frames of play not yet summed up.
    played: Played,
    /// The labels the recorded input has asked for a summary under in the frame going on.
    asked: Vec<String>,
    /// Whether a summary has been told.
    told: bool,
}

/// What frames of play took. Each list has one item a frame, a frame without a part
/// counting none of it.
#[derive(Default)]
struct Played {
    /// The whole frame, but for what a check's pictures took.
    frame: Vec<Duration>,
    /// The same without its [`WAITS`].
    work: Vec<Duration>,
    /// What of its work is in none of its parts.
    rest: Vec<Duration>,
    parts: BTreeMap<&'static str, Vec<Duration>>,
    /// Of each frame drawn on the renderer's own thread: its work there, that part by part,
    /// and its wait for the display.
    drawn: Vec<Duration>,
    drawn_parts: Vec<(&'static str, Vec<Duration>)>,
    displayed: Vec<Duration>,
    /// What each frame measured cost the graphics device, and each part of it, in the order
    /// drawn.
    device: Vec<Duration>,
    device_parts: Vec<(&'static str, Vec<Duration>)>,
    /// Of each frame that came after another: how long from the end of that one to its
    /// own, how much of that the run slept to keep its pace, how much it waited for a picture
    /// to draw to, and how much was none of those nor the frame.
    apart: Vec<Duration>,
    paced: Vec<Duration>,
    waited: Vec<Duration>,
    between: Vec<Duration>,
    /// How many of those were handed to the display.
    shown: usize,
}

impl Timings {
    pub fn new(on: bool) -> Timings {
        Timings {
            on,
            from: Instant::now(),
            said: String::new(),
            frames: 0,
            parts: Vec::new(),
            device: None,
            passes: Vec::new(),
            beside: None,
            shown: false,
            paced: Duration::ZERO,
            waited: Duration::ZERO,
            last: None,
            played: Played::default(),
            asked: Vec::new(),
            told: false,
        }
    }

    /// Whether the timeline is told.
    pub fn on(&self) -> bool {
        self.on
    }

    /// Tells of a step.
    pub fn mark(&self, what: &str) {
        self.mark_at(what, Instant::now());
    }

    /// Tells of a step that happened at `at`, as on another thread.
    pub fn mark_at(&self, what: &str, at: Instant) {
        if self.on {
            eprintln!(
                "placewright-player: timings {:8.3} s  {what}",
                at.saturating_duration_since(self.from).as_secs_f64()
            );
        }
    }

    /// Writes words of the recorded input, whether the timeline is told or not, with its
    /// time and the number of the frame going on.
    pub fn say(&self, words: &str) {
        eprintln!(
            "placewright-player: recorded {:8.3} s  frame {}: {words}",
            self.from.elapsed().as_secs_f64(),
            self.frames + 1
        );
    }

    /// Tells of a step, unless it is the one told of last, as the loading screen's
    /// words are from frame to frame.
    pub fn step(&mut self, what: &str) {
        if self.on && self.said != what {
            self.mark(what);
            self.said = what.to_owned();
        }
    }

    /// Runs `work`, a part of the frame going on, and notes how long it took.
    pub fn part<T>(&mut self, name: &'static str, work: impl FnOnce() -> T) -> T {
        let started = Instant::now();
        let done = work();
        self.took(name, started.elapsed());
        done
    }

    /// Notes that a part of the frame going on took `took`.
    pub fn took(&mut self, name: &'static str, took: Duration) {
        if self.on {
            self.parts.push((name, took));
        }
    }

    /// Notes that the frame going on was handed to the display.
    pub fn shown(&mut self) {
        self.shown = true;
    }

    /// Notes that the run slept for `slept` between two frames, to keep its pace.
    pub fn paced(&mut self, slept: Duration) {
        self.paced += slept;
    }

    /// Notes that the run waited for `waited` between two frames, for a picture to draw to.
    pub fn waited(&mut self, waited: Duration) {
        self.waited += waited;
    }

    /// Notes what a frame took on the renderer's own thread, if it was told of one.
    pub fn beside(&mut self, beside: Option<Beside>) {
        self.beside = beside.or(self.beside.take());
    }

    /// Asks that the frames of play since the last summary, up to and with the one going
    /// on, are summed up under `label` as it ends, and the next ones apart from them.
    pub fn sum_up(&mut self, label: String) {
        self.asked.push(label);
    }

    /// Notes what the graphics device has told that it took over a frame, in seconds, and
    /// over each part of others.
    pub fn device(&mut self, took: Option<f64>, passes: Vec<PassTimes>) {
        self.device = took;
        self.passes.extend(passes);
    }

    /// Counts a frame that went from `started` to `ended`, done while `during`, and tells
    /// of it if it was long, with the parts it spent the most on.
    pub fn frame(&mut self, started: Instant, ended: Instant, during: &str) {
        self.frames += 1;
        let parts = std::mem::take(&mut self.parts);
        let device = self.device.take();
        let passes = std::mem::take(&mut self.passes);
        let beside = self.beside.take();
        let shown = std::mem::take(&mut self.shown);
        let paced = std::mem::take(&mut self.paced);
        let waited = std::mem::take(&mut self.waited);
        let asked = std::mem::take(&mut self.asked);
        if !self.on {
            return;
        }
        let took = ended.saturating_duration_since(started);
        let last = self.last.take();
        if during == PLAYING {
            let took = self.played.count(took, &parts);
            self.played.elsewhere(beside, device, passes);
            if let Some(last) = last {
                let between = started.saturating_duration_since(last);
                self.played.follow(took, between, [paced, waited], shown);
            }
            self.last = Some(ended);
        }
        if took > LONG_FRAME {
            let ms = |took: Duration| took.as_secs_f64() * 1000.0;
            let parts: Vec<String> = parts
                .iter()
                .filter(|(_, took)| ms(*took) >= 1.0)
                .map(|(name, took)| format!("{name} {:.0}", ms(*took)))
                .collect();
            eprintln!(
                "placewright-player: timings {:8.3} s  frame {} took {:.0} ms ({during}): {}",
                self.from.elapsed().as_secs_f64(),
                self.frames,
                ms(took),
                parts.join(", ")
            );
        }
        for label in asked {
            let lines = self.take_summary(&label);
            if lines.is_empty() {
                eprintln!("placewright-player: timings {label}: no frames of play");
            }
            tell(&lines);
            // Telling it is none of the next frame's time.
            self.last = self.last.map(|_| Instant::now());
        }
    }

    /// What the frames of play since the last summary cost, in lines to tell, and starts
    /// afresh. Nothing without frames of play.
    pub fn take_summary(&mut self, label: &str) -> Vec<String> {
        self.told = true;
        std::mem::take(&mut self.played).summary(label)
    }

    /// Tells what the frames of play not yet summed up cost, as the run ends, if the
    /// timeline is told.
    pub fn tell_summary(&mut self) {
        if self.on {
            let label = if self.told { "the rest" } else { "the run" };
            tell(&self.take_summary(label));
        }
    }
}

impl Played {
    /// Counts a frame that took `took` in all. Returns that without what its pictures
    /// for a check took.
    fn count(&mut self, took: Duration, parts: &[(&'static str, Duration)]) -> Duration {
        let before = self.frame.len();
        for (name, _) in parts {
            if *name != SCREENSHOT {
                self.parts
                    .entry(name)
                    .or_insert_with(|| vec![Duration::ZERO; before]);
            }
        }
        for (name, times) in &mut self.parts {
            times.push(sum(parts, |part| part == *name));
        }
        let took = took.saturating_sub(sum(parts, |part| part == SCREENSHOT));
        let work = took.saturating_sub(sum(parts, |part| WAITS.contains(&part)));
        let known = sum(parts, |part| part != SCREENSHOT && !WAITS.contains(&part));
        self.frame.push(took);
        self.work.push(work);
        self.rest.push(work.saturating_sub(known));
        took
    }

    /// Counts what frames took on the renderer's own thread and on the device.
    fn elsewhere(&mut self, beside: Option<Beside>, device: Option<f64>, passes: Vec<PassTimes>) {
        if let Some(Beside { work, waited }) = beside {
            let work: Vec<_> = work
                .into_iter()
                .map(|(name, s)| (name, seconds(s)))
                .collect();
            let all = work.iter().map(|(_, took)| *took).sum();
            add(&mut self.drawn_parts, self.drawn.len(), &work);
            self.drawn.push(all);
            self.displayed.push(seconds(waited));
        }
        self.device.extend(device.map(seconds));
        for passes in passes {
            let of = |(name, ms): (_, f64)| (name, seconds(ms / 1000.0));
            let passes: Vec<_> = passes.into_iter().map(of).collect();
            let before = self
                .device_parts
                .first()
                .map_or(0, |(_, times)| times.len());
            add(&mut self.device_parts, before, &passes);
        }
    }

    /// Counts how the frame just counted, which took `took`, came after the one before:
    /// `between` later, of which the run slept `paced`
    /// and `waited` for a picture.
    fn follow(
        &mut self,
        took: Duration,
        between: Duration,
        [paced, waited]: [Duration; 2],
        shown: bool,
    ) {
        self.apart.push(between + took);
        self.paced.push(paced);
        self.waited.push(waited);
        self.between.push(between.saturating_sub(paced + waited));
        self.shown += usize::from(shown);
    }

    /// The frames in lines to tell, under `label`: how many there were and how many a
    /// second were shown, how many were long, and for each part the mean, median, 95th
    /// percentile and worst in milliseconds.
    fn summary(&self, label: &str) -> Vec<String> {
        if self.frame.is_empty() {
            return Vec::new();
        }
        let line = |name: &str, times: &[Duration]| {
            let [mean, median, high, worst] = spread(times);
            format!("{name:<30}{mean:8.2}{median:8.2}{high:8.2}{worst:8.2}")
        };
        let seconds = self.apart.iter().sum::<Duration>().as_secs_f64();
        let rate = if seconds > 0.0 {
            self.shown as f64 / seconds
        } else {
            0.0
        };
        let over =
            |times: &[Duration]| OVER.map(|most| times.iter().filter(|took| **took > most).count());
        let (frame, work) = (over(&self.frame), over(&self.work));
        // Where drawing is a thread's own work, frames can be late by that too.
        let drawn = |at: usize| match self.drawn.is_empty() {
            true => String::new(),
            false => format!(", {} of drawing", over(&self.drawn)[at]),
        };
        let mut lines = vec![
            format!(
                "{label}: {} frames of play in {seconds:.1} s, {rate:.1} shown a second",
                self.frame.len()
            ),
            format!(
                "over 16 ms: {} frames, {} by work alone{}; over 33 ms: {}, {} by work alone{}",
                frame[0],
                work[0],
                drawn(0),
                frame[1],
                work[1],
                drawn(1)
            ),
            format!(
                "{:<30}{:>8}{:>8}{:>8}{:>8}",
                "ms a frame", "mean", "median", "95th", "worst"
            ),
            line("frame", &self.frame),
            line("  work", &self.work),
        ];
        let is_wait = |name: &str| WAITS.contains(&name);
        for (name, times) in self.parts.iter().filter(|(name, _)| !is_wait(name)) {
            lines.push(line(&format!("    {name}"), times));
        }
        lines.push(line("    in no part", &self.rest));
        for (name, times) in self.parts.iter().filter(|(name, _)| is_wait(name)) {
            lines.push(line(&format!("  wait: {name}"), times));
        }
        if !self.apart.is_empty() {
            lines.push(line("from frame to frame", &self.apart));
            lines.push(line("  wait: pace", &self.paced));
            lines.push(line("  wait: picture", &self.waited));
            lines.push(line("  between frames", &self.between));
        }
        if !self.drawn.is_empty() {
            lines.push(line("drawing, on its own thread", &self.drawn));
            for (name, times) in &self.drawn_parts {
                lines.push(line(&format!("    {name}"), times));
            }
            lines.push(line("  wait: display", &self.displayed));
        }
        if !self.device.is_empty() {
            lines.push(line("on the device", &self.device));
        }
        for (name, times) in &self.device_parts {
            lines.push(line(&format!("    {name}"), times));
        }
        lines
    }
}

fn tell(lines: &[String]) {
    for line in lines {
        eprintln!("placewright-player: timings {line}");
    }
}

fn seconds(seconds: f64) -> Duration {
    Duration::from_secs_f64(seconds.max(0.0))
}

/// Adds what a frame took part by part to those of the `before` frames before it, one without
/// a part counting none of it.
fn add(
    all: &mut Vec<(&'static str, Vec<Duration>)>,
    before: usize,
    of: &[(&'static str, Duration)],
) {
    for (name, _) in of {
        if !all.iter().any(|(known, _)| known == name) {
            all.push((name, vec![Duration::ZERO; before]));
        }
    }
    for (name, times) in all {
        times.push(sum(of, |part| part == *name));
    }
}

/// How long the parts that `wanted` names took together.
fn sum(parts: &[(&'static str, Duration)], wanted: impl Fn(&str) -> bool) -> Duration {
    let of_them = parts.iter().filter(|(name, _)| wanted(name));
    of_them.map(|(_, took)| *took).sum()
}

impl Meter for Timings {
    fn part<T>(&mut self, name: &'static str, work: impl FnOnce() -> T) -> T {
        Timings::part(self, name, work)
    }
}

/// The mean, median, 95th percentile (the nearest rank) and greatest of `times`, in
/// milliseconds.
fn spread(times: &[Duration]) -> [f64; 4] {
    let mut ms: Vec<f64> = times.iter().map(|t| t.as_secs_f64() * 1000.0).collect();
    if ms.is_empty() {
        return [0.0; 4];
    }
    ms.sort_by(f64::total_cmp);
    let rank = |share: f64| ms[((share * ms.len() as f64).ceil() as usize).clamp(1, ms.len()) - 1];
    let mean = ms.iter().sum::<f64>() / ms.len() as f64;
    [mean, rank(0.5), rank(0.95), ms[ms.len() - 1]]
}
