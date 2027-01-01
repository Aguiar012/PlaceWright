//! When the system's own menu for editing text is up, on a device held in the hand: a finger
//! that stays on a box that is typed in asks for it, as anywhere on such a device. The keys of
//! a computer do the same there, so it has none.

use placewright_gui::Typed;

/// How long a finger stays to ask for it, in seconds, and how far it may stray meanwhile, in
/// the game's pixels. They are what makes a [long press](placewright_gui) of the interface's.
const STAYS: f64 = 0.5;
const STRAYS: f32 = 10.0;

/// What the player asked for there, or in the menu of their keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub enum Asked {
    SelectAll,
    Cut,
    Copy,
    Paste,
    /// The menu to be gone, which it is.
    Gone,
}

/// The box that is typed in, as the menu is for it.
#[derive(Clone, Debug, PartialEq)]
pub struct About {
    pub typed: Typed,
    /// The corners of the caret in the window, in its pixels.
    pub caret: [f32; 4],
    pub editable: bool,
    /// Whether what is selected may not be copied.
    pub hidden: bool,
}

/// What the system is to do with the menu.
#[derive(Debug, PartialEq)]
pub enum Order<'a> {
    Show(&'a About),
    Hide,
}

struct Finger {
    id: u64,
    at: [f32; 2],
    since: f64,
    strayed: bool,
    /// Whether it was taken for one that stays.
    stayed: bool,
}

#[derive(Default)]
pub struct EditMenu {
    finger: Option<Finger>,
    /// The text it was asked for over, while it is wanted.
    wanted: Option<Option<String>>,
    shown: Option<About>,
}

impl EditMenu {
    /// A finger came down at a place in the game's pixels. The menu of before is of no more
    /// use.
    pub fn touched(&mut self, id: u64, at: [f32; 2], now: f64) {
        self.wanted = None;
        if self.finger.is_none() {
            self.finger = Some(Finger {
                id,
                at,
                since: now,
                strayed: false,
                stayed: false,
            });
        }
    }

    pub fn moved(&mut self, id: u64, to: [f32; 2]) {
        if let Some(finger) = self.finger.as_mut().filter(|finger| finger.id == id) {
            let strays = [0, 1].map(|axis| to[axis] - finger.at[axis]);
            finger.strayed |= strays[0].hypot(strays[1]) > STRAYS;
        }
    }

    pub fn lifted(&mut self, id: u64) {
        self.finger = self.finger.take().filter(|finger| finger.id != id);
    }

    /// Where a finger has stayed long enough to ask for the menu. It says so once.
    pub fn take_stayed(&mut self, now: f64) -> Option<[f32; 2]> {
        let finger = self.finger.as_mut()?;
        let stays = !finger.strayed && !finger.stayed && now >= finger.since + STAYS;
        finger.stayed |= stays;
        stays.then_some(finger.at)
    }

    /// Has it up from now on, until the player does something else.
    pub fn open(&mut self) {
        self.wanted = Some(None);
    }

    pub fn close(&mut self) {
        self.wanted = None;
    }

    /// The system has put it away itself.
    pub fn gone(&mut self) {
        self.wanted = None;
        self.shown = None;
    }

    /// After a frame: what the menu is to do for the box that is typed in `now`. It goes with
    /// the text it was for, and out of the way of a finger that selects more.
    pub fn follow(&mut self, now: Option<About>) -> Option<Order<'_>> {
        match (&now, &mut self.wanted) {
            (None, _) => self.wanted = None,
            (Some(now), Some(over)) => {
                let over = over.get_or_insert_with(|| now.typed.text.clone());
                if *over != now.typed.text {
                    self.wanted = None;
                }
            }
            _ => {}
        }
        let selects = self.finger.as_ref().is_some_and(|finger| finger.strayed);
        let now = now.filter(|_| self.wanted.is_some() && !selects);
        if now == self.shown {
            return None;
        }
        self.shown = now;
        Some(self.shown.as_ref().map_or(Order::Hide, Order::Show))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn about(text: &str, caret: usize) -> About {
        About {
            typed: Typed {
                text: text.to_owned(),
                caret,
                ..Typed::default()
            },
            caret: [10.0, 10.0, 12.0, 30.0],
            editable: true,
            hidden: false,
        }
    }

    #[test]
    fn a_finger_that_stays_asks_for_it_once() {
        let mut menu = EditMenu::default();
        menu.touched(1, [50.0, 50.0], 1.0);
        menu.moved(1, [55.0, 52.0]);
        assert_eq!(menu.take_stayed(1.4), None);
        assert_eq!(menu.take_stayed(1.5), Some([50.0, 50.0]));
        assert_eq!(menu.take_stayed(1.6), None);
        menu.lifted(1);
        menu.touched(2, [50.0, 50.0], 2.0);
        menu.moved(2, [70.0, 50.0]);
        assert_eq!(menu.take_stayed(9.0), None);
        menu.lifted(2);
        menu.touched(3, [50.0, 50.0], 10.0);
        menu.lifted(3);
        assert_eq!(menu.take_stayed(20.0), None);
    }

    #[test]
    fn it_follows_the_caret_and_goes_with_the_text_or_the_box() {
        let mut menu = EditMenu::default();
        let (here, there) = (about("some text", 4), about("some text", 9));
        assert_eq!(menu.follow(Some(here.clone())), None);
        menu.open();
        assert_eq!(menu.follow(Some(here.clone())), Some(Order::Show(&here)));
        assert_eq!(menu.follow(Some(here.clone())), None);
        assert_eq!(menu.follow(Some(there.clone())), Some(Order::Show(&there)));
        assert_eq!(menu.follow(Some(about("some", 4))), Some(Order::Hide));
        assert_eq!(menu.follow(Some(about("some", 4))), None);
        menu.open();
        menu.follow(Some(here.clone()));
        assert_eq!(menu.follow(None), Some(Order::Hide));
        menu.open();
        menu.follow(Some(here.clone()));
        menu.touched(1, [0.0, 0.0], 0.0);
        assert_eq!(menu.follow(Some(here)), Some(Order::Hide));
    }

    #[test]
    fn it_is_out_of_the_way_while_a_finger_selects() {
        let mut menu = EditMenu::default();
        let here = about("some text", 4);
        menu.touched(1, [0.0, 0.0], 0.0);
        menu.open();
        assert!(menu.follow(Some(here.clone())).is_some());
        menu.moved(1, [40.0, 0.0]);
        assert_eq!(menu.follow(Some(here.clone())), Some(Order::Hide));
        menu.lifted(1);
        assert_eq!(menu.follow(Some(here.clone())), Some(Order::Show(&here)));
        menu.gone();
        assert_eq!(menu.follow(Some(here)), None);
    }
}
