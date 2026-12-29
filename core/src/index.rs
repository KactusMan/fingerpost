//! Every file on the drives, held in memory for folder sizes and search, and kept up to date.

mod live;
mod search;
mod tree;
mod walk;

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use headroom_core::places::within;
use windows::Win32::System::Threading::{CreateEventW, SetEvent};
use windows::core::PCWSTR;

use crate::types::{Kind, Match, Progress, Query};
use live::Volume;
use tree::Tree;
use walk::Handle;

pub struct Index {
    shared: Arc<Shared>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

struct Shared {
    volumes: Vec<Volume>,
    stopped: AtomicBool,
    stop: Handle,
    /// Drives still being built.
    building: Mutex<usize>,
    built: Condvar,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inside {
    pub files: u64,
    pub folders: u64,
    pub size: u64,
    pub biggest: Option<Match>,
    pub pictures: Vec<Match>,
}

impl Index {
    /// Starts building in the background and returns at once.
    ///
    /// `on_progress` is called about 5 times a second while building, and once with `ready` set.
    /// `on_change` is called with folders whose contents changed on disk, including ones that are gone.
    pub fn start(
        roots: Vec<PathBuf>,
        on_progress: impl Fn(Progress) + Send + Sync + 'static,
        on_change: impl Fn(Vec<PathBuf>) + Send + Sync + 'static,
    ) -> Arc<Self> {
        let mut kept: Vec<PathBuf> = Vec::new();
        for root in roots {
            let root = std::path::absolute(&root).unwrap_or(root);
            if !kept.iter().any(|k| within(&root, k)) {
                kept.retain(|k| !within(k, &root));
                kept.push(root);
            }
        }
        // SAFETY: plain call; the handle is closed by `Handle`.
        let stop = unsafe { CreateEventW(None, true, false, PCWSTR::null()) };
        let shared = Arc::new(Shared {
            building: Mutex::new(kept.len()),
            volumes: kept.into_iter().map(Volume::new).collect(),
            stopped: AtomicBool::new(false),
            stop: Handle(stop.expect("Windows can create an event")),
            built: Condvar::new(),
        });

        let on_change = Arc::new(on_change);
        let mut threads = Vec::new();
        for drive in 0..shared.volumes.len() {
            // Watching starts before building, so nothing that changes meanwhile is missed.
            let (ready, watching) = sync_channel(1);
            let ours = shared.clone();
            threads.push(thread::spawn(move || {
                ours.volumes[drive].watch(&ours.stop, ready)
            }));
            let (ours, on_change) = (shared.clone(), on_change.clone());
            threads.push(thread::spawn(move || {
                // An error means this root can't be watched, but it can still be searched.
                let _ = watching.recv();
                if ours.volumes[drive].build(&ours.stopped) {
                    *ours.building() -= 1;
                    ours.built.notify_all();
                    ours.volumes[drive].follow(&ours.stopped, &*on_change);
                }
            }));
        }
        let ours = shared.clone();
        threads.push(thread::spawn(move || ours.report(on_progress)));
        Arc::new(Self {
            shared,
            threads: Mutex::new(threads),
        })
    }

    pub fn progress(&self) -> Progress {
        self.shared.progress()
    }

    /// Size of everything below a folder. `None` until its drive is ready or if it isn't indexed.
    pub fn folder_size(&self, path: &Path) -> Option<u64> {
        self.at(path, |tree, id| tree.get(id).size)
    }

    /// Sizes of the folders directly inside `path`, keyed by lower-case name.
    pub fn child_sizes(&self, path: &Path) -> HashMap<String, u64> {
        self.at(path, |tree, id| {
            tree.children(id)
                .filter(|&child| tree.get(child).is_dir())
                .map(|child| {
                    (
                        tree.name(child).to_string_lossy().to_lowercase(),
                        tree.get(child).size,
                    )
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// What is below a folder, with its biggest file and up to `pictures` of its newest pictures and
    /// videos.
    pub fn look_inside(&self, path: &Path, pictures: usize) -> Option<Inside> {
        self.at(path, |tree, top| {
            let mut inside = Inside {
                size: tree.get(top).size,
                ..Inside::default()
            };
            let mut biggest: Option<(u64, u32)> = None;
            let mut newest = BinaryHeap::new();
            let mut waiting = vec![top];
            while let Some(folder) = waiting.pop() {
                for id in tree.children(folder) {
                    let entry = tree.get(id);
                    if entry.is_dir() {
                        inside.folders += 1;
                        waiting.push(id);
                        continue;
                    }
                    inside.files += 1;
                    biggest = biggest.max(Some((entry.size, id)));
                    if matches!(entry.kind, Kind::Picture | Kind::Video) {
                        newest.push(Reverse((entry.modified, id)));
                        if newest.len() > pictures {
                            newest.pop();
                        }
                    }
                }
            }
            inside.biggest = biggest.map(|(_, id)| tree.to_match(id));
            let newest = newest.into_sorted_vec();
            inside.pictures = newest
                .into_iter()
                .map(|Reverse((_, id))| tree.to_match(id))
                .collect();
            inside
        })
    }

    /// How many things match, and the best `query.limit` of them (200 if that is zero). A query with
    /// neither text nor filters matches nothing.
    pub fn find(&self, query: &Query) -> (usize, Vec<Match>) {
        let guards: Vec<_> = self.shared.volumes.iter().map(Volume::read).collect();
        let trees: Vec<&Tree> = guards.iter().filter_map(|g| g.as_ref()).collect();
        search::find(&trees, query)
    }

    /// Space used per kind on one drive, largest first.
    pub fn by_kind(&self, letter: char) -> Vec<(Kind, u64)> {
        const KINDS: [Kind; 8] = [
            Kind::Folder,
            Kind::Picture,
            Kind::Video,
            Kind::Audio,
            Kind::Document,
            Kind::Archive,
            Kind::Program,
            Kind::Other,
        ];
        let letter = Some(letter.to_ascii_uppercase());
        let mut totals = [0; 8];
        for volume in self.shared.volumes.iter().filter(|v| v.letter == letter) {
            if let Some(tree) = &*volume.read() {
                for kind in KINDS {
                    totals[kind as usize] += tree.kinds[kind as usize];
                }
            }
        }
        let mut used: Vec<_> = KINDS
            .into_iter()
            .map(|k| (k, totals[k as usize]))
            .filter(|&(_, size)| size > 0)
            .collect();
        used.sort_by_key(|&(_, size)| Reverse(size));
        used
    }

    /// Ends every background thread and waits for them. What is already indexed can still be searched.
    pub fn stop(&self) {
        self.shared.stopped.store(true, Relaxed);
        // SAFETY: the event lives as long as `shared`.
        unsafe {
            let _ = SetEvent(self.shared.stop.0);
        }
        drop(self.shared.building());
        self.shared.built.notify_all();
        for volume in &self.shared.volumes {
            volume.wake();
        }
        let threads =
            std::mem::take(&mut *self.threads.lock().unwrap_or_else(PoisonError::into_inner));
        for thread in threads {
            // A callback may be the one stopping us, and a thread can't wait for itself.
            if thread.thread().id() != thread::current().id() {
                let _ = thread.join();
            }
        }
    }

    fn at<T>(&self, path: &Path, read: impl FnOnce(&Tree, u32) -> T) -> Option<T> {
        let (volume, names) = self
            .shared
            .volumes
            .iter()
            .find_map(|v| Some((v, v.names(path)?)))?;
        let tree = volume.read();
        let tree = tree.as_ref()?;
        Some(read(tree, tree.folder(names)?))
    }
}

impl Drop for Index {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Shared {
    fn building(&self) -> MutexGuard<'_, usize> {
        self.building.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn progress(&self) -> Progress {
        let ready = *self.building() == 0;
        Progress {
            ready,
            files: self.volumes.iter().map(|v| v.files.load(Relaxed)).sum(),
        }
    }

    fn report(&self, on_progress: impl Fn(Progress)) {
        loop {
            let waiting = |left: &mut usize| *left > 0 && !self.stopped.load(Relaxed);
            drop(self.built.wait_timeout_while(
                self.building(),
                Duration::from_millis(200),
                waiting,
            ));
            if self.stopped.load(Relaxed) {
                return;
            }
            let progress = self.progress();
            let ready = progress.ready;
            on_progress(progress);
            if ready {
                return;
            }
        }
    }
}
