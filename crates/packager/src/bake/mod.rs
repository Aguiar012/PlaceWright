//! What a player and a server would else make of a game's images and meshes each time they
//! load, made once and put in the packs beside them: images in the blocks a graphics card
//! reads, meshes with their lesser levels of detail, and the hulls meshes collide as.
//!
//! Each is made by the function that makes it as it loads. A form that cannot be made, or
//! that a reader finds no use in, is left out: what asks for it is then given the file.
//!
//! The results are kept in a folder of the project's outputs, so that the next build makes
//! only those of files that are new.

mod blocks;
mod wants;

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use placewright_pack::ids::{Form, GAME_ICON};
use placewright_pack::image::Effort;
use placewright_pack::{Encoding, Hash, Kind, PackBuilder, Stored};
use placewright_physics::{write_cuts, Fit};
use placewright_render::ModelMesh;

use crate::project::Compression;
pub use wants::{Want, Wants};

/// The folder in a project's outputs that keeps what was made.
pub const FOLDER: &str = "baked";

/// Raised when what is made of the same file changes, so that nothing an older build kept
/// is taken for it.
const MADE_AS: u32 = 3;

/// How many of each were made for the packs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Baked {
    pub images: usize,
    pub meshes: usize,
    pub hulls: usize,
}

/// One thing to make: of which asset, as what, and what for.
struct Work<'a> {
    id: String,
    kind: Kind,
    bytes: &'a [u8],
    wants: BTreeSet<Want>,
    /// How much smaller an image is made; a mesh is made the same whatever this is.
    compression: Compression,
}

/// Makes what the images and meshes of `builder` are wanted as, and adds it to them. What
/// `kept` holds of an earlier build is taken from there, and what is made is put there.
/// Images are made as small as `compression` says.
pub fn add(
    builder: &mut PackBuilder,
    wants: &Wants,
    compression: Compression,
    kept: Option<&Path>,
    told: &mut dyn FnMut(usize, usize),
) -> Baked {
    let mut work = Vec::new();
    for (names, bytes) in builder.named(Kind::Image) {
        // The window's icon is read by the player itself.
        if names[0] == GAME_ICON {
            continue;
        }
        work.push(Work {
            id: Form::Drawn.of(names[0]),
            kind: Kind::Texture,
            bytes,
            wants: wants.of_image(&names),
            compression,
        });
    }
    for (names, bytes) in builder.named(Kind::Mesh) {
        for (form, kind) in [(Form::Drawn, Kind::DrawnMesh), (Form::Hulls, Kind::Hulls)] {
            work.push(Work {
                id: form.of(names[0]),
                kind,
                bytes,
                wants: match form {
                    Form::Drawn => BTreeSet::new(),
                    Form::Hulls => wants.of_mesh(&names),
                },
                compression: Compression::None,
            });
        }
    }
    let kept = kept.filter(|folder| std::fs::create_dir_all(folder).is_ok());
    let made = on_threads(&work, &|work| made_or_kept(work, kept), told);
    if let Some(folder) = kept {
        let used = made.iter().map(|(name, _)| name.as_str()).collect();
        forget_others(folder, &used);
    }
    let ids: Vec<_> = work.into_iter().map(|work| (work.id, work.kind)).collect();
    let mut baked = Baked::default();
    for ((id, kind), (_, piece)) in ids.into_iter().zip(made) {
        let Some(piece) = piece else {
            continue;
        };
        match kind {
            Kind::Texture => baked.images += 1,
            Kind::DrawnMesh => baked.meshes += 1,
            _ => baked.hulls += 1,
        }
        builder.add_stored(&id, kind, piece);
    }
    baked
}

/// Does each piece of work on as many threads as the machine runs at once, and gives the
/// results in the work's order. `told` is given how many are done, of how many, as each is.
fn on_threads<W: Sync, R: Send>(
    work: &[W],
    of: &(dyn Fn(&W) -> R + Sync),
    told: &mut dyn FnMut(usize, usize),
) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let (one_done, each_done) = std::sync::mpsc::channel();
        let run = |one_done: std::sync::mpsc::Sender<()>| {
            let mut done = Vec::new();
            loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(one) = work.get(at) else {
                    return done;
                };
                done.push((at, of(one)));
                let _ = one_done.send(());
            }
        };
        let threads: Vec<_> = (0..threads.min(work.len()))
            .map(|_| {
                let one_done = one_done.clone();
                scope.spawn(move || run(one_done))
            })
            .collect();
        // Ends when every thread has, each of which holds a sender until then.
        drop(one_done);
        for (n, ()) in each_done.iter().enumerate() {
            told(n + 1, work.len());
        }
        let joined = threads.into_iter().map(|thread| match thread.join() {
            Ok(done) => done,
            Err(panicked) => std::panic::resume_unwind(panicked),
        });
        joined.flatten().collect()
    });
    done.sort_by_key(|(at, _)| *at);
    done.into_iter().map(|(_, result)| result).collect()
}

/// What an earlier build kept of this, or what is made now and kept, with the name of the
/// file it is kept in.
fn made_or_kept(work: &Work<'_>, folder: Option<&Path>) -> (String, Option<Stored>) {
    let how = work.compression.text();
    let said = format!("{MADE_AS} {} {:?} {how} ", work.kind.name(), work.wants);
    let name = Hash::of(format!("{said}{}", Hash::of(work.bytes)).as_bytes()).to_string();
    let path = folder.map(|folder| folder.join(&name));
    if let Some(piece) = path.as_deref().and_then(read_kept) {
        return (name, piece);
    }
    let made = make(work.kind, work.bytes, &work.wants, work.compression);
    let piece = made.map(|bytes| Stored::new(&bytes, work.kind, Effort::Small));
    if let Some(path) = path {
        // One that cannot be kept is made again by the next build.
        let _ = keep(&path, piece.as_ref());
    }
    (name, piece)
}

/// Makes one form of a file. `None` where it has none.
fn make(
    kind: Kind,
    bytes: &[u8],
    wants: &BTreeSet<Want>,
    compression: Compression,
) -> Option<Vec<u8>> {
    match kind {
        Kind::Texture => blocks::texture(bytes, wants, compression),
        Kind::DrawnMesh => {
            let mesh = placewright_mesh::read(bytes).ok()?;
            ModelMesh::with_levels(mesh).write()
        }
        Kind::Hulls => {
            let fits = wants.iter().filter_map(|want| match want {
                Want::Fit(fit) => Some(*fit),
                Want::Image(_) => None,
            });
            // Every mesh has these two, which are small: a script may ask for either.
            let fits: BTreeSet<Fit> = fits.chain([Fit::Box, Fit::Hull]).collect();
            let cuts = placewright_simulation::cut_mesh(bytes, fits).ok()?;
            Some(write_cuts(&cuts))
        }
        _ => None,
    }
}

/// A kept piece as a file: how it is stored, its size once decoded, and its bytes; or an
/// empty file for one that has none.
fn keep(path: &Path, piece: Option<&Stored>) -> std::io::Result<()> {
    let mut out = Vec::new();
    if let Some(piece) = piece {
        out.push(match piece.encoding {
            Encoding::None => 0,
            Encoding::Deflate => 1,
        });
        out.extend(piece.size.to_le_bytes());
        out.extend(Hash::of(&piece.bytes).to_string().as_bytes());
        out.extend(&piece.bytes);
    }
    // Named whole at once, so a build that is stopped leaves no half of one.
    let part = path.with_extension("part");
    std::fs::write(&part, out)?;
    std::fs::rename(part, path)
}

/// Reads what [`keep`] wrote. `None` for a file that is not there or is damaged.
fn read_kept(path: &Path) -> Option<Option<Stored>> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.is_empty() {
        return Some(None);
    }
    let ([encoding], rest) = bytes.split_first_chunk()?;
    let (size, rest) = rest.split_first_chunk()?;
    let (hash, rest) = rest.split_first_chunk::<64>()?;
    let encoding = match encoding {
        0 => Encoding::None,
        1 => Encoding::Deflate,
        _ => return None,
    };
    if Hash::of(rest).to_string().as_bytes() != hash {
        return None;
    }
    Some(Some(Stored {
        bytes: rest.to_vec(),
        encoding,
        size: u64::from_le_bytes(*size),
    }))
}

/// Removes what no file of the project comes to any more.
fn forget_others(folder: &Path, used: &BTreeSet<&str>) {
    let found = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let others = found
        .map(|file| file.path())
        .filter(|path| !(path.file_name()).is_some_and(|n| used.contains(&*n.to_string_lossy())));
    for path in others.filter(|path| is_ours(path)) {
        let _ = std::fs::remove_file(path);
    }
}

/// Whether a file is named as this names one.
fn is_ours(path: &Path) -> bool {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    path.is_file() && Hash::from_hex(&stem).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use placewright_physics::read_cuts;
    use placewright_testkit::meshes::trough;

    #[test]
    fn what_is_baked_is_what_is_made_as_a_game_loads_and_is_kept_for_the_next_build() {
        let folder = std::env::temp_dir().join(format!("placewright-baked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut builder = PackBuilder::new();
        builder.add("placewright://m", Kind::Mesh, trough());
        builder.alias("rbxassetid://1", "placewright://m");
        builder.add("placewright://bad", Kind::Mesh, vec![1, 2, 3]);
        let mut wants = Wants::default();
        wants.note("rbxassetid://1", Want::Fit(Fit::Cut));
        let bake = |wants: &Wants| {
            let mut builder = builder.clone();
            let baked = add(
                &mut builder,
                wants,
                Compression::None,
                Some(&folder),
                &mut |_, _| {},
            );
            assert_eq!((baked.meshes, baked.hulls), (1, 1));
            let pack = builder.build("b", placewright_pack::Sides::BOTH).unwrap();
            let piece = |form: Form| {
                let asset = &pack.index.assets[&form.of("placewright://m")];
                let piece = &pack.index.pieces[&asset.piece];
                let stored = &pack.pieces[&asset.piece];
                match piece.encoding {
                    Encoding::None => stored.clone(),
                    Encoding::Deflate => miniz_oxide::inflate::decompress_to_vec(stored).unwrap(),
                }
            };
            (piece(Form::Drawn), piece(Form::Hulls))
        };
        let (drawn, hulls) = bake(&wants);
        let mesh = placewright_mesh::read(&trough()).unwrap();
        assert_eq!(Some(&drawn), ModelMesh::with_levels(mesh).write().as_ref());
        let fits = [Fit::Box, Fit::Hull, Fit::Cut];
        let cut = placewright_simulation::cut_mesh(&trough(), fits).unwrap();
        assert_eq!(read_cuts(&hulls), Some(cut));
        // The next build takes them from the folder, and what is damaged there it makes.
        let kept = || {
            std::fs::read_dir(&folder)
                .unwrap()
                .map(|f| f.unwrap().path())
        };
        assert_eq!(kept().count(), 4);
        for path in kept() {
            let mut bytes = std::fs::read(&path).unwrap();
            if let Some(last) = bytes.last_mut() {
                *last ^= 1;
                std::fs::write(path, bytes).unwrap();
            }
        }
        assert_eq!(bake(&wants), (drawn.clone(), hulls));
        // One of other wants is another, and the last build's own is let go of.
        let (same, fewer) = bake(&Wants::default());
        assert_eq!(same, drawn);
        assert_eq!(read_cuts(&fewer).unwrap().len(), 2);
        assert_eq!(kept().count(), 4);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
