//! What a player's own device makes of the game, in words to show over it: for a device with no
//! console to read, such as a phone.

use placewright_render::{Automatic, Quality, Renderer};

/// Counts the pictures shown, and how long the host worked for each, since they were last told.
#[derive(Clone, Debug)]
pub struct Tally {
    /// When it was last told, in seconds, once it has been.
    since: Option<f64>,
    pictures: u32,
    turns: u32,
    /// When the display last asked, and the three shortest times between two askings.
    asked: Option<f64>,
    shortest: [f64; 3],
    work: f64,
    most: f64,
}

/// The longest a display is taken to show a picture for, in seconds.
const SLOWEST: f64 = 1.0 / 30.0;

impl Default for Tally {
    fn default() -> Self {
        Tally {
            since: None,
            pictures: 0,
            turns: 0,
            asked: None,
            shortest: [f64::INFINITY; 3],
            work: 0.0,
            most: 0.0,
        }
    }
}

impl Tally {
    /// The display asked for a picture at `now`, in seconds, whether or not it gets one.
    pub fn turn(&mut self, now: f64) {
        self.turns += 1;
        let Some(asked) = self.asked.replace(now) else {
            return;
        };
        let longest = &mut self.shortest[2];
        *longest = longest.min((now - asked).max(0.0));
        self.shortest.sort_by(f64::total_cmp);
    }

    /// How long the display shows each picture, in seconds, for a host that is not told: as
    /// often as it ever asked for one, but for a time or two. One that saves power may show 30
    /// a second, which is not the game's doing.
    pub fn display(&self) -> f64 {
        self.shortest[2].min(SLOWEST)
    }

    /// A picture was shown, for which the host worked `work` seconds.
    pub fn picture(&mut self, work: f64) {
        self.pictures += 1;
        self.work += work;
        self.most = self.most.max(work);
    }

    /// How it has gone up to `now`, a line for each thing: pictures a second and of how many
    /// the display asked for, the host's work for one in the middle and at the most, the
    /// device's time, and how much is drawn at which size. Counts anew from then on.
    pub fn tell(
        &mut self,
        now: f64,
        automatic: &Automatic,
        renderer: &mut dyn Renderer,
        [width, height]: [u32; 2],
    ) -> String {
        let new = Tally {
            since: Some(now),
            asked: self.asked,
            shortest: self.shortest,
            ..Tally::default()
        };
        let was = std::mem::replace(self, new);
        let passed = was.since.map_or(0.0, |since| now - since);
        let a_second = |count: u32| match passed > 0.0 {
            true => f64::from(count) / passed,
            false => 0.0,
        };
        let device = match (renderer.device_time(), renderer.done_within()) {
            (Some(took), _) => format!("{:.1} ms", took * 1000.0),
            (None, Some(within)) => format!("at most {:.1} ms", within * 1000.0),
            (None, None) => "not told".to_owned(),
        };
        let mut passes = String::new();
        for (at, (name, took)) in renderer.passes_took().into_iter().enumerate() {
            // Two to a line, so that it leaves some of a phone's screen to see.
            passes += if at % 2 == 0 { "\n" } else { ", " };
            passes += &format!("{name} {:.1}", took * 1000.0);
        }
        let drawn = automatic.drawn();
        let side = |side: u32| (side as f32 * drawn.resolution).round();
        format!(
            "{:.0} fps (display {:.0})\nCPU {:.1} ms, most {:.1}\nGPU {device}{passes}\nquality {}{}{}\n{}x{} of {width}x{height}",
            a_second(was.pictures),
            a_second(was.turns),
            1000.0 * was.work / f64::from(was.pictures.max(1)),
            1000.0 * was.most,
            drawn.level.number(),
            match automatic.chosen() {
                Quality::Automatic => ", automatic",
                Quality::Fixed(_) => "",
            },
            if automatic.is_even() { ", paced for 30" } else { "" },
            side(width),
            side(height),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use placewright_render::{Frame, Image, Presented, RenderError};

    struct Untold;

    impl Renderer for Untold {
        fn resize(&mut self, _: u32, _: u32) {}
        fn set_image(&mut self, _: &str, _: &Image) {}
        fn render(&mut self, _: &Frame) -> Presented {
            Presented::Yes
        }
        fn capture(&mut self, _: &Frame) -> Result<Image, RenderError> {
            Err(RenderError::Graphics("it draws nothing".to_owned()))
        }
        fn description(&self) -> String {
            String::new()
        }
        fn done_within(&mut self) -> Option<f64> {
            Some(0.0084)
        }
        fn passes_took(&mut self) -> Vec<(&'static str, f64)> {
            vec![("shadow 1", 0.002), ("world", 0.005), ("gui", 0.0014)]
        }
    }

    #[test]
    fn it_tells_of_the_time_since_it_last_told() {
        let mut tally = Tally::default();
        let automatic = Automatic::in_hand();
        tally.tell(10.0, &automatic, &mut Untold, [1830, 824]);
        for turn in 0..120 {
            tally.turn(10.0 + f64::from(turn) / 60.0);
            if turn % 4 == 0 {
                tally.picture(if turn == 0 { 0.040 } else { 0.010 });
            }
        }
        assert_eq!(
            tally.tell(12.0, &automatic, &mut Untold, [1830, 824]),
            "15 fps (display 60)\nCPU 11.0 ms, most 40.0\nGPU at most 8.4 ms\n\
             shadow 1 2.0, world 5.0\ngui 1.4\n\
             quality 2, automatic\n1098x494 of 1830x824"
        );
    }

    #[test]
    fn a_display_is_as_fast_as_it_ever_asked_though_the_game_is_slow() {
        let mut tally = Tally::default();
        assert_eq!(tally.display(), 1.0 / 30.0);
        let mut now = 0.0;
        for gap in [2, 1, 3, 1, 2, 1, 4, 4, 4] {
            tally.turn(now);
            now += f64::from(gap) / 60.0;
        }
        assert!((tally.display() - 1.0 / 60.0).abs() < 1e-9);
        // One late asking after another comes early.
        let mut slow = Tally::default();
        for now in [0.0, 0.033, 0.066, 0.075, 0.1, 0.133, 0.166] {
            slow.turn(now);
        }
        assert!(slow.display() > 0.03);
    }
}
