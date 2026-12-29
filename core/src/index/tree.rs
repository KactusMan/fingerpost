//! One drive held in memory: compact entries, plus every lower-cased name in one long string so that a
//! search is a single sweep. A folder always comes before what is inside it, which lets one pass over
//! the entries add up or hand down anything along the tree.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use crate::types::{Kind, Match};

pub const ROOT: u32 = 0;
const NONE: u32 = u32::MAX;

const DEAD: u8 = 1;
/// Inside a folder the person rarely means, such as Windows or node_modules.
const QUIET: u8 = 2;
/// Is itself such a folder, so everything below it is quiet.
const QUIETENS: u8 = 4;
const HIDDEN: u8 = 8;

/// One line of a folder's listing.
#[derive(Clone, Debug)]
pub struct Found {
    pub name: OsString,
    pub is_dir: bool,
    pub hidden: bool,
    pub size: u64,
    pub modified: i64,
    /// Latest sign of use in Unix seconds, zero when unknown.
    pub used: u32,
}

pub struct Entry {
    /// For a folder, everything below it.
    pub size: u64,
    pub modified: i64,
    pub used: u32,
    pub parent: u32,
    next: u32,
    first: u32,
    /// Where the name in its own capitals starts, if that differs from the lower-case one.
    original: u32,
    pub kind: Kind,
    flags: u8,
}

impl Entry {
    pub fn is_dir(&self) -> bool {
        self.kind == Kind::Folder
    }

    pub fn alive(&self) -> bool {
        self.flags & DEAD == 0
    }

    pub fn quiet(&self) -> bool {
        self.flags & QUIET != 0
    }
}

pub struct Tree {
    root: PathBuf,
    pub entries: Vec<Entry>,
    /// Where each entry's name starts in `lower`. Names end with a zero byte.
    starts: Vec<u32>,
    pub lower: String,
    originals: Vec<u8>,
    /// Every folder, parents first. May include removed ones.
    pub dirs: Vec<u32>,
    pub kinds: [u64; 8],
    pub files: u64,
    dead: usize,
}

/// Lower-cases so that two spellings of a name compare equal, whatever the script.
pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    // Greek has two small sigmas for one capital.
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ς' { 'σ' } else { c })
        .collect()
}

/// `Vec` doubles when full. At this size that would waste more memory than the index itself needs.
fn room<T>(list: &mut Vec<T>, extra: usize) {
    if list.capacity() - list.len() < extra {
        list.reserve_exact(extra.max(list.len() / 8).max(64));
    }
}

impl Tree {
    pub fn new(root: PathBuf) -> Self {
        let mut tree = Self {
            root,
            entries: Vec::new(),
            starts: Vec::new(),
            lower: String::new(),
            originals: Vec::new(),
            dirs: Vec::new(),
            kinds: [0; 8],
            files: 0,
            dead: 0,
        };
        let top = Found {
            name: OsString::new(),
            is_dir: true,
            hidden: false,
            size: 0,
            modified: 0,
            used: 0,
        };
        tree.push(NONE, &top);
        tree
    }

    pub fn len(&self) -> u32 {
        self.entries.len() as u32
    }

    pub fn get(&self, id: u32) -> &Entry {
        &self.entries[id as usize]
    }

    fn get_mut(&mut self, id: u32) -> &mut Entry {
        &mut self.entries[id as usize]
    }

    /// Adds an entry. Folder totals are left to the caller.
    pub fn push(&mut self, parent: u32, found: &Found) -> u32 {
        let id = self.len();
        let text = found.name.to_string_lossy();
        let lower = fold(&text);
        let kind = if found.is_dir {
            Kind::Folder
        } else {
            Kind::of(&text)
        };

        let mut flags = if found.hidden { HIDDEN } else { 0 };
        let mut next = NONE;
        if parent != NONE {
            let up = self.get_mut(parent);
            next = std::mem::replace(&mut up.first, id);
            if up.flags & (QUIET | QUIETENS) != 0 {
                flags |= QUIET;
            }
        }
        if found.is_dir {
            let quietens = match lower.as_str() {
                "windows" | "program files" | "program files (x86)" => parent == ROOT,
                "appdata" | "node_modules" | ".git" => true,
                _ => false,
            };
            if quietens {
                flags |= QUIETENS;
            }
            room(&mut self.dirs, 1);
            self.dirs.push(id);
        } else {
            self.files += 1;
            self.kinds[kind as usize] += found.size;
        }

        let bytes = found.name.as_encoded_bytes();
        let original = if bytes == lower.as_bytes() {
            NONE
        } else {
            let at = self.originals.len() as u32;
            room(&mut self.originals, bytes.len() + 1);
            self.originals.extend_from_slice(bytes);
            self.originals.push(0);
            at
        };
        room(&mut self.starts, 1);
        self.starts.push(self.lower.len() as u32);
        if self.lower.capacity() - self.lower.len() <= lower.len() {
            self.lower
                .reserve_exact((self.lower.len() / 8).max(lower.len() + 64));
        }
        self.lower.push_str(&lower);
        self.lower.push('\0');

        room(&mut self.entries, 1);
        self.entries.push(Entry {
            size: if found.is_dir { 0 } else { found.size },
            modified: found.modified,
            used: found.used,
            parent,
            next,
            first: NONE,
            original,
            kind,
            flags,
        });
        id
    }

    /// Adds up folder sizes after a fresh walk.
    pub fn add_up(&mut self) {
        for id in (1..self.entries.len()).rev() {
            let (size, parent) = (self.entries[id].size, self.entries[id].parent);
            self.get_mut(parent).size += size;
        }
    }

    pub fn shrink(&mut self) {
        self.entries.shrink_to_fit();
        self.starts.shrink_to_fit();
        self.lower.shrink_to_fit();
        self.originals.shrink_to_fit();
        self.dirs.shrink_to_fit();
    }

    /// Where an entry's lower-case name starts and ends in `lower`.
    pub fn span(&self, id: u32) -> (usize, usize) {
        let id = id as usize;
        let end = self
            .starts
            .get(id + 1)
            .map_or(self.lower.len(), |&s| s as usize);
        (self.starts[id] as usize, end - 1)
    }

    pub fn lower_name(&self, id: u32) -> &str {
        let (start, end) = self.span(id);
        &self.lower[start..end]
    }

    pub fn name(&self, id: u32) -> &OsStr {
        let original = self.get(id).original;
        if original == NONE {
            return OsStr::new(self.lower_name(id));
        }
        let rest = &self.originals[original as usize..];
        let end = memchr::memchr(0, rest).unwrap_or(rest.len());
        // SAFETY: these are exactly the bytes `push` took from an `OsStr`, whole.
        unsafe { OsStr::from_encoded_bytes_unchecked(&rest[..end]) }
    }

    /// Which entry's name covers `at`, looking forwards from `from`. Quick when it is close by.
    pub fn entry_at(&self, from: u32, at: usize) -> u32 {
        let at = at as u32;
        let (mut low, mut step) = (from as usize, 1);
        while self.starts.get(low + step).is_some_and(|&s| s <= at) {
            low += step;
            step *= 2;
        }
        let high = (low + step).min(self.starts.len());
        (low + self.starts[low..high].partition_point(|&s| s <= at) - 1) as u32
    }

    pub fn path(&self, mut id: u32) -> PathBuf {
        let mut names = Vec::new();
        while id != ROOT {
            names.push(self.name(id));
            id = self.get(id).parent;
        }
        let mut path = self.root.clone();
        path.extend(names.into_iter().rev());
        path
    }

    pub fn to_match(&self, id: u32) -> Match {
        let entry = self.get(id);
        Match {
            path: self.path(id),
            is_dir: entry.is_dir(),
            size: entry.size,
            modified: entry.modified,
        }
    }

    pub fn children(&self, id: u32) -> impl Iterator<Item = u32> {
        let mut at = self.get(id).first;
        std::iter::from_fn(move || {
            let id = (at != NONE).then_some(at)?;
            at = self.get(id).next;
            Some(id)
        })
    }

    /// The folder reached by following `names` down from the root, ignoring capitals.
    pub fn folder<'a>(&self, names: impl IntoIterator<Item = &'a OsStr>) -> Option<u32> {
        names.into_iter().try_fold(ROOT, |id, name| {
            let lower = fold(&name.to_string_lossy());
            let mut close = None;
            for child in self.children(id) {
                if self.get(child).is_dir() && self.lower_name(child) == lower {
                    // Folders shared with Linux can hold both "a" and "A".
                    if self.name(child) == name {
                        return Some(child);
                    }
                    close = Some(child);
                }
            }
            close
        })
    }

    fn found(&self, id: u32) -> Found {
        let entry = self.get(id);
        Found {
            name: self.name(id).to_os_string(),
            is_dir: entry.is_dir(),
            hidden: entry.flags & HIDDEN != 0,
            size: entry.size,
            modified: entry.modified,
            used: entry.used,
        }
    }

    /// Whether a listing says something new about an entry. Being read since doesn't count.
    pub fn differs(&self, id: u32, found: &Found) -> bool {
        let entry = self.get(id);
        entry.modified != found.modified
            || (entry.flags & HIDDEN != 0) != found.hidden
            || !entry.is_dir() && entry.size != found.size
    }

    fn update(&mut self, id: u32, found: &Found) -> i64 {
        let entry = self.get_mut(id);
        entry.modified = found.modified;
        entry.used = found.used;
        entry.flags = entry.flags & !HIDDEN | if found.hidden { HIDDEN } else { 0 };
        if entry.is_dir() {
            return 0;
        }
        let (old, kind) = (
            std::mem::replace(&mut entry.size, found.size),
            entry.kind as usize,
        );
        self.kinds[kind] = self.kinds[kind] - old + found.size;
        found.size as i64 - old as i64
    }

    /// Adds a folder along with everything a walk found in it. Returns its size.
    fn graft(&mut self, parent: u32, found: &Found, inside: &Tree) -> i64 {
        // Both trees grow one entry at a time, so ids inside are simply shifted.
        let base = self.push(parent, found);
        self.get_mut(base).size = inside.get(ROOT).size;
        for id in 1..inside.len() {
            let new = self.push(base + inside.get(id).parent, &inside.found(id));
            self.get_mut(new).size = inside.get(id).size;
        }
        inside.get(ROOT).size as i64
    }

    fn remove(&mut self, top: u32) -> i64 {
        let mut waiting = vec![top];
        while let Some(id) = waiting.pop() {
            waiting.extend(self.children(id));
            let entry = self.get_mut(id);
            entry.flags |= DEAD;
            let (kind, size) = (entry.kind, entry.size);
            self.dead += 1;
            if kind != Kind::Folder {
                self.files -= 1;
                self.kinds[kind as usize] -= size;
            }
        }
        -(self.get(top).size as i64)
    }

    /// Brings one folder up to date and corrects the totals of every folder above it.
    pub fn apply(&mut self, folder: u32, news: &News) {
        let mut change = 0;
        for &id in &news.gone {
            change += self.remove(id);
        }
        if !news.gone.is_empty() {
            let kept: Vec<u32> = self
                .children(folder)
                .filter(|&c| self.get(c).alive())
                .collect();
            let mut next = NONE;
            for &id in kept.iter().rev() {
                self.get_mut(id).next = next;
                next = id;
            }
            self.get_mut(folder).first = next;
        }
        for (id, found) in &news.changed {
            change += self.update(*id, found);
        }
        for (found, inside) in &news.added {
            change += match inside {
                Some(inside) => self.graft(folder, found, inside),
                None => {
                    self.push(folder, found);
                    found.size as i64
                }
            };
        }
        let mut at = folder;
        while change != 0 && at != NONE {
            let entry = self.get_mut(at);
            entry.size = entry.size.saturating_add_signed(change);
            at = entry.parent;
        }
    }

    /// Whether removed entries now take up enough room to be worth clearing out.
    pub fn wasteful(&self) -> bool {
        self.dead > 10_000 && self.dead > self.entries.len() / 4
    }

    /// The same tree without its removed entries.
    pub fn compacted(&self) -> Self {
        let mut tree = Self::new(self.root.clone());
        let mut ids = vec![ROOT; self.entries.len()];
        tree.entries[0].size = self.entries[0].size;
        for id in 1..self.len() {
            let entry = self.get(id);
            if entry.alive() {
                let new = tree.push(ids[entry.parent as usize], &self.found(id));
                tree.get_mut(new).size = entry.size;
                ids[id as usize] = new;
            }
        }
        tree
    }
}

/// How a folder's listing differs from what the tree holds.
#[derive(Default)]
pub struct News {
    pub gone: Vec<u32>,
    pub changed: Vec<(u32, Found)>,
    /// New entries, with what is inside them if they are folders.
    pub added: Vec<(Found, Option<Tree>)>,
}
