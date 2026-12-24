//! How far the reading of a catalogue is, told while it goes on.
use crate::{Error, Result, catalog::Catalog, model::Kind};
use std::{
    ops::ControlFlow,
    time::{Duration, Instant},
};

/// Often enough for a count to be seen going up.
const EVERY: Duration = Duration::from_millis(40);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Step {
    /// The account is being checked, or the file asked for.
    #[default]
    Connecting,
    /// One part of an Xtream catalogue, the parts coming one after the other.
    Part(Kind),
    /// An M3U file, where all the parts are mixed.
    File,
    /// All is read and goes to the database.
    Saving,
}

/// What was read so far: titles that will be kept, not lines or bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Progress {
    pub step: Step,
    pub live: usize,
    pub movies: usize,
    pub series: usize,
}

impl Progress {
    pub(crate) fn of(step: Step, catalog: &Catalog) -> Self {
        let [live, movies, series] = Kind::ALL.map(|kind| catalog.listing(kind).rows.len());
        Self { step, live, movies, series }
    }

    pub fn count(&self, kind: Kind) -> usize {
        match kind {
            Kind::Live => self.live,
            Kind::Movie => self.movies,
            Kind::Series => self.series,
        }
    }

    pub fn total(&self) -> usize {
        self.live + self.movies + self.series
    }
}

/// Tells the caller how far it is, and stops when it answers so.
pub(crate) struct Meter<'a> {
    tell: &'a mut dyn FnMut(Progress) -> ControlFlow<()>,
    told: Instant,
}

impl<'a> Meter<'a> {
    pub fn new(tell: &'a mut dyn FnMut(Progress) -> ControlFlow<()>) -> Self {
        Self { tell, told: Instant::now() }
    }

    pub fn tell(&mut self, progress: Progress) -> Result<()> {
        self.told = Instant::now();
        match (self.tell)(progress) {
            ControlFlow::Continue(()) => Ok(()),
            ControlFlow::Break(()) => Err(Error::Stopped),
        }
    }

    /// Lets `pause` go by, unless it is to stop.
    pub fn wait(&mut self, pause: Duration, progress: Progress) -> Result<()> {
        let start = Instant::now();
        loop {
            self.tell(progress)?;
            let left = pause.saturating_sub(start.elapsed());
            if left.is_zero() {
                return Ok(());
            }
            std::thread::sleep(left.min(EVERY));
        }
    }

    /// The same as `tell`, unless it was told an instant ago.
    pub fn tick(&mut self, progress: impl FnOnce() -> Progress) -> Result<()> {
        if self.told.elapsed() < EVERY { Ok(()) } else { self.tell(progress()) }
    }
}
