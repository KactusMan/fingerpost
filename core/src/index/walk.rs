//! Lists folders. A listing already carries every file's size and dates, so files are never opened.

use std::ffi::{OsStr, OsString};
use std::io::{Error, Result};
use std::mem::offset_of;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};

use headroom_core::places::verbatim;
use headroom_core::sys;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, GetLastError, HANDLE,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAGS_AND_ATTRIBUTES, FILE_FULL_DIR_INFO,
    FILE_LIST_DIRECTORY, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FileFullDirectoryInfo, GetFileInformationByHandleEx, OPEN_EXISTING,
};
use windows::core::PCWSTR;

use super::tree::{Found, ROOT, Tree};

const ATTR_HIDDEN: u32 = 0x2;
const ATTR_FOLDER: u32 = 0x10;
/// Set in the tag of links that stand for another place: junctions and symlinks, but not cloud folders.
const NAME_SURROGATE: u32 = 0x2000_0000;

pub struct Handle(pub HANDLE);

// SAFETY: a Windows handle may be used and closed from any thread.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and is closed only here.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn open_folder(path: &Path, extra: FILE_FLAGS_AND_ATTRIBUTES) -> Result<Handle> {
    let name = sys::wide(path);
    // SAFETY: `name` ends with a zero and outlives the call.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(name.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | extra,
            None,
        )
    };
    match handle {
        Ok(handle) => Ok(Handle(handle)),
        Err(_) => Err(Error::last_os_error()),
    }
}

fn left_out(name: &OsStr) -> bool {
    name.eq_ignore_ascii_case("$recycle.bin")
        || name.eq_ignore_ascii_case("system volume information")
}

/// What is directly inside a folder, given in its `\\?\` form.
pub fn list(path: &Path) -> Result<Vec<Found>> {
    let folder = open_folder(path, FILE_FLAGS_AND_ATTRIBUTES(0))?;
    let mut found = Vec::new();
    // u64s, because the records must start on 8-byte boundaries.
    let mut buffer = vec![0u64; 8192];
    let bytes = buffer.len() * 8;
    loop {
        // SAFETY: the buffer is writable for `bytes` bytes.
        let more = unsafe {
            GetFileInformationByHandleEx(
                folder.0,
                FileFullDirectoryInfo,
                buffer.as_mut_ptr().cast(),
                bytes as u32,
            )
        };
        if more.is_err() {
            // SAFETY: only reads this thread's last error.
            return match unsafe { GetLastError() } {
                ERROR_NO_MORE_FILES | ERROR_FILE_NOT_FOUND => Ok(found),
                error => Err(Error::from_raw_os_error(error.0 as i32)),
            };
        }
        let mut at = 0;
        loop {
            // SAFETY: Windows filled the buffer with a chain of aligned records, each followed by its name.
            let (info, name) = unsafe {
                let record = buffer.as_ptr().cast::<u8>().add(at);
                let info = &*record.cast::<FILE_FULL_DIR_INFO>();
                let name = record
                    .add(offset_of!(FILE_FULL_DIR_INFO, FileName))
                    .cast::<u16>();
                (
                    info,
                    std::slice::from_raw_parts(name, info.FileNameLength as usize / 2),
                )
            };
            found.extend(read(info, name));
            if info.NextEntryOffset == 0 {
                break;
            }
            at += info.NextEntryOffset as usize;
        }
    }
}

fn read(info: &FILE_FULL_DIR_INFO, name: &[u16]) -> Option<Found> {
    const DOT: u16 = b'.' as u16;
    let attributes = info.FileAttributes;
    // For links, the field for extended attributes holds the kind of link instead.
    let link = attributes & sys::ATTR_REPARSE != 0 && info.EaSize & NAME_SURROGATE != 0;
    if link || matches!(name, [DOT] | [DOT, DOT]) {
        return None;
    }
    let name = OsString::from_wide(name);
    let is_dir = attributes & ATTR_FOLDER != 0;
    if is_dir && left_out(&name) {
        return None;
    }
    let size = if is_dir || attributes & sys::ATTR_CLOUD_ONLY != 0 {
        0
    } else if attributes & (sys::ATTR_COMPRESSED | sys::ATTR_SPARSE) != 0 {
        info.EndOfFile.min(info.AllocationSize)
    } else {
        info.EndOfFile
    };
    let time = |ticks: i64| sys::from_filetime(ticks.max(0) as u64).unwrap_or(0);
    let mut used = time(info.CreationTime).max(time(info.LastWriteTime));
    if !is_dir {
        // Listing a folder counts as reading it, so for folders this would only record our own visit.
        used = used.max(time(info.LastAccessTime));
    }
    Some(Found {
        name,
        is_dir,
        hidden: attributes & ATTR_HIDDEN != 0,
        size: size.max(0) as u64,
        modified: time(info.LastWriteTime),
        used: used.clamp(0, i64::from(u32::MAX)) as u32,
    })
}

struct State {
    tree: Tree,
    waiting: Vec<(u32, PathBuf)>,
    busy: usize,
    idle: usize,
}

/// Lists everything below a folder. `files` counts up along the way. `None` if cancelled.
pub fn walk(top: &Path, workers: usize, cancel: &AtomicBool, files: &AtomicU64) -> Option<Tree> {
    let state = Mutex::new(State {
        tree: Tree::new(top.to_path_buf()),
        waiting: vec![(ROOT, verbatim(top))],
        busy: 0,
        idle: 0,
    });
    let wake = Condvar::new();
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| work(&state, &wake, cancel, files));
        }
    });
    let mut tree = state.into_inner().unwrap().tree;
    if cancel.load(Relaxed) {
        return None;
    }
    tree.add_up();
    Some(tree)
}

fn work(state: &Mutex<State>, wake: &Condvar, cancel: &AtomicBool, files: &AtomicU64) {
    let mut now = state.lock().unwrap();
    loop {
        if cancel.load(Relaxed) || now.waiting.is_empty() && now.busy == 0 {
            wake.notify_all();
            return;
        }
        let Some((id, path)) = now.waiting.pop() else {
            now.idle += 1;
            now = wake.wait(now).unwrap();
            now.idle -= 1;
            continue;
        };
        now.busy += 1;
        drop(now);

        let found = list(&path).unwrap_or_default();
        files.fetch_add(found.iter().filter(|f| !f.is_dir).count() as u64, Relaxed);

        now = state.lock().unwrap();
        let before = now.waiting.len();
        for item in &found {
            let child = now.tree.push(id, item);
            if item.is_dir {
                now.waiting.push((child, below(&path, &item.name)));
            }
        }
        now.busy -= 1;
        // This thread takes one itself.
        for _ in 0..now.idle.min((now.waiting.len() - before).saturating_sub(1)) {
            wake.notify_one();
        }
    }
}

/// Joins without `Path::join`'s special treatment of some names.
fn below(path: &Path, name: &OsStr) -> PathBuf {
    let mut full = OsString::with_capacity(path.as_os_str().len() + name.len() + 1);
    full.push(path);
    if !full.as_encoded_bytes().ends_with(b"\\") {
        full.push("\\");
    }
    full.push(name);
    full.into()
}
