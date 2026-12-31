//! The haze and the clouds, drawn on a device and held to what Studio shows. Skipped
//! where there is no graphics adapter.

use std::sync::Arc;

use crate::support::{near, renderer, rgb};
use placewright_render::{
    Atmosphere, Camera, Clouds, Color, Frame, GuiLayer, GuiPlace, GuiQuad, GuiShapes, Image,
    Lighting, Renderer, Transform, WgpuRenderer,
};

#[test]
fn the_haze_and_the_clouds_are_as_studios() {
    let Some(mut renderer) = renderer(64, 64, true) else {
        return;
    };
    boards_go_into_the_haze_as_studios_do(&mut renderer);
    clouds_close_the_sky_as_their_cover_grows(&mut renderer);
    a_sky_with_no_images_is_dark_at_night(&mut renderer);
}

/// A frame of nothing under a sky of one colour, which is the horizon's too.
fn frame(sky: Color) -> Frame {
    Frame {
        clear: sky,
        camera: Camera {
            transform: Transform::IDENTITY,
            field_of_view: 70.0,
            ..Camera::default()
        },
        lighting: Lighting::default(),
        blocks: Vec::new().into(),
        highlights: Vec::new(),
        terrain: None,
        time: 0.0,
        vignette: None,
        effects: None,
        adorns: Vec::new(),
        post: Default::default(),
        gui: Vec::new(),
        viewports: Vec::new(),
        pointer: None,
    }
}

/// A board of one colour that fills the picture from this many studs away and takes no
/// light: a `SurfaceGui` with a `LightInfluence` of 0.
fn board(distance: f32, colour: f32) -> GuiLayer {
    let pixel = distance / 50.0;
    GuiLayer {
        place: GuiPlace::World {
            origin: [-50.0 * pixel, 50.0 * pixel, -distance],
            right: [pixel, 0.0, 0.0],
            down: [0.0, -pixel, 0.0],
            on_top: false,
            light: [1.0; 3],
            influence: 0.0,
        },
        shapes: Arc::new(GuiShapes {
            main: 0..1,
            quads: vec![GuiQuad::filled(
                [0.0, 0.0, 100.0, 100.0],
                [colour, colour, colour, 1.0],
            )],
            ..Default::default()
        }),
    }
}

/// What Studio shows of a black board, a middle grey one and a white one, in the
/// `Atmosphere` a new place has.
fn boards_go_into_the_haze_as_studios_do(renderer: &mut WgpuRenderer) {
    let studio: [(f32, [[u8; 3]; 3]); 4] = [
        (100.0, [[13, 30, 40], [128, 136, 139], [220, 221, 223]]),
        (208.0, [[27, 56, 74], [128, 141, 149], [218, 219, 221]]),
        (500.0, [[57, 105, 128], [128, 156, 169], [207, 215, 218]]),
        (2000.0, [[136, 189, 204], [148, 194, 207], [177, 207, 217]]),
    ];
    // As light as the sky is at the horizon there.
    let mut wanted = frame(Color::new(0.55, 0.66, 0.78));
    wanted.lighting.atmosphere = Some(Atmosphere {
        density: 0.3,
        offset: 0.25,
        color: Color::new(0.78, 0.78, 0.78),
        decay: Color::new(0.42, 0.44, 0.49),
        glare: 0.0,
        haze: 0.0,
        start_distance: 0.0,
    });
    for (distance, shown) in studio {
        for (colour, shown) in [0.0, 128.0 / 255.0, 1.0].into_iter().zip(shown) {
            wanted.gui = vec![board(distance, colour)];
            let got = rgb(&renderer.capture(&wanted).unwrap(), 32, 32);
            // The white one far off is a little less red than Studio's.
            let by = if colour == 1.0 { 20 } else { 8 };
            assert!(
                near(got, shown, by),
                "{colour} at {distance}: got {got:?}, Studio shows {shown:?}"
            );
        }
    }
}

/// The public documentation's pictures show about a third of the sky under cloud at a
/// `Cover` of 0.65 and nearly all of it at 0.8; Studio shows no gap at 0.9.
fn clouds_close_the_sky_as_their_cover_grows(renderer: &mut WgpuRenderer) {
    renderer.resize(160, 160);
    let sky = Color::new(0.1, 0.3, 0.8);
    let mut wanted = frame(sky);
    wanted.camera.field_of_view = 100.0;
    // Straight up.
    wanted.camera.transform.rotation = [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]];
    let mut open = |cover: f32| {
        let mut all = 0;
        let mut clear = 0;
        // Several places in the clouds, as any one of them may be bare.
        for carried in [0.0, 9_000.0, 21_000.0, 40_000.0] {
            wanted.post.clouds = Some(Clouds {
                color: Color::WHITE,
                cover,
                density: 0.4,
                carried: [carried, carried * 0.5],
            });
            let image = renderer.capture(&wanted).unwrap();
            let bare = |image: &Image, x, y| near(rgb(image, x, y), [26, 77, 204], 6);
            for y in (0..160).step_by(4) {
                for x in (0..160).step_by(4) {
                    all += 1;
                    clear += usize::from(bare(&image, x, y));
                }
            }
        }
        clear as f32 / all as f32
    };
    let shares = [0.0, 0.5, 0.65, 0.8, 0.9, 1.0].map(&mut open);
    println!("open sky: {shares:?}");
    assert_eq!(shares[0], 1.0);
    assert!((0.7..1.0).contains(&shares[1]), "{shares:?}");
    assert!((0.4..0.8).contains(&shares[2]), "{shares:?}");
    assert!((0.005..0.25).contains(&shares[3]), "{shares:?}");
    assert_eq!(shares[4..], [0.0, 0.0]);
}

/// A place with no `Sky` has a day and a night too: one colour by day, less of it as the
/// sun sets, and stars on a dark sky by night.
fn a_sky_with_no_images_is_dark_at_night(renderer: &mut WgpuRenderer) {
    renderer.resize(160, 160);
    let mut wanted = frame(Color::new(0.45, 0.62, 0.84));
    let mut at = |sun: [f32; 3]| {
        wanted.lighting.sun_direction = sun;
        wanted.lighting.moon_direction = sun.map(|n| -n);
        let image = renderer.capture(&wanted).unwrap();
        let mut seen: Vec<[u8; 3]> = (0..160 * 160)
            .map(|n| rgb(&image, n % 160, n / 160))
            .collect();
        seen.sort_by_key(|colour| colour.iter().map(|&n| u32::from(n)).sum::<u32>());
        (seen[seen.len() / 2], seen[seen.len() - 1])
    };
    let (noon, brightest) = at([0.0, 1.0, 0.0]);
    assert!(near(noon, [115, 158, 214], 3), "{noon:?}");
    assert!(near(brightest, noon, 1), "no star by day: {brightest:?}");
    let (dusk, _) = at([1.0, -0.04, 0.0]);
    let (night, star) = at([0.0, -1.0, 0.0]);
    assert!(dusk[2] < noon[2] && night[2] < dusk[2], "{dusk:?}");
    assert!(night.iter().all(|&n| n < 20), "{night:?}");
    assert!(star[1] > night[1] + 15, "{star:?} on {night:?}");
}
