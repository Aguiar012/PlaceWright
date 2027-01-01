//! A renderer is fed the images its pictures name, from the pack, exactly as drawn.

use std::collections::HashMap;
use std::rc::Rc;

use crate::helping::{of_files, WAYS};
use placewright_core::made::Made;
use placewright_core::picture::{Area, Canvas};
use placewright_core::video::Pictures;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_pack::ids::Form;
use placewright_pack::{image, Kind, Loader, Location, MemoryFetch, PackBuilder, Side, Sides};
use placewright_render::{
    BlockTexture, Families, Frame, Image, LiveImage, MapKind, ModelMap, ModelMesh, Patch,
    Presented, RenderError, Renderer, Texture,
};
use placewright_scene::images::ImageFeed;
use placewright_scene::{avatar, blocks, lighting, placeholders};
use placewright_testkit::tree;

#[derive(Default)]
struct Kept(HashMap<String, Image>);

impl Renderer for Kept {
    fn resize(&mut self, _: u32, _: u32) {}
    fn set_image(&mut self, name: &str, image: &Image) {
        self.0.insert(name.to_owned(), image.clone());
    }
    fn render(&mut self, _: &Frame) -> Presented {
        Presented::Yes
    }
    fn capture(&mut self, _: &Frame) -> Result<Image, RenderError> {
        Err(RenderError::Capture("not drawn".into()))
    }
    fn description(&self) -> String {
        "kept".into()
    }
}

fn decal(model: &mut DataModel, part: InstanceId, image: &str) {
    let decal = tree::child(model, "Decal", part);
    model
        .set(decal, "TextureContent", Value::Content(Some(image.into())))
        .unwrap();
}

/// A part with three decals, one naming an image no pack has, and a feed from the
/// engine's own pack.
fn three_decals() -> (DataModel, ImageFeed) {
    let mut model = tree::model();
    let workspace = model.create_service("Workspace").unwrap();
    let part = tree::child(&mut model, "Part", workspace);
    decal(&mut model, part, placeholders::GRID);
    decal(&mut model, part, avatar::FACE);
    decal(&mut model, part, "rbxassetid://404");

    let loader = placewright_assets::built_in("test", Side::Client).unwrap();
    (model, ImageFeed::new(loader))
}

#[test]
fn the_images_a_picture_names_come_from_the_pack_as_they_were_drawn() {
    let (model, mut feed) = three_decals();
    let (blocks, lighting) = (blocks(&model), lighting(&model));
    feed.want(&blocks, &lighting);
    feed.want(&blocks, &lighting);
    let warnings = feed.poll(0.0);
    assert_eq!(
        warnings,
        vec!["cannot load the image `rbxassetid://404`: the game's files hold no such asset"]
    );
    assert_eq!(feed.pending(), 0);
    let mut renderer = Kept::default();
    feed.deliver(&mut renderer);
    assert_eq!(renderer.0.len(), 2);
    assert_eq!(renderer.0[placeholders::GRID], placeholders::grid());
    assert_eq!(renderer.0[avatar::FACE], avatar::face());
    // Each is given once.
    feed.want(&blocks, &lighting);
    assert!(feed.poll(1.0).is_empty());
    let mut again = Kept::default();
    feed.deliver(&mut again);
    assert!(again.0.is_empty());
    // Another renderer is given them again, as its host says there is one.
    feed.renew(Families::default());
    feed.want(&blocks, &lighting);
    feed.poll(2.0);
    assert_eq!(feed.pending(), 0);
    feed.deliver(&mut again);
    assert_eq!(again.0, renderer.0);
}

/// One lost while its images were on their way, or decoded and not yet given.
#[test]
fn another_renderer_is_given_what_the_last_one_waited_for() {
    let (model, mut feed) = three_decals();
    let (blocks, lighting) = (blocks(&model), lighting(&model));
    for polls in [false, true] {
        feed.renew(Families::default());
        feed.want(&blocks, &lighting);
        if polls {
            feed.poll(0.0);
            assert_eq!(feed.ready(), 2);
        }
        feed.renew(Families::default());
        feed.want(&blocks, &lighting);
        feed.poll(1.0);
        assert_eq!((feed.pending(), feed.ready()), (0, 2));
        let mut renderer = Kept::default();
        feed.deliver(&mut renderer);
        assert_eq!(renderer.0.len(), 2);
    }
}

#[test]
fn a_host_with_a_budget_decodes_and_gives_the_images_a_few_at_a_time() {
    let (model, mut feed) = three_decals();
    feed.want(&blocks(&model), &lighting(&model));
    assert_eq!(feed.asked(), 3);
    // A budget of one decodes one a call, and gives one a call; one of nothing,
    // none.
    let one = || {
        let mut left = 1;
        move || {
            left -= 1;
            left >= 0
        }
    };
    let mut renderer = Kept::default();
    let mut warnings = feed.poll_within(0.0, &mut || false);
    assert!(warnings.is_empty());
    assert_eq!(feed.ready(), 0);
    let mut calls = 0;
    while feed.pending() > 0 {
        let before = feed.pending();
        warnings.extend(feed.poll_within(f64::from(calls), &mut one()));
        calls += 1;
        assert!(feed.pending() + 1 >= before, "one at most a call");
        assert!(calls < 100);
    }
    assert_eq!(warnings.len(), 1);
    assert_eq!(feed.ready(), 2);
    feed.deliver_within(&mut renderer, &mut || false);
    assert_eq!((renderer.0.len(), feed.ready()), (0, 2));
    feed.deliver_within(&mut renderer, &mut one());
    assert_eq!((renderer.0.len(), feed.ready()), (1, 1));
    feed.deliver_within(&mut renderer, &mut one());
    assert_eq!((renderer.0.len(), feed.ready()), (2, 0));
    assert_eq!(renderer.0[placeholders::GRID], placeholders::grid());
    assert_eq!(renderer.0[avatar::FACE], avatar::face());
}

/// What a renderer was told of meshes and of the images over them: whether each can be
/// had.
#[derive(Default)]
struct Models {
    meshes: HashMap<String, bool>,
    maps: HashMap<(String, MapKind), bool>,
    images: Vec<String>,
    /// How many bytes were written of images that change, by what each is held as.
    patched: HashMap<(String, Option<MapKind>), usize>,
    forgotten: Vec<String>,
    /// The images given in blocks, for one that takes them.
    blocks: Option<Vec<String>>,
    /// The blocks it takes.
    takes: Families,
}

impl Renderer for Models {
    fn resize(&mut self, _: u32, _: u32) {}
    fn set_image(&mut self, name: &str, _: &Image) {
        self.images.push(name.to_owned());
    }
    fn takes_blocks(&self) -> Families {
        self.takes
    }
    fn set_block_image(&mut self, name: &str, _: BlockTexture) {
        self.blocks.as_mut().unwrap().push(name.to_owned());
    }
    fn patch_image(&mut self, name: &str, live: &LiveImage, patches: &[Patch]) {
        let written = patches.iter().map(Patch::bytes).sum::<usize>();
        let key = (name.to_owned(), live.kind());
        *self.patched.entry(key).or_default() += written;
    }
    fn forget(&mut self, name: &str) {
        self.forgotten.push(name.to_owned());
    }
    fn set_mesh(&mut self, name: &str, mesh: Option<ModelMesh>) {
        self.meshes.insert(name.to_owned(), mesh.is_some());
    }
    fn set_map(&mut self, name: &str, kind: MapKind, map: Option<ModelMap>) {
        self.maps.insert((name.to_owned(), kind), map.is_some());
    }
    fn render(&mut self, _: &Frame) -> Presented {
        Presented::Yes
    }
    fn capture(&mut self, _: &Frame) -> Result<Image, RenderError> {
        Err(RenderError::Capture("not drawn".into()))
    }
    fn description(&self) -> String {
        "models".into()
    }
}

const MESH: &[u8] =
    b"version 1.00\n1\n[0,0,0][0,0,1][0,0,0][2,0,0][0,0,1][1,0,0][0,2,0][0,0,1][0,1,0]";

#[test]
fn a_mesh_and_the_images_over_it_come_and_one_that_cannot_is_told() {
    let mut model = tree::model();
    let workspace = model.create_service("Workspace").unwrap();
    let content = |name: &str| Value::Content(Some(name.into()));
    for (mesh, paint) in [("mesh", "paint"), ("mesh", "gone"), ("damaged", "paint")] {
        let part = tree::child(&mut model, "MeshPart", workspace);
        model
            .set_unchecked(part, "MeshContent", content(mesh))
            .unwrap();
        let look = tree::child(&mut model, "SurfaceAppearance", part);
        model
            .set_unchecked(look, "ColorMapContent", content(paint))
            .unwrap();
        // One image wanted as two things.
        model
            .set_unchecked(look, "RoughnessMapContent", content("paint"))
            .unwrap();
    }
    let blocks = blocks(&model);
    let paint = image::encode_png(2, 2, &[200; 16]).unwrap();

    for way in WAYS {
        let mut pack = PackBuilder::new();
        pack.add("mesh", Kind::Mesh, MESH.to_vec());
        pack.add("damaged", Kind::Mesh, MESH[..40].to_vec());
        pack.add("paint", Kind::Image, paint.clone());
        let mut fetch = MemoryFetch::new();
        fetch.insert_folder("pack", pack.build("test", Sides::CLIENT).unwrap().folder());
        let mut feed = ImageFeed::new(Loader::new(
            Box::new(fetch),
            Location::Folder("pack".into()),
        ));
        way.set(&mut feed);
        let mut warnings = Vec::new();
        let mut come = |feed: &mut ImageFeed| {
            for turn in 0..1000 {
                feed.want_models(&blocks);
                warnings.extend(of_files(feed.poll(f64::from(turn))));
                if feed.pending() == 0 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        come(&mut feed);
        let mut first = Models::default();
        feed.deliver(&mut first);
        // Another renderer is given the same, and nothing is warned of twice.
        feed.renew(Families::default());
        come(&mut feed);
        warnings.sort();
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].starts_with("cannot load the image `gone`"));
        assert!(warnings[1].starts_with("cannot load the mesh `damaged`"));
        let mut told = Models::default();
        feed.deliver(&mut told);
        assert_eq!(
            told.meshes,
            HashMap::from([("mesh".into(), true), ("damaged".into(), false)])
        );
        assert_eq!((&told.meshes, &told.maps), (&first.meshes, &first.maps));
        let map = |name: &str, kind| (name.to_owned(), kind);
        assert_eq!(
            told.maps,
            HashMap::from([
                (map("paint", MapKind::Over), true),
                (map("paint", MapKind::Grey), true),
                (map("gone", MapKind::Over), false),
            ])
        );
    }
}

#[test]
fn a_mesh_the_game_makes_is_read_from_its_tree_and_let_go_with_it() {
    let mut model = tree::model();
    let workspace = model.create_service("Workspace").unwrap();
    let made = Made::of(&model);
    let name = made.add(MESH.to_vec());
    let part = tree::child(&mut model, "MeshPart", workspace);
    let content = Value::Content(Some(name.clone()));
    model.set_unchecked(part, "MeshContent", content).unwrap();

    let loader = placewright_assets::built_in("test", Side::Client).unwrap();
    let mut feed = ImageFeed::new(loader);
    let told = |feed: &mut ImageFeed| {
        feed.follow(&model);
        feed.want_models(&blocks(&model));
        assert!(feed.poll(0.0).is_empty());
        let mut told = Models::default();
        feed.deliver(&mut told);
        (told.meshes.contains_key(&*name), told.forgotten.len())
    };
    assert_eq!(told(&mut feed), (true, 0));
    assert_eq!(told(&mut feed), (false, 0), "it is given once");
    // Made anew under its name, it is given again.
    made.put(&name, MESH.into(), true);
    assert_eq!(told(&mut feed), (true, 0));
    feed.renew(Families::default());
    assert_eq!(told(&mut feed), (true, 0), "another renderer is given it");
    made.remove(&name);
    assert_eq!(told(&mut feed), (false, 1));
    assert_eq!(told(&mut feed), (false, 0));
}

#[test]
fn a_mesh_the_game_makes_is_given_in_the_frame_that_first_shows_it() {
    let mut model = tree::model();
    let workspace = model.create_service("Workspace").unwrap();
    let part = tree::child(&mut model, "MeshPart", workspace);
    let loader = placewright_assets::built_in("test", Side::Client).unwrap();
    let mut feed = ImageFeed::new(loader);
    // A runner that never comes to anything, and a frame with no time to spare.
    feed.set_runner(Box::new(|_| {}), 1);
    for turn in 1..4 {
        // Longer than what lesser levels of detail are made of, and another each time.
        let mut mesh = MESH.to_vec();
        mesh.extend(b" ".repeat(5000 * turn));
        let name = Made::of(&model).add(mesh);
        let content = Value::Content(Some(name.clone()));
        model.set_unchecked(part, "MeshContent", content).unwrap();
        let mut told = Models::default();
        feed.follow(&model);
        feed.want_models(&blocks(&model));
        assert!(feed.poll_within(0.0, &mut || false).is_empty());
        feed.deliver_within(&mut told, &mut || false);
        assert_eq!(told.meshes, HashMap::from([(name.to_string(), true)]));
    }
}

/// A part with a decal, and a mesh with a texture, each showing the image of a name.
fn showing(name: &str) -> DataModel {
    let mut model = tree::model();
    let workspace = model.create_service("Workspace").unwrap();
    let part = model.create("Part").unwrap();
    decal(&mut model, part, name);
    let mesh = model.create("MeshPart").unwrap();
    for (property, of) in [("MeshContent", "mesh"), ("TextureContent", name)] {
        let content = Value::Content(Some(of.into()));
        model.set_unchecked(mesh, property, content).unwrap();
    }
    for one in [part, mesh] {
        model.set_parent(one, Some(workspace)).unwrap();
    }
    model
}

#[test]
fn what_the_pack_made_ready_is_taken_and_the_file_where_it_is_not_for_the_use() {
    let model = showing("paint");
    let blocks = blocks(&model);
    let paint = image::encode_png(4, 4, &[200; 64]).unwrap();
    let pixels = Image::new(4, 4, vec![200; 64]).unwrap();
    // Packed to be shown whole, and not to cover a mesh.
    let texture = Texture::new(&pixels, &[None], &mut |_, _, _, _| vec![0; 16]).unwrap();
    let mesh = ModelMesh::with_levels(placewright_mesh::read(MESH).unwrap());
    let mut pack = PackBuilder::new();
    pack.add("mesh", Kind::Mesh, MESH[..40].to_vec());
    let form = |name| Form::Drawn.of(name);
    // The mesh's own file is damaged, which nobody sees.
    pack.add(&form("mesh"), Kind::DrawnMesh, mesh.write().unwrap());
    pack.add("paint", Kind::Image, paint);
    pack.add(&form("paint"), Kind::Texture, texture.write());
    let pack = pack.build("test", Sides::CLIENT).unwrap();
    // A device that reads these blocks, one that reads only others, and one that reads none.
    for (bc, astc) in [(true, false), (false, true), (false, false)] {
        let takes = bc;
        let mut told = Models {
            blocks: takes.then(Vec::new),
            takes: Families { bc, astc },
            ..Models::default()
        };
        let mut fetch = MemoryFetch::new();
        fetch.insert_folder("pack", pack.folder());
        let folder = Location::Folder("pack".into());
        let mut feed = ImageFeed::new(Loader::new(Box::new(fetch), folder));
        feed.take_blocks(told.takes_blocks());
        feed.want(&blocks, &lighting(&model));
        feed.want_models(&blocks);
        assert!(feed.poll(0.0).is_empty() && feed.poll(1.0).is_empty());
        assert_eq!(feed.pending(), 0);
        feed.deliver(&mut told);
        assert_eq!(told.meshes, HashMap::from([("mesh".into(), true)]));
        let map = ("paint".to_owned(), MapKind::Over);
        assert_eq!(told.maps, HashMap::from([(map, true)]));
        assert_eq!(told.images.len(), usize::from(!takes));
        assert_eq!(told.blocks, takes.then(|| vec!["paint".to_owned()]));
        assert_eq!(feed.size_of("paint"), Some([4, 4]));
    }
}

#[test]
fn an_image_the_pack_holds_in_blocks_alone_is_read_from_them_where_they_are_not_for_the_use() {
    let model = showing("paint");
    let blocks = blocks(&model);
    let pixels = Image::new(4, 4, vec![200; 64]).unwrap();
    // Packed to be shown whole, and not to cover a mesh: one block of one colour.
    let block = [
        0x10, 0xc8, 0x90, 0x21, 0x43, 0x86, 0x0c, 0xff, 0xff, 0x03, 0, 0, 0, 0, 0, 0,
    ];
    let texture = Texture::new(&pixels, &[None], &mut |_, _, _, _| block.to_vec()).unwrap();
    let mesh = ModelMesh::with_levels(placewright_mesh::read(MESH).unwrap());
    let mut pack = PackBuilder::new();
    pack.add("mesh", Kind::Mesh, MESH.to_vec());
    pack.add(
        &Form::Drawn.of("mesh"),
        Kind::DrawnMesh,
        mesh.write().unwrap(),
    );
    pack.add(
        "paint",
        Kind::Image,
        image::encode_png(4, 4, &[200; 64]).unwrap(),
    );
    pack.add(&Form::Drawn.of("paint"), Kind::Texture, texture.write());
    let pack = pack.build("test", Sides::CLIENT).unwrap();
    let pack = pack.images_in_blocks_alone();
    assert!(!pack.index.assets.contains_key("paint"));
    // The pixels are the blocks', which every reader of the file is given.
    let read = image::decode(&texture.write()).unwrap();
    assert_eq!((read.width, read.height), (4, 4));
    // A device that reads these blocks, one that reads only others, and one that reads none.
    for (bc, astc) in [(true, false), (false, true), (false, false)] {
        let takes = bc;
        let mut told = Models {
            blocks: takes.then(Vec::new),
            takes: Families { bc, astc },
            ..Models::default()
        };
        let mut fetch = MemoryFetch::new();
        fetch.insert_folder("pack", pack.folder());
        let folder = Location::Folder("pack".into());
        let mut feed = ImageFeed::new(Loader::new(Box::new(fetch), folder));
        feed.take_blocks(told.takes_blocks());
        feed.want(&blocks, &lighting(&model));
        feed.want_models(&blocks);
        for now in 0..4 {
            assert!(feed.poll(f64::from(now)).is_empty());
        }
        assert_eq!(feed.pending(), 0);
        feed.deliver(&mut told);
        // What covers the mesh is made of the blocks' pixels, and so is the image whole
        // for a device that takes no blocks.
        let map = ("paint".to_owned(), MapKind::Over);
        assert_eq!(told.maps, HashMap::from([(map, true)]));
        assert_eq!(told.images.len(), usize::from(!takes));
        assert_eq!(told.blocks, takes.then(|| vec!["paint".to_owned()]));
        assert_eq!(feed.size_of("paint"), Some([4, 4]));
    }
}

fn drawn(feed: &mut ImageFeed, model: &DataModel) -> Models {
    feed.follow(model);
    let blocks = blocks(model);
    feed.want(&blocks, &lighting(model));
    feed.want_models(&blocks);
    feed.poll(0.0);
    let mut told = Models::default();
    // With no budget at all.
    feed.deliver_within(&mut told, &mut || false);
    told
}

#[test]
fn an_image_a_script_draws_on_is_given_whole_and_then_by_what_changed() {
    let model = showing("placewright://made/drawn/1");
    let canvas = Rc::new(Canvas::new([512, 512], vec![255; 512 * 512 * 4]).unwrap());
    let made = Made::of(&model);
    let name = made.keep_canvas(Rc::clone(&canvas), model.root());
    assert_eq!(&*name, "placewright://made/drawn/1");
    let mut feed = ImageFeed::new(placewright_assets::built_in("test", Side::Client).unwrap());
    let kinds = [None, Some(MapKind::Over)].map(|kind| (name.to_string(), kind));

    let first = drawn(&mut feed, &model);
    for kind in &kinds {
        assert!(first.patched[kind] > 512 * 512 * 4, "{kind:?}");
    }
    assert_eq!(feed.size_of(&name), Some([512, 512]));
    assert!(drawn(&mut feed, &model).patched.is_empty());

    let area = Area {
        at: [100, 40],
        size: [8, 8],
    };
    canvas.change(&[area], |_| {});
    let next = drawn(&mut feed, &model);
    for kind in &kinds {
        assert!((1..2000).contains(&next.patched[kind]), "{kind:?}");
    }

    made.remove(&name);
    let gone = drawn(&mut feed, &model);
    assert!(gone.patched.is_empty());
    assert_eq!(gone.forgotten, [name.to_string()]);
    assert_eq!(feed.size_of(&name), None);
}

#[test]
fn an_image_the_sky_shows_is_given_whole_each_time() {
    let mut model = tree::model();
    let place = model.create_service("Lighting").unwrap();
    let canvas = Rc::new(Canvas::new([8, 8], vec![255; 256]).unwrap());
    let name = Made::of(&model).keep_canvas(Rc::clone(&canvas), model.root());
    let sky = model.create("Sky").unwrap();
    let content = Value::Content(Some(name.clone()));
    model
        .set_unchecked(sky, "SkyboxUpContent", content)
        .unwrap();
    model.set_parent(sky, Some(place)).unwrap();
    let mut feed = ImageFeed::new(placewright_assets::built_in("test", Side::Client).unwrap());
    for _ in 0..2 {
        let told = drawn(&mut feed, &model);
        assert_eq!(told.images, [name.to_string()]);
        assert!(told.patched.is_empty());
        canvas.change(&[canvas.area()], |_| {});
    }
}

#[test]
fn an_image_the_game_made_is_read_from_its_tree() {
    let bytes = image::encode_png(2, 2, &[200; 16]).unwrap();
    let name = {
        let model = tree::model();
        Made::of(&model).add(bytes.clone())
    };
    let model = showing(&name);
    let made = Made::of(&model);
    made.add(bytes);
    let mut feed = ImageFeed::new(placewright_assets::built_in("test", Side::Client).unwrap());
    drawn(&mut feed, &model);
    let mut told = Models::default();
    feed.deliver(&mut told);
    assert_eq!(told.images, [name.to_string()]);
    assert!(told.maps[&(name.to_string(), MapKind::Over)]);
    assert_eq!(feed.size_of(&name), Some([2, 2]));
}

#[test]
fn the_picture_a_video_shows_is_given_each_time_it_is_another() {
    let mut model = tree::model();
    let frame = model.create("VideoFrame").unwrap();
    let mut feed = ImageFeed::new(placewright_assets::built_in("test", Side::Client).unwrap());
    let shown = Pictures::of(&model);
    let name = placewright_core::video::name_of(frame).to_string();
    let key = (name.clone(), None);
    assert!(drawn(&mut feed, &model).patched.is_empty());
    for _ in 0..2 {
        shown.put(frame, [4, 2], vec![255; 32]);
        // Itself, and copies of 2 by 1 and of one pixel.
        assert_eq!(drawn(&mut feed, &model).patched[&key], (8 + 2 + 1) * 4);
        assert!(drawn(&mut feed, &model).patched.is_empty());
    }
    shown.put(frame, [2, 2], vec![255; 16]);
    assert_eq!(drawn(&mut feed, &model).patched[&key], (4 + 1) * 4);
    shown.remove(frame);
    assert_eq!(drawn(&mut feed, &model).forgotten, [name]);
}

#[test]
fn a_limb_shows_what_it_wore_until_its_new_clothes_have_come() {
    const STRIPED: &str = "placewright://avatar/clothes/shirt-striped";
    const PLAIN: &str = "placewright://avatar/clothes/shirt-plain";
    for way in WAYS {
        let mut model = tree::model();
        let workspace = model.create_service("Workspace").unwrap();
        let body = tree::child(&mut model, "Model", workspace);
        tree::child(&mut model, "Humanoid", body);
        let torso = tree::named(&mut model, "Part", "Torso", body);
        let loader = placewright_assets::built_in("test", Side::Client).unwrap();
        let (mut feed, mut kept) = (ImageFeed::new(loader), Kept::default());
        way.set(&mut feed);
        // What each frame shows of the torso, until it shows the image `wanted`.
        let mut looks = |model: &DataModel, wanted: Option<&str>| {
            let mut seen = Vec::new();
            for turn in 0..2000 {
                let (blocks, _) = placewright_scene::kept_blocks(model);
                let front = blocks[0].surfaces.first().map(|on| on.image.to_string());
                feed.follow(model);
                feed.want(&blocks, &lighting(model));
                let is_there = front.as_ref().is_none_or(|name| kept.0.contains_key(name));
                assert!(is_there, "{front:?} is drawn before it has come");
                feed.poll(f64::from(turn));
                feed.deliver(&mut kept);
                let look = (front, blocks[0].color.r);
                let is_done = look.0.as_deref() == wanted;
                if seen.last() != Some(&look) {
                    seen.push(look);
                }
                if is_done {
                    return seen;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            panic!("{wanted:?} never came, but {seen:?}");
        };
        let color = |model: &mut DataModel, red: f32| {
            let color = Value::Color3([red, 0.0, 0.0]);
            model.set(torso, "Color", color).unwrap();
        };
        let put_on = |model: &mut DataModel, image: &str| {
            let shirt = tree::child(model, "Shirt", body);
            let image = Value::string(image);
            model.set(shirt, "ShirtTemplate", image).unwrap();
            shirt
        };
        let named = |name: &str, red: f32| (Some(name.to_owned()), red);

        color(&mut model, 0.0);
        looks(&model, None);
        // The colour of the skin comes with the shirt over it, and not before.
        color(&mut model, 1.0);
        let shirt = put_on(&mut model, STRIPED);
        assert_eq!(
            looks(&model, Some(STRIPED)),
            [(None, 0.0), named(STRIPED, 1.0)]
        );
        // One shirt gives way to the next with nothing between.
        model.destroy(shirt).unwrap();
        let shirt = put_on(&mut model, PLAIN);
        assert_eq!(
            looks(&model, Some(PLAIN)),
            [named(STRIPED, 1.0), named(PLAIN, 1.0)]
        );
        // One that cannot be had is not waited for for ever.
        model.destroy(shirt).unwrap();
        put_on(&mut model, "rbxassetid://404");
        for _ in 0..2000 {
            let (blocks, _) = placewright_scene::kept_blocks(&model);
            if &*blocks[0].surfaces[0].image == "rbxassetid://404" {
                break;
            }
            looks(&model, Some(PLAIN));
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let (blocks, _) = placewright_scene::kept_blocks(&model);
        assert_eq!(&*blocks[0].surfaces[0].image, "rbxassetid://404");
    }
}
