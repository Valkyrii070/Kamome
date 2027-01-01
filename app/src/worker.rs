//! Work that reads files or talks to a server runs on a background
//! thread, so the window never freezes. Progress and the result come back
//! to the window's thread.

use gtk::glib;
use kamome_engine::{thumbnail, Photo};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};

enum Message<P, T> {
    Progress(P),
    Done(T),
}

/// Runs `work` on a background thread. It is given a way to report
/// progress; `progress` and `done` are called on the window's thread.
pub fn run<P, T, W, G, D>(work: W, progress: G, done: D)
where
    P: Send + 'static,
    T: Send + 'static,
    W: FnOnce(&dyn Fn(P)) -> T + Send + 'static,
    G: Fn(P) + 'static,
    D: FnOnce(T) + 'static,
{
    let (tx, rx) = async_channel::unbounded::<Message<P, T>>();
    std::thread::spawn(move || {
        let report = tx.clone();
        let result = work(&move |p| {
            let _ = report.send_blocking(Message::Progress(p));
        });
        let _ = tx.send_blocking(Message::Done(result));
    });
    glib::spawn_future_local(async move {
        let mut done = Some(done);
        while let Ok(message) = rx.recv().await {
            match message {
                Message::Progress(p) => progress(p),
                Message::Done(result) => {
                    if let Some(done) = done.take() {
                        done(result);
                    }
                    break;
                }
            }
        }
    });
}

/// The thumbnails asked for and not yet started, and a way to wake a
/// worker when one is added.
type Jobs = Arc<(Mutex<Vec<(Photo, u32)>>, Condvar)>;
type Waiting = Rc<RefCell<HashMap<(i64, u32), Vec<Box<dyn FnOnce(Option<&Path>)>>>>>;

/// Makes thumbnails in the background. The picture asked for last is made
/// first, since it is the one on screen.
pub struct Thumbs {
    jobs: Jobs,
    waiting: Waiting,
}

impl Thumbs {
    pub fn new(cache: PathBuf) -> Thumbs {
        let jobs: Jobs = Arc::new((Mutex::new(Vec::new()), Condvar::new()));
        let (tx, rx) = async_channel::unbounded::<(i64, u32, Option<PathBuf>)>();
        let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(2, 4);
        for _ in 0..workers {
            let (jobs, tx, cache) = (jobs.clone(), tx.clone(), cache.clone());
            std::thread::spawn(move || loop {
                let (photo, size) = {
                    let (lock, wake) = &*jobs;
                    let Ok(mut queue) = lock.lock() else { return };
                    loop {
                        if let Some(job) = queue.pop() {
                            break job;
                        }
                        queue = match wake.wait(queue) {
                            Ok(queue) => queue,
                            Err(_) => return,
                        };
                    }
                };
                let made = thumbnail(&cache, &photo, size).ok();
                if tx.send_blocking((photo.id, size, made)).is_err() {
                    return;
                }
            });
        }
        let waiting: Waiting = Rc::new(RefCell::new(HashMap::new()));
        let theirs = waiting.clone();
        glib::spawn_future_local(async move {
            while let Ok((id, size, made)) = rx.recv().await {
                let callbacks = theirs.borrow_mut().remove(&(id, size)).unwrap_or_default();
                for callback in callbacks {
                    callback(made.as_deref());
                }
            }
        });
        Thumbs { jobs, waiting }
    }

    /// Asks for a photo's thumbnail; `ready` is called with the file, or
    /// with nothing when the photo cannot be shown.
    pub fn request(&self, photo: &Photo, size: u32, ready: impl FnOnce(Option<&Path>) + 'static) {
        let mut waiting = self.waiting.borrow_mut();
        let first = !waiting.contains_key(&(photo.id, size));
        waiting.entry((photo.id, size)).or_default().push(Box::new(ready));
        drop(waiting);
        if first {
            let (lock, wake) = &*self.jobs;
            if let Ok(mut queue) = lock.lock() {
                queue.push((photo.clone(), size));
                wake.notify_one();
            }
        }
    }

    /// Drops everything asked for and not yet made: the view changed.
    pub fn forget(&self) {
        if let Ok(mut queue) = self.jobs.0.lock() {
            queue.clear();
        }
        self.waiting.borrow_mut().clear();
    }
}
