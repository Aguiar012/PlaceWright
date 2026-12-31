//! How much detail the picture is drawn with: ten levels, one of which is
//! [picked](crate::frame::automatic) unless the player fixes one.
//!
//! A level is only a name for a [`Detail`], the numbers the renderer and the scene are
//! given; neither knows of levels.

/// How much detail is drawn, as the numbers that set it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detail {
    /// How wide and high the picture is drawn, as a share of what it is shown at.
    pub resolution: f32,
    /// How far from the eye each of the sun's shadow maps reaches, in studs. Past the
    /// last there are no shadows.
    pub shadow_reach: [f32; 3],
    /// How many texels wide and high each of those maps is.
    pub shadow_size: u32,
    /// Whether a point near a shadow's edge is looked up with all 48 taps, or only the
    /// nine that find the edge, which leaves its fade in steps.
    pub shadow_edges: bool,
    /// Between which distances, in studs, the ground's relief and roughness maps fade
    /// out. They are not read past the second.
    pub relief: [f32; 2],
    /// How many frames each of the sun's shadow maps may go undrawn while only things that
    /// move in it have changed, the nearest first. What moves far off then has a shadow a
    /// few frames late.
    pub shadow_waits: [u32; 3],
    /// Within how many studs every blade of grass is drawn; past it the share drawn
    /// falls as the distance grows.
    pub grass_full: f32,
    /// How far off the farthest blades are drawn, in studs, or 0 for none.
    pub grass_reach: f32,
    /// How many steps a ray the water mirrors takes through the picture. With 0 the
    /// water mirrors the sky alone, and what is under it is seen unbent.
    pub mirror_steps: u32,
    /// Whether water has waves, a mirror and the sun's glints, or is a flat colour.
    pub waves: bool,
    /// How far off terrain is meshed from voxels twice, four times and eight times as
    /// wide, in studs.
    pub coarse_terrain: [f32; 3],
    /// How many pixels the surface of a mesh drawn with fewer triangles may be from where
    /// all of them would have it. With more than one, wheels are no longer round, and rock
    /// up and down as they turn.
    pub mesh_strays: f32,
    /// How many pixels across the smallest mesh is that is drawn.
    pub mesh_least: f32,
    /// The most particles that live at once.
    pub particles: usize,
    /// What share of the particles an emitter asks for are given off by its `Rate`.
    pub particle_rate: f32,
    /// How far off effects are drawn, in studs.
    pub effects_reach: f32,
    /// How many of the lights in the world light the picture, the nearest first.
    pub lights: usize,
    /// How many shadow maps they have: a point takes six, any other light one.
    pub light_shadows: usize,
    /// Whether bloom, depth of field and the sun's rays are drawn.
    pub post: bool,
    /// How many steps a ray takes through the clouds.
    pub cloud_steps: u32,
}

impl Detail {
    /// All there is: the highest level's.
    pub const FULL: Detail = Detail {
        resolution: 1.0,
        shadow_reach: [28.0, 120.0, 520.0],
        shadow_size: 2048,
        shadow_edges: true,
        relief: [30.0, 110.0],
        shadow_waits: [0; 3],
        grass_full: 26.0,
        grass_reach: 360.0,
        mirror_steps: 20,
        waves: true,
        coarse_terrain: [384.0, 768.0, 1536.0],
        mesh_strays: 0.5,
        mesh_least: 1.0,
        particles: 60_000,
        particle_rate: 1.0,
        effects_reach: 1000.0,
        lights: 64,
        light_shadows: 24,
        post: true,
        cloud_steps: 12,
    };

    /// The same on a device held in the hand, whose graphics take more to fill a shadow map
    /// than to draw what is in it, and whose shadows are seen small.
    pub fn in_hand(self) -> Detail {
        Detail {
            shadow_size: IN_HAND_SHADOWS.min(self.shadow_size),
            shadow_waits: IN_HAND_WAITS,
            ..self
        }
    }
}

/// How many texels wide and high the sun's shadow maps are on a device held in the hand.
const IN_HAND_SHADOWS: u32 = 1024;

/// How many frames each of them may wait there: the second is drawn every other frame and the
/// third every fourth.
const IN_HAND_WAITS: [u32; 3] = [0, 1, 3];

impl Default for Detail {
    fn default() -> Self {
        Detail::FULL
    }
}

/// A quality level, from 1, the fastest, to 10, all there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Level(pub(super) u8);

impl Level {
    pub const LOWEST: Level = Level(1);
    pub const HIGHEST: Level = Level(10);

    /// The level of a number, if there is one.
    pub fn new(number: u8) -> Option<Level> {
        (Level::LOWEST.0..=Level::HIGHEST.0)
            .contains(&number)
            .then_some(Level(number))
    }

    pub fn number(self) -> u8 {
        self.0
    }

    /// The least share of the window's width and height the picture is drawn at before a
    /// lower level is picked.
    pub(super) fn least_resolution(self) -> f32 {
        match self.0 {
            1 => 0.5,
            2 => 0.6,
            _ => 0.7,
        }
    }

    /// The same on a device held in the hand, whose pixels are small.
    pub(super) fn least_resolution_in_hand(self) -> f32 {
        match self.0 {
            1 => 0.4,
            2 => 0.5,
            _ => 0.6,
        }
    }

    /// This many levels lower, or the lowest.
    pub(super) fn lower(self, by: u8) -> Level {
        Level(self.0.saturating_sub(by).max(Level::LOWEST.0))
    }

    /// This many levels higher, or the highest.
    pub(super) fn higher(self, by: u8) -> Level {
        Level((self.0 + by).min(Level::HIGHEST.0))
    }

    /// The detail drawn at this level. Each step down draws faster, and what is lost
    /// first is what shows least: far shapes, far grass and far shadows go before
    /// anything near, and the picture is drawn at its full size down to level 6.
    pub fn detail(self) -> Detail {
        let coarse = |from: f32| [from, from * 2.0, from * 4.0];
        match self.0 {
            1 => Detail {
                mesh_strays: 1.0,
                mesh_least: 12.0,
                resolution: 0.5,
                shadow_reach: [20.0, 45.0, 80.0],
                shadow_size: Detail::FULL.shadow_size,
                shadow_edges: false,
                relief: [0.0, 0.0],
                shadow_waits: [0; 3],
                grass_full: 7.0,
                grass_reach: 0.0,
                mirror_steps: 0,
                waves: false,
                coarse_terrain: coarse(128.0),
                particles: 6_000,
                particle_rate: 0.3,
                effects_reach: 150.0,
                lights: 8,
                light_shadows: 0,
                post: false,
                cloud_steps: 3,
            },
            2 => Detail {
                mesh_least: 9.0,
                resolution: 0.6,
                particles: 8_000,
                particle_rate: 0.4,
                effects_reach: 200.0,
                shadow_reach: [20.0, 50.0, 100.0],
                grass_reach: 60.0,
                waves: true,
                ..Level(1).detail()
            },
            3 => Detail {
                mesh_least: 7.0,
                resolution: 0.7,
                particles: 12_000,
                particle_rate: 0.5,
                effects_reach: 260.0,
                lights: 16,
                light_shadows: 1,
                shadow_reach: [24.0, 60.0, 120.0],
                grass_full: 9.0,
                grass_reach: 80.0,
                ..Level(2).detail()
            },
            4 => Detail {
                mesh_least: 5.0,
                resolution: 0.8,
                post: true,
                cloud_steps: 5,
                particles: 16_000,
                particle_rate: 0.6,
                effects_reach: 320.0,
                shadow_reach: [24.0, 70.0, 150.0],
                relief: [15.0, 40.0],
                grass_full: 11.0,
                grass_reach: 100.0,
                ..Level(3).detail()
            },
            5 => Detail {
                mesh_least: 4.0,
                resolution: 0.9,
                particles: 24_000,
                particle_rate: 0.7,
                effects_reach: 400.0,
                lights: 24,
                light_shadows: 6,
                shadow_reach: [24.0, 80.0, 180.0],
                relief: [20.0, 60.0],
                grass_full: 14.0,
                grass_reach: 120.0,
                mirror_steps: 8,
                ..Level(4).detail()
            },
            6 => Detail {
                mesh_strays: 1.0,
                mesh_least: 3.0,
                resolution: 1.0,
                shadow_reach: [26.0, 90.0, 210.0],
                shadow_size: Detail::FULL.shadow_size,
                shadow_edges: false,
                relief: [20.0, 80.0],
                shadow_waits: [0; 3],
                grass_full: 18.0,
                grass_reach: 150.0,
                mirror_steps: 12,
                waves: true,
                coarse_terrain: coarse(160.0),
                particles: 30_000,
                particle_rate: 0.8,
                effects_reach: 500.0,
                lights: 32,
                light_shadows: 12,
                post: true,
                cloud_steps: 8,
            },
            7 => Detail {
                mesh_least: 2.5,
                shadow_reach: [28.0, 110.0, 260.0],
                shadow_edges: true,
                relief: Detail::FULL.relief,
                grass_full: 22.0,
                grass_reach: 190.0,
                mirror_steps: 16,
                coarse_terrain: coarse(192.0),
                ..Level(6).detail()
            },
            8 => Detail {
                mesh_strays: 0.75,
                mesh_least: 2.0,
                shadow_reach: [28.0, 120.0, 330.0],
                grass_reach: 240.0,
                coarse_terrain: coarse(224.0),
                ..Detail::FULL
            },
            9 => Detail {
                mesh_strays: 0.6,
                mesh_least: 1.5,
                shadow_reach: [28.0, 120.0, 420.0],
                grass_reach: 300.0,
                coarse_terrain: coarse(288.0),
                ..Detail::FULL
            },
            _ => Detail::FULL,
        }
    }
}

/// What a player asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    /// The level is picked by how long frames take.
    #[default]
    Automatic,
    Fixed(Level),
}

impl Quality {
    /// The number of the level, or none where it is picked.
    pub fn number(self) -> Option<u8> {
        match self {
            Quality::Automatic => None,
            Quality::Fixed(level) => Some(level.number()),
        }
    }

    /// The next choice up or down from this one: automatic comes before level 1, and there
    /// is none past either end.
    pub fn beside(self, up: bool) -> Quality {
        let number = self.number().unwrap_or(0);
        let next = if up {
            (number + 1).min(Level::HIGHEST.0)
        } else {
            number.saturating_sub(1)
        };
        Level::new(next).map_or(Quality::Automatic, Quality::Fixed)
    }
}

impl std::str::FromStr for Quality {
    type Err = String;

    /// `auto`, or a level's number.
    fn from_str(text: &str) -> Result<Quality, String> {
        if text == "auto" {
            return Ok(Quality::Automatic);
        }
        text.parse()
            .ok()
            .and_then(Level::new)
            .map(Quality::Fixed)
            .ok_or_else(|| format!("a quality is `auto` or a level from 1 to 10, not `{text}`"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_highest_level_is_all_there_is_and_each_below_draws_less() {
        assert_eq!(Level::HIGHEST.detail(), Detail::FULL);
        assert_eq!(Detail::default(), Detail::FULL);
        for number in 1..10 {
            let (low, high) = (Level(number).detail(), Level(number + 1).detail());
            assert_ne!(low, high, "{number}");
            assert!(low.resolution <= high.resolution, "{number}");
            assert!(low.shadow_edges <= high.shadow_edges, "{number}");
            assert!(low.relief[1] <= high.relief[1], "{number}");
            assert!(low.grass_full <= high.grass_full, "{number}");
            assert!(low.grass_reach <= high.grass_reach, "{number}");
            assert!(low.mirror_steps <= high.mirror_steps, "{number}");
            assert!(low.waves <= high.waves, "{number}");
            assert!(low.particles <= high.particles, "{number}");
            assert!(low.particle_rate <= high.particle_rate, "{number}");
            assert!(low.effects_reach <= high.effects_reach, "{number}");
            assert!(low.lights <= high.lights, "{number}");
            assert!(low.light_shadows <= high.light_shadows, "{number}");
            assert!(low.post <= high.post, "{number}");
            assert!(low.cloud_steps <= high.cloud_steps, "{number}");
            for part in 0..3 {
                assert!(low.shadow_reach[part] <= high.shadow_reach[part]);
                assert!(low.coarse_terrain[part] <= high.coarse_terrain[part]);
            }
            assert!(low.shadow_reach[2] < high.shadow_reach[2], "{number}");
        }
        for number in 1..=10 {
            let detail = Level(number).detail();
            assert!(detail.shadow_reach.is_sorted() && detail.coarse_terrain.is_sorted());
            assert!((0.5..=1.0).contains(&detail.resolution));
            // Or what is round no longer looks it.
            assert!(detail.mesh_strays <= 1.0, "{number}");
            // From here up the picture is drawn at its full size.
            assert_eq!(detail.resolution == 1.0, number >= 6, "{number}");
            assert_eq!(detail.grass_reach > 0.0, number >= 2, "{number}");
        }
    }

    #[test]
    fn a_quality_is_auto_or_a_level() {
        assert_eq!("auto".parse(), Ok(Quality::Automatic));
        assert_eq!("1".parse(), Ok(Quality::Fixed(Level::LOWEST)));
        assert_eq!("10".parse(), Ok(Quality::Fixed(Level::HIGHEST)));
        for wrong in ["0", "11", "-1", "", "high", "1.5"] {
            assert!(wrong.parse::<Quality>().is_err(), "{wrong}");
        }
    }
}
