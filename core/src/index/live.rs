//! Keeps one drive's tree in step with the disk.
//!
//! Windows says which folders changed. Those are listed again and compared, which gives the right
//! answer however many changes were made in between and in whatever order.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::io::ErrorKind;
use std::mem::offset_of;
use std::os::windows::ffi::OsStringExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::SyncSender;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard};
use std::time::{Duration, Instant};

use headroom_core::places::{drive_letter, parts, verbatim};
use headroom_core::sys;
use windows::Win32::Foundation::{ERROR_NOTIFY_ENUM_DIR, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForMultipleObjects};
use windows::core::PCWSTR;

use super::tree::{Found, News, ROOT, Tree, fold};
use super::walk::{Handle, list, open_folder, walk};

const DEBOUNCE: Duration = Duration::from_millis(300);
/// Past this many changed folders it is simpler to look at all of them.
const TOO_MANY: usize = 50_000;
/// Folders checked again in one go after losing track, between looks at newer changes.
const RESCAN: usize = 2_000;

#[derive(Default)]
struct Pending {
    /// Changed folders, relative to the root, with the lower-case names that came or went in each.
    folders: HashMap<PathBuf, HashSet<String>>,
    /// Windows dropped some changes, so any folder may be out of date.
    lost: bool,
    since: Option<Instant>,
}

pub struct Volume {
    pub root: PathBuf,
    root_parts: Vec<String>,
    pub letter: Option<char>,
    /// `None` until built, and if the root doesn't exist.
    tree: RwLock<Option<Tree>>,
    pub files: AtomicU64,
    pending: Mutex<Pending>,
    wake: Condvar,
}

impl Volume {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root_parts: parts(&root),
            letter: drive_letter(&root),
            root,
            tree: RwLock::new(None),
            files: AtomicU64::new(0),
            pending: Mutex::default(),
            wake: Condvar::new(),
        }
    }

    pub fn read(&self) -> RwLockReadGuard<'_, Option<Tree>> {
        self.tree.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self, change: impl FnOnce(&mut Option<Tree>)) {
        let mut tree = self.tree.write().unwrap_or_else(PoisonError::into_inner);
        change(&mut tree);
        self.files
            .store(tree.as_ref().map_or(0, |t| t.files), Relaxed);
    }

    /// The names leading from this root down to `path`. `None` if it is somewhere else.
    pub fn names<'a>(&self, path: &'a Path) -> Option<Vec<&'a OsStr>> {
        if !parts(path).starts_with(&self.root_parts) {
            return None;
        }
        let mut names = Vec::new();
        for part in path.components() {
            match part {
                Component::Normal(name) => names.push(name),
                Component::ParentDir => return None,
                _ => {}
            }
        }
        let prefix = matches!(path.components().next(), Some(Component::Prefix(_)));
        names.drain(..self.root_parts.len() - usize::from(prefix));
        Some(names)
    }

    /// Returns false if it was stopped before the end.
    pub fn build(&self, stopped: &AtomicBool) -> bool {
        let workers = std::thread::available_parallelism()
            .map_or(4, |n| n.get())
            .min(8);
        let Some(mut tree) = walk(&self.root, workers, stopped, &self.files) else {
            return false;
        };
        tree.shrink();
        let there = verbatim(&self.root).is_dir();
        self.write(|slot| *slot = there.then_some(tree));
        true
    }

    pub fn wake(&self) {
        drop(self.pending());
        self.wake.notify_all();
    }

    fn pending(&self) -> MutexGuard<'_, Pending> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn note(&self, add: impl FnOnce(&mut Pending)) {
        let mut pending = self.pending();
        add(&mut pending);
        if pending.folders.len() > TOO_MANY {
            pending.lost = true;
        }
        if pending.lost {
            pending.folders.clear();
        }
        pending.since.get_or_insert_with(Instant::now);
        self.wake.notify_all();
    }

    /// Notes changes until stopped. Sends on `ready` once nothing can be missed any more.
    pub fn watch(&self, stop: &Handle, ready: SyncSender<()>) {
        let watched = self.watch_until(stop, ready);
        if watched.is_err() {
            // Most likely the root itself went away.
            self.note(|p| {
                p.folders.entry(PathBuf::new()).or_default();
            });
        }
    }

    fn watch_until(&self, stop: &Handle, ready: SyncSender<()>) -> windows::core::Result<()> {
        let folder = open_folder(&verbatim(&self.root), FILE_FLAG_OVERLAPPED)?;
        // SAFETY: plain call; the handle is closed by `Handle`.
        let event = Handle(unsafe { CreateEventW(None, false, false, PCWSTR::null())? });
        let mut buffer = vec![0u32; 64 * 1024];
        loop {
            let mut overlapped = OVERLAPPED {
                hEvent: event.0,
                ..Default::default()
            };
            let mut bytes = 0;
            // SAFETY: `buffer` and `overlapped` stay put until the read has finished, which every path
            // below waits for.
            let result = unsafe {
                ReadDirectoryChangesW(
                    folder.0,
                    buffer.as_mut_ptr().cast(),
                    (buffer.len() * 4) as u32,
                    true,
                    FILE_NOTIFY_CHANGE_FILE_NAME
                        | FILE_NOTIFY_CHANGE_DIR_NAME
                        | FILE_NOTIFY_CHANGE_ATTRIBUTES
                        | FILE_NOTIFY_CHANGE_SIZE
                        | FILE_NOTIFY_CHANGE_LAST_WRITE,
                    None,
                    Some(&mut overlapped),
                    None,
                )
                .and_then(|()| {
                    let _ = ready.try_send(());
                    if WaitForMultipleObjects(&[stop.0, event.0], false, INFINITE) == WAIT_OBJECT_0
                    {
                        let _ = CancelIoEx(folder.0, Some(&overlapped));
                        let _ = GetOverlappedResult(folder.0, &overlapped, &mut bytes, true);
                        return Ok(false);
                    }
                    GetOverlappedResult(folder.0, &overlapped, &mut bytes, true).map(|()| true)
                })
            };
            match result {
                Ok(false) => return Ok(()),
                Ok(true) if bytes > 0 => self.note(|p| read_changes(&buffer, p)),
                Err(e) if e.code() != ERROR_NOTIFY_ENUM_DIR.to_hresult() => return Err(e),
                // More changed than fits in the buffer.
                _ => self.note(|p| p.lost = true),
            }
        }
    }

    /// Applies changes until stopped, handing on the folders that turned out different.
    pub fn follow(&self, stopped: &AtomicBool, on_change: &(dyn Fn(Vec<PathBuf>) + Send + Sync)) {
        let mut pause = DEBOUNCE;
        // After losing track: the folders still to check, last first.
        let mut unchecked: Vec<u32> = Vec::new();
        while let Some(pending) = self.next_batch(stopped, pause, !unchecked.is_empty()) {
            let started = Instant::now();
            let mut changed = self.catch_up(pending, &mut unchecked, stopped);
            let mut seen = HashSet::new();
            changed.retain(|path| seen.insert(path.clone()));
            if !changed.is_empty() && !stopped.load(Relaxed) {
                on_change(changed);
            }
            // Never spend more than a fifth of the time on a drive that is being hammered.
            pause = (started.elapsed() * 4).clamp(DEBOUNCE, DEBOUNCE * 10);
        }
    }

    fn next_batch(&self, stopped: &AtomicBool, pause: Duration, busy: bool) -> Option<Pending> {
        let mut pending = self.pending();
        loop {
            if stopped.load(Relaxed) {
                return None;
            }
            pending = match pending.since.map(|since| since.elapsed()) {
                Some(waited) if !busy && waited < pause => {
                    let left = pause - waited;
                    self.wake
                        .wait_timeout(pending, left)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
                None if !busy => self
                    .wake
                    .wait(pending)
                    .unwrap_or_else(PoisonError::into_inner),
                _ => return Some(std::mem::take(&mut pending)),
            };
        }
    }

    fn catch_up(
        &self,
        pending: Pending,
        unchecked: &mut Vec<u32>,
        stopped: &AtomicBool,
    ) -> Vec<PathBuf> {
        let Some(known) = self.read().as_ref().map(Tree::len) else {
            return Vec::new();
        };
        let mut changed = Vec::new();
        let mut folders: Vec<_> = pending.folders.into_iter().collect();
        // Outer folders first: listing one often brings in or removes the others.
        folders.sort_by_cached_key(|(path, _)| path.components().count());
        for (path, moved) in &folders {
            // Anything newer was listed a moment ago, after these changes were made.
            if let Some(id) = self.locate(path).filter(|&id| id < known) {
                changed.extend(self.refresh(id, moved, stopped));
            }
        }

        if pending.lost
            && let Some(tree) = &*self.read()
        {
            // Those already waiting stay first in line, or a busy drive might never get to them.
            let waiting: HashSet<u32> = unchecked.iter().copied().collect();
            let others = tree.dirs.iter().rev().copied();
            let mut all: Vec<u32> = others
                .filter(|d| tree.get(*d).alive() && !waiting.contains(d))
                .collect();
            all.append(unchecked);
            *unchecked = all;
        }
        let rest = unchecked.len().saturating_sub(RESCAN);
        changed.extend(self.recheck(&unchecked.split_off(rest), stopped));

        // Clearing out renumbers everything, so it waits until no numbers are being held.
        if unchecked.is_empty() && self.read().as_ref().is_some_and(Tree::wasteful) {
            // Only this thread changes the tree, so it can't move on between copy and swap.
            let smaller = self.read().as_ref().map(Tree::compacted);
            self.write(|tree| *tree = smaller);
        }
        changed
    }

    fn locate(&self, path: &Path) -> Option<u32> {
        let find = |path: &Path| self.read().as_ref()?.folder(path.iter());
        find(path).or_else(|| {
            // Windows may name a folder by its old-style short name, such as PROGRA~1.
            let short = path.as_os_str().as_encoded_bytes().contains(&b'~');
            find(&short.then(|| long_name(&self.root, path))??)
        })
    }

    fn recheck(&self, folders: &[u32], stopped: &AtomicBool) -> Vec<PathBuf> {
        if folders.is_empty() {
            return Vec::new();
        }
        let none = &HashSet::new();
        std::thread::scope(|scope| {
            let threads: Vec<_> = folders
                .rchunks(folders.len().div_ceil(4))
                .map(|part| {
                    scope.spawn(move || -> Vec<PathBuf> {
                        part.iter()
                            .rev()
                            .flat_map(|&id| self.refresh(id, none, stopped))
                            .collect()
                    })
                })
                .collect();
            threads
                .into_iter()
                .flat_map(|t| t.join().expect("rescan thread panicked"))
                .collect()
        })
    }

    /// Lists one folder again. `moved` holds names that came or went there: a folder still called the
    /// same may be a different one by now. Returns the folders that changed, including removed ones.
    fn refresh(&self, id: u32, moved: &HashSet<String>, stopped: &AtomicBool) -> Vec<PathBuf> {
        if stopped.load(Relaxed) {
            return Vec::new();
        }
        let path = match self.read().as_ref().filter(|t| t.get(id).alive()) {
            Some(tree) => tree.path(id),
            None => return Vec::new(),
        };
        let listing = match list(&verbatim(&path)) {
            Ok(listing) => listing,
            Err(e) if id == ROOT && e.kind() == ErrorKind::NotFound => Vec::new(),
            // If it was removed, the folder above it says so too.
            Err(_) => return Vec::new(),
        };

        let mut news = News::default();
        let mut changed = vec![path.clone()];
        {
            let tree = self.read();
            let Some(tree) = tree.as_ref().filter(|t| t.get(id).alive()) else {
                return Vec::new();
            };
            let mut before: HashMap<&OsStr, u32> = tree
                .children(id)
                .map(|child| (tree.name(child), child))
                .collect();
            for found in listing {
                let same = before.get(&*found.name).copied().filter(|&child| {
                    tree.get(child).is_dir() == found.is_dir
                        && !(found.is_dir && moved.contains(&fold(&found.name.to_string_lossy())))
                });
                match same {
                    None => news.added.push((found, None)),
                    Some(child) => {
                        before.remove(&*found.name);
                        if tree.differs(child, &found) {
                            news.changed.push((child, found));
                        }
                    }
                }
            }
            news.gone.extend(before.into_values());
            let gone = news.gone.iter().filter(|&&gone| tree.get(gone).is_dir());
            changed.extend(gone.map(|&gone| tree.path(gone)));
        }
        if news.gone.is_empty() && news.changed.is_empty() && news.added.is_empty() {
            return Vec::new();
        }
        for (Found { name, is_dir, .. }, inside) in &mut news.added {
            if *is_dir {
                *inside = walk(&path.join(name), 4, stopped, &AtomicU64::new(0));
                if inside.is_none() {
                    return Vec::new();
                }
            }
        }
        self.write(|tree| {
            // A rescan on another thread may have removed it meanwhile.
            if let Some(tree) = tree.as_mut().filter(|t| t.get(id).alive()) {
                tree.apply(id, &news);
            }
        });
        changed
    }
}

fn read_changes(buffer: &[u32], pending: &mut Pending) {
    let mut at = 0;
    loop {
        // SAFETY: Windows filled the buffer with a chain of aligned records, each followed by its name.
        let (next, action, name) = unsafe {
            let record = buffer.as_ptr().cast::<u8>().add(at);
            let info = &*record.cast::<FILE_NOTIFY_INFORMATION>();
            let name = record
                .add(offset_of!(FILE_NOTIFY_INFORMATION, FileName))
                .cast::<u16>();
            let name = std::slice::from_raw_parts(name, info.FileNameLength as usize / 2);
            (info.NextEntryOffset as usize, info.Action, name)
        };
        let path = PathBuf::from(OsString::from_wide(name));
        if let (Some(folder), Some(name)) = (path.parent(), path.file_name()) {
            if !pending.folders.contains_key(folder) {
                pending.folders.insert(folder.to_path_buf(), HashSet::new());
            }
            if action != FILE_ACTION_MODIFIED
                && let Some(moved) = pending.folders.get_mut(folder)
            {
                moved.insert(fold(&name.to_string_lossy()));
            }
        }
        if next == 0 {
            return;
        }
        at += next;
    }
}

fn long_name(root: &Path, path: &Path) -> Option<PathBuf> {
    let root = verbatim(root);
    let short = sys::wide(&root.join(path));
    let mut long = vec![0u16; 32_768];
    // SAFETY: `short` ends with a zero, and the buffer's length is passed along with it.
    let len = unsafe { GetLongPathNameW(PCWSTR(short.as_ptr()), Some(&mut long)) } as usize;
    let long = PathBuf::from(OsString::from_wide(
        long.get(..len).filter(|l| !l.is_empty())?,
    ));
    Some(long.strip_prefix(&root).ok()?.to_path_buf())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::types::{Kind, Query};

    /// Everything the tree holds, with its totals.
    fn contents(volume: &Volume) -> (Vec<(PathBuf, u64)>, [u64; 8], u64) {
        let guard = volume.read();
        let tree = guard.as_ref().unwrap();
        let alive = (0..tree.len()).filter(|&id| tree.get(id).alive());
        let mut all: Vec<_> = alive.map(|id| (tree.path(id), tree.get(id).size)).collect();
        all.sort();
        (all, tree.kinds, tree.files)
    }

    fn built(root: &Path) -> Volume {
        let volume = Volume::new(root.to_path_buf());
        assert!(volume.build(&AtomicBool::new(false)));
        volume
    }

    #[test]
    fn finds_every_change_again_after_losing_track() {
        let temp = tempfile::Builder::new()
            .prefix("fingerpost-")
            .tempdir()
            .unwrap();
        let root = temp.path();
        for name in ["a", "b", "c"] {
            fs::create_dir_all(root.join(name).join("deep")).unwrap();
            fs::write(root.join(name).join("deep").join("one.txt"), name).unwrap();
        }
        let volume = built(root);

        fs::rename(root.join("a"), root.join("old")).unwrap();
        fs::rename(root.join("b"), root.join("a")).unwrap();
        fs::write(root.join(r"a\deep\one.txt"), "much longer than before").unwrap();
        fs::write(root.join(r"c\deep\two.jpg"), "picture").unwrap();
        volume.note(|p| p.lost = true);
        volume.note(|p| read_nothing(p));

        let stopped = AtomicBool::new(false);
        let mut unchecked = Vec::new();
        let pending = volume.next_batch(&stopped, DEBOUNCE, false).unwrap();
        assert!(pending.lost && pending.folders.is_empty());
        let changed = volume.catch_up(pending, &mut unchecked, &stopped);
        assert!(unchecked.is_empty());
        assert!(changed.contains(&root.join(r"c\deep")));
        assert_eq!(contents(&volume), contents(&built(root)));
    }

    fn read_nothing(pending: &mut Pending) {
        pending.folders.entry(PathBuf::from("a")).or_default();
    }

    #[test]
    fn clearing_out_removed_entries_changes_nothing_else() {
        let temp = tempfile::Builder::new()
            .prefix("fingerpost-")
            .tempdir()
            .unwrap();
        let root = temp.path();
        for i in 0..20 {
            let folder = root.join(format!("Folder {i}"));
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join("Ünique Käse.TXT"), vec![0; i]).unwrap();
        }
        let volume = built(root);
        for i in 0..10 {
            fs::remove_dir_all(root.join(format!("Folder {i}"))).unwrap();
        }
        volume.refresh(ROOT, &HashSet::new(), &AtomicBool::new(false));
        let before = contents(&volume);
        let smaller = volume.read().as_ref().unwrap().compacted();
        assert_eq!(smaller.len(), 21);
        volume.write(|tree| *tree = Some(smaller));
        assert_eq!(contents(&volume), before);
        assert_eq!(contents(&volume), contents(&built(root)));

        let query = Query {
            text: "käse".into(),
            kind: Some(Kind::Document),
            ..Query::default()
        };
        let guard = volume.read();
        assert_eq!(
            super::super::search::find(&[guard.as_ref().unwrap()], &query).0,
            10
        );
    }
}
