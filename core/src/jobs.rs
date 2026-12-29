//! Copying, moving and recycling. The rule above all others: never lose a file.
//!
//! A copy is written under a temporary name and only gets its real name once complete. Nothing is
//! overwritten, and an original is removed only after its copy has been checked.

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::fs;
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use headroom_core::explain::{self, Advice};
use headroom_core::places::{Places, parts, same, shown, verbatim, within};
use headroom_core::{recycle, sys};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::*;
use windows::core::PCWSTR;

use crate::types::{Action, Clash, Job, Problem, State};
use crate::undo::{Step, UndoLog};

const KEEP: usize = 20;
const PART: &str = ".fingerpost-part";
const TELL_EVERY: Duration = Duration::from_millis(125);

const SHARING_VIOLATION: u32 = 32;
const LOCK_VIOLATION: u32 = 33;
const FILE_EXISTS: u32 = 80;
const ALREADY_EXISTS: u32 = 183;
const ABORTED: u32 = 1235;

const GONE: &str = "It's no longer there.";
const IN_THE_WAY: &str = "Something with the same name is already there.";
const LINK: &str = "It's a link to somewhere else, so it was left alone.";

/// A lock that survives a panic elsewhere: the data behind it is always whole.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---------------------------------------------------------------------------------------------
// Small steps on the disk, shared with undo.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What {
    File,
    Folder,
    Link,
}

/// What is at `path`, without following it if it is a link. `None` if nothing is there.
pub(crate) fn what(path: &Path) -> Option<What> {
    let kind = fs::symlink_metadata(verbatim(path)).ok()?.file_type();
    Some(match (kind.is_symlink(), kind.is_dir()) {
        (true, _) => What::Link,
        (_, true) => What::Folder,
        _ => What::File,
    })
}

/// Enough to notice that a file has changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    size: u64,
    changed: u64,
}

pub(crate) fn mark(path: &Path) -> io::Result<Mark> {
    fs::symlink_metadata(verbatim(path)).map(|m| Mark {
        size: m.file_size(),
        changed: m.last_write_time(),
    })
}

pub(crate) fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || shown(path).trim_end_matches('\\').to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

fn code_of(error: &windows::core::Error) -> u32 {
    error.code().0 as u32 & 0xffff
}

fn io_code(error: &io::Error) -> u32 {
    error.raw_os_error().unwrap_or(0) as u32
}

/// Gives something a new name or place on the same drive. Never overwrites.
pub(crate) fn rename_only(from: &Path, to: &Path) -> Result<(), u32> {
    let (from, to) = (sys::wide(&verbatim(from)), sys::wide(&verbatim(to)));
    unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVE_FILE_FLAGS(0),
        )
    }
    .map_err(|e| code_of(&e))
}

fn set_attributes(path: &Path, attributes: u32) {
    let name = sys::wide(&verbatim(path));
    let _ =
        unsafe { SetFileAttributesW(PCWSTR(name.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(attributes)) };
}

/// Runs `action`, lifting the read-only flag if that is what stands in its way.
fn despite_read_only(path: &Path, action: impl Fn(&Path) -> io::Result<()>) -> io::Result<()> {
    let long = verbatim(path);
    let result = action(&long);
    let attributes = fs::symlink_metadata(&long).map_or(0, |m| m.file_attributes());
    if result.is_ok() || attributes & FILE_ATTRIBUTE_READONLY.0 == 0 {
        return result;
    }
    set_attributes(path, attributes & !FILE_ATTRIBUTE_READONLY.0);
    let second = action(&long);
    if fs::symlink_metadata(&long).is_ok() {
        set_attributes(path, attributes);
    }
    second
}

/// Only for copies this program has just made itself.
fn discard(path: &Path) {
    let _ = despite_read_only(path, |p| fs::remove_file(p));
}

/// Windows refuses this when the folder has anything in it, which is the point.
pub(crate) fn remove_if_empty(path: &Path) -> bool {
    despite_read_only(path, |p| fs::remove_dir(p)).is_ok()
}

/// The first unused name of the form `photo (2).jpg`.
pub(crate) fn free_name(folder: &Path, name: &str, whole: bool) -> PathBuf {
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 && !whole => name.split_at(dot),
        _ => (name, ""),
    };
    (2u32..)
        .map(|n| folder.join(format!("{stem} ({n}){ext}")))
        .find(|p| what(p).is_none())
        .unwrap_or_default()
}

fn part_name(near: &Path) -> PathBuf {
    let folder = near.parent().unwrap_or(near);
    // A name can hold 255 characters, and the ending has to fit too.
    let mut stem = name_of(near);
    while stem.encode_utf16().count() > 220 {
        stem.pop();
    }
    let plain = folder.join(format!("{stem}{PART}"));
    if what(&plain).is_none() {
        return plain;
    }
    (2u32..)
        .map(|n| folder.join(format!("{stem}.{n}{PART}")))
        .find(|p| what(p).is_none())
        .unwrap_or_default()
}

/// Programs that have this file, or something in this folder, open.
fn holders(path: &Path) -> Vec<String> {
    let ask = |file: &Path| {
        let short = file.as_os_str().len() < 260;
        sys::open_in(&if short {
            file.to_path_buf()
        } else {
            verbatim(file)
        })
    };
    if what(path) != Some(What::Folder) {
        return ask(path);
    }
    let mut waiting = vec![path.to_path_buf()];
    let mut left = 2000;
    while let Some(folder) = waiting.pop() {
        for entry in fs::read_dir(verbatim(&folder))
            .into_iter()
            .flatten()
            .flatten()
        {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let here = folder.join(entry.file_name());
            if kind.is_dir() {
                waiting.push(here);
            } else if kind.is_file() {
                let alone = fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(verbatim(&here));
                if alone.is_err_and(|e| io_code(&e) == SHARING_VIOLATION) {
                    return ask(&here);
                }
                left -= 1;
                if left == 0 {
                    return Vec::new();
                }
            }
        }
    }
    Vec::new()
}

fn open_elsewhere(names: &[String]) -> String {
    match names {
        [] => "It's open in another program. Close it there and try again.".into(),
        [one] => format!("It's open in {one}. Close it there and try again."),
        [most @ .., last] => format!(
            "It's open in {} and {last}. Close it there and try again.",
            most.join(", ")
        ),
    }
}

/// A Windows error in plain words.
pub(crate) fn why(code: u32, path: &Path) -> String {
    let text = match code {
        SHARING_VIOLATION | LOCK_VIOLATION => return open_elsewhere(&holders(path)),
        // Windows also says "access denied" when a file inside a folder is open.
        5 => {
            let names = if what(path) == Some(What::Folder) {
                holders(path)
            } else {
                Vec::new()
            };
            if !names.is_empty() {
                return open_elsewhere(&names);
            }
            "Windows doesn't allow this change here. It may need an administrator."
        }
        2 | 3 => GONE,
        FILE_EXISTS | ALREADY_EXISTS => IN_THE_WAY,
        39 | 112 => "The drive is full.",
        223 => "The file is too big for the way that drive is set up.",
        19 => "The drive is protected against changes.",
        123 | 206 => "The name is too long, or has characters that don't work there.",
        17 => "It's on a different drive, which wasn't expected here. Try again.",
        21 | 55 | 64 | 433 | 1167 => "The drive was disconnected.",
        23 | 1117 => "The drive couldn't read or write it. The drive may be failing.",
        _ => {
            let message = io::Error::from_raw_os_error(code as i32).to_string();
            let message = message
                .split(" (os error")
                .next()
                .unwrap_or_default()
                .trim_end_matches('.');
            return format!("Windows reported a problem: {message}.");
        }
    };
    text.into()
}

fn why_io(error: &io::Error, path: &Path) -> String {
    why(io_code(error), path)
}

enum Stop {
    Cancelled,
    Failed(String),
}

impl From<String> for Stop {
    fn from(why: String) -> Self {
        Self::Failed(why)
    }
}

/// Hears how many bytes of a file are done. Answers false to stop.
type Tick<'a> = &'a dyn Fn(u64) -> bool;

struct Watch<'a> {
    tick: Tick<'a>,
    cancelled: AtomicBool,
}

unsafe extern "system" fn on_progress(
    _: i64,
    done: i64,
    _: i64,
    _: i64,
    _: u32,
    _: LPPROGRESS_ROUTINE_CALLBACK_REASON,
    _: HANDLE,
    _: HANDLE,
    data: *const c_void,
) -> COPYPROGRESSROUTINE_PROGRESS {
    let watch = unsafe { &*data.cast::<Watch>() };
    // A panic must not travel through Windows' own code.
    match catch_unwind(AssertUnwindSafe(|| (watch.tick)(done as u64))) {
        Ok(true) => PROGRESS_CONTINUE,
        Ok(false) => {
            watch.cancelled.store(true, Ordering::Relaxed);
            PROGRESS_CANCEL
        }
        Err(_) => PROGRESS_CANCEL,
    }
}

/// Copies a file to a temporary name beside `near`, and checks the result.
fn fetch(from: &Path, near: &Path, flush: bool, tick: Tick) -> Result<(PathBuf, Mark), Stop> {
    let before = mark(from).map_err(|e| why_io(&e, from))?;
    let part = part_name(near);
    let watch = Watch {
        tick,
        cancelled: AtomicBool::new(false),
    };
    let (source, target) = (sys::wide(&verbatim(from)), sys::wide(&verbatim(&part)));
    let copied = unsafe {
        CopyFileExW(
            PCWSTR(source.as_ptr()),
            PCWSTR(target.as_ptr()),
            Some(on_progress),
            Some((&raw const watch).cast()),
            None,
            COPY_FILE_FAIL_IF_EXISTS,
        )
    };
    if let Err(error) = copied {
        let code = code_of(&error);
        if code != FILE_EXISTS {
            discard(&part);
        }
        return Err(match code {
            ABORTED if watch.cancelled.into_inner() => Stop::Cancelled,
            ABORTED => Stop::Failed("The copy stopped unexpectedly.".into()),
            _ => Stop::Failed(why(code, from)),
        });
    }
    let checked = || -> Result<(), String> {
        if flush {
            let attributes = fs::metadata(verbatim(&part))
                .map_err(|e| why_io(&e, &part))?
                .file_attributes();
            let read_only = attributes & FILE_ATTRIBUTE_READONLY.0 != 0;
            if read_only {
                set_attributes(&part, attributes & !FILE_ATTRIBUTE_READONLY.0);
            }
            let flushed = fs::OpenOptions::new()
                .write(true)
                .open(verbatim(&part))
                .and_then(|f| f.sync_all());
            if read_only {
                set_attributes(&part, attributes);
            }
            flushed.map_err(|e| why_io(&e, &part))?;
        }
        if mark(from).ok() != Some(before) {
            return Err("It changed while it was being copied. Try again.".into());
        }
        if mark(&part).ok().map(|m| m.size) != Some(before.size) {
            return Err("The copy didn't come out the same size, so it was thrown away.".into());
        }
        Ok(())
    };
    match checked() {
        Ok(()) => Ok((part, before)),
        Err(why) => {
            discard(&part);
            Err(why.into())
        }
    }
}

/// Finds out before a long copy whether the original could be removed afterwards.
fn can_remove(path: &Path) -> Result<(), String> {
    fs::OpenOptions::new()
        .access_mode(DELETE.0)
        .share_mode(7)
        .open(verbatim(path))
        .map(drop)
        .map_err(|e| why_io(&e, path))
}

/// Removes an original whose copy is safely in place, unless it has changed since it was copied.
fn remove_original(path: &Path, copied: Mark) -> Result<(), String> {
    match mark(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Ok(now) if now == copied => {}
        _ => {
            return Err("It changed while it was being moved, so it was left where it was.".into());
        }
    }
    despite_read_only(path, |p| fs::remove_file(p)).map_err(|e| why_io(&e, path))
}

/// Moves one thing to an exact, unused place. `across` copies, checks, then removes the original.
pub(crate) fn move_exactly(from: &Path, to: &Path, across: bool) -> Result<(), String> {
    if !across || what(from) != Some(What::File) {
        return rename_only(from, to).map_err(|code| why(code, from));
    }
    can_remove(from)?;
    let (part, copied) = fetch(from, to, true, &|_| true).map_err(|stop| match stop {
        Stop::Failed(why) => why,
        Stop::Cancelled => "It was stopped.".into(),
    })?;
    if let Err(code) = rename_only(&part, to) {
        discard(&part);
        return Err(why(code, to));
    }
    remove_original(from, copied).inspect_err(|_| discard(to))
}

/// The Recycle Bin dates things to the second and is searched by path. Two things recycled from the
/// same place within a second couldn't be told apart, so the second one waits.
static JUST_RECYCLED: LazyLock<Mutex<HashMap<Vec<String>, i64>>> = LazyLock::new(Mutex::default);

fn wait_for_a_new_second(path: &Path) {
    let last = {
        let mut recent = lock(&JUST_RECYCLED);
        recent.retain(|_, when| *when >= sys::now());
        recent.get(&parts(path)).copied()
    };
    // Bounded, in case the clock is set back.
    for _ in 0..60 {
        if last.is_none_or(|when| sys::now() > when) {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Sends each path to the Recycle Bin. Links are left alone.
fn recycle_each(
    paths: Vec<PathBuf>,
    allow: impl Fn() -> bool + Send,
    mut done: impl FnMut(usize, &Path, Result<(), String>) + Send,
) {
    let all = paths.clone();
    let check = move |_: usize, path: &Path| {
        if !allow() {
            return Err(String::new());
        }
        match what(path) {
            None => return Err(GONE.into()),
            Some(What::Link) => return Err(LINK.into()),
            _ => {}
        }
        // The shell tidies such names, and could pick up a different file with the tidied one.
        if parts(path)
            .iter()
            .skip(1)
            .any(|p| p.ends_with(['.', ' ']) || is_device(p))
        {
            return Err(
                "Its name is one the Recycle Bin can't handle, so it was left alone.".into(),
            );
        }
        wait_for_a_new_second(path);
        Ok(())
    };
    recycle::send(paths, check, |index, result| {
        let path = &all[index];
        let result = match result {
            Ok(()) => {
                lock(&JUST_RECYCLED).insert(parts(path), sys::now());
                Ok(())
            }
            Err(text) if text.starts_with("It's open") => Err(open_elsewhere(&holders(path))),
            // The bin can't take very long paths, which has nothing to do with room.
            Err(text) if text.contains("won't fit") && path.as_os_str().len() >= 260 => {
                Err("It sits too deep in folders for the Recycle Bin, so it was left alone.".into())
            }
            // For a folder with an open file inside, Windows fails without giving a reason.
            Err(text) if text.starts_with("Windows wouldn't move it") => Err(match holders(path) {
                names if !names.is_empty() => open_elsewhere(&names),
                _ if text.ends_with(": ") => "Windows wouldn't move it to the Recycle Bin.".into(),
                _ => text,
            }),
            Err(text) => Err(text),
        };
        done(index, path, result);
    });
}

pub(crate) fn recycle_one(path: &Path) -> Result<(), String> {
    let mut answer = Err("Windows left it in place without saying why.".to_string());
    recycle_each(
        vec![path.to_path_buf()],
        || true,
        |_, _, result| answer = result,
    );
    answer
}

// ---------------------------------------------------------------------------------------------
// What may be changed at all.

/// Tidies a path without touching the disk. Refuses anything that isn't a plain, full path.
fn tidy(path: &Path) -> Result<PathBuf, String> {
    let odd = || format!("{} isn't a full path to a file or folder.", shown(path));
    let text = path.to_string_lossy();
    let path = match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.to_uppercase().starts_with(r"UNC\") => PathBuf::from(rest),
        _ => path.to_path_buf(),
    };
    let stream =
        |c: Component| matches!(c, Component::Normal(n) if n.to_string_lossy().contains(':'));
    if !path.is_absolute()
        || path
            .components()
            .any(|c| c == Component::ParentDir || stream(c))
    {
        return Err(odd());
    }
    Ok(path.components().collect())
}

/// The real location, with links and short names on the way there followed, but not a link at the end.
fn real(path: &Path) -> PathBuf {
    let whole = |p: &Path| {
        let found = PathBuf::from(shown(&fs::canonicalize(verbatim(p)).ok()?));
        // Network places keep the spelling they were given.
        headroom_core::places::drive_letter(&found).map(|_| found)
    };
    let found = match (what(path), path.parent(), path.file_name()) {
        (Some(What::Link), Some(parent), Some(name)) => whole(parent).map(|p| p.join(name)),
        _ => whole(path),
    };
    found.unwrap_or_else(|| path.to_path_buf())
}

/// Why this must not be renamed, moved or deleted, whatever the person says.
#[doc(hidden)]
pub fn refuse(path: &Path, places: &Places) -> Option<String> {
    let name = name_of(path);
    if path.file_name().is_none() {
        return Some(format!(
            "{name} is a whole drive, so it can't be changed here."
        ));
    }
    if within(path, &places.windows) {
        return Some(format!(
            "{name} is part of Windows, so it can't be changed here."
        ));
    }
    if let Some(users) = places.profile.parent()
        && (same(path, users) || path.parent().is_some_and(|p| same(p, users)))
    {
        return Some(format!(
            "{name} holds a person's whole account, so it can't be changed here."
        ));
    }
    let drive = places.windows.parent().unwrap_or(Path::new(r"C:\"));
    let programs = ["Program Files", "Program Files (x86)"].map(|n| drive.join(n));
    let apps = [&places.local, &places.roaming, &places.program_data];
    if programs
        .iter()
        .chain(apps)
        .chain([&places.windows])
        .any(|p| within(p, path))
    {
        return Some(format!(
            "{name} is needed by Windows and your programs, so it can't be changed here."
        ));
    }
    let mine = places
        .personal
        .iter()
        .chain([&places.downloads, &places.profile]);
    for folder in mine {
        if same(folder, path) {
            return Some(format!(
                "{name} is one of your main folders, so it can't be changed here."
            ));
        }
        if within(folder, path) {
            return Some(format!(
                "{name} holds one of your main folders, so it can't be changed here."
            ));
        }
    }
    None
}

/// The same places as Windows names them, and where they really are when a link or a short name leads there.
fn spellings(places: &Places) -> [Places; 2] {
    let find = |p: &PathBuf| {
        fs::canonicalize(verbatim(p))
            .map(|f| PathBuf::from(shown(&f)))
            .ok()
            .filter(|f| headroom_core::places::drive_letter(f).is_some())
            .unwrap_or_else(|| p.clone())
    };
    let real = Places {
        profile: find(&places.profile),
        local: find(&places.local),
        roaming: find(&places.roaming),
        windows: find(&places.windows),
        program_data: find(&places.program_data),
        personal: places.personal.iter().map(find).collect(),
        downloads: find(&places.downloads),
    };
    [places.clone(), real]
}

/// Tidies a path and makes sure it may be changed.
fn changeable(path: &Path, places: &[Places; 2]) -> Result<PathBuf, String> {
    let path = tidy(path)?;
    let place = real(&path);
    let refused = places
        .iter()
        .find_map(|p| refuse(&path, p).or_else(|| refuse(&place, p)));
    match refused {
        Some(why) => Err(why),
        None => Ok(place),
    }
}

/// Tidies a folder's path and makes sure things may be put in it.
fn receiving(folder: &Path, places: &[Places; 2]) -> Result<PathBuf, String> {
    let folder = tidy(folder)?;
    if !fs::metadata(verbatim(&folder)).is_ok_and(|m| m.is_dir()) {
        return Err(format!(
            "{} isn't a folder that's there right now.",
            name_of(&folder)
        ));
    }
    let place = real(&folder);
    // `real` stops at a link; what counts here is the folder it leads to.
    let place = if what(&place) == Some(What::Link) {
        fs::canonicalize(verbatim(&place)).map_or(place, |p| PathBuf::from(shown(&p)))
    } else {
        place
    };
    if places
        .iter()
        .any(|p| within(&folder, &p.windows) || within(&place, &p.windows))
    {
        return Err(format!(
            "{} is part of Windows, so nothing can be put there.",
            name_of(&folder)
        ));
    }
    Ok(place)
}

fn holds_programs(folder: &Path) -> bool {
    fs::read_dir(verbatim(folder))
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| {
            Path::new(&e.file_name())
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("dll"))
        })
}

/// One sentence to confirm before moving, renaming or deleting something risky.
pub fn check(paths: &[PathBuf], places: &Places) -> Option<String> {
    let mut found: Option<(u8, String)> = None;
    for path in paths {
        let name = name_of(path);
        if let Some(why) = refuse(path, places) {
            return Some(why);
        }
        let folder = if what(path) == Some(What::Folder) {
            Some(path.as_path())
        } else {
            path.parent()
        };
        let personal = |f: &Path| {
            places
                .personal
                .iter()
                .chain([&places.downloads, &places.profile])
                .any(|p| same(p, f))
        };
        let program =
            folder.is_some_and(|f| f.file_name().is_some() && !personal(f) && holds_programs(f));
        let about = explain::root_file(&name)
            .filter(|_| path.parent().is_some_and(|p| p.file_name().is_none()))
            .or_else(|| explain::folder(path, places, None, program));
        let inside_apps = [&places.local, &places.roaming, &places.program_data]
            .into_iter()
            .any(|p| within(path, p));
        let warning = match about.map(|a| a.advice) {
            Some(Advice::Leave) => (
                3,
                format!(
                    "{name} belongs to Windows or one of your apps, and changing it could stop something working."
                ),
            ),
            Some(Advice::Uninstall) => (
                2,
                format!(
                    "{name} looks like part of an installed program, which is safer to uninstall from Windows Settings."
                ),
            ),
            Some(Advice::Manage | Advice::Developer) => (
                1,
                format!(
                    "{name} is looked after by Windows or an app, and changing it by hand could cause trouble."
                ),
            ),
            Some(Advice::Clearable) => continue,
            Some(Advice::Yours) | None if inside_apps => (
                3,
                format!(
                    "{name} belongs to one of your apps, and changing it could stop the app working."
                ),
            ),
            Some(Advice::Yours) | None => continue,
        };
        if found.as_ref().is_none_or(|(level, _)| warning.0 > *level) {
            found = Some(warning);
        }
    }
    found.map(|(_, text)| text)
}

/// Names that are already taken in the target folder.
pub fn clashes(paths: &[PathBuf], target: &Path) -> Vec<String> {
    paths
        .iter()
        // A copy into its own folder always gets a new name, so there is nothing to ask.
        .filter(|p| !p.parent().is_some_and(|parent| same(parent, target)))
        .filter_map(|p| p.file_name())
        .filter(|name| what(&target.join(name)).is_some())
        .map(|name| name.to_string_lossy().into_owned())
        .collect()
}

/// Names Windows keeps for devices, with or without an ending.
fn is_device(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let digit = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .unwrap_or_default();
    let mut digits = digit.chars();
    matches!(
        (digits.next(), digits.next()),
        (Some('0'..='9' | '¹' | '²' | '³'), None)
    )
}

fn valid_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("Type a name first.".into());
    }
    if name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
        return Err(r#"A name can't have any of these in it: \ / : * ? " < > |"#.into());
    }
    if name.chars().any(|c| c < ' ') {
        return Err("A name can't have line breaks or other invisible characters in it.".into());
    }
    if name.ends_with(['.', ' ']) {
        return Err("A name can't end with a dot or a space.".into());
    }
    if is_device(name) {
        return Err(format!(
            "Windows keeps the name {name} for itself. Pick another one."
        ));
    }
    if name.encode_utf16().count() > 255 {
        return Err("That name is too long. Keep it under 255 characters.".into());
    }
    Ok(())
}

pub fn rename(path: &Path, name: &str, undo: &UndoLog) -> Result<PathBuf, String> {
    rename_in(path, name, undo, &Places::detect())
}

#[doc(hidden)]
pub fn rename_in(
    path: &Path,
    name: &str,
    undo: &UndoLog,
    places: &Places,
) -> Result<PathBuf, String> {
    valid_name(name)?;
    changeable(path, &spellings(places))?;
    let from = tidy(path)?;
    let old = name_of(&from);
    if what(&from).is_none() {
        return Err(format!("{old} is no longer there."));
    }
    if old == name {
        return Ok(from);
    }
    let to = from.with_file_name(name);
    rename_only(&from, &to).map_err(|code| match code {
        FILE_EXISTS | ALREADY_EXISTS => format!("There's already something called {name} here."),
        _ => why(code, &from),
    })?;
    undo.record(
        format!("Renamed {old} to {name}"),
        vec![Step::Moved {
            from,
            to: to.clone(),
            across: false,
        }],
    );
    Ok(to)
}

pub fn new_folder(parent: &Path, name: &str, undo: &UndoLog) -> Result<PathBuf, String> {
    valid_name(name)?;
    receiving(parent, &spellings(&Places::detect()))?;
    let path = tidy(parent)?.join(name);
    fs::create_dir(verbatim(&path)).map_err(|e| match io_code(&e) {
        FILE_EXISTS | ALREADY_EXISTS => format!("There's already something called {name} here."),
        code => why(code, parent),
    })?;
    undo.record(
        format!("Made the folder {name}"),
        vec![Step::NewFolder { path: path.clone() }],
    );
    Ok(path)
}

// ---------------------------------------------------------------------------------------------
// Jobs.

/// One thing to copy, move or recycle.
#[derive(Clone, Debug)]
struct Task {
    from: PathBuf,
    /// The folder it goes into. Empty when recycling.
    into: PathBuf,
    /// For a retry inside a moved folder: the outermost folder to clear away once it is empty.
    root: Option<PathBuf>,
}

struct Pace {
    told: Instant,
    since: Instant,
    bytes: u64,
    speed: f64,
}

/// A job and everything needed to steer it or try it again.
struct Live {
    job: Mutex<Job>,
    cancel: AtomicBool,
    pace: Mutex<Pace>,
    target: Option<PathBuf>,
    clash: Clash,
    failed: Mutex<Vec<Task>>,
    /// What this job has put in place. A later item with the same name must not replace it.
    made: Arc<Mutex<HashSet<Vec<String>>>>,
}

impl Live {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn problem(&self, path: &Path, why: String) {
        lock(&self.job).problems.push(Problem {
            name: name_of(path),
            why,
        });
    }
}

/// Lets tests stand in for a second drive, a full drive, or someone else's folders.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct Rig {
    pub places: Option<Places>,
    /// Treat every move as if it went to another drive.
    pub across: bool,
    pub free_space: Option<u64>,
    /// Pass on every bit of news at once, so a test can act partway through on any disk.
    pub all_news: bool,
}

pub struct Runner {
    undo: Arc<UndoLog>,
    on_change: Box<dyn Fn(Job) + Send + Sync>,
    rig: Rig,
    next: AtomicU32,
    live: Mutex<Vec<Arc<Live>>>,
}

fn noun(count: usize, folders: usize) -> &'static str {
    match folders {
        0 => "files",
        n if n == count => "folders",
        _ => "items",
    }
}

/// Such as "photo.jpg" or "3 folders".
fn describe(paths: &[(PathBuf, bool)]) -> String {
    match paths {
        [(one, _)] => name_of(one),
        many => format!(
            "{} {}",
            many.len(),
            noun(
                many.len(),
                many.iter().filter(|(_, folder)| *folder).count()
            )
        ),
    }
}

impl Runner {
    pub fn new(undo: Arc<UndoLog>, on_change: impl Fn(Job) + Send + Sync + 'static) -> Arc<Self> {
        Self::rigged(undo, on_change, Rig::default())
    }

    #[doc(hidden)]
    pub fn rigged(
        undo: Arc<UndoLog>,
        on_change: impl Fn(Job) + Send + Sync + 'static,
        rig: Rig,
    ) -> Arc<Self> {
        Arc::new(Self {
            undo,
            on_change: Box::new(on_change),
            rig,
            next: AtomicU32::new(1),
            live: Mutex::default(),
        })
    }

    pub fn start(
        self: &Arc<Self>,
        action: Action,
        sources: Vec<PathBuf>,
        target: Option<PathBuf>,
        clash: Clash,
    ) -> Result<u32, String> {
        let places = spellings(&self.rig.places.clone().unwrap_or_else(Places::detect));
        if sources.is_empty() {
            return Err("Nothing is selected.".into());
        }
        let target = match (action, target) {
            (Action::Recycle, _) => None,
            (_, Some(folder)) => Some(receiving(&folder, &places)?),
            (_, None) => return Err("Choose a folder to put them in.".into()),
        };
        let mut seen = HashSet::new();
        let mut paths = Vec::new();
        for source in &sources {
            let path = match action {
                Action::Copy => {
                    let path = tidy(source)?;
                    if path.file_name().is_none() {
                        return Err(
                            "A whole drive can't be copied at once. Choose what's on it instead."
                                .into(),
                        );
                    }
                    real(&path)
                }
                _ => changeable(source, &places)?,
            };
            if let Some(target) = &target
                && what(&path) == Some(What::Folder)
                && within(target, &path)
            {
                return Err(format!("{} can't go inside itself.", name_of(&path)));
            }
            if seen.insert(parts(&path)) {
                paths.push(path);
            }
        }
        if action != Action::Copy {
            // Something inside a chosen folder goes along with it.
            paths.retain(|p| !p.ancestors().skip(1).any(|a| seen.contains(&parts(a))));
        }
        if let (Action::Move, Some(target)) = (action, &target) {
            paths.retain(|p| !p.parent().is_some_and(|parent| same(parent, target)));
            if paths.is_empty() {
                return Err(format!("That's already in {}.", name_of(target)));
            }
        }
        let tasks = paths
            .into_iter()
            .map(|from| Task {
                from,
                into: target.clone().unwrap_or_default(),
                root: None,
            })
            .collect();
        self.launch(action, tasks, target, clash, Arc::default())
    }

    fn launch(
        self: &Arc<Self>,
        action: Action,
        tasks: Vec<Task>,
        target: Option<PathBuf>,
        clash: Clash,
        made: Arc<Mutex<HashSet<Vec<String>>>>,
    ) -> Result<u32, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let shapes: Vec<_> = tasks
            .iter()
            .map(|t| (t.from.clone(), what(&t.from) == Some(What::Folder)))
            .collect();
        let things = describe(&shapes);
        let place = target.as_deref().map(name_of).unwrap_or_default();
        let title = match action {
            Action::Copy => format!("Copying {things} to {place}"),
            Action::Move => format!("Moving {things} to {place}"),
            Action::Recycle => format!("Moving {things} to the Recycle Bin"),
        };
        let now = Instant::now();
        let live = Arc::new(Live {
            job: Mutex::new(Job {
                id,
                action,
                state: State::Running,
                title,
                done_bytes: 0,
                total_bytes: 0,
                done_files: 0,
                total_files: tasks.len() as u64,
                seconds_left: None,
                problems: Vec::new(),
            }),
            cancel: AtomicBool::new(false),
            pace: Mutex::new(Pace {
                told: now,
                since: now,
                bytes: 0,
                speed: 0.0,
            }),
            target,
            clash,
            failed: Mutex::default(),
            made,
        });
        {
            let mut all = lock(&self.live);
            all.push(live.clone());
            while all.len() > KEEP {
                let Some(old) = all
                    .iter()
                    .position(|l| lock(&l.job).state != State::Running)
                else {
                    break;
                };
                all.remove(old);
            }
        }
        let runner = self.clone();
        let worker_live = live.clone();
        std::thread::Builder::new()
            .name("fingerpost-job".into())
            // Folders can be nested thousands deep.
            .stack_size(32 << 20)
            .spawn(move || runner.work(&worker_live, tasks))
            .map_err(|_| {
                lock(&self.live).retain(|l| !Arc::ptr_eq(l, &live));
                "The laptop is too busy to start this. Try again in a moment.".to_string()
            })?;
        Ok(id)
    }

    pub fn cancel(&self, job: u32) {
        if let Some(live) = self.find(job) {
            live.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn retry(self: &Arc<Self>, job: u32) -> Result<u32, String> {
        let live = self.find(job).ok_or("That's too long ago to try again.")?;
        let (state, action) = {
            let job = lock(&live.job);
            (job.state, job.action)
        };
        if state == State::Running {
            return Err("It's still going. Wait until it finishes.".into());
        }
        let tasks = std::mem::take(&mut *lock(&live.failed));
        if tasks.is_empty() {
            return Err("There's nothing left to try again.".into());
        }
        let started = self.launch(
            action,
            tasks.clone(),
            live.target.clone(),
            live.clash,
            live.made.clone(),
        );
        if started.is_err() {
            *lock(&live.failed) = tasks;
        }
        started
    }

    /// Newest first.
    pub fn jobs(&self) -> Vec<Job> {
        lock(&self.live)
            .iter()
            .rev()
            .map(|l| lock(&l.job).clone())
            .collect()
    }

    fn find(&self, job: u32) -> Option<Arc<Live>> {
        lock(&self.live)
            .iter()
            .find(|l| lock(&l.job).id == job)
            .cloned()
    }

    /// Passes news on, but not so often that the window can't keep up.
    fn tell(&self, live: &Live) {
        let now = Instant::now();
        let news = {
            let mut pace = lock(&live.pace);
            if now - pace.told < TELL_EVERY && !self.rig.all_news {
                return;
            }
            pace.told = now;
            let mut job = lock(&live.job);
            let span = (now - pace.since).as_secs_f64();
            if span >= 0.5 {
                let recent = job.done_bytes.saturating_sub(pace.bytes) as f64 / span;
                pace.speed = if pace.speed == 0.0 {
                    recent
                } else {
                    pace.speed * 0.6 + recent * 0.4
                };
                pace.since = now;
                pace.bytes = job.done_bytes;
                let left = job.total_bytes.saturating_sub(job.done_bytes) as f64;
                job.seconds_left = (pace.speed >= 1.0 && job.total_bytes > 0)
                    .then(|| (left / pace.speed).ceil() as u64);
            }
            job.clone()
        };
        (self.on_change)(news);
    }

    fn work(&self, live: &Live, tasks: Vec<Task>) {
        let action = lock(&live.job).action;
        let worker = Worker {
            runner: self,
            live,
            moving: action == Action::Move,
            sources: tasks.iter().map(|t| parts(&t.from)).collect(),
            steps: Mutex::default(),
            acted: Mutex::default(),
        };
        let result: Result<(), Box<dyn Any + Send>> = catch_unwind(AssertUnwindSafe(|| {
            if action == Action::Recycle {
                worker.recycle(&tasks);
            } else {
                worker.carry(&tasks);
            }
        }));

        // Whatever was done is recorded, however the job ended.
        let steps = std::mem::take(&mut *lock(&worker.steps));
        if !steps.is_empty() {
            let things = describe(&lock(&worker.acted));
            let place = live.target.as_deref().map(name_of).unwrap_or_default();
            let title = match action {
                Action::Copy => format!("Copied {things} to {place}"),
                Action::Move => format!("Moved {things} to {place}"),
                Action::Recycle => format!("Moved {things} to the Recycle Bin"),
            };
            self.undo.record(title, steps);
        }
        let last = {
            let mut job = lock(&live.job);
            if result.is_err() {
                let why = "Something went wrong in Fingerpost, so this stopped early.".into();
                let name = job.title.clone();
                job.problems.push(Problem { name, why });
            }
            job.state = if live.cancelled() {
                State::Cancelled
            } else {
                State::Done
            };
            job.seconds_left = None;
            job.clone()
        };
        let _ = catch_unwind(AssertUnwindSafe(|| (self.on_change)(last)));
    }
}

/// Where an item should end up.
enum Spot {
    /// This name is unused.
    Free(PathBuf),
    /// Recycle what's there, then take its place.
    Over(PathBuf),
    Skip,
    Blocked(&'static str),
}

struct Worker<'a> {
    runner: &'a Runner,
    live: &'a Live,
    moving: bool,
    sources: HashSet<Vec<String>>,
    steps: Mutex<Vec<Step>>,
    /// The chosen items that were at least partly dealt with, and whether each is a folder.
    acted: Mutex<Vec<(PathBuf, bool)>>,
}

impl Worker<'_> {
    fn step(&self, step: Step) {
        if let Step::Moved { to: path, .. } | Step::Copied { path, .. } | Step::Made { path } =
            &step
        {
            lock(&self.live.made).insert(parts(path));
        }
        lock(&self.steps).push(step);
    }

    fn fail(&self, from: &Path, into: &Path, root: &Path, why: String) {
        self.live.problem(from, why);
        lock(&self.live.failed).push(Task {
            from: from.to_path_buf(),
            into: into.to_path_buf(),
            root: (root != from).then(|| root.to_path_buf()),
        });
    }

    fn count(&self, files: u64) {
        lock(&self.live.job).done_files += files;
        self.runner.tell(self.live);
    }

    fn recycle(&self, tasks: &[Task]) {
        let folders: Vec<bool> = tasks
            .iter()
            .map(|t| what(&t.from) == Some(What::Folder))
            .collect();
        recycle_each(
            tasks.iter().map(|t| t.from.clone()).collect(),
            || !self.live.cancelled(),
            |index, path, result| match result {
                Ok(()) => {
                    self.step(Step::Recycled {
                        path: path.to_path_buf(),
                    });
                    lock(&self.acted).push((path.to_path_buf(), folders[index]));
                    self.count(1);
                }
                Err(why) if why.is_empty() => {}
                Err(why) if why == LINK => self.live.problem(path, why),
                Err(why) => self.fail(path, Path::new(""), path, why),
            },
        );
    }

    fn carry(&self, tasks: &[Task]) {
        let across: Vec<bool> = tasks
            .iter()
            .map(|t| self.moving && self.is_across(t))
            .collect();
        // Renames need no room and take no time; only real copying is worth measuring.
        let (mut files, mut bytes) = (0, 0);
        for (task, across) in tasks.iter().zip(&across) {
            if !self.moving || *across {
                let (f, b) = measure(&task.from, self.live);
                files += f;
                bytes += b;
            } else {
                files += 1;
            }
        }
        if self.live.cancelled() {
            return;
        }
        {
            let mut job = lock(&self.live.job);
            (job.total_files, job.total_bytes) = (files, bytes);
        }
        if let Some(target) = &self.live.target
            && let Some(free) = self.runner.rig.free_space.or_else(|| free_space(target))
            && bytes > free
        {
            let why = format!(
                "There isn't enough room: this needs {} and {} is free.",
                size(bytes),
                size(free)
            );
            self.live.problem(target, why);
            *lock(&self.live.failed) = tasks.to_vec();
            return;
        }
        for (task, across) in tasks.iter().zip(across) {
            if self.live.cancelled() {
                return;
            }
            let folder = what(&task.from) == Some(What::Folder);
            let before = lock(&self.steps).len();
            let root = task.root.as_deref().unwrap_or(&task.from);
            if what(&task.into) != Some(What::Folder) {
                self.fail(
                    &task.from,
                    &task.into,
                    root,
                    "The folder it was going to is no longer there.".into(),
                );
                continue;
            }
            let all = self.item(&task.from, &task.into, root, across);
            if all && self.moving && task.root.is_some() {
                self.clear_up(&task.from, root);
            }
            if lock(&self.steps).len() > before {
                lock(&self.acted).push((task.from.clone(), folder));
            }
        }
    }

    fn is_across(&self, task: &Task) -> bool {
        self.runner.rig.across
            || volume(task.from.parent().unwrap_or(&task.from)) != volume(&task.into)
    }

    /// After a retry has moved the last file out, removes the folders it was in.
    fn clear_up(&self, from: &Path, root: &Path) {
        for folder in from.ancestors().skip(1).take_while(|p| within(p, root)) {
            if !remove_if_empty(folder) {
                break;
            }
            self.step(Step::Emptied {
                path: folder.to_path_buf(),
            });
        }
    }

    /// Copies or moves one thing. False if any of it was left undone.
    fn item(&self, from: &Path, into: &Path, root: &Path, across: bool) -> bool {
        if self.live.cancelled() {
            return false;
        }
        match what(from) {
            None => {
                self.fail(from, into, root, GONE.into());
                false
            }
            Some(What::Link) if !self.moving || across => {
                self.live.problem(from, LINK.into());
                false
            }
            Some(What::Folder) => self.folder(from, into, root, across),
            Some(kind) => self.file(from, into, root, across, kind),
        }
    }

    fn settle(&self, from: &Path, into: &Path, kind: What) -> Spot {
        let name = name_of(from);
        let wanted = into.join(from.file_name().unwrap_or_default());
        let Some(there) = what(&wanted) else {
            return Spot::Free(wanted);
        };
        let place = parts(&wanted);
        // Never replace something this job has made or is still going to read.
        let ours = lock(&self.live.made).contains(&place)
            || (1..=place.len()).any(|n| self.sources.contains(&place[..n]))
            || from.parent().is_some_and(|p| same(p, into));
        match self.live.clash {
            Clash::KeepBoth => Spot::Free(free_name(into, &name, kind == What::Folder)),
            _ if ours => Spot::Free(free_name(into, &name, kind == What::Folder)),
            Clash::Skip => Spot::Skip,
            Clash::Replace if kind == What::File && there == What::File => Spot::Over(wanted),
            Clash::Replace => Spot::Blocked(match there {
                What::File => {
                    "There's already a file with that name, and a file can't be swapped for this."
                }
                What::Folder => {
                    "There's already a folder with that name, and a file can't take its place."
                }
                What::Link => "There's already a link with that name, so both were left alone.",
            }),
        }
    }

    /// Gives `ready` its final name. Returns where it ended up, and whether something was recycled.
    fn place(&self, ready: &Path, spot: &Spot, from: &Path) -> Result<(PathBuf, bool), String> {
        let (mut to, over) = match spot {
            Spot::Free(to) => (to.clone(), false),
            Spot::Over(to) => (to.clone(), true),
            Spot::Skip | Spot::Blocked(_) => return Err(IN_THE_WAY.into()),
        };
        if over {
            recycle_one(&to).map_err(|why| {
                format!("The one already there couldn't go to the Recycle Bin. {why}")
            })?;
        }
        for _ in 0..20 {
            match rename_only(ready, &to) {
                Ok(()) => return Ok((to, over)),
                // Someone else took the name a moment ago.
                Err(FILE_EXISTS | ALREADY_EXISTS)
                    if !over && self.live.clash == Clash::KeepBoth =>
                {
                    let folder = to.parent().unwrap_or(Path::new("")).to_path_buf();
                    to = free_name(&folder, &name_of(from), what(ready) == Some(What::Folder));
                }
                Err(code) => {
                    let reason = why(code, ready);
                    return Err(if over {
                        self.put_back(&to, reason)
                    } else {
                        reason
                    });
                }
            }
        }
        Err(IN_THE_WAY.into())
    }

    /// Brings back a replaced file after its replacement fell through.
    fn put_back(&self, path: &Path, reason: String) -> String {
        if recycle::restore(path).is_ok() {
            return reason;
        }
        self.step(Step::Recycled {
            path: path.to_path_buf(),
        });
        format!("{reason} The one that was there before is in the Recycle Bin.")
    }

    fn file(&self, from: &Path, into: &Path, root: &Path, across: bool, kind: What) -> bool {
        let spot = self.settle(from, into, kind);
        let length = if self.moving && !across {
            0
        } else {
            mark(from).map_or(0, |m| m.size)
        };
        match &spot {
            Spot::Skip => {
                {
                    let mut job = lock(&self.live.job);
                    job.total_files = job.total_files.saturating_sub(1);
                    job.total_bytes = job.total_bytes.saturating_sub(length);
                }
                self.runner.tell(self.live);
                return true;
            }
            Spot::Blocked(why) => {
                self.fail(from, into, root, (*why).into());
                return false;
            }
            _ => {}
        }
        let start = lock(&self.live.job).done_bytes;
        let result = if self.moving && !across {
            self.place(from, &spot, from)
                .map_err(Stop::from)
                .map(|(to, over)| {
                    self.recycled(&to, over);
                    self.step(Step::Moved {
                        from: from.into(),
                        to,
                        across,
                    });
                })
        } else {
            self.copy(from, into, &spot, start, length)
        };
        match result {
            Ok(()) => {
                lock(&self.live.job).done_bytes = start + length;
                self.count(1);
                true
            }
            Err(stop) => {
                lock(&self.live.job).done_bytes = start;
                if let Stop::Failed(why) = stop {
                    self.fail(from, into, root, why);
                }
                false
            }
        }
    }

    fn recycled(&self, path: &Path, over: bool) {
        if over {
            self.step(Step::Recycled {
                path: path.to_path_buf(),
            });
        }
    }

    /// Copies a file into place. When moving, the original goes last, once the copy is checked.
    fn copy(
        &self,
        from: &Path,
        into: &Path,
        spot: &Spot,
        start: u64,
        length: u64,
    ) -> Result<(), Stop> {
        if self.moving {
            can_remove(from)?;
        }
        let tick = |bytes: u64| {
            lock(&self.live.job).done_bytes = start + bytes.min(length);
            self.runner.tell(self.live);
            !self.live.cancelled()
        };
        let near = into.join(from.file_name().unwrap_or_default());
        let (part, copied) = fetch(from, &near, self.moving, &tick)?;
        let (to, over) = self
            .place(&part, spot, from)
            .inspect_err(|_| discard(&part))?;
        if self.moving {
            if let Err(reason) = remove_original(from, copied) {
                discard(&to);
                return Err(Stop::Failed(if over {
                    self.put_back(&to, reason)
                } else {
                    reason
                }));
            }
            self.recycled(&to, over);
            self.step(Step::Moved {
                from: from.into(),
                to,
                across: true,
            });
        } else {
            self.recycled(&to, over);
            let mark = mark(&to).unwrap_or(copied);
            self.step(Step::Copied { path: to, mark });
        }
        Ok(())
    }

    fn folder(&self, from: &Path, into: &Path, root: &Path, across: bool) -> bool {
        let wanted = into.join(from.file_name().unwrap_or_default());
        let own = from.parent().is_some_and(|p| same(p, into));
        let merge = !own && what(&wanted) == Some(What::Folder);
        let renaming = self.moving && !across;
        let mut to = wanted;
        if !merge {
            let spot = self.settle(from, into, What::Folder);
            match &spot {
                Spot::Free(free) => to = free.clone(),
                Spot::Blocked(why) => {
                    self.fail(from, into, root, (*why).into());
                    return false;
                }
                Spot::Skip | Spot::Over(_) => {
                    let (files, bytes) = if renaming {
                        (1, 0)
                    } else {
                        measure(from, self.live)
                    };
                    let mut job = lock(&self.live.job);
                    job.total_files = job.total_files.saturating_sub(files);
                    job.total_bytes = job.total_bytes.saturating_sub(bytes);
                    return true;
                }
            }
            if renaming {
                return match self.place(from, &spot, from) {
                    Ok((to, _)) => {
                        self.step(Step::Moved {
                            from: from.into(),
                            to,
                            across,
                        });
                        self.count(1);
                        true
                    }
                    Err(why) => {
                        self.fail(from, into, root, why);
                        false
                    }
                };
            }
            if let Err(error) = fs::create_dir(verbatim(&to)) {
                self.fail(from, into, root, why_io(&error, into));
                return false;
            }
            self.step(Step::Made { path: to.clone() });
        }

        // Listed in full first, so nothing put in along the way is picked up again.
        let listed = fs::read_dir(verbatim(from))
            .and_then(|all| all.map(|e| e.map(|e| e.file_name())).collect());
        let mut names: Vec<_> = match listed {
            Ok(names) => names,
            Err(error) => {
                self.fail(from, into, root, why_io(&error, from));
                return false;
            }
        };
        names.sort();
        if renaming {
            lock(&self.live.job).total_files += names.len() as u64;
        }
        let mut all = true;
        for name in names {
            all &= self.item(&from.join(name), &to, root, across);
        }
        if !merge {
            dress(from, &to);
            if self.live.cancelled() && remove_if_empty(&to) {
                lock(&self.steps).retain(|s| !matches!(s, Step::Made { path } if *path == to));
            }
        }
        if all && self.moving && remove_if_empty(from) {
            self.step(Step::Emptied {
                path: from.to_path_buf(),
            });
        }
        if renaming && all {
            self.count(1);
        }
        all
    }
}

/// Gives a new folder the date and look of the one it was made from.
fn dress(from: &Path, to: &Path) {
    let Ok(meta) = fs::metadata(verbatim(from)) else {
        return;
    };
    let folder = fs::OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(verbatim(to));
    if let (Ok(folder), Ok(changed)) = (folder, meta.modified()) {
        let _ = folder.set_times(fs::FileTimes::new().set_modified(changed));
    }
    let look = FILE_ATTRIBUTE_READONLY.0 | FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0;
    if meta.file_attributes() & look != 0
        && let Ok(now) = fs::metadata(verbatim(to))
    {
        set_attributes(to, now.file_attributes() | meta.file_attributes() & look);
    }
}

/// Files and bytes in something, not counting anything behind a link.
fn measure(path: &Path, live: &Live) -> (u64, u64) {
    match what(path) {
        Some(What::File) => return (1, mark(path).map_or(0, |m| m.size)),
        Some(What::Folder) => {}
        _ => return (0, 0),
    }
    let (mut files, mut bytes) = (0, 0);
    let mut waiting = vec![verbatim(path)];
    while let Some(folder) = waiting.pop() {
        if live.cancelled() {
            break;
        }
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                waiting.push(entry.path());
            } else if meta.is_file() {
                files += 1;
                bytes += meta.len();
            }
        }
    }
    (files, bytes)
}

fn volume(path: &Path) -> String {
    let name = sys::wide(&verbatim(path));
    let mut buffer = [0u16; 1024];
    match unsafe { GetVolumePathNameW(PCWSTR(name.as_ptr()), &mut buffer) } {
        Ok(()) => sys::from_wide(&buffer).to_lowercase(),
        Err(_) => parts(path).into_iter().next().unwrap_or_default(),
    }
}

fn free_space(folder: &Path) -> Option<u64> {
    let name = sys::wide(&verbatim(folder));
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(PCWSTR(name.as_ptr()), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

fn size(bytes: u64) -> String {
    let mut amount = bytes as f64;
    for unit in ["bytes", "KB", "MB", "GB"] {
        if amount < 1000.0 {
            let places = usize::from(unit != "bytes" && amount < 10.0);
            return format!("{amount:.places$} {unit}");
        }
        amount /= 1024.0;
    }
    format!("{amount:.1} TB")
}
