//! What the loaders of one game were asked for and what became of it, told by all of them
//! to one place.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use crate::hash::Hash;
use crate::index::Index;
use crate::loader::Location;

/// The most the assets fetched ahead of need may hold, in bytes, before the one fetched
/// first is let go.
const MOST_AHEAD: usize = 128 * 1024 * 1024;

/// How far the fetch of an asset has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchState {
    Loading,
    Come,
    /// It cannot be had.
    Failed,
}

/// Where a game's loaders say what they fetch. A copy is the same place.
#[derive(Clone, Default)]
pub struct Fetches(Rc<RefCell<Told>>);

#[derive(Default)]
struct Told {
    states: HashMap<String, FetchState>,
    changes: Vec<(String, FetchState)>,
    /// How many loaders wait for each asset.
    pending: HashMap<String, usize>,
    ahead: Ahead,
    /// The index of each pack they read.
    indexes: Vec<(Location, Rc<Index>)>,
}

/// What was fetched ahead of need and no loader has asked for since. A game preloads its
/// assets by the thousand, so each is found by its id and by its piece without a look at
/// the others.
#[derive(Default)]
struct Ahead {
    /// Each by its place in the order they came.
    kept: BTreeMap<u64, Kept>,
    by_id: HashMap<String, u64>,
    /// The last of each piece.
    by_piece: HashMap<Hash, u64>,
    next: u64,
    held: usize,
}

struct Kept {
    id: String,
    piece: Option<Hash>,
    bytes: Vec<u8>,
}

impl Ahead {
    fn keep(&mut self, kept: Kept) {
        if let Some(at) = self.by_id.get(&kept.id) {
            self.remove(*at);
        }
        let at = self.next;
        self.next += 1;
        self.held += kept.bytes.len();
        self.by_id.insert(kept.id.clone(), at);
        if let Some(piece) = kept.piece {
            self.by_piece.insert(piece, at);
        }
        self.kept.insert(at, kept);
        while self.held > MOST_AHEAD {
            let Some(first) = self.kept.keys().next().copied() else {
                break;
            };
            self.remove(first);
        }
    }

    fn remove(&mut self, at: u64) -> Option<Vec<u8>> {
        let gone = self.kept.remove(&at)?;
        self.held -= gone.bytes.len();
        self.by_id.remove(&gone.id);
        if let Some(piece) = gone.piece {
            if self.by_piece.get(&piece) == Some(&at) {
                self.by_piece.remove(&piece);
            }
        }
        Some(gone.bytes)
    }
}

impl Fetches {
    /// How far the asset an id names has come, or `None` if nobody asked for it.
    pub fn state(&self, id: &str) -> Option<FetchState> {
        self.0.borrow().states.get(id).copied()
    }

    /// The assets whose state changed since the last call, in the order they did.
    pub fn take_changes(&self) -> Vec<(String, FetchState)> {
        std::mem::take(&mut self.0.borrow_mut().changes)
    }

    /// How many assets are asked for and have not come.
    pub fn pending(&self) -> usize {
        self.0.borrow().pending.len()
    }

    /// Keeps an asset fetched ahead of need, for the first loader that asks for it by this
    /// id or by another that `index`, the pack's, says is of the same bytes.
    pub fn keep(&self, id: String, index: Option<&Index>, bytes: Vec<u8>) {
        let piece = piece_of(&id, index);
        let ahead = &mut self.0.borrow_mut().ahead;
        ahead.keep(Kept { id, piece, bytes });
    }

    /// Takes an asset that was fetched ahead of need, by the same id or by another that
    /// `index` says is of the same bytes.
    pub(crate) fn take(&self, id: &str, index: Option<&Index>) -> Option<Vec<u8>> {
        let ahead = &mut self.0.borrow_mut().ahead;
        if ahead.kept.is_empty() {
            return None;
        }
        let same = || ahead.by_piece.get(&piece_of(id, index)?);
        let at = *ahead.by_id.get(id).or_else(same)?;
        ahead.remove(at)
    }

    /// The index of the pack there, if one of the loaders has read it.
    pub(crate) fn index_of(&self, location: &Location) -> Option<Rc<Index>> {
        let told = self.0.borrow();
        let known = told.indexes.iter().find(|(of, _)| of == location);
        known.map(|(_, index)| Rc::clone(index))
    }

    pub(crate) fn keep_index(&self, location: &Location, index: &Rc<Index>) {
        let indexes = &mut self.0.borrow_mut().indexes;
        indexes.retain(|(of, _)| of != location);
        indexes.push((location.clone(), Rc::clone(index)));
    }

    pub(crate) fn begun(&self, id: &str) {
        let mut told = self.0.borrow_mut();
        *told.pending.entry(id.to_owned()).or_default() += 1;
        // One that has come once does not go back for another loader's sake.
        if told.states.get(id) != Some(&FetchState::Come) {
            told.set(id, FetchState::Loading);
        }
    }

    pub(crate) fn ended(&self, id: &str, came: bool) {
        let mut told = self.0.borrow_mut();
        if let Some(left) = told.pending.get_mut(id) {
            *left -= 1;
            if *left == 0 {
                told.pending.remove(id);
            }
        }
        let state = if came {
            FetchState::Come
        } else {
            FetchState::Failed
        };
        told.set(id, state);
    }
}

/// The piece of the pack an id names, as far as its index is here.
fn piece_of(id: &str, index: Option<&Index>) -> Option<Hash> {
    Some(index?.resolve(id)?.1.piece)
}

impl Told {
    fn set(&mut self, id: &str, state: FetchState) {
        if self.states.insert(id.to_owned(), state) != Some(state) {
            self.changes.push((id.to_owned(), state));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Kind, LoadError, Loader, Location, MemoryFetch, PackBuilder, Side};

    fn loaders() -> (Fetches, Loader, Loader) {
        let mut builder = PackBuilder::new();
        builder.add("placewright://a", Kind::Image, vec![1, 2, 3]);
        let pack = builder.build("b", Side::Client.into()).unwrap();
        let fetches = Fetches::default();
        let loader = || {
            let mut fetch = MemoryFetch::new();
            fetch.insert_folder("p", pack.folder());
            Loader::new(Box::new(fetch), Location::Folder("p".to_owned())).report_to(&fetches)
        };
        (fetches.clone(), loader(), loader())
    }

    #[test]
    fn every_loader_tells_the_same_place() {
        let (fetches, mut one, mut two) = loaders();
        assert_eq!(fetches.state("placewright://a"), None);
        one.request("placewright://a");
        two.request("placewright://a");
        two.request("placewright://none");
        assert_eq!(fetches.pending(), 2);
        assert_eq!(fetches.state("placewright://a"), Some(FetchState::Loading));
        one.poll(0.0);
        assert_eq!(fetches.pending(), 2);
        two.poll(0.0);
        assert_eq!(fetches.pending(), 0);
        let told = |id: &str, state| (id.to_owned(), state);
        assert_eq!(
            fetches.take_changes(),
            [
                told("placewright://a", FetchState::Loading),
                told("placewright://none", FetchState::Loading),
                told("placewright://a", FetchState::Come),
                told("placewright://none", FetchState::Failed),
            ]
        );
        assert_eq!(fetches.take_changes(), []);
    }

    #[test]
    fn the_index_is_read_by_one_loader_for_all() {
        let (_, mut one, mut two) = loaders();
        one.poll(0.0);
        two.request("placewright://a");
        assert_eq!(two.poll(0.0)[0].result, Ok(vec![1, 2, 3]));
        let at = |loader: &Loader| loader.index().map(std::ptr::from_ref);
        assert!(at(&one).is_some());
        assert_eq!(at(&one), at(&two));
        // One of another build does not take it.
        let (fetches, mut one, two) = loaders();
        one.poll(0.0);
        let mut two = two.report_to(&fetches).expect_build("other");
        two.request("placewright://a");
        let came = two.poll(0.0);
        assert!(matches!(came[0].result, Err(LoadError::WrongBuild { .. })));
    }

    #[test]
    fn what_was_fetched_ahead_is_given_once_without_a_fetch() {
        let (fetches, mut one, _) = loaders();
        fetches.keep("placewright://ahead".to_owned(), None, vec![7]);
        one.request("placewright://ahead");
        let came = one.poll(0.0);
        assert_eq!(came[0].result, Ok(vec![7]));
        // It is in no pack, so the next time it is not had.
        one.request("placewright://ahead");
        assert!(one.poll(0.0)[0].result.is_err());
        // The first kept is let go first.
        fetches.keep("x".to_owned(), None, vec![0; MOST_AHEAD]);
        fetches.keep("y".to_owned(), None, vec![0; 10]);
        assert_eq!(fetches.take("x", None), None);
        assert_eq!(fetches.take("y", None), Some(vec![0; 10]));
        // One kept again is the later alone.
        fetches.keep("z".to_owned(), None, vec![1]);
        fetches.keep("z".to_owned(), None, vec![2]);
        assert_eq!(fetches.take("z", None), Some(vec![2]));
        assert_eq!(fetches.take("z", None), None);
        assert_eq!(fetches.0.borrow().ahead.held, 0);
    }

    #[test]
    fn what_was_fetched_ahead_is_given_by_another_id_of_the_same_bytes() {
        let mut builder = PackBuilder::new();
        for id in ["placewright://a", "placewright://b", "placewright://c"] {
            let bytes = if id.ends_with('c') { 9 } else { 7 };
            builder.add(id, Kind::Image, vec![bytes; 4]);
        }
        let pack = builder.build("b", Side::Client.into()).unwrap();
        let mut fetch = MemoryFetch::new();
        fetch.insert_folder("p", pack.folder());
        let mut loader = Loader::new(Box::new(fetch), Location::Folder("p".to_owned()));
        loader.poll(0.0);
        let index = loader.index();
        assert!(index.is_some());
        let fetches = Fetches::default();
        fetches.keep("placewright://a".to_owned(), index, vec![7; 4]);
        assert_eq!(fetches.take("placewright://c", index), None);
        assert_eq!(fetches.take("placewright://b", index), Some(vec![7; 4]));
        assert_eq!(fetches.take("placewright://a", index), None);
    }
}
