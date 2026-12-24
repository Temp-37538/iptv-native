//! Messages from a worker thread to the interface's thread.
use std::{
    collections::VecDeque,
    future::poll_fn,
    sync::{Arc, Mutex},
    task::{Poll, Waker},
};

struct Queue<T> {
    items: VecDeque<T>,
    waker: Option<Waker>,
    closed: bool,
}

pub struct Sender<T>(Arc<Mutex<Queue<T>>>);
pub struct Receiver<T>(Arc<Mutex<Queue<T>>>);

pub fn channel<T>() -> (Sender<T>, Receiver<T>) {
    let queue = Arc::new(Mutex::new(Queue { items: VecDeque::new(), waker: None, closed: false }));
    (Sender(queue.clone()), Receiver(queue))
}

impl<T> Sender<T> {
    pub fn send(&self, item: T) {
        let waker = {
            let mut queue = self.0.lock().unwrap();
            queue.items.push_back(item);
            queue.waker.take()
        };
        waker.inspect(Waker::wake_by_ref);
    }
}

impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        let waker = {
            // Also dropped by a worker that panicked.
            let mut queue = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            queue.closed = true;
            queue.waker.take()
        };
        waker.inspect(Waker::wake_by_ref);
    }
}

impl<T> Receiver<T> {
    /// The next message already there.
    pub fn ready(&self) -> Option<T> {
        self.0.lock().unwrap().items.pop_front()
    }

    /// The next message; `None` once the sender is gone and all are read.
    pub async fn next(&self) -> Option<T> {
        poll_fn(|cx| {
            let mut queue = self.0.lock().unwrap();
            if let Some(item) = queue.items.pop_front() {
                return Poll::Ready(Some(item));
            }
            if queue.closed {
                return Poll::Ready(None);
            }
            queue.waker = Some(cx.waker().clone());
            Poll::Pending
        })
        .await
    }
}
