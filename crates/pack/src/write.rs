//! Making a pack.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{self, Write};
use std::sync::Arc;

use placewright_roles::{Logins, PlayerKeys};

use crate::bundle::{Trailer, TRAILER_LEN};
use crate::encoding;
use crate::hash::Hash;
use crate::ids::Form;
use crate::image::Effort;
use crate::index::{
    Asset, Encoding, GameOptions, Index, Kind, Piece, Place, Saves, Side, Sides, VERSION,
};
use crate::{piece_path, INDEX_PATH};

/// Gathers assets for a pack.
#[derive(Clone, Debug, Default)]
pub struct PackBuilder {
    assets: BTreeMap<String, (Kind, Contents)>,
    aliases: BTreeMap<String, String>,
    game: Option<String>,
    game_id: u64,
    places: Vec<Place>,
    saves: Option<Saves>,
    options: GameOptions,
    privacy_policy: Option<String>,
    contact: Option<String>,
    logins: Logins,
    player_keys: Vec<PlayerKeys>,
    plain: bool,
    effort: Effort,
}

/// What an asset holds.
#[derive(Clone, Debug)]
enum Contents {
    /// Shared with the packs that store them as they are.
    Bytes(Arc<Vec<u8>>),
    Stored(Stored),
}

/// A piece as a pack stores it. Compressing one takes a while, and a host with threads
/// may make many at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    /// Shared by the packs made with it, as a game's pieces may be most of the memory.
    pub bytes: Arc<Vec<u8>>,
    pub encoding: Encoding,
    /// How large the piece is once decoded.
    pub size: u64,
}

impl Stored {
    fn piece(&self, hash: Hash) -> Piece {
        Piece {
            hash,
            stored_size: self.bytes.len() as u64,
            encoding: self.encoding,
            size: self.size,
            offset: None,
        }
    }

    /// Compresses a piece where that is worth it.
    pub fn new(bytes: &[u8], kind: Kind, effort: Effort) -> Stored {
        let size = bytes.len() as u64;
        let (bytes, encoding) = encoding::encode(bytes, kind.is_compressed(), effort);
        Stored {
            bytes: Arc::new(bytes),
            encoding,
            size,
        }
    }
}

/// Why a pack cannot be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteError {
    /// An alias names an id no asset has.
    Alias { reference: String, id: String },
    /// An id cannot be written in an index: it is empty, or holds a line break.
    Id(String),
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WriteError::Alias { reference, id } => {
                write!(
                    f,
                    "`{reference}` is to stand for `{id}`, which the pack does not hold"
                )
            }
            WriteError::Id(id) => write!(f, "`{id:?}` cannot be a content id"),
        }
    }
}

impl std::error::Error for WriteError {}

fn writable(id: &str) -> bool {
    !id.is_empty() && !id.contains(['\n', '\r']) && !id.starts_with(' ')
}

impl PackBuilder {
    pub fn new() -> PackBuilder {
        PackBuilder::default()
    }

    /// Adds an asset under a content id, replacing one of the same id.
    pub fn add(&mut self, id: &str, kind: Kind, bytes: Vec<u8>) {
        self.assets
            .insert(id.to_owned(), (kind, Contents::Bytes(Arc::new(bytes))));
    }

    /// Adds an asset as [`add`](Self::add) does, its piece made already.
    pub fn add_stored(&mut self, id: &str, kind: Kind, piece: Stored) {
        self.assets
            .insert(id.to_owned(), (kind, Contents::Stored(piece)));
    }

    /// Stores every piece as it is, uncompressed: for a pack made in memory as a program
    /// starts, where the time to compress is worth more than the room.
    pub fn store_plain(&mut self) {
        self.plain = true;
    }

    /// How hard pieces are compressed: [`Effort::Small`] unless this says otherwise.
    pub fn set_effort(&mut self, effort: Effort) {
        self.effort = effort;
    }

    /// Names the game the pack is for. The name must be one line.
    pub fn set_game(&mut self, name: &str) {
        self.game = Some(name.to_owned());
    }

    /// Says the game's id and its places, of which one is the start.
    pub fn set_places(&mut self, game: u64, places: Vec<Place>) {
        self.game_id = game;
        self.places = places;
    }

    /// Says where the game's player side keeps a player's saves. The folder must be
    /// one line.
    pub fn set_saves(&mut self, saves: Saves) {
        self.saves = Some(saves);
    }

    /// Says how the game's window is.
    pub fn set_options(&mut self, options: GameOptions) {
        self.options = options;
    }

    /// Says where everybody can read the game's privacy policy.
    pub fn set_privacy_policy(&mut self, address: &str) {
        self.privacy_policy = Some(address.to_owned());
    }

    /// Says where players write to, in one line.
    pub fn set_contact(&mut self, contact: &str) {
        self.contact = Some(contact.to_owned());
    }

    /// Says how players may log in. What Google knows the game by must each be one line.
    pub fn set_logins(&mut self, logins: Logins) {
        self.logins = logins;
    }

    /// Says which keys of the game's data stores are about one player.
    pub fn set_player_keys(&mut self, keys: Vec<PlayerKeys>) {
        self.player_keys = keys;
    }

    /// Has `reference` stand for the asset `id`.
    pub fn alias(&mut self, reference: &str, id: &str) {
        self.aliases.insert(reference.to_owned(), id.to_owned());
    }

    /// The assets of one kind it has so far, each by every name it goes by. One added with
    /// its piece made already is not among them.
    pub fn named(&self, kind: Kind) -> impl Iterator<Item = (Vec<&str>, &[u8])> {
        let of_kind = self.assets.iter().filter(move |(_, asset)| asset.0 == kind);
        of_kind.filter_map(|(id, (_, contents))| {
            let Contents::Bytes(bytes) = contents else {
                return None;
            };
            let aliases = self.aliases.iter().filter(move |(_, to)| *to == id);
            let mut names = vec![id.as_str()];
            names.extend(aliases.map(|(name, _)| name.as_str()));
            Some((names, bytes.as_slice()))
        })
    }

    /// The pack, made for one build and the given sides. Assets of kinds those sides
    /// do not carry are left out.
    pub fn build(&self, build: &str, sides: Sides) -> Result<Pack, WriteError> {
        let mut pieces = BTreeMap::new();
        let mut stored = BTreeMap::new();
        let mut assets = BTreeMap::new();
        if let Some(game) = self.game.as_ref().filter(|game| !writable(game)) {
            return Err(WriteError::Id(game.clone()));
        }
        let policy = self.privacy_policy.as_ref();
        if let Some(address) = policy.filter(|address| !writable(address)) {
            return Err(WriteError::Id(address.clone()));
        }
        if let Some(saves) = self
            .saves
            .as_ref()
            .filter(|saves| !writable(saves.folder()))
        {
            return Err(WriteError::Id(saves.folder().to_owned()));
        }
        for (id, (kind, contents)) in &self.assets {
            if !writable(id) {
                return Err(WriteError::Id(id.clone()));
            }
            if !kind.sides().meet(sides) {
                continue;
            }
            let piece = match contents {
                Contents::Stored(piece) => piece.clone(),
                Contents::Bytes(bytes) if self.plain || kind.is_compressed() => Stored {
                    bytes: Arc::clone(bytes),
                    encoding: Encoding::None,
                    size: bytes.len() as u64,
                },
                Contents::Bytes(bytes) => Stored::new(bytes, *kind, self.effort),
            };
            let hash = Hash::of(&piece.bytes);
            pieces.insert(hash, piece.piece(hash));
            stored.insert(hash, piece.bytes);
            assets.insert(
                id.clone(),
                Asset {
                    kind: *kind,
                    piece: hash,
                },
            );
        }
        let mut aliases = BTreeMap::new();
        for (reference, id) in &self.aliases {
            if !writable(reference) {
                return Err(WriteError::Id(reference.clone()));
            }
            match self.assets.get(id) {
                None => {
                    return Err(WriteError::Alias {
                        reference: reference.clone(),
                        id: id.clone(),
                    })
                }
                Some(_) if assets.contains_key(id) => {
                    aliases.insert(reference.clone(), id.clone());
                }
                Some(_) => {}
            }
        }
        Ok(Pack {
            index: Index {
                build: build.to_owned(),
                sides,
                game: self.game.clone(),
                game_id: self.game_id,
                places: self.places.clone(),
                saves: self.saves.clone(),
                options: self.options,
                privacy_policy: self.privacy_policy.clone(),
                contact: self.contact.clone(),
                logins: self.logins.clone(),
                player_keys: self.player_keys.clone(),
                relay: None,
                stores: BTreeMap::new(),
                pieces,
                assets,
                aliases,
            },
            pieces: stored,
        })
    }
}

/// A pack in memory: its index and each piece's stored bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pack {
    pub index: Index,
    pub pieces: BTreeMap<Hash, Arc<Vec<u8>>>,
}

impl Pack {
    /// The pack one side is given.
    pub fn subset(&self, side: Side) -> Pack {
        self.subset_of(side, &|_| true)
    }

    /// The pack one side is given, of the kinds `wanted` says.
    pub fn subset_of(&self, side: Side, wanted: &dyn Fn(Kind) -> bool) -> Pack {
        let index = self.index.subset_of(side, wanted);
        let pieces = self
            .pieces
            .iter()
            .filter(|(hash, _)| index.pieces.contains_key(hash))
            .map(|(hash, bytes)| (*hash, Arc::clone(bytes)))
            .collect();
        Pack { index, pieces }
    }

    /// The pack with other blocks of its images: for each image's blocks by their id, these,
    /// or none. An image the pack does not have is let be.
    pub fn with_textures(&self, textures: &BTreeMap<String, Option<Stored>>) -> Pack {
        let mut pack = self.clone();
        for (id, texture) in textures {
            pack.index.assets.remove(id);
            let (of, _) = Form::split(id);
            let Some(texture) = texture
                .as_ref()
                .filter(|_| self.index.assets.contains_key(of))
            else {
                continue;
            };
            let hash = Hash::of(&texture.bytes);
            let kind = Kind::Texture;
            (pack.index.assets).insert(id.clone(), Asset { kind, piece: hash });
            (pack.index.pieces).insert(hash, texture.piece(hash));
            (pack.pieces).insert(hash, Arc::clone(&texture.bytes));
        }
        let named: BTreeSet<Hash> = (pack.index.assets.values())
            .map(|asset| asset.piece)
            .collect();
        pack.index.pieces.retain(|hash, _| named.contains(hash));
        pack.pieces.retain(|hash, _| named.contains(hash));
        pack
    }

    /// The pack without the file of each image it also holds in blocks; see
    /// [`Index::images_in_blocks_alone`].
    pub fn images_in_blocks_alone(&self) -> Pack {
        let index = self.index.images_in_blocks_alone();
        let mut pieces = self.pieces.clone();
        pieces.retain(|hash, _| index.pieces.contains_key(hash));
        Pack { index, pieces }
    }

    /// The pack without the file of each mesh it also holds ready to draw; see
    /// [`Index::meshes_ready_alone`].
    pub fn meshes_ready_alone(&self, keep: &BTreeSet<String>) -> Pack {
        let index = self.index.meshes_ready_alone(keep);
        let mut pieces = self.pieces.clone();
        pieces.retain(|hash, _| index.pieces.contains_key(hash));
        Pack { index, pieces }
    }

    /// The files of the pack laid out as a folder: each path from the folder, and
    /// its bytes. The index comes first.
    pub fn folder(&self) -> Vec<(String, Vec<u8>)> {
        self.files()
            .map(|(path, bytes)| (path, bytes.into_owned()))
            .collect()
    }

    /// The files of [`folder`](Self::folder) one at a time, each piece's bytes the pack's
    /// own.
    pub fn files(&self) -> impl Iterator<Item = (String, Cow<'_, [u8]>)> {
        let mut index = self.index.clone();
        for piece in index.pieces.values_mut() {
            piece.offset = None;
        }
        let index = (
            INDEX_PATH.to_owned(),
            Cow::Owned(index.write().into_bytes()),
        );
        let pieces = self.pieces.iter();
        let pieces = pieces.map(|(hash, bytes)| (piece_path(hash), Cow::Borrowed(&bytes[..])));
        std::iter::once(index).chain(pieces)
    }

    /// The pack as one file; see [`bundle`](crate::bundle).
    pub fn bundle(&self) -> Vec<u8> {
        let mut out = Vec::new();
        // Writing to memory does not fail.
        let _ = self.write_bundle(&mut out);
        out
    }

    /// Writes the pack as [`bundle`](Self::bundle) gives it, a piece at a time.
    pub fn write_bundle(&self, out: &mut impl Write) -> io::Result<()> {
        let mut index = self.index.clone();
        let mut index_offset = 0;
        for (hash, bytes) in &self.pieces {
            if let Some(piece) = index.pieces.get_mut(hash) {
                piece.offset = Some(index_offset);
            }
            out.write_all(bytes)?;
            index_offset += bytes.len() as u64;
        }
        let text = index.write();
        out.write_all(text.as_bytes())?;
        let index_len = text.len() as u64;
        let trailer = Trailer {
            version: VERSION as u16,
            index_offset,
            index_len,
            pack_len: index_offset + index_len + TRAILER_LEN,
        };
        out.write_all(&trailer.to_bytes())
    }
}
