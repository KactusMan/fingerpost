//! Steps back through changes. Undoing never overwrites: if something is in the way, it says so and
//! the change stays in the list.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use headroom_core::places::{parts, same, verbatim, within};
use headroom_core::{recycle, sys};

use crate::jobs::{
    Mark, What, free_name, lock, mark, move_exactly, name_of, recycle_one, remove_if_empty,
    rename_only, what, why,
};
use crate::types::Change;

const KEEP: usize = 50;

/// One thing that was done, with what it takes to reverse it.
#[derive(Clone, Debug)]
pub(crate) enum Step {
    Moved {
        from: PathBuf,
        to: PathBuf,
        across: bool,
    },
    Copied {
        path: PathBuf,
        mark: Mark,
    },
    /// A folder made along the way to hold copies.
    Made {
        path: PathBuf,
    },
    /// A folder removed once everything in it had moved out.
    Emptied {
        path: PathBuf,
    },
    Recycled {
        path: PathBuf,
    },
    /// A folder the person asked for.
    NewFolder {
        path: PathBuf,
    },
}

struct Entry {
    change: Change,
    steps: Vec<Step>,
}

#[derive(Default)]
struct Log {
    last: u32,
    /// Oldest first.
    entries: Vec<Entry>,
}

#[derive(Default)]
pub struct UndoLog(Mutex<Log>);

type Places = HashSet<Vec<String>>;

fn recycled(steps: &[Step]) -> impl Iterator<Item = Vec<String>> {
    steps.iter().filter_map(|s| match s {
        Step::Recycled { path } => Some(parts(path)),
        _ => None,
    })
}

impl UndoLog {
    pub fn new() -> Self {
        Self::default()
    }

    /// Newest first.
    pub fn list(&self) -> Vec<Change> {
        lock(&self.0)
            .entries
            .iter()
            .rev()
            .map(|e| e.change.clone())
            .collect()
    }

    pub(crate) fn record(&self, title: String, steps: Vec<Step>) {
        let mut log = lock(&self.0);
        log.last += 1;
        let change = Change {
            id: log.last,
            title,
            when: sys::now(),
        };
        log.entries.push(Entry { change, steps });
        let extra = log.entries.len().saturating_sub(KEEP);
        log.entries.drain(..extra);
    }

    pub fn undo(&self, id: u32) -> Result<(), String> {
        let (mut entry, binned) = {
            let mut log = lock(&self.0);
            let at = log
                .entries
                .iter()
                .position(|e| e.change.id == id)
                .ok_or("That can't be undone any more.")?;
            let steps = &log.entries[at].steps;
            // The bin hands back whichever was recycled last, so those have to be undone in order.
            let mine: Places = recycled(steps).collect();
            let later = log.entries[at + 1..]
                .iter()
                .find(|e| recycled(&e.steps).any(|p| mine.contains(&p)));
            if let Some(later) = later {
                return Err(format!(
                    "Undo \"{}\" first, because it changed the same place later.",
                    later.change.title
                ));
            }
            in_the_way(steps)?;
            let binned: Places = log
                .entries
                .iter()
                .flat_map(|e| recycled(&e.steps))
                .collect();
            (log.entries.remove(at), binned)
        };
        let (left, trouble) = reverse(std::mem::take(&mut entry.steps), &binned);
        let Some(trouble) = trouble else {
            return Ok(());
        };
        entry.steps = left;
        let mut log = lock(&self.0);
        let at = log.entries.partition_point(|e| e.change.id < id);
        log.entries.insert(at, entry);
        Err(trouble)
    }
}

/// Looks before touching anything, so a blocked undo changes nothing at all.
fn in_the_way(steps: &[Step]) -> Result<(), String> {
    let leaving: Places = steps
        .iter()
        .filter_map(|s| match s {
            Step::Moved { to: path, .. } | Step::Copied { path, .. } => Some(parts(path)),
            _ => None,
        })
        .collect();
    for step in steps {
        let (Step::Moved { from: path, .. } | Step::Recycled { path }) = step else {
            continue;
        };
        if what(path).is_some() && !leaving.contains(&parts(path)) {
            let folder = path.parent().map(name_of).unwrap_or_default();
            return Err(format!(
                "There's already something called {} in {folder}, so nothing was changed.",
                name_of(path)
            ));
        }
    }
    Ok(())
}

/// Undoes the steps from last to first. Returns those that couldn't be, and why.
fn reverse(steps: Vec<Step>, binned: &Places) -> (Vec<Step>, Option<String>) {
    let mut steps = steps;
    let mut left = Vec::new();
    let mut troubles: Vec<String> = Vec::new();
    for folder in untouched_copies(&steps) {
        if recycle_copy(&folder, binned).is_ok() {
            steps.retain(|s| !matches!(s, Step::Copied { path, .. } | Step::Made { path } if within(path, &folder)));
        }
    }
    for step in steps.into_iter().rev() {
        let result = match &step {
            Step::Moved { from, to, across } => move_back(from, to, *across),
            Step::Copied { path, mark: then } => match mark(path) {
                Err(_) if what(path).is_none() => Ok(()),
                Ok(now) if now == *then => recycle_copy(path, binned),
                _ => Err("It has changed since it was copied, so it was left where it is.".into()),
            },
            Step::Made { path } => {
                let waiting = left.iter().any(|s| match s {
                    Step::Moved { to: inner, .. }
                    | Step::Copied { path: inner, .. }
                    | Step::Made { path: inner } => within(inner, path),
                    _ => false,
                });
                if !remove_if_empty(path) && waiting {
                    left.push(step);
                }
                continue;
            }
            Step::Emptied { path } => fs::create_dir_all(verbatim(path))
                .map_err(|e| why(e.raw_os_error().unwrap_or(0) as u32, path)),
            Step::Recycled { path } => {
                if what(path).is_some() {
                    Err("Something with the same name is already there.".into())
                } else {
                    recycle::restore(path)
                }
            }
            Step::NewFolder { path } => match what(path) {
                None => Ok(()),
                Some(What::Folder) if remove_if_empty(path) => Ok(()),
                _ => Err("It isn't empty any more, so it was left where it is.".into()),
            },
        };
        if let Err(reason) = result {
            let (Step::Moved { to: path, .. }
            | Step::Copied { path, .. }
            | Step::Made { path }
            | Step::Emptied { path }
            | Step::Recycled { path }
            | Step::NewFolder { path }) = &step;
            troubles.push(format!("{} couldn't be undone. {reason}", name_of(path)));
            left.push(step);
        }
    }
    left.reverse();
    let trouble = match troubles.as_slice() {
        [] => None,
        [one] => Some(one.clone()),
        [first, rest @ ..] => Some(format!("{first} The same goes for {} more.", rest.len())),
    };
    (left, trouble)
}

fn move_back(from: &Path, to: &Path, across: bool) -> Result<(), String> {
    if what(to).is_none() {
        return Err("It's no longer where it was put.".into());
    }
    // Changing only the case of a name finds the item itself "in the way".
    if what(from).is_some() && !same(from, to) {
        return Err("Something with the same name is already there.".into());
    }
    if let Some(folder) = from.parent() {
        fs::create_dir_all(verbatim(folder))
            .map_err(|e| why(e.raw_os_error().unwrap_or(0) as u32, folder))?;
    }
    move_exactly(to, from, across)
}

/// Recycles a copy. If the bin may still hold something else from the same place, the copy goes in
/// under another name, so that bringing the older one back later finds the right one.
fn recycle_copy(path: &Path, binned: &Places) -> Result<(), String> {
    let (true, Some(folder)) = (binned.contains(&parts(path)), path.parent()) else {
        return recycle_one(path);
    };
    let aside = free_name(folder, &name_of(path), what(path) == Some(What::Folder));
    rename_only(path, &aside).map_err(|code| why(code, path))?;
    recycle_one(&aside).inspect_err(|_| {
        let _ = rename_only(&aside, path);
    })
}

/// The outermost folders made for copies that still hold those copies and nothing else. They can go
/// to the bin in one piece instead of file by file.
fn untouched_copies(steps: &[Step]) -> Vec<PathBuf> {
    let mut made = Places::new();
    let mut copies = std::collections::HashMap::new();
    for step in steps {
        match step {
            Step::Made { path } => {
                made.insert(parts(path));
            }
            Step::Copied { path, mark } => {
                copies.insert(parts(path), *mark);
            }
            Step::Moved { .. } => return Vec::new(),
            _ => {}
        }
    }
    let untouched = |top: &Path| {
        let mut waiting = vec![top.to_path_buf()];
        while let Some(folder) = waiting.pop() {
            let Ok(entries) = fs::read_dir(verbatim(&folder)) else {
                return false;
            };
            for entry in entries {
                let Ok(entry) = entry else { return false };
                let path = folder.join(entry.file_name());
                let key = parts(&path);
                match what(&path) {
                    Some(What::Folder) if made.contains(&key) => waiting.push(path),
                    Some(What::File)
                        if copies.contains_key(&key)
                            && mark(&path).ok() == copies.get(&key).copied() => {}
                    _ => return false,
                }
            }
        }
        true
    };
    steps
        .iter()
        .filter_map(|s| match s {
            Step::Made { path } => Some(path.clone()),
            _ => None,
        })
        .filter(|p| {
            !p.parent()
                .is_some_and(|parent| made.contains(&parts(parent)))
        })
        .filter(|p| what(p) == Some(What::Folder) && untouched(p))
        .collect()
}
