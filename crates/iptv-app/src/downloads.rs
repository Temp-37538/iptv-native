//! Downloads of pictures: a few at once, and a host that does not answer never
//! holds up the others.
use std::{
    collections::{HashMap, VecDeque},
    future::poll_fn,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Condvar, Mutex, Weak},
    task::{Poll, Waker},
};

/// Downloads at once, all hosts together.
const WORKERS: usize = 6;
/// Among them, those that may wait on hosts not known to answer.
const UNSURE: usize = 4;
/// Hosts remembered: logos can come from thousands.
const HOSTS: usize = 256;

type Fetch<T> = Box<dyn FnOnce(&dyn Fn()) -> Result<T, String> + Send>;

/// In the order they are served.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Trust {
    Answers,
    #[default]
    New,
    Silent,
}

#[derive(Default)]
struct Host {
    trust: Trust,
    running: usize,
}

struct Job<T> {
    host: String,
    fetch: Fetch<T>,
    reply: Weak<Mutex<Reply<T>>>,
}

struct Reply<T> {
    result: Option<Result<T, String>>,
    waker: Option<Waker>,
}

struct State<T> {
    jobs: VecDeque<Job<T>>,
    hosts: HashMap<String, Host>,
}

impl<T> State<T> {
    /// The next job that may run. A host not known to answer gets one request
    /// at a time: the first answer opens it to the others.
    fn next(&mut self) -> Option<Job<T>> {
        // Nobody waits any more for what has scrolled away.
        self.jobs.retain(|job| job.reply.strong_count() > 0);
        let unsure: usize = self.hosts.values().filter(|host| host.trust != Trust::Answers).map(|h| h.running).sum();
        let ready = self.jobs.iter().enumerate().filter_map(|(index, job)| {
            let (trust, running) = self.hosts.get(&job.host).map_or_else(Default::default, |h| (h.trust, h.running));
            (trust == Trust::Answers || running == 0 && unsure < UNSURE).then_some((trust, index))
        });
        let (_, index) = ready.min()?;
        let job = self.jobs.remove(index)?;
        if self.hosts.len() >= HOSTS {
            self.hosts.retain(|_, host| host.running > 0);
        }
        self.hosts.entry(job.host.clone()).or_default().running += 1;
        Some(job)
    }
}

struct Shared<T> {
    state: Mutex<State<T>>,
    changed: Condvar,
}

impl<T> Shared<T> {
    fn work(&self) {
        let mut state = self.state.lock().unwrap();
        loop {
            let Some(Job { host, fetch, reply }) = state.next() else {
                state = self.changed.wait(state).unwrap();
                continue;
            };
            drop(state);
            let answered = || {
                if let Some(host) = self.state.lock().unwrap().hosts.get_mut(&host) {
                    host.trust = Trust::Answers;
                }
                self.changed.notify_all();
            };
            let heard = std::cell::Cell::new(false);
            let result = catch_unwind(AssertUnwindSafe(|| {
                fetch(&|| {
                    heard.set(true);
                    answered();
                })
            }))
            .unwrap_or_else(|_| Err("panicked".into()));
            let silent = result.is_err() && !heard.get();
            if let Some(reply) = reply.upgrade() {
                let waker = {
                    let mut reply = reply.lock().unwrap();
                    reply.result = Some(result);
                    reply.waker.take()
                };
                waker.into_iter().for_each(Waker::wake);
            }
            state = self.state.lock().unwrap();
            if let Some(host) = state.hosts.get_mut(&host) {
                host.running -= 1;
                if silent {
                    host.trust = Trust::Silent;
                }
            }
            self.changed.notify_all();
        }
    }
}

/// Lives as long as the app: its threads are never stopped.
pub struct Downloads<T>(Arc<Shared<T>>);

impl<T> Clone for Downloads<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: Send + 'static> Downloads<T> {
    pub fn new() -> std::io::Result<Self> {
        let state = State { jobs: VecDeque::new(), hosts: HashMap::new() };
        let shared = Arc::new(Shared { state: Mutex::new(state), changed: Condvar::new() });
        for _ in 0..WORKERS {
            let shared = shared.clone();
            std::thread::Builder::new().name("pictures".into()).spawn(move || shared.work())?;
        }
        Ok(Self(shared))
    }

    /// Runs `fetch` when it is the turn of `address`. It calls what it is given
    /// as soon as the host answers. Dropping the future leaves the queue.
    pub fn run<F: FnOnce(&dyn Fn()) -> Result<T, String> + Send + 'static>(
        &self,
        address: &str,
        fetch: F,
    ) -> impl Future<Output = Result<T, String>> + use<T, F> {
        let reply = Arc::new(Mutex::new(Reply { result: None, waker: None }));
        let host = address.split('/').nth(2).unwrap_or_default().to_owned();
        let job = Job { host, fetch: Box::new(fetch), reply: Arc::downgrade(&reply) };
        self.0.state.lock().unwrap().jobs.push_back(job);
        self.0.changed.notify_one();
        poll_fn(move |cx| {
            let mut reply = reply.lock().unwrap();
            if let Some(result) = reply.result.take() {
                return Poll::Ready(result);
            }
            reply.waker = Some(cx.waker().clone());
            Poll::Pending
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::mpsc::{Receiver, Sender, channel},
        time::Duration,
    };
    use zgx::task::{LocalExecutor, TaskHandle};

    const SOON: Duration = Duration::from_secs(5);
    const NEVER: Duration = Duration::from_millis(100);

    /// Downloads that say when they start, then wait to be told how they end.
    struct Bench {
        downloads: Downloads<()>,
        tasks: LocalExecutor,
        started: (Sender<Started>, Receiver<Started>),
    }

    type Started = (String, Sender<bool>);

    impl Bench {
        fn new() -> Self {
            Self { downloads: Downloads::new().unwrap(), tasks: LocalExecutor::new(), started: channel() }
        }

        fn ask(&mut self, address: &str) -> TaskHandle {
            let (started, name) = (self.started.0.clone(), address.to_owned());
            let download = self.downloads.run(address, move |answered| {
                let (end, ended) = channel();
                started.send((name, end)).unwrap();
                match ended.recv() {
                    Ok(true) => {
                        answered();
                        // Held until the test lets go of it.
                        let _ = ended.recv();
                        Ok(())
                    }
                    _ => Err("no answer".into()),
                }
            });
            self.tasks.spawn_scoped(async move {
                let _ = download.await;
            })
        }

        fn next(&self) -> Started {
            self.started.1.recv_timeout(SOON).expect("nothing starts")
        }

        fn nothing_starts(&self) {
            assert!(self.started.1.recv_timeout(NEVER).is_err());
        }
    }

    #[test]
    fn a_silent_host_holds_one_download_and_the_others_go_on() {
        let mut bench = Bench::new();
        let _dead: Vec<_> = (0..20).map(|n| bench.ask(&format!("http://dead.test/{n}"))).collect();
        let held = bench.next();
        bench.nothing_starts();
        let _good: Vec<_> = (0..20).map(|n| bench.ask(&format!("http://good.test/{n}"))).collect();
        for _ in 0..20 {
            let (name, end) = bench.next();
            assert!(name.starts_with("http://good.test/"), "{name}");
            end.send(true).unwrap();
        }
        // Given up on, it is still asked, one at a time, and opens once back.
        held.1.send(false).unwrap();
        let (_, back) = bench.next();
        bench.nothing_starts();
        back.send(true).unwrap();
        let _running: Vec<_> = (0..WORKERS - 1).map(|_| bench.next()).collect();
        bench.nothing_starts();
    }

    #[test]
    fn many_silent_hosts_leave_room_for_those_that_answer() {
        let mut bench = Bench::new();
        let _first = bench.ask("http://good.test/first");
        bench.next().1.send(true).unwrap();
        let _dead: Vec<_> = (0..20).map(|n| bench.ask(&format!("http://dead{n}.test/"))).collect();
        let _held: Vec<_> = (0..UNSURE).map(|_| bench.next()).collect();
        bench.nothing_starts();
        let _good = bench.ask("http://good.test/second");
        assert_eq!(bench.next().0, "http://good.test/second");
    }

    #[test]
    fn what_nobody_waits_for_any_more_is_not_downloaded() {
        let mut bench = Bench::new();
        let _shown = bench.ask("http://host.test/shown");
        let held = bench.next();
        let passed: Vec<_> = (0..1000).map(|n| bench.ask(&format!("http://host.test/{n}"))).collect();
        drop(passed);
        bench.tasks.tick();
        let _last = bench.ask("http://host.test/last");
        held.1.send(true).unwrap();
        assert_eq!(bench.next().0, "http://host.test/last");
        bench.nothing_starts();
    }

    #[test]
    fn a_panic_costs_no_worker() {
        let downloads = Downloads::<()>::new().unwrap();
        let mut tasks = LocalExecutor::new();
        let (done, results) = channel();
        for _ in 0..2 * WORKERS {
            let (download, done) = (downloads.run("http://host.test/", |_| panic!("on purpose")), done.clone());
            tasks.spawn(async move { done.send(download.await).unwrap() });
        }
        let mut left = 2 * WORKERS;
        let started = std::time::Instant::now();
        while left > 0 && started.elapsed() < SOON {
            tasks.tick();
            left -= results.try_iter().inspect(|result| assert!(result.is_err())).count();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(left, 0);
    }

    #[test]
    fn the_hosts_remembered_are_bounded() {
        let mut state = State::<()> { jobs: VecDeque::new(), hosts: HashMap::new() };
        let reply = Arc::new(Mutex::new(Reply { result: None, waker: None }));
        for n in 0..3 * HOSTS {
            let (host, reply) = (n.to_string(), Arc::downgrade(&reply));
            state.jobs.push_back(Job { host: host.clone(), fetch: Box::new(|_| Ok(())), reply });
            assert!(state.next().is_some());
            state.hosts.get_mut(&host).unwrap().running = 0;
        }
        assert!(state.hosts.len() <= HOSTS);
    }
}
