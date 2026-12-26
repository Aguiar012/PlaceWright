//! The chunks of the terrain's body made on the host's other threads: meshed, and their
//! triangles sorted for rays and contacts, which is nearly all of the work.

use std::collections::{BTreeSet, VecDeque};
use std::fmt;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use placewright_terrain::{Grid, Mesher};

use super::{ground, SlotSurfaces};
use crate::world::{MadePiece, MeshDesc};

/// What a host runs a piece of work with, away from its steps.
pub type Runner = Box<dyn Fn(Box<dyn FnOnce() + Send>)>;

/// The most chunks one piece of work makes: neighbours share most of the voxels copied
/// for it.
pub(crate) const CHUNKS_A_JOB: usize = 16;

/// The most pieces of work under way at once.
const AT_ONCE: usize = 4;

/// Chunks, each by its place and made ready for the world.
type Made = Vec<([i32; 3], MadePiece)>;

/// The chunks being made and those made that wait to be put into the world.
#[derive(Default)]
pub(crate) struct Making {
    runner: Option<Runner>,
    /// The work under way: the chunks it makes, and where they come from.
    jobs: Vec<(Vec<[i32; 3]>, Receiver<Made>)>,
    made: VecDeque<([i32; 3], MadePiece)>,
    /// The chunks of both.
    held: BTreeSet<[i32; 3]>,
}

impl fmt::Debug for Making {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Making")
            .field("held", &self.held)
            .finish_non_exhaustive()
    }
}

impl Making {
    pub(crate) fn make_with(&mut self, runner: Runner) {
        self.runner = Some(runner);
    }

    pub(crate) fn is_given_a_runner(&self) -> bool {
        self.runner.is_some()
    }

    /// Forgets every chunk: the terrain they are of is gone.
    pub(crate) fn clear(&mut self) {
        self.jobs.clear();
        self.made.clear();
        self.held.clear();
    }

    /// How many chunks are being made or wait to be put into the world.
    pub(crate) fn len(&self) -> usize {
        self.held.len()
    }

    pub(crate) fn holds(&self, chunk: [i32; 3]) -> bool {
        self.held.contains(&chunk)
    }

    pub(crate) fn has_room(&self) -> bool {
        self.jobs.len() < AT_ONCE
    }

    /// Whether a chunk is made and waits to be [taken](Self::take).
    pub(crate) fn has_made(&mut self) -> bool {
        let (made, held) = (&mut self.made, &mut self.held);
        self.jobs
            .retain(|(chunks, coming)| match coming.try_recv() {
                Ok(come) => {
                    made.extend(come);
                    false
                }
                Err(TryRecvError::Empty) => true,
                // The work failed: its chunks stay as they were.
                Err(TryRecvError::Disconnected) => {
                    for chunk in chunks {
                        held.remove(chunk);
                    }
                    false
                }
            });
        !self.made.is_empty()
    }

    pub(crate) fn take(&mut self) -> Option<([i32; 3], MadePiece)> {
        let (chunk, piece) = self.made.pop_front()?;
        self.held.remove(&chunk);
        Some((chunk, piece))
    }

    /// Has `chunks` made as `grid` has them now.
    pub(crate) fn start(
        &mut self,
        grid: &Grid,
        chunks: Vec<[i32; 3]>,
        made_of: SlotSurfaces,
        make: fn(Vec<MeshDesc>) -> MadePiece,
    ) {
        let Some(runner) = &self.runner else {
            return;
        };
        self.held.extend(&chunks);
        let near = grid.around(&chunks);
        let (sender, coming) = channel();
        let theirs = chunks.clone();
        runner(Box::new(move || {
            let mut mesher = Mesher::new();
            let made = theirs.into_iter().map(|chunk| {
                let surfaces = ground(&mut mesher, &near, chunk, &made_of);
                (chunk, make(surfaces))
            });
            // A world that is gone wants nothing.
            let _ = sender.send(made.collect());
        }));
        self.jobs.push((chunks, coming));
    }
}
