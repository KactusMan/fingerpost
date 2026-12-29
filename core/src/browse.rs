//! Reading folders, and the numbers the window uses in place of paths.

use std::collections::{HashMap, HashSet};
use std::fs::Metadata;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use headroom_core::explain::{self, Advice};
use headroom_core::places::{Places, shown, verbatim};
use headroom_core::sys;
use headroom_core::usage::{Recent, link_target};
use serde::Serialize;

use crate::index::Index;
use crate::settings::Settings;
use crate::types::{Item, Kind, Match};

const HIDDEN: u32 = 0x2;

/// Hands out a number for each path the window is told about. The same path always gets the same
/// number, and nothing the window sends back can name a path it wasn't given.
#[derive(Default)]
pub struct Ids(Mutex<Table>);

type Table = (Vec<Arc<Path>>, HashMap<Arc<Path>, u32>);

impl Ids {
    pub fn of(&self, path: &Path) -> u32 {
        let mut table = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(id) = table.1.get(path) {
            return *id;
        }
        let path: Arc<Path> = path.into();
        let id = table.0.len() as u32;
        table.0.push(path.clone());
        table.1.insert(path, id);
        id
    }

    pub fn path(&self, id: u32) -> Result<PathBuf, String> {
        let table = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        table
            .0
            .get(id as usize)
            .map(|p| p.to_path_buf())
            .ok_or_else(|| "That item isn't known any more.".into())
    }

    /// The number of a path, only if the window has already seen it.
    pub fn known(&self, path: &Path) -> Option<u32> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .get(path)
            .copied()
    }
}

#[derive(Serialize)]
pub struct Note {
    pub level: &'static str,
    pub text: String,
}

#[derive(Serialize)]
pub struct Listing {
    pub here: Item,
    pub trail: Vec<Item>,
    pub items: Vec<Item>,
    pub size: Option<u64>,
    pub note: Option<Note>,
}

/// Recently opened files, and the folders that have any. Most folders have none, and knowing that
/// saves looking up every file in them.
struct Lately {
    files: Recent,
    folders: HashSet<String>,
}

impl Lately {
    fn load(places: &Places) -> Self {
        let folders = links(places)
            .iter()
            .filter_map(|l| target(&l.1)?.parent().map(lower))
            .collect();
        Self {
            files: Recent::load(places),
            folders,
        }
    }
}

/// What is the same for every file in one folder.
struct Around {
    folder: String,
    tracked: bool,
    recent: Option<Arc<Lately>>,
}

fn lower(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// Windows' shortcuts to recently opened files, newest first.
fn links(places: &Places) -> Vec<(i64, PathBuf)> {
    let mut links: Vec<(i64, PathBuf)> =
        std::fs::read_dir(places.roaming.join(r"Microsoft\Windows\Recent"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                e.path()
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
            })
            .filter_map(|e| Some((secs(e.metadata().ok()?.modified()), e.path())))
            .collect();
    links.sort_unstable_by_key(|l| std::cmp::Reverse(l.0));
    links
}

fn target(link: &Path) -> Option<PathBuf> {
    std::fs::read(link).ok().and_then(|b| link_target(&b))
}

/// Everything needed to describe a file.
pub struct Reader {
    pub ids: Ids,
    pub places: Places,
    pub settings: Settings,
    pub index: Arc<Index>,
    recent: Mutex<(i64, Arc<Lately>)>,
    tracked: HashMap<char, bool>,
}

fn secs(time: std::io::Result<SystemTime>) -> i64 {
    time.map(sys::unix).unwrap_or(0)
}

fn plain(e: &std::io::Error, name: &str) -> String {
    match e.raw_os_error() {
        Some(5) => format!("Windows won't let you open \u{201c}{name}\u{201d}."),
        Some(2 | 3) => format!("\u{201c}{name}\u{201d} isn't there any more."),
        Some(21) => "There's no disk in that drive.".into(),
        _ => format!("\u{201c}{name}\u{201d} couldn't be opened: {e}"),
    }
}

/// The last part of a path, or the drive (`C:`) for a root.
pub fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || shown(path).trim_end_matches('\\').to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

impl Reader {
    pub fn new(places: Places, settings: Settings, index: Arc<Index>) -> Self {
        let recent = Arc::new(Lately::load(&places));
        let on = sys::tracks_opens();
        let tracked = sys::drives()
            .iter()
            .map(|d| (d.letter, on && d.format == "NTFS"))
            .collect();
        Self {
            ids: Ids::default(),
            places,
            settings,
            index,
            recent: Mutex::new((sys::now(), recent)),
            tracked,
        }
    }

    /// The Recent Items list, read again when it's more than a few seconds old.
    fn recent(&self) -> Arc<Lately> {
        let mut held = self.recent.lock().unwrap_or_else(PoisonError::into_inner);
        if sys::now() - held.0 > 20 {
            *held = (sys::now(), Arc::new(Lately::load(&self.places)));
        }
        held.1.clone()
    }

    pub fn opened(&self, path: &Path) -> Option<i64> {
        self.recent().files.opened(path)
    }

    fn around(&self, folder: Option<&Path>) -> Around {
        let letter = folder.and_then(headroom_core::places::drive_letter);
        let recent = self.recent();
        Around {
            folder: folder.map(shown).unwrap_or_default(),
            tracked: letter.is_some_and(|l| self.tracked.get(&l).copied().unwrap_or(false)),
            recent: folder
                .is_some_and(|f| recent.folders.contains(&lower(f)))
                .then_some(recent),
        }
    }

    fn describe(
        &self,
        path: &Path,
        meta: &Metadata,
        is_dir: bool,
        size: Option<u64>,
        around: &Around,
    ) -> Item {
        let name = name_of(path);
        let (created, modified) = (secs(meta.created()), secs(meta.modified()));
        let used = if is_dir {
            None
        } else {
            let read = around
                .tracked
                .then(|| secs(meta.accessed()).max(created).max(modified));
            around
                .recent
                .as_ref()
                .and_then(|r| r.files.opened(path))
                .max(read)
        };
        Item {
            id: self.ids.of(path),
            kind: if is_dir {
                Kind::Folder
            } else {
                Kind::of(&name)
            },
            folder: around.folder.clone(),
            name,
            is_dir,
            size,
            modified,
            created,
            used,
            hidden: meta.file_attributes() & HIDDEN != 0,
            colour: if is_dir {
                self.settings.colour(path)
            } else {
                None
            },
        }
    }

    pub fn item(&self, path: &Path) -> Result<Item, String> {
        let meta = std::fs::metadata(verbatim(path)).map_err(|e| plain(&e, &name_of(path)))?;
        let size = if meta.is_dir() {
            self.index.folder_size(path)
        } else {
            Some(meta.len())
        };
        Ok(self.describe(
            path,
            &meta,
            meta.is_dir(),
            size,
            &self.around(path.parent()),
        ))
    }

    /// Describes a search result from what the index already knows, without touching the disk.
    pub fn found(&self, m: &Match) -> Item {
        let name = name_of(&m.path);
        Item {
            id: self.ids.of(&m.path),
            kind: if m.is_dir {
                Kind::Folder
            } else {
                Kind::of(&name)
            },
            folder: m.path.parent().map(shown).unwrap_or_default(),
            name,
            is_dir: m.is_dir,
            size: Some(m.size),
            modified: m.modified,
            created: m.modified,
            used: None,
            hidden: false,
            colour: if m.is_dir {
                self.settings.colour(&m.path)
            } else {
                None
            },
        }
    }

    pub fn list(&self, path: &Path) -> Result<Listing, String> {
        let entries = std::fs::read_dir(verbatim(path)).map_err(|e| plain(&e, &name_of(path)))?;
        let around = self.around(Some(path));
        let sizes = self.index.child_sizes(path);
        let mut items = Vec::new();
        for entry in entries.flatten() {
            let (Ok(kind), Ok(meta)) = (entry.file_type(), entry.metadata()) else {
                continue;
            };
            // As in Windows' own explorer, hidden files stay hidden.
            if meta.file_attributes() & HIDDEN != 0 {
                continue;
            }
            let child = path.join(entry.file_name());
            // A link is described by what it leads to.
            let target = kind
                .is_symlink()
                .then(|| std::fs::metadata(verbatim(&child)).ok())
                .flatten();
            let is_dir = target.as_ref().map_or(kind.is_dir(), Metadata::is_dir);
            let size = if is_dir {
                sizes
                    .get(&entry.file_name().to_string_lossy().to_lowercase())
                    .copied()
            } else {
                Some(target.as_ref().unwrap_or(&meta).len())
            };
            items.push(self.describe(&child, &meta, is_dir, size, &around));
        }
        let mut trail: Vec<Item> = path.ancestors().filter_map(|p| self.item(p).ok()).collect();
        trail.reverse();
        let here = self.item(path)?;
        Ok(Listing {
            size: here.size,
            here,
            trail,
            items,
            note: self.note(path),
        })
    }

    /// Headroom's knowledge of what a folder is, reworded for a program without Headroom's pages.
    fn note(&self, path: &Path) -> Option<Note> {
        let about = explain::folder(path, &self.places, None, false)?;
        let level = match about.advice {
            Advice::Yours => return None,
            Advice::Leave => "leave",
            Advice::Clearable | Advice::Developer => "clearable",
            Advice::Manage | Advice::Uninstall => "care",
        };
        let text = [
            "from the Programs page",
            "from the Developer page",
            "from the Clean up page",
        ]
        .iter()
        .fold(about.text.to_string(), |t, page| {
            t.replace(page, "with Headroom")
        })
        .replace("on the Programs page", "in Headroom");
        Some(Note { level, text })
    }

    /// Files the person opened lately, newest first.
    pub fn lately(&self, most: usize) -> Vec<Item> {
        let mut items: Vec<Item> = Vec::new();
        for (when, link) in links(&self.places).into_iter().take(120) {
            let Some(target) = target(&link) else {
                continue;
            };
            let Ok(mut item) = self.item(&target) else {
                continue;
            };
            if item.is_dir || item.hidden || items.iter().any(|i| i.id == item.id) {
                continue;
            }
            item.used = Some(when);
            items.push(item);
            if items.len() == most {
                break;
            }
        }
        items
    }

    /// Turns what a person typed into a folder. A file's path leads to the folder it is in.
    pub fn typed(&self, text: &str) -> Result<PathBuf, String> {
        let mut text = text.trim().trim_matches('"').replace('/', "\\");
        while let Some((before, rest)) = text.split_once('%') {
            let Some((name, after)) = rest.split_once('%') else {
                break;
            };
            let value =
                std::env::var(name).map_err(|_| format!("Windows doesn't know %{name}%."))?;
            text = format!("{before}{value}{after}");
        }
        if text.len() == 2 && text.ends_with(':') {
            text.push('\\');
        }
        let path = PathBuf::from(&text);
        if !path.is_absolute() {
            return Err("Type the whole path, starting with the drive, such as C:\\Users.".into());
        }
        // Tidies `..` and doubled separators, so one folder never gets two numbers.
        let mut tidy = PathBuf::new();
        for part in path.components() {
            match part {
                Component::ParentDir => {
                    tidy.pop();
                }
                Component::CurDir => {}
                other => tidy.push(other),
            }
        }
        let meta = std::fs::metadata(verbatim(&tidy)).map_err(|e| plain(&e, &name_of(&tidy)))?;
        if meta.is_dir() {
            return Ok(tidy);
        }
        tidy.parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| "That isn't a folder.".into())
    }
}
