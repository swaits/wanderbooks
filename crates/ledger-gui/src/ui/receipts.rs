//! Receipts and documents rendered for the GPUI viewer: the same pure
//! renderer as the egui viewer's (crate::receipts::render and
//! render_thumb: the verifying blob store, the one PDF extractor, the
//! shared on-disk thumbnail cache), its pictures turned into GPUI images.
//!
//! ```text
//! GOAL: a tile's thumbnail and a document's pages render off the UI
//!       thread, once per blob, and stop when their tab closes.
//! SOURCE: WB-viewer (docs/receipt-store.md, Viewer); crate::receipts.
//! INVARIANTS:
//!   1. Each job runs on a thread counted in its tab's job registry, so
//!      closing the tab stops what is queued and no thumbnail is written
//!      for it (crate::receipts::render_thumb checks the stop signal).
//!   2. A blob that fails verification shows its error, never a picture.
//!   3. Nothing is read from anywhere but the books' blob store and the
//!      thumbnail cache: no remote image is ever loaded.
//!   4. When the books refresh, what was rendered from a file that has
//!      changed since it was asked for is forgotten (a render still under
//!      way too) and read, so verified, again. A file that has not changed
//!      is not rendered again.
//! ```

use crate::jobs::{Hold, Spawner, Wake};
use crate::receipts::Rendered;
use gpui::RenderImage;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::SystemTime;

/// A blob as the page draws it.
#[derive(Clone)]
pub enum Shown {
    Loading,
    Pages(Vec<Arc<RenderImage>>),
    Text { text: String, markdown: bool },
    Failed(String),
}

/// What tells a stored file from the one rendered, without reading it:
/// its size and times, and on Unix its identity and change time, which
/// no one can set back. None: not there.
type Stamp = Option<(u64, Option<SystemTime>, Option<(u64, i64, i64)>)>;

fn stamp(blob: &Path) -> Stamp {
    let m = std::fs::metadata(blob).ok()?;
    #[cfg(unix)]
    let id = {
        use std::os::unix::fs::MetadataExt;
        Some((m.ino(), m.ctime(), m.ctime_nsec()))
    };
    #[cfg(not(unix))]
    let id = None;
    Some((m.len(), m.modified().ok(), id))
}

/// The blob store's file for `sha` (docs/receipt-store.md); an id that is
/// not a SHA-256 names no file.
fn blob_path(root: &Path, sha: &str) -> PathBuf {
    match (sha.get(..2), sha.get(2..4)) {
        (Some(a), Some(b)) if sha.bytes().all(|c| c.is_ascii_hexdigit()) => {
            root.join(a).join(b).join(sha)
        }
        _ => root.to_path_buf(),
    }
}

/// One asked-for render.
struct Cached {
    shown: Shown,
    blob: PathBuf,
    /// The file as it was before the render read it.
    stamp: Stamp,
    /// The job whose answer this takes.
    ticket: u64,
}

struct Job {
    ticket: u64,
    sha: String,
    mime: String,
    root: PathBuf,
    /// Some: a thumbnail, kept in this directory when Some(Some).
    thumb: Option<Option<PathBuf>>,
}

struct Done {
    ticket: u64,
    sha: String,
    thumb: bool,
    result: Result<Rendered, String>,
}

#[derive(Default)]
struct Inner {
    full: HashMap<String, Cached>,
    thumbs: HashMap<String, Cached>,
    tickets: u64,
    queues: Option<(Sender<Job>, Sender<Job>)>,
    done: Option<Receiver<Done>>,
    spawner: Option<Spawner>,
    wake: Option<Wake>,
    thumb_dir: Option<PathBuf>,
}

/// One tab's renders. Pages ask for a blob while they draw (it is a
/// cell: drawing reads the tab's state), the tab takes what finished in
/// its pump.
#[derive(Default)]
pub struct Receipts(RefCell<Inner>);

impl Receipts {
    /// Run this tab's jobs in `spawner` (stopped when the tab closes),
    /// waking the window with `wake` when one finishes; keep thumbnails
    /// in `thumb_dir` (None: in memory only).
    pub fn attach(&self, spawner: Spawner, wake: Option<Wake>, thumb_dir: Option<PathBuf>) {
        let mut i = self.0.borrow_mut();
        i.spawner = Some(spawner);
        i.wake = wake;
        i.thumb_dir = thumb_dir;
    }

    /// Reload verifies the blobs anew. Discard the old result channel
    /// too, so a render already underway cannot repopulate the cache.
    pub(super) fn reset(&mut self) {
        let i = self.0.get_mut();
        i.queues = None;
        i.done = None;
        i.full.clear();
        i.thumbs.clear();
    }

    /// The books refreshed: forget what came from a file that has changed
    /// since (INVARIANT 4). The next draw asks for it again.
    pub(super) fn refresh(&mut self) {
        let i = self.0.get_mut();
        for map in [&mut i.full, &mut i.thumbs] {
            map.retain(|_, c| stamp(&c.blob) == c.stamp);
        }
    }

    /// A blob rendered in full, starting it if needed.
    pub fn full(&self, sha: &str, mime: &str, root: PathBuf) -> Shown {
        self.ask(sha, mime, root, false)
    }

    /// A blob's thumbnail, starting it if needed.
    pub fn thumb(&self, sha: &str, mime: &str, root: PathBuf) -> Shown {
        self.ask(sha, mime, root, true)
    }

    fn ask(&self, sha: &str, mime: &str, root: PathBuf, thumb: bool) -> Shown {
        let mut i = self.0.borrow_mut();
        let have = if thumb { &i.thumbs } else { &i.full };
        if let Some(c) = have.get(sha) {
            return c.shown.clone();
        }
        i.start();
        i.tickets += 1;
        let ticket = i.tickets;
        let dir = i.thumb_dir.clone();
        let blob = blob_path(&root, sha);
        let stamp = stamp(&blob);
        let job = Job {
            ticket,
            sha: sha.to_string(),
            mime: mime.to_string(),
            root,
            thumb: thumb.then_some(dir),
        };
        let sent = i
            .queues
            .as_ref()
            .is_some_and(|(full, thumbs)| if thumb { thumbs } else { full }.send(job).is_ok());
        let state = if sent {
            Shown::Loading
        } else {
            Shown::Failed("the viewer could not start a renderer".into())
        };
        let map = if thumb { &mut i.thumbs } else { &mut i.full };
        let cached = Cached {
            shown: state.clone(),
            blob,
            stamp,
            ticket,
        };
        map.insert(sha.to_string(), cached);
        state
    }

    /// Take what finished; whether anything did.
    pub fn pump(&self) -> bool {
        let mut i = self.0.borrow_mut();
        let Some(rx) = i.done.as_ref() else {
            return false;
        };
        let done: Vec<Done> = rx.try_iter().collect();
        let any = !done.is_empty();
        for d in done {
            let state = match d.result {
                Ok(Rendered::Text { text, markdown }) => Shown::Text { text, markdown },
                Ok(Rendered::Pages(pages)) => Shown::Pages(pages.into_iter().map(image).collect()),
                Err(e) => Shown::Failed(e),
            };
            let map = if d.thumb { &mut i.thumbs } else { &mut i.full };
            // A forgotten render's late answer is dropped.
            if let Some(c) = map.get_mut(&d.sha).filter(|c| c.ticket == d.ticket) {
                c.shown = state;
            }
        }
        any
    }

    /// Whether anything is still rendering.
    pub fn busy(&self) -> bool {
        let i = self.0.borrow();
        i.full
            .values()
            .chain(i.thumbs.values())
            .any(|c| matches!(c.shown, Shown::Loading))
    }
}

impl Inner {
    /// The workers, the first time anything is asked for.
    fn start(&mut self) {
        if self.queues.is_some() {
            return;
        }
        let spawner = self.spawner.clone().unwrap_or_default();
        let (done_tx, done) = channel();
        let n = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(2, 4));
        let full = workers(&spawner, &done_tx, self.wake.clone(), "receipt-render", n);
        let thumbs = workers(&spawner, &done_tx, self.wake.clone(), "thumb-render", 2);
        self.queues = Some((full, thumbs));
        self.done = Some(done);
    }
}

fn workers(
    spawner: &Spawner,
    done_tx: &Sender<Done>,
    wake: Option<Wake>,
    name: &str,
    n: usize,
) -> Sender<Job> {
    let (jobs, job_rx) = channel::<Job>();
    let job_rx = Arc::new(std::sync::Mutex::new(job_rx));
    for k in 0..n {
        let job_rx = job_rx.clone();
        let done_tx = done_tx.clone();
        let wake = wake.clone();
        spawner.spawn(&format!("{name}-{k}"), Hold::Free, move |stop| {
            loop {
                let Ok(job) = job_rx
                    .lock()
                    .map_err(|_| ())
                    .and_then(|rx| rx.recv().map_err(|_| ()))
                else {
                    return;
                };
                // The tab is gone: what is still queued isn't rendered.
                if stop.requested() {
                    return;
                }
                let result =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match &job.thumb {
                        Some(dir) => crate::receipts::render_thumb(
                            &job.root,
                            &job.sha,
                            &job.mime,
                            dir.as_deref(),
                            stop,
                        ),
                        None => crate::receipts::render(&job.root, &job.sha, &job.mime),
                    }))
                    .unwrap_or_else(|_| Err("the renderer crashed on this file".into()));
                if done_tx
                    .send(Done {
                        ticket: job.ticket,
                        sha: job.sha,
                        thumb: job.thumb.is_some(),
                        result,
                    })
                    .is_err()
                {
                    return;
                }
                if let Some(w) = &wake {
                    w();
                }
            }
        });
    }
    jobs
}

/// A picture as GPUI draws it (BGRA, as its renderer takes images).
fn image(mut img: image::RgbaImage) -> Arc<RenderImage> {
    for px in img.pixels_mut() {
        px.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(img)]))
}
