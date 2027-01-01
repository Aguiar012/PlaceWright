//! What picks the [level](crate::frame::quality) and the resolution by how long frames take.
//!
//! [`Automatic`] keeps no clock: whoever runs the frames tells it how long each took. It has two
//! dials, how much detail and how many pixels, and turns down the pixels first.

use crate::frame::quality::{Detail, Level, Quality};

/// How long a frame has at 60 a second.
pub const BUDGET: f64 = 1.0 / 60.0;

/// What a frame took, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameTimes {
    /// From the last frame to this, the wait for the display and all.
    pub interval: f64,
    /// What the host did for it, any wait for the display left out.
    pub work: f64,
    /// What the graphics device did for the last frame it has told of, where it can:
    /// [`Renderer::device_time`](crate::Renderer::device_time).
    pub device: Option<f64>,
    /// How long after the host handed it a frame the device was known to be done with it, for
    /// the last frame known of: no less than it took. For a device that does not tell what it
    /// did: [`Renderer::done_within`](crate::Renderer::done_within).
    pub done_within: Option<f64>,
}

/// How long frames are watched before each decision, in seconds, and how many there
/// must be at the least.
const WINDOW: f64 = 1.0;
const WINDOW_FRAMES: usize = 8;
/// Frames come late when they are this many budgets apart.
const LATE: f64 = 1.05;
/// Late frames are the device's doing when it is at work for longer than the host, and the two
/// together for more than this share of the budget: one may have to wait for the other.
const SLOW: f64 = 0.9;
/// A device at work for no more than this share of the budget is given no less to do, however late
/// the frames are: little would be saved.
const LITTLE: f64 = 0.5;
/// The level is lowered by one for each of this share of the budget the device is over
/// [`SLOW`], or part of one, since a level less seldom saves more. So a slow device is not
/// slow for longer than it takes to find out.
const A_LEVEL: f64 = 0.25;
/// Where the device does not tell, a frame just late seems to take twice as long, and the
/// level is lowered by no more than two at once, when a frame took more than this share.
const VERY_SLOW: f64 = 1.5;
/// There is clear room for a level more when the middle frame took less than this share,
/// in so many windows in turn.
const FAST: f64 = 0.55;
const FAST_WINDOWS: u32 = 3;
const FAST_WINDOWS_UNTOLD: u32 = 10;
/// A level more is tried once frames have come in time for this many windows in turn,
/// whatever the device says it took: an integrated one slows its own clock when it has
/// time to spare, and then takes most of the budget whatever it draws.
const IN_TIME_WINDOWS: u32 = 30;
/// What the share of the window's width and height that is drawn goes up and down by.
const RESOLUTION_STEP: f32 = 0.05;
/// What share of the time there is for the device a picture of more pixels may be reckoned
/// to take, for it to be drawn with them.
const SPARE: f64 = 0.85;
/// How long frames are not watched after a change, in seconds: the terrain is meshed
/// and grass grown anew meanwhile, which is not what the level costs.
const SETTLE: f64 = 1.0;
/// How long, in seconds, no more is tried after less was drawn: this at first, then so many
/// times as long each time what was tried was too slow, up to the most. It never gets shorter
/// again, so that a device at the edge of two levels does not go to and fro between them.
const HOLD: f64 = 30.0;
const LONGER: f64 = 4.0;
const HOLD_MOST: f64 = 1920.0;
/// Once what is drawn has stood for so many seconds, one window of late frames is something
/// else's doing, and only a second in turn lowers it, unless frames are more than
/// [`VERY_SLOW`] budgets apart.
const STANDS: f64 = 10.0;
/// Where the device takes no more than such a share of the budget the level goes up by so many
/// at once: fewer changes are seen.
const STRIDES: [(f64, u8); 2] = [(0.15, 3), (0.3, 2)];
/// Drawing less was of use if a frame then took this share, or less, of what it took before.
const OF_USE: f64 = 0.92;
/// How long, in seconds, less is not tried again once it was of no use: this at first, then
/// [`LONGER`].
const NO_USE: f64 = 120.0;

/// What a device held in the hand starts with: about half a million pixels on a phone, and no
/// pass over the whole picture but one. More is drawn once it has shown that it has room.
const IN_HAND: Drawn = Drawn {
    level: Level(2),
    resolution: 0.6,
};
/// How many frames are watched at the least on one, where few come in a second.
const IN_HAND_FRAMES: usize = 4;
/// On one, frames in time for [`IN_TIME_WINDOWS`] are no proof of room unless a frame took less
/// than this share of the budget: it grows hot, and is then slower than it was.
const ROOMY: f64 = 0.75;
/// Frames this close, in seconds, are one too many on a device held in the hand: its display
/// may show 120 a second, at twice the work and the heat of 60.
const TOO_CLOSE: f64 = 0.010;

/// How often a device held in the hand that cannot draw 60 pictures a second is given one, in
/// seconds: every other picture of a display that shows 60. Some shown for one of its turns and
/// some for two seem to jump, though there are more of them.
const EVEN: f64 = 1.0 / 30.0;
/// Pictures so many budgets apart, for so many windows in turn, are too seldom for 60.
const UNEVEN: f64 = 1.15;
const UNEVEN_WINDOWS: u32 = 3;
/// 60 are tried again once a picture has left clear room in one for so many windows in turn.
const QUICK_WINDOWS: u32 = 10;
/// While 30 are drawn a level more is tried once pictures have come in time for this many
/// windows in turn, whatever they took: a phone slows its clocks when it has time to spare.
const EVEN_WINDOWS: u32 = 5;

/// What is picked: how much detail, and the share of the window's width and height the
/// picture is drawn at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawn {
    pub level: Level,
    pub resolution: f32,
}

impl Drawn {
    /// The detail drawn: the level's, at this resolution in place of the level's own.
    pub fn detail(self) -> Detail {
        Detail {
            resolution: self.resolution,
            ..self.level.detail()
        }
    }
}

/// A change of level, of resolution or of both, and why.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change {
    pub from: Drawn,
    pub to: Drawn,
    /// How long the last window's frames took to draw, in seconds: the middle one on
    /// the device, or where that does not tell, the time between frames.
    pub took: f64,
}

/// Picks the level and the resolution by how long frames take, so that 60 are drawn a
/// second: fewer pixels soon when they come late for the drawing, then a lower level;
/// more only once there has been room for a while, the level first. Given the same times it
/// always picks the same.
#[derive(Clone, Debug)]
pub struct Automatic {
    /// How long a frame has: a sixtieth of a second, or what the display takes to show
    /// one if that is longer.
    budget: f64,
    /// How often the display shows a picture, in seconds.
    display: f64,
    /// Whether 30 pictures a second are drawn, evenly, as 60 are too many.
    even: bool,
    /// How many windows in turn were too slow for 60, and how many had clear room for it.
    uneven: u32,
    quick: u32,
    /// How long 60 are not tried again yet, and for how long they are not the next time.
    even_held: f64,
    even_hold: f64,
    level: Level,
    resolution: f32,
    /// Whether the device is held in the hand: it starts low, is given less as soon as frames
    /// are late, and more only where there is clear room.
    in_hand: bool,
    /// Whether the player fixed the level, which nothing changes then.
    fixed: bool,
    /// The resolution, where it is fixed whatever the level.
    fixed_resolution: Option<f32>,
    /// The frames of the window, and how long it has lasted.
    window: Vec<FrameTimes>,
    lasted: f64,
    /// How long frames are still not watched.
    settling: f64,
    /// How many windows in turn were fast, and how many had frames in time.
    fast: u32,
    in_time: u32,
    /// How many windows in turn were slow.
    slow: u32,
    /// How long what is drawn has stood, in seconds.
    stood: f64,
    /// How long no more is tried yet, and for how long it was not from when less was last drawn.
    held: f64,
    hold: f64,
    /// Whether the level was what was raised last and found too slow, so that the resolution is
    /// tried next.
    level_failed: bool,
    /// How long frames took each time less was drawn, with nothing raised between.
    took: Vec<f64>,
    /// How long less is still not tried, as it was of no use.
    no_use: f64,
    no_use_for: f64,
    /// What was drawn before the last change, where that was to more, and so was not too
    /// slow.
    raised_from: Option<Drawn>,
}

impl Default for Automatic {
    fn default() -> Self {
        Automatic::new()
    }
}

/// The value below which `share` of the frames' values lie.
fn rank(window: &[FrameTimes], share: f64, of: impl Fn(&FrameTimes) -> f64) -> f64 {
    let mut all: Vec<f64> = window.iter().map(of).collect();
    all.sort_by(f64::total_cmp);
    let at = (all.len() as f64 * share) as usize;
    all.get(at.min(all.len().saturating_sub(1)))
        .copied()
        .unwrap_or(0.0)
}

impl Automatic {
    /// Starts at the highest level, so a machine that can draw it never shows less.
    pub fn new() -> Automatic {
        Automatic {
            budget: BUDGET,
            display: BUDGET,
            even: false,
            uneven: 0,
            quick: 0,
            even_held: 0.0,
            even_hold: HOLD,
            level: Level::HIGHEST,
            resolution: 1.0,
            in_hand: false,
            fixed: false,
            fixed_resolution: None,
            window: Vec::new(),
            lasted: 0.0,
            settling: SETTLE,
            fast: 0,
            in_time: 0,
            slow: 0,
            stood: 0.0,
            held: 0.0,
            hold: HOLD,
            level_failed: false,
            took: Vec::new(),
            no_use: 0.0,
            no_use_for: NO_USE,
            raised_from: None,
        }
    }

    /// For a device held in the hand, a phone or a tablet: starts low, so one that can draw
    /// little is never asked for much.
    pub fn in_hand() -> Automatic {
        Automatic {
            level: IN_HAND.level,
            resolution: IN_HAND.resolution,
            in_hand: true,
            ..Automatic::new()
        }
    }

    /// What draws as the player asks: at one level, or at the one that is picked.
    pub fn of(quality: Quality) -> Automatic {
        let mut automatic = Automatic::new();
        automatic.choose(quality);
        automatic
    }

    /// Has the picture drawn at this share of the window's width and height, whatever the
    /// level, or as is picked again.
    pub fn fix_resolution(&mut self, resolution: Option<f32>) {
        self.fixed_resolution = resolution;
    }

    pub fn level(&self) -> Level {
        self.level
    }

    /// What is drawn: a level the player fixed at that level's own resolution.
    pub fn drawn(&self) -> Drawn {
        Drawn {
            level: self.level,
            resolution: match (self.fixed_resolution, self.fixed) {
                (Some(resolution), _) => resolution,
                (None, true) => self.level.detail().resolution,
                (None, false) => self.resolution,
            },
        }
    }

    pub fn detail(&self) -> Detail {
        let detail = self.drawn().detail();
        match self.in_hand {
            true => detail.in_hand(),
            false => detail,
        }
    }

    /// Whether a frame `since` seconds after the last is one the device is better off without.
    pub fn too_soon(&self, since: f64) -> bool {
        let close = match self.even {
            // The turn of the display nearest to it is the right one.
            true => EVEN - self.display / 2.0,
            false => TOO_CLOSE,
        };
        self.in_hand && (0.0..close).contains(&since)
    }

    /// How long a picture is to be shown for at the least, in seconds, on a device that is
    /// better off without more: for a host that chooses when it draws, where
    /// [`too_soon`](Self::too_soon) is for one that is called.
    pub fn shortest(&self) -> Option<f64> {
        self.in_hand
            .then_some(if self.even { EVEN } else { BUDGET })
    }

    /// Whether 30 pictures a second are drawn, as 60 are too many for the device.
    pub fn is_even(&self) -> bool {
        self.even
    }

    /// How long a frame has.
    fn time(&self) -> f64 {
        match self.even {
            true => self.budget.max(EVEN),
            false => self.budget,
        }
    }

    /// Whether what is drawn is no more than a device held in the hand starts with.
    fn is_least_wanted(&self) -> bool {
        let Drawn { level, resolution } = self.drawn();
        level <= IN_HAND.level && resolution <= IN_HAND.resolution + 0.01
    }

    /// Turns to 30 pictures a second, or back to 60, by a window whose frames came `apart`
    /// seconds from one another and took the host `work` and the device `device`. Says whether
    /// it did, or is about to: there is then nothing else to change.
    fn pace(&mut self, apart: f64, work: f64, device: Option<f64>) -> bool {
        let mut anew = false;
        if self.even {
            let quick = work.max(device.unwrap_or(f64::INFINITY)) < ROOMY * self.budget;
            self.quick = if quick { self.quick + 1 } else { 0 };
            // With nothing more to draw it is tried too, as what was slow may have passed.
            let Drawn { level, resolution } = self.drawn();
            let all = self.fixed || level == Level::HIGHEST && resolution >= 1.0;
            let tried = self.quick >= QUICK_WINDOWS || all && apart <= LATE * self.time();
            if !tried || self.even_held > 0.0 {
                return false;
            }
        } else {
            // Less detail comes first, where that would help and there is some to spare, but for
            // detail that was drawn well at 30.
            let last = self.fixed
                || self.is_least_wanted()
                || work > SLOW * self.budget
                || self.even_hold > HOLD;
            let uneven = last && self.budget < EVEN && apart > UNEVEN * self.budget;
            self.uneven = if uneven { self.uneven + 1 } else { 0 };
            if self.uneven < UNEVEN_WINDOWS {
                // Too slow for 30 as well, it is spared at once.
                return uneven && apart <= LATE * EVEN;
            }
            anew = self.even_hold == HOLD;
            self.even_held = self.even_hold;
            self.even_hold = (self.even_hold * LONGER).min(HOLD_MOST);
        }
        let even = !self.even;
        // It starts with no less than it did at first, where frames were half as long.
        let least = if anew && !self.fixed && apart <= LATE * EVEN {
            IN_HAND
        } else {
            self.drawn()
        };
        // What was found out of more and of less was so for frames of another length, but for
        // how long more was found not to be worth another try.
        let hold = if anew { HOLD } else { self.hold };
        *self = Automatic {
            even,
            even_held: self.even_held,
            even_hold: self.even_hold,
            budget: self.budget,
            display: self.display,
            level: self.level.max(least.level),
            resolution: self.resolution.max(least.resolution),
            in_hand: self.in_hand,
            fixed: self.fixed,
            fixed_resolution: self.fixed_resolution,
            hold,
            held: if anew { 0.0 } else { hold },
            ..Automatic::new()
        };
        true
    }

    /// The least share of the window's width and height `level` is drawn at.
    fn least(&self, level: Level) -> f32 {
        match self.in_hand {
            true => level.least_resolution_in_hand(),
            false => level.least_resolution(),
        }
    }

    /// What the player asks for.
    pub fn chosen(&self) -> Quality {
        if self.fixed {
            Quality::Fixed(self.level)
        } else {
            Quality::Automatic
        }
    }

    /// The player asks for something else. A level that is picked again is picked from the
    /// one there was, or in the hand from no more than what it starts with.
    pub fn choose(&mut self, quality: Quality) {
        let from = match self.in_hand {
            true => self.level.min(IN_HAND.level),
            false => self.level,
        };
        *self = Automatic {
            budget: self.budget,
            display: self.display,
            level: match quality {
                Quality::Fixed(level) => level,
                Quality::Automatic => from,
            },
            resolution: match self.in_hand {
                true => self.resolution.min(IN_HAND.resolution),
                false => self.resolution,
            },
            in_hand: self.in_hand,
            fixed_resolution: self.fixed_resolution,
            fixed: quality != Quality::Automatic,
            ..Automatic::new()
        };
    }

    /// The display shows a picture only so often, in seconds. One slower than 60 a
    /// second gives each frame that long, or its frames would all seem late.
    pub fn set_display(&mut self, period: f64) {
        self.display = if period.is_finite() { period } else { BUDGET };
        self.budget = if period.is_finite() {
            period.max(BUDGET)
        } else {
            BUDGET
        };
    }

    /// Takes in a frame that was shown, and says whether what is drawn changes.
    pub fn frame(&mut self, times: FrameTimes) -> Option<Change> {
        if self.fixed && !self.in_hand {
            return None;
        }
        let passed = times.interval.max(0.0);
        self.held = (self.held - passed).max(0.0);
        self.no_use = (self.no_use - passed).max(0.0);
        self.even_held = (self.even_held - passed).max(0.0);
        self.stood += passed;
        if self.settling > 0.0 {
            self.settling -= passed;
            return None;
        }
        self.window.push(times);
        self.lasted += passed;
        let least = match self.in_hand {
            true => IN_HAND_FRAMES,
            false => WINDOW_FRAMES,
        };
        if self.lasted < WINDOW || self.window.len() < least {
            return None;
        }
        let window = std::mem::take(&mut self.window);
        let apart = std::mem::take(&mut self.lasted) / window.len() as f64;
        // Middle ones, which a stall or two does not move.
        let work = rank(&window, 0.5, |frame| frame.work);
        let told = window.iter().all(|frame| frame.device.is_some());
        let of_device = |frame: &FrameTimes| frame.device.or(frame.done_within);
        let device = (window.iter().all(|frame| of_device(frame).is_some()))
            .then(|| rank(&window, 0.5, |frame| of_device(frame).unwrap_or_default()));
        let from = self.drawn();
        if self.in_hand && self.pace(apart, work, device) || self.fixed {
            let to = self.drawn();
            let took = device.unwrap_or(apart);
            return (to != from).then_some(Change { from, to, took });
        }
        let (took, slow) = match device {
            // In the hand the host and the device share their heat and their power, and less to
            // draw is less for both: a host that is late too is no reason to wait.
            Some(device) if self.in_hand => {
                let behind = device > LITTLE * self.time();
                (device, behind && apart > LATE * self.time())
            }
            // Less detail helps only where it is the device that is behind, not where
            // scripts or physics hold frames up.
            Some(device) => {
                let behind =
                    device + work > SLOW * self.time() && device > work.max(LITTLE * self.time());
                (device, behind && apart > LATE * self.time())
            }
            // Nothing says what the device took, only that frames came late, a quarter
            // of them or more, though the host was done in time.
            None => {
                let apart = rank(&window, 0.75, |frame| frame.interval);
                let late = apart > LATE * self.time();
                let took = if late { apart } else { work };
                let device_is_late = self.in_hand || work < SLOW * self.time();
                (took, late && device_is_late)
            }
        };
        let in_time = apart <= LATE * self.time();
        // In the hand room is only what the device has shown to have.
        let shown = !self.in_hand || device.is_some();
        self.fast = if shown && in_time && took < FAST * self.time() {
            self.fast + 1
        } else {
            0
        };
        let enough = if self.even {
            EVEN_WINDOWS
        } else {
            IN_TIME_WINDOWS
        };
        let roomy = !self.in_hand || self.even || took.max(work) < ROOMY * self.time();
        self.in_time = if in_time && roomy {
            self.in_time + 1
        } else {
            0
        };

        self.slow = if slow { self.slow + 1 } else { 0 };
        let doubted = self.stood > STANDS && self.slow < 2 && apart < VERY_SLOW * self.time();
        // What the device may take, of what the host leaves it.
        let room = (SLOW * self.time() - work).max(LITTLE * self.time());
        let (to, by_level) = if slow {
            if doubted || self.no_use > 0.0 {
                return None;
            }
            let now = device.unwrap_or(apart);
            if self.no_help(now, work) {
                self.no_use = self.no_use_for;
                self.no_use_for = (self.no_use_for * LONGER).min(HOLD_MOST);
                self.took.clear();
                return None;
            }
            self.took.push(now);
            (self.less(from, took, room, told), false)
        } else if self.held == 0.0
            && (self.fast >= self.fast_windows(device) || self.in_time >= enough)
        {
            let known = (self.in_time < enough && told).then_some((took, room));
            let to = self.more(from, known);
            (to, to.level > from.level)
        } else {
            return None;
        };
        if to == from {
            return None;
        }
        if slow {
            if let Some(before) = self.raised_from {
                self.level_failed = from.level > before.level;
                self.hold = (self.hold * LONGER).min(HOLD_MOST);
            }
            self.held = self.hold;
        } else {
            self.took.clear();
            self.level_failed &= !by_level;
        }
        self.level = to.level;
        self.resolution = to.resolution;
        self.raised_from = (!slow).then_some(from);
        self.fast = 0;
        self.in_time = 0;
        self.slow = 0;
        self.stood = 0.0;
        self.settling = SETTLE;
        Some(Change { from, to, took })
    }

    /// How many windows in turn must be fast for more to be drawn. With no word of the device it
    /// is a guess.
    fn fast_windows(&self, device: Option<f64>) -> u32 {
        match device {
            Some(_) => FAST_WINDOWS,
            None => FAST_WINDOWS_UNTOLD,
        }
    }

    /// Whether drawing less was of no use: a frame takes `now`, on the device or, where that is
    /// not known, from one to the next, about as long as it did before, twice in turn, and the
    /// host is at work for long too. The device may seem busy whatever it draws while the host
    /// holds frames up, as one does that slows its clock.
    fn no_help(&self, now: f64, work: f64) -> bool {
        let [.., before, last] = self.took[..] else {
            return false;
        };
        work > LITTLE * now && last > before * OF_USE && now > last * OF_USE
    }

    /// What to draw in place of `from`, which took the device `took` seconds where it has
    /// `room`.
    fn less(&self, from: Drawn, took: f64, room: f64, told: bool) -> Drawn {
        // What was found too slow before was tried from what was not.
        if let Some(before) = self.raised_from {
            return before;
        }
        // As if it were all pixels: what is not is found out in the next window.
        let share = f64::from(from.resolution);
        let wanted = match told {
            true => share * (room / took).sqrt(),
            false if took > VERY_SLOW * self.time() => share - 0.2,
            false => share - 0.1,
        };
        let least = match self.fixed_resolution {
            Some(fixed) => fixed,
            None => self.least(from.level),
        };
        let resolution = step_down(wanted as f32, from.resolution).max(least);
        if from.resolution > least && wanted >= f64::from(least) {
            return Drawn { resolution, ..from };
        }
        // The fewest pixels are too many, or there are no fewer: less detail too, by as many
        // levels as they would still be over.
        let took = match told {
            true => took * (f64::from(resolution) / share).powi(2),
            false => took,
        };
        let by = if told {
            let over = (took / self.time() - SLOW) / A_LEVEL;
            over.ceil().clamp(1.0, 9.0) as u8
        } else if took > VERY_SLOW * self.time() {
            2
        } else {
            1
        };
        let level = from.level.lower(by);
        // The lowest levels are drawn with fewer pixels still, once they are too slow too.
        Drawn { level, resolution }
    }

    /// What to draw in place of `from`, which left time to spare: `known` is how long it
    /// took the device and how long that has, where that tells what more would take.
    fn more(&self, from: Drawn, known: Option<(f64, f64)>) -> Drawn {
        let fewer = from.resolution < 1.0 && self.fixed_resolution.is_none();
        if from.level < Level::HIGHEST && !(self.level_failed && fewer) {
            let stride = known.and_then(|(took, _)| {
                let strides = STRIDES.iter();
                let mut fit = strides.filter(|(share, _)| took < share * self.time());
                fit.next().map(|(_, by)| *by)
            });
            let level = from.level.higher(stride.unwrap_or(1));
            let resolution = match self.fixed_resolution {
                Some(fixed) => fixed,
                None => from.resolution.max(self.least(level)),
            };
            return Drawn { level, resolution };
        }
        if !fewer {
            return from;
        }
        let next = from.resolution + RESOLUTION_STEP;
        let resolution = match known {
            // Reckoned as if it were all pixels, which is the most it can be.
            Some((took, room)) => {
                let fits = from.resolution * (SPARE * room / took).sqrt() as f32;
                step_down(fits, 1.0 + RESOLUTION_STEP).min(1.0)
            }
            None => step_down(next + RESOLUTION_STEP * 1.5, 1.0 + RESOLUTION_STEP).min(1.0),
        };
        if resolution > from.resolution {
            return Drawn { resolution, ..from };
        }
        from
    }
}

/// The greatest step of the resolution that is no more than `wanted` and is under `below`.
fn step_down(wanted: f32, below: f32) -> f32 {
    let steps = |share: f32| share / RESOLUTION_STEP;
    // A step's own number may come out a hair under it.
    let step = (steps(wanted) + 0.01)
        .floor()
        .min((steps(below) - 0.01).ceil() - 1.0);
    step * RESOLUTION_STEP
}
#[cfg(test)]
mod tests {
    use super::*;

    const MS: f64 = 0.001;

    /// Frames at 60 a second, each drawn by the device in `device` seconds.
    fn paced(device: f64) -> FrameTimes {
        FrameTimes {
            interval: BUDGET.max(device),
            work: 2.0 * MS,
            device: Some(device),
            done_within: None,
        }
    }

    /// What a device takes that spends `pixels` milliseconds on the whole picture's pixels
    /// and `rest` on each level's shapes.
    fn device(drawn: Drawn, pixels: f64, rest: f64) -> f64 {
        let share = f64::from(drawn.resolution).powi(2);
        (pixels * share + rest * f64::from(drawn.level.number())) * MS
    }

    /// Runs `auto` for `seconds` on a machine that draws what it picks in `cost`, and gives
    /// all it changed to: the level, and the resolution in hundredths.
    fn run(
        auto: &mut Automatic,
        seconds: f64,
        mut cost: impl FnMut(Drawn) -> FrameTimes,
    ) -> Vec<(u8, u32)> {
        let mut at = 0.0;
        let mut changes = Vec::new();
        while at < seconds {
            let mut times = cost(auto.drawn());
            if auto.is_even() {
                times.interval = times.interval.max(EVEN);
            }
            at += times.interval;
            if let Some(change) = auto.frame(times) {
                assert_eq!(change.to, auto.drawn());
                assert_ne!(change.from, change.to);
                let least = if auto.in_hand { 0.4 } else { 0.5 };
                assert!((least..=1.0).contains(&change.to.resolution));
                changes.push(told(change.to));
            }
        }
        changes
    }

    fn told(drawn: Drawn) -> (u8, u32) {
        (
            drawn.level.number(),
            (drawn.resolution * 100.0).round() as u32,
        )
    }

    #[test]
    fn a_step_of_the_resolution_is_the_greatest_that_fits() {
        for (wanted, below, step) in [
            (0.72, 1.0, 0.7),
            (0.7, 1.0, 0.7),
            (0.99, 1.0, 0.95),
            (1.2, 1.0, 0.95),
            (0.74, 0.7, 0.65),
            (1.0, 1.05, 1.0),
        ] {
            let got = step_down(wanted, below);
            assert!((got - step).abs() < 1e-5, "{wanted} below {below}: {got}");
        }
    }

    #[test]
    fn late_frames_take_pixels_first_and_detail_once_no_more_can_go() {
        // Pixels alone make this one late, and it is seen at once how many fit.
        let mut auto = Automatic::new();
        let steps = run(&mut auto, 25.0, |drawn| paced(device(drawn, 18.0, 0.0)));
        assert_eq!(steps, [(10, 85)]);
        // Shapes do: the pixels go as far as they may, and then the level.
        let mut auto = Automatic::new();
        let steps = run(&mut auto, 25.0, |drawn| paced(device(drawn, 4.0, 2.0)));
        assert_eq!(steps[0].0, 10, "{steps:?}");
        assert!(steps[0].1 < 100, "{steps:?}");
        assert!(auto.level() < Level::HIGHEST, "{steps:?}");
        assert!(steps.is_sorted_by(|a, b| a.0 >= b.0), "{steps:?}");
        // Never fast enough: down to the least there is, and no further.
        let mut auto = Automatic::new();
        let steps = run(&mut auto, 60.0, |_| paced(40.0 * MS));
        assert_eq!(steps.last(), Some(&(1, 50)), "{steps:?}");
        assert!(steps.len() <= 4, "{steps:?}");
    }

    #[test]
    fn with_time_to_spare_the_level_comes_back_first_and_then_the_pixels() {
        let mut auto = Automatic::new();
        run(&mut auto, 60.0, |_| paced(40.0 * MS));
        assert_eq!(told(auto.drawn()), (1, 50));
        let steps = run(&mut auto, 600.0, |_| paced(3.0 * MS));
        let levels: Vec<u8> = steps.iter().map(|step| step.0).collect();
        assert_eq!(levels, [3, 5, 7, 9, 10, 10]);
        assert_eq!(steps.last(), Some(&(10, 100)));
        // At the highest it stays, and a machine that is fast from the start never
        // leaves it.
        assert_eq!(run(&mut auto, 60.0, |_| paced(3.0 * MS)), []);
        assert_eq!(run(&mut Automatic::new(), 60.0, |_| paced(3.0 * MS)), []);
    }

    #[test]
    fn frames_neither_slow_nor_fast_hold_what_is_drawn() {
        for took in [9.5 * MS, 12.0 * MS, 16.0 * MS] {
            let mut auto = Automatic::new();
            assert_eq!(run(&mut auto, 300.0, |_| paced(took)), [], "{took}");
            run(&mut auto, 3.0, |_| paced(20.0 * MS));
            assert!(auto.drawn().resolution < 1.0);
            assert_eq!(run(&mut auto, 25.0, |_| paced(took)), [], "{took}");
        }
    }

    #[test]
    fn a_device_that_slows_its_clock_gets_all_back() {
        // One that takes three quarters of the budget whatever it draws while it has
        // time to spare, after a while when it was busy with something else.
        let mut auto = Automatic::new();
        run(&mut auto, 8.0, |_| paced(20.0 * MS));
        assert!(auto.level() < Level::HIGHEST);
        run(&mut auto, 900.0, |_| paced(0.75 * BUDGET));
        assert_eq!(told(auto.drawn()), (10, 100));
    }

    #[test]
    fn a_display_slower_than_60_a_second_does_not_make_frames_late() {
        let shown = FrameTimes {
            interval: 0.02,
            work: 2.0 * MS,
            device: Some(18.5 * MS),
            done_within: None,
        };
        let mut auto = Automatic::new();
        auto.set_display(1.0 / 50.0);
        assert_eq!(run(&mut auto, 60.0, |_| shown), []);
    }

    #[test]
    fn it_settles_where_the_machine_keeps_up() {
        // Half pixels and half shapes, twice as much at the most as there is time for.
        let cost = |drawn: Drawn| paced(device(drawn, 16.0, 1.6));
        let mut auto = Automatic::new();
        run(&mut auto, 30.0, cost);
        let settled = told(auto.drawn());
        assert!(settled.0 >= 4, "{settled:?}");
        // It tries more now and then, ever more seldom, and comes back at once.
        let changes = run(&mut auto, 1200.0, cost);
        assert!(changes.len() <= 24, "{changes:?}");
        assert!(changes
            .iter()
            .all(|&(level, _)| level.abs_diff(settled.0) <= 1));
        assert!(cost(auto.drawn()).interval < LATE * BUDGET);
    }

    #[test]
    fn a_level_found_too_slow_is_tried_again_ever_more_seldom() {
        // Level 6 and up cannot be drawn in time, and 5 leaves room: without a wait
        // the level would go up and down for ever.
        let cost = |drawn: Drawn| paced(if drawn.level.number() > 5 { 20.0 } else { 5.0 } * MS);
        let mut auto = Automatic::new();
        run(&mut auto, 40.0, cost);
        let changes = run(&mut auto, 600.0, cost).len();
        assert!((2..=12).contains(&changes), "{changes}");
        assert!(run(&mut auto, 400.0, cost).len() <= 2);
        assert_eq!(told(auto.drawn()), (5, 100));
    }

    #[test]
    fn a_level_the_player_chose_stays_until_another_is_chosen() {
        let slow = |_: Drawn| paced(40.0 * MS);
        let three = Quality::Fixed(Level(3));
        let mut auto = Automatic::of(three);
        assert_eq!(auto.chosen(), three);
        assert_eq!(run(&mut auto, 60.0, slow), []);
        assert_eq!(auto.level(), Level(3));
        // It is drawn at the level's own resolution.
        assert_eq!(auto.detail(), Level(3).detail());
        // Picked again, it goes on from the level there was.
        auto.choose(Quality::Automatic);
        assert_eq!(
            (auto.chosen(), auto.level()),
            (Quality::Automatic, Level(3))
        );
        assert_eq!(run(&mut auto, 60.0, slow).last(), Some(&(1, 50)));
        // Stepped through, there is nothing past either end.
        let mut quality = Quality::Automatic;
        assert_eq!(quality.beside(false), quality);
        for n in 1..=10 {
            quality = quality.beside(true);
            assert_eq!(quality.number(), Some(n));
        }
        assert_eq!(quality.beside(true), quality);
        assert_eq!(quality.beside(false).number(), Some(9));
    }

    #[test]
    fn a_stall_changes_nothing() {
        let (mut auto, mut untold) = (Automatic::new(), Automatic::new());
        for n in 0..3000 {
            let device = if n % 60 == 0 { 200.0 } else { 6.0 };
            assert_eq!(auto.frame(paced(device * MS)), None);
            let unmeasured = FrameTimes {
                device: None,
                ..paced(device * MS)
            };
            assert_eq!(untold.frame(unmeasured), None);
        }
    }

    #[test]
    fn where_the_device_does_not_tell_late_frames_count_as_slow() {
        let shown = |interval: f64, work: f64| FrameTimes {
            interval: interval * MS,
            work: work * MS,
            device: None,
            done_within: None,
        };
        // Every other picture of the display missed.
        let mut auto = Automatic::new();
        let steps = run(&mut auto, 9.0, |_| shown(33.3, 4.0));
        assert_eq!(steps[..3], [(10, 80), (8, 70), (6, 70)]);
        // In time: nothing says it is slow, whatever the wait for the display.
        let mut auto = Automatic::new();
        assert_eq!(run(&mut auto, 60.0, |_| shown(16.7, 12.0)), []);
        // A machine that misses at 8 and up settles below, trying 8 ever more seldom.
        let cost = |drawn: Drawn| shown(if drawn.level.number() > 7 { 33.3 } else { 16.7 }, 3.0);
        run(&mut auto, 60.0, cost);
        assert!(run(&mut auto, 1000.0, cost).len() <= 20);
        assert!(auto.level().number() <= 8);
    }

    #[test]
    fn a_device_that_waits_for_the_host_is_given_what_is_left_of_the_frame() {
        let mut auto = Automatic::new();
        let cost = |drawn: Drawn| {
            let device = device(drawn, 3.0, 1.2);
            FrameTimes {
                interval: BUDGET.max(8.0 * MS + device),
                work: 8.0 * MS,
                device: Some(device),
                done_within: None,
            }
        };
        run(&mut auto, 25.0, cost);
        assert!(
            (5..=8).contains(&auto.level().number()),
            "{:?}",
            auto.drawn()
        );
        // As late with less for the device to do than for the host, or little, it would not
        // help.
        for work in [10.0, 7.8] {
            let mut auto = Automatic::new();
            let other = |_: Drawn| FrameTimes {
                interval: 18.0 * MS,
                work: work * MS,
                device: Some(8.0 * MS),
                done_within: None,
            };
            assert_eq!(run(&mut auto, 25.0, other), []);
        }
    }

    #[test]
    fn scripts_that_hold_frames_up_do_not_lower_the_level() {
        let mut auto = Automatic::new();
        let busy = FrameTimes {
            interval: 40.0 * MS,
            work: 38.0 * MS,
            device: Some(20.0 * MS),
            done_within: None,
        };
        assert_eq!(run(&mut auto, 60.0, |_| busy), []);
        let untold = FrameTimes {
            device: None,
            ..busy
        };
        assert_eq!(run(&mut auto, 60.0, |_| untold), []);
    }

    /// Frames of a device held in the hand that does not tell its time, but for within how long
    /// it was `done`, if that is known, in milliseconds.
    fn held(interval: f64, work: f64, done: Option<f64>) -> FrameTimes {
        FrameTimes {
            interval: interval * MS,
            work: work * MS,
            device: None,
            done_within: done.map(|done| done * MS),
        }
    }

    #[test]
    fn a_device_in_the_hand_starts_low_and_goes_up_with_clear_room_alone() {
        let mut auto = Automatic::in_hand();
        assert_eq!(told(auto.drawn()), (2, 60));
        assert_eq!(auto.detail().shadow_size, 1024);
        assert_eq!(Automatic::new().detail().shadow_size, 2048);
        // Room to spare, as far as is known.
        run(&mut auto, 120.0, |_| held(16.7, 4.0, Some(6.0)));
        assert_eq!(told(auto.drawn()), (10, 100));
        // Frames in time are not enough, whether the device is nearly late or the host is.
        for frame in [
            held(16.7, 4.0, Some(13.0)),
            held(16.7, 13.0, Some(9.5)),
            held(16.7, 13.0, None),
        ] {
            let mut auto = Automatic::in_hand();
            assert_eq!(run(&mut auto, 600.0, |_| frame), [], "{frame:?}");
        }
        // Where nothing is known of the device it is tried, slowly.
        let mut auto = Automatic::in_hand();
        assert_eq!(run(&mut auto, 25.0, |_| held(16.7, 4.0, None)), []);
        assert_eq!(run(&mut auto, 10.0, |_| held(16.7, 4.0, None)), [(3, 60)]);
    }

    #[test]
    fn a_device_in_the_hand_comes_down_at_once_though_the_host_is_late_too() {
        for done in [None, Some(60.0)] {
            // At four frames a second and at twenty.
            for (interval, work) in [(250.0, 100.0), (50.0, 45.0)] {
                let mut auto = Automatic::in_hand();
                let steps = run(&mut auto, 6.0, |_| held(interval, work, done));
                assert_eq!(steps.last(), Some(&(1, 40)), "{done:?} {steps:?}");
            }
        }
        // It is spared nothing where it is known to be done long before the host.
        let mut auto = Automatic::in_hand();
        assert_eq!(run(&mut auto, 60.0, |_| held(40.0, 38.0, Some(5.0))), []);
    }

    #[test]
    fn a_device_in_the_hand_settles_below_what_it_is_too_slow_for() {
        let cost = |drawn: Drawn| {
            let late = drawn.level.number() > 4;
            held(if late { 33.3 } else { 16.7 }, 5.0, Some(8.0))
        };
        let mut auto = Automatic::in_hand();
        run(&mut auto, 60.0, |drawn| FrameTimes {
            done_within: Some(if drawn.level.number() > 4 {
                0.030
            } else {
                0.008
            }),
            ..cost(drawn)
        });
        assert_eq!(auto.level(), Level(4));
        // One the player chose is drawn as it is, but for what no level sets there; picked
        // again, it starts low.
        auto.choose(Quality::Fixed(Level::HIGHEST));
        assert_eq!(auto.detail(), Detail::FULL.in_hand());
        auto.choose(Quality::Automatic);
        assert_eq!(told(auto.drawn()), (2, 60));
    }

    #[test]
    fn a_device_in_the_hand_is_not_given_every_picture_of_a_fast_display() {
        let hand = Automatic::in_hand();
        assert!(hand.too_soon(1.0 / 120.0));
        assert!(!hand.too_soon(1.0 / 90.0));
        assert!(!hand.too_soon(1.0 / 60.0));
        assert!(!Automatic::new().too_soon(1.0 / 240.0));
        assert_eq!(hand.shortest(), Some(1.0 / 60.0));
        assert_eq!(Automatic::new().shortest(), None);
    }

    /// A phone whose display shows 60 a second, or more, whose host takes `work` milliseconds
    /// and whose device takes what `device` says.
    fn phone(
        work: f64,
        display: f64,
        device: impl Fn(Drawn) -> f64,
    ) -> impl Fn(Drawn) -> FrameTimes {
        move |drawn| {
            let device = device(drawn) / MS;
            let shown = (work.max(device) * display / 1000.0 - 0.02).ceil().max(1.0);
            FrameTimes {
                device: Some(device * MS),
                ..held(shown.max(display / 60.0) * 1000.0 / display, work, None)
            }
        }
    }

    #[test]
    fn a_phone_too_slow_for_60_draws_an_even_30_with_more_detail() {
        // The host alone is too slow for 60, or the device is, at the least it starts with.
        let shapes = |drawn| device(drawn, 10.0, 2.2);
        let pixels = |drawn| device(drawn, 34.0, 3.2);
        let mut hosts = Automatic::in_hand();
        run(&mut hosts, 90.0, phone(21.0, 60.0, shapes));
        let mut devices = Automatic::in_hand();
        run(&mut devices, 90.0, phone(9.0, 60.0, pixels));
        for auto in [&hosts, &devices] {
            assert!(auto.is_even() && auto.level() > IN_HAND.level, "{auto:?}");
        }
        // So is one that slows its clocks once it has time to spare, which seems busy whatever it
        // draws, and it is given back what it was spared before.
        let slowed = |drawn: Drawn| (shapes(drawn) * 1.3).max(24.0 * MS);
        let mut hosts = Automatic::in_hand();
        let first = run(&mut hosts, 15.0, phone(21.0, 60.0, slowed));
        assert!(
            hosts.is_even() && first.iter().all(|&(level, _)| level >= 2),
            "{first:?}"
        );
        run(&mut hosts, 75.0, phone(21.0, 60.0, slowed));
        assert!(hosts.level() >= Level(5), "{hosts:?}");
        // It stays so.
        run(&mut hosts, 900.0, phone(21.0, 60.0, shapes));
        assert!(hosts.is_even());
        // One that can draw 60 does, with less detail where it must be.
        let mut quick = Automatic::in_hand();
        run(&mut quick, 90.0, phone(9.0, 60.0, shapes));
        assert!(!quick.is_even());
        // Nor is a machine that is not in the hand ever held to 30.
        let mut other = Automatic::new();
        run(&mut other, 90.0, phone(21.0, 60.0, shapes));
        assert!(!other.is_even());
    }

    #[test]
    fn a_level_the_player_chose_is_drawn_at_an_even_30_until_it_leaves_room_for_60() {
        let mut auto = Automatic::in_hand();
        auto.choose(Quality::Fixed(Level(7)));
        let steady = |work| phone(work, 60.0, |_| 10.0 * MS);
        run(&mut auto, 5.0, steady(20.0));
        assert!(auto.is_even());
        // Every other turn of the display is left out, however fast it is.
        for display in [60.0, 90.0, 120.0] {
            auto.set_display(1.0 / display);
            let turns = 1..(display as u32);
            let first = turns
                .map(|n| f64::from(n) / display)
                .find(|&t| !auto.too_soon(t));
            assert!((first.unwrap() - EVEN).abs() < 1e-9, "{display}: {first:?}");
        }
        auto.set_display(BUDGET);
        run(&mut auto, 20.0, steady(9.0));
        assert!(auto.is_even(), "too soon to tell");
        run(&mut auto, 25.0, steady(9.0));
        assert!(!auto.is_even());
        // Found too many again, 60 wait longer to be tried.
        run(&mut auto, 5.0, steady(20.0));
        run(&mut auto, 100.0, steady(9.0));
        assert!(auto.is_even());
        assert_eq!(auto.level(), Level(7));
    }

    /// Numbers that look random and are the same at every run, from 0 to 1.
    struct Noise(u64);

    impl Noise {
        fn next(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
            (self.0 >> 33) as f64 / (1u64 << 31) as f64
        }
    }

    /// A machine under a steady load, its times in milliseconds.
    #[derive(Clone, Copy, Debug)]
    struct Machine {
        /// What the host works a frame, and by how much more or less at most.
        work: f64,
        noise: f64,
        /// What the device spends on all the pixels, and on each level's shapes.
        pixels: f64,
        shapes: f64,
        /// The least the device spends, whatever it draws: one that slows its clock.
        least: f64,
        /// How often the display shows a picture.
        display: f64,
        /// Whether the device tells what it took, or only when it was done.
        tells: bool,
        done: bool,
    }

    const MACHINE: Machine = Machine {
        work: 5.0,
        noise: 0.1,
        pixels: 6.0,
        shapes: 0.4,
        least: 0.0,
        display: 1000.0 / 60.0,
        tells: true,
        done: false,
    };

    impl Machine {
        fn frame(&self, drawn: Drawn, noise: &mut Noise) -> FrameTimes {
            let mut about = |time: f64| time * (1.0 + self.noise * (2.0 * noise.next() - 1.0));
            let work = about(self.work);
            let device = about((device(drawn, self.pixels, self.shapes) / MS).max(self.least));
            // Now and then something else holds the machine up.
            let stall = if noise.next() < 0.01 { 30.0 } else { 0.0 };
            // The two overlap, but not wholly, and a picture waits for the display.
            let took = work.max(device).max(0.75 * (work + device)) + stall;
            let shown = (took / self.display - 0.02).ceil().max(1.0) * self.display;
            FrameTimes {
                interval: shown * MS,
                work: work * MS,
                device: self.tells.then_some(device * MS),
                done_within: self.done.then_some((device + 2.0) * MS),
            }
        }
    }

    fn machines() -> Vec<Machine> {
        let base = [
            MACHINE,
            // One at the edge of its pixels.
            Machine {
                pixels: 15.5,
                shapes: 0.0,
                ..MACHINE
            },
            // One at the edge of two levels.
            Machine {
                pixels: 3.0,
                shapes: 1.9,
                ..MACHINE
            },
            // One with a slow host.
            Machine {
                work: 15.5,
                pixels: 8.0,
                shapes: 0.5,
                ..MACHINE
            },
            // One whose host is far too slow.
            Machine {
                work: 30.0,
                pixels: 8.0,
                shapes: 0.5,
                ..MACHINE
            },
            // One that slows its clock.
            Machine {
                work: 11.0,
                pixels: 12.0,
                shapes: 0.6,
                least: 10.0,
                ..MACHINE
            },
            Machine {
                //x
                pixels: 30.0,
                shapes: 3.0,
                ..MACHINE
            },
        ];
        let mut all = Vec::new();
        for machine in base {
            for noise in [0.05, 0.3] {
                for display in [30.0, 60.0, 75.0, 120.0, 144.0] {
                    for (tells, done) in [(true, false), (false, true), (false, false)] {
                        all.push(Machine {
                            noise,
                            display: 1000.0 / display,
                            tells,
                            done,
                            ..machine
                        });
                    }
                }
            }
        }
        all
    }

    #[test]
    fn under_a_steady_load_a_change_is_seldom_seen() {
        let tried = machines().into_iter().flat_map(|machine| {
            let starts = [Automatic::new(), Automatic::in_hand()];
            starts.map(|auto| (machine, auto))
        });
        // The most changes and the most to less of any, in the first minute, in the five after it
        // and in five more: of the machines whose device is known of and of the others.
        let mut most = [[[0; 2]; 3]; 2];
        for (machine, mut auto) in tried {
            auto.set_display(machine.display * MS);
            let mut noise = Noise(7);
            for (part, seconds) in [60.0, 300.0, 300.0].into_iter().enumerate() {
                let mut before = told(auto.drawn());
                let steps = run(&mut auto, seconds, |drawn| machine.frame(drawn, &mut noise));
                let less = steps
                    .iter()
                    .filter(|step| **step < std::mem::replace(&mut before, **step));
                let of = &mut most[usize::from(!machine.tells && !machine.done)][part];
                *of = [of[0].max(steps.len()), of[1].max(less.count())];
            }
        }
        // One in the hand that is held to 30 goes from the least to all there is,
        // whenever that comes.
        let bounds = [[[14, 9], [11, 3], [6, 3]], [[10, 8], [11, 5], [4, 4]]];
        for (most, bound) in most.iter().flatten().zip(bounds.iter().flatten()) {
            assert!(
                most[0] <= bound[0] && most[1] <= bound[1],
                "{most:?} {bound:?}"
            );
        }
    }
}
