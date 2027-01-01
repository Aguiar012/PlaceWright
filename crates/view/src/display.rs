//! The display's scale: how many of its pixels a pixel of the game's is.

use placewright_script::Runtime;

/// How many of the picture's pixels one of the game's is, across and down. The game
/// counts in pixels of its own, as on Roblox, where a display set to show things larger
/// shows an interface larger too: `ViewportSize`, the pointer, fingers and every GUI are
/// in them. The picture is in the display's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Display {
    scale: f32,
    /// How far the picture goes on, left, above, right and below, beyond what is safe to put
    /// an interface in, in its own pixels. The game counts from the corner of that.
    beyond: [f32; 4],
}

/// The most of the picture's pixels one of the game's is on a device held in the hand, where
/// displays have three and more. The interface is drawn at the picture's full size whatever
/// the quality, so this is what holds down its cost.
const IN_HAND_MOST: f32 = 2.0;

impl Default for Display {
    fn default() -> Self {
        Display {
            scale: 1.0,
            beyond: [0.0; 4],
        }
    }
}

impl Display {
    /// One of this scale, kept to what a display can have.
    pub fn new(scale: f64) -> Display {
        let scale = if scale.is_finite() { scale } else { 1.0 };
        Display {
            scale: scale.clamp(0.5, 8.0) as f32,
            ..Display::default()
        }
    }

    /// The same with this much of the picture, left, above, right and below, beside a camera
    /// in the screen.
    pub fn with_beyond(self, beyond: [f32; 4]) -> Display {
        Display { beyond, ..self }
    }

    /// One of a device held in the hand, of this scale. Its pixels are smaller than is seen from
    /// where it is held, so the picture has fewer: no more than [`IN_HAND_MOST`] to one of
    /// the game's, and whoever shows it stretches it.
    pub fn in_hand(scale: f64) -> Display {
        let whole = Display::new(scale);
        Display {
            scale: whole.scale.min(IN_HAND_MOST),
            ..whole
        }
    }

    pub fn scale(self) -> f32 {
        self.scale
    }

    /// The corner the game counts from, in the picture's pixels.
    pub fn corner(self) -> [f32; 2] {
        [self.beyond[0], self.beyond[1]]
    }

    /// A place in the picture in the game's pixels.
    pub fn to_game(self, at: [f32; 2]) -> [f32; 2] {
        let corner = self.corner();
        [0, 1].map(|axis| (at[axis] - corner[axis]) / self.scale)
    }

    /// A place of the game's in the picture's pixels.
    pub fn to_picture(self, at: [f32; 2]) -> [f32; 2] {
        let corner = self.corner();
        [0, 1].map(|axis| at[axis] * self.scale + corner[axis])
    }

    /// The size of a picture in the game's pixels, less what is beyond what is safe: whole
    /// ones, that cover it.
    pub fn viewport(self, [width, height]: [u32; 2]) -> [f32; 2] {
        let [left, top, right, bottom] = self.beyond;
        let safe = [width as f32 - left - right, height as f32 - top - bottom];
        // What rounding alone adds is not a pixel more.
        safe.map(|n| (n / self.scale - 1e-3).ceil().max(1.0))
    }

    /// Tells a game the size of the picture it is drawn into, and this scale.
    pub fn tell(self, runtime: &Runtime, size: [u32; 2]) {
        runtime.set_display_scale(self.scale);
        runtime.set_beyond(self.beyond.map(|n| n / self.scale));
        runtime.set_viewport_size(self.viewport(size));
    }
}

#[cfg(test)]
mod tests {
    use super::Display;

    #[test]
    fn the_viewport_is_in_whole_pixels_that_cover_the_picture() {
        assert_eq!(Display::default().viewport([1280, 720]), [1280.0, 720.0]);
        let large = Display::new(1.75);
        assert_eq!(large.viewport([2560, 1600]), [1463.0, 915.0]);
        assert_eq!(large.viewport([2240, 1260]), [1280.0, 720.0]);
        assert_eq!(large.to_game([175.0, 350.0]), [100.0, 200.0]);
        assert_eq!(large.to_picture([100.0, 200.0]), [175.0, 350.0]);
        assert_eq!(Display::new(f64::NAN), Display::default());
    }

    #[test]
    fn beside_a_camera_in_the_screen_the_game_has_no_pixels() {
        let notched = Display::new(2.0).with_beyond([80.0, 0.0, 0.0, 20.0]);
        assert_eq!(notched.viewport([1600, 820]), [760.0, 400.0]);
        assert_eq!(notched.to_game([80.0, 0.0]), [0.0, 0.0]);
        assert_eq!(notched.to_game([0.0, 40.0]), [-40.0, 20.0]);
        assert_eq!(notched.to_picture([10.0, 10.0]), [100.0, 20.0]);
    }

    #[test]
    fn in_the_hand_the_picture_has_fewer_pixels_than_the_display() {
        assert_eq!(Display::in_hand(2.625), Display::new(2.0));
        assert_eq!(Display::in_hand(1.5), Display::new(1.5));
        // The game's own pixels are as many as ever.
        assert_eq!(
            Display::in_hand(2.625).viewport([1830, 824]),
            [915.0, 412.0]
        );
    }
}
