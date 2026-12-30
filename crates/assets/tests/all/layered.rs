//! A renderer is fed the meshes that layered clothing is fitted as.

use std::collections::HashMap;
use std::sync::Arc;

use crate::helping::{of_files, Way, WAYS};
use placewright_core::made::Made;
use placewright_core::{DataModel, Value};
use placewright_render::{Frame, Image, ModelMesh, Presented, RenderError, Renderer};
use placewright_scene::blocks;
use placewright_scene::images::ImageFeed;
use placewright_testkit::clothes::{body, dress, files, wardrobe};
use placewright_testkit::tree;

/// Which meshes a renderer holds, and how often it was given each. One it is told cannot be
/// had it would draw as a box, which none here is to be.
#[derive(Default)]
struct Held(HashMap<String, usize>);

impl Renderer for Held {
    fn resize(&mut self, _: u32, _: u32) {}
    fn set_image(&mut self, _: &str, _: &Image) {}
    fn set_mesh(&mut self, name: &str, mesh: Option<ModelMesh>) {
        assert!(mesh.is_some(), "`{name}` cannot be had");
        *self.0.entry(name.to_owned()).or_default() += 1;
    }
    fn forget(&mut self, name: &str) {
        self.0.remove(name);
    }
    fn render(&mut self, _: &Frame) -> Presented {
        Presented::Yes
    }
    fn capture(&mut self, _: &Frame) -> Result<Image, RenderError> {
        Err(RenderError::Capture("not drawn".into()))
    }
    fn description(&self) -> String {
        "held".into()
    }
}

impl Held {
    fn fitted(&self) -> Vec<&String> {
        let names = self.0.keys();
        names.filter(|name| name.starts_with("fit:")).collect()
    }
}

/// Runs frames until all has come. Gives the mesh the garment is then drawn as.
fn settle(model: &DataModel, feed: &mut ImageFeed, held: &mut Held) -> Arc<str> {
    let mut quiet = 0;
    for turn in 0..2000 {
        let blocks = blocks(model);
        feed.follow(model);
        feed.want_models(&blocks);
        let warnings = of_files(feed.poll(f64::from(turn)));
        assert_eq!(warnings, Vec::<String>::new());
        feed.deliver(held);
        quiet = if feed.pending() == 0 { quiet + 1 } else { 0 };
        if quiet == 3 {
            return blocks[2].model.as_ref().unwrap().mesh.clone();
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the meshes never came");
}

#[test]
fn a_garment_is_fetched_fitted_and_given_and_kept_a_while_for_the_same_look() {
    for way in WAYS {
        let mut model = tree::model();
        let workspace = model.create_service("Workspace").unwrap();
        let body = body(&mut model, workspace, 1.5);
        let (_, layer) = dress(&mut model, body, 1);
        let (mut feed, mut held) = (ImageFeed::new(wardrobe()), Held::default());
        way.set(&mut feed);
        let first = settle(&model, &mut feed, &mut held);
        assert_eq!(held.fitted(), [&first.to_string()]);
        model.set(layer, "Puffiness", Value::Number(0.5)).unwrap();
        let second = settle(&model, &mut feed, &mut held);
        assert_ne!(first, second);
        // Back as it was, it is there at once and is not fitted again.
        model.set(layer, "Puffiness", Value::Number(1.0)).unwrap();
        assert_eq!(settle(&model, &mut feed, &mut held), first);
        assert_eq!(held.0[&*first], 1);
        model.set(layer, "Puffiness", Value::Number(0.5)).unwrap();
        assert_eq!(settle(&model, &mut feed, &mut held), second);
        assert_eq!((held.0[&*second], held.fitted().len()), (1, 2));

        // A cage the running game makes, which a script then changes.
        let made = Made::of(&model);
        let outer = |files: Vec<(&str, Vec<u8>)>, name: &str| {
            let mut files = files.into_iter();
            files.find(|(of, _)| *of == name).unwrap().1
        };
        let cage = made.add(outer(files(), "outer"));
        let content = Value::Content(Some(cage.clone()));
        model
            .set_unchecked(layer, "CageMeshContent", content)
            .unwrap();
        let third = settle(&model, &mut feed, &mut held);
        assert_eq!(held.0[&*third], 1);
        made.put(&cage, outer(files(), "cloth").into(), true);
        assert_eq!(settle(&model, &mut feed, &mut held), third);
        assert_eq!(held.0[&*third], 2, "it was not fitted again");

        // Those longest out of sight go.
        for look in 1..=40 {
            let puffed = Value::Number(f64::from(look) / 100.0);
            model.set(layer, "Puffiness", puffed).unwrap();
            settle(&model, &mut feed, &mut held);
        }
        assert_eq!(held.fitted().len(), 33);
        assert!(!held.0.contains_key(&*first) && !held.0.contains_key(&*third));
        model.destroy(body).unwrap();
        blocks(&model);
        feed.follow(&model);
        feed.deliver(&mut held);
        assert_eq!(held.fitted().len(), 32);
    }
}

/// A script gives a new look so long to be fitted, however busy the frames are meanwhile.
#[test]
fn a_garment_is_fitted_away_from_the_frames_though_they_have_no_time_left() {
    for way in [Way::OnThreads, Way::ByHelpers] {
        let mut model = tree::model();
        let workspace = model.create_service("Workspace").unwrap();
        let body = body(&mut model, workspace, 1.5);
        dress(&mut model, body, 1);
        let (mut feed, mut held) = (ImageFeed::new(wardrobe()), Held::default());
        way.set(&mut feed);
        let came = (0..2000).any(|turn| {
            blocks(&model);
            feed.follow(&model);
            let warnings = feed.poll_within(f64::from(turn), &mut || false);
            assert_eq!(warnings, Vec::<String>::new());
            feed.deliver_within(&mut held, &mut || false);
            std::thread::sleep(std::time::Duration::from_millis(1));
            !held.fitted().is_empty()
        });
        assert!(came, "{way:?}");
    }
}
