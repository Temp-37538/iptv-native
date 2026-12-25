//! The threads that wait in the place of the interface's. A provider may take
//! 20 s not to answer: what asks one never holds back what is read here.
use std::io;
use zgx::background::{BackgroundPool, BackgroundTask, SpawnError};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lane {
    /// Reads and writes the database, and asks no one.
    Local,
    /// Asks a provider for what the user waits for.
    Asked,
    /// Asks a provider for what nobody waits for: a refresh takes no place
    /// from the page being opened.
    Behind,
}

pub struct Workers {
    local: BackgroundPool,
    asked: BackgroundPool,
    behind: BackgroundPool,
}

impl Workers {
    /// The last two make 4 requests at once at most: providers ban accounts
    /// that send many.
    pub fn new() -> io::Result<Self> {
        let pool = |workers| BackgroundPool::new(workers, 256);
        Ok(Self { local: pool(4)?, asked: pool(2)?, behind: pool(2)? })
    }

    /// Work whose answer is dropped before it starts is never done.
    pub fn run<T: Send + 'static>(
        &self,
        lane: Lane,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<BackgroundTask<T>, SpawnError> {
        let pool = match lane {
            Lane::Local => &self.local,
            Lane::Asked => &self.asked,
            Lane::Behind => &self.behind,
        };
        pool.spawn(work)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::mpsc::{Receiver, Sender, channel},
        time::Duration,
    };

    const SOON: Duration = Duration::from_secs(5);

    /// Work that waits for a provider which never answers, until `Sender` is
    /// dropped. The receiver hears of each that started.
    fn silent(workers: &Workers, lane: Lane, count: usize) -> (Vec<BackgroundTask<()>>, Vec<Sender<()>>, Receiver<()>) {
        let (started, starts) = channel();
        let (tasks, ends) = (0..count)
            .map(|_| {
                let (end, ended) = channel::<()>();
                let started = started.clone();
                let work = move || {
                    let _ = started.send(());
                    let _ = ended.recv();
                };
                (workers.run(lane, work).unwrap(), end)
            })
            .unzip();
        (tasks, ends, starts)
    }

    fn answers(workers: &Workers, lane: Lane) -> bool {
        let (sender, receiver) = channel();
        let _task = workers.run(lane, move || sender.send(())).unwrap();
        receiver.recv_timeout(SOON).is_ok()
    }

    #[test]
    fn the_database_never_waits_for_a_provider() {
        let workers = Workers::new().unwrap();
        let _pages = silent(&workers, Lane::Asked, 10);
        let _refreshes = silent(&workers, Lane::Behind, 10);
        assert!(answers(&workers, Lane::Local));
    }

    #[test]
    fn a_page_never_waits_for_a_refresh() {
        let workers = Workers::new().unwrap();
        let _refreshes = silent(&workers, Lane::Behind, 10);
        assert!(answers(&workers, Lane::Asked));
    }

    #[test]
    fn providers_get_four_requests_at_once_at_most() {
        let workers = Workers::new().unwrap();
        let (_pages, _ends, pages) = silent(&workers, Lane::Asked, 10);
        let (_refreshes, _others, refreshes) = silent(&workers, Lane::Behind, 10);
        for starts in [pages, refreshes] {
            assert!((0..2).all(|_| starts.recv_timeout(SOON).is_ok()));
            assert!(starts.recv_timeout(Duration::from_millis(100)).is_err());
        }
    }

    #[test]
    fn titles_left_before_their_turn_are_not_asked_for() {
        let workers = Workers::new().unwrap();
        let (_open, ends, _starts) = silent(&workers, Lane::Asked, 2);
        let (left, _others, asked) = silent(&workers, Lane::Asked, 10);
        drop(left);
        drop(ends);
        assert!(answers(&workers, Lane::Asked));
        assert!(asked.try_recv().is_err());
    }
}
