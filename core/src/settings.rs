//! What the person has chosen: folder colours, pins, and which folders they visit most.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use headroom_core::places::{same, within};
use serde::{Deserialize, Serialize};

const COLOURS: &[&str] = &["coral", "green", "sun", "sky"];

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    colours: HashMap<PathBuf, String>,
    pins: Vec<PathBuf>,
    visits: HashMap<PathBuf, (u32, i64)>,
}

pub struct Settings {
    file: PathBuf,
    saved: Mutex<Saved>,
}

/// Windows ignores the case of names, so settings must too.
fn key(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().to_lowercase())
}

impl Settings {
    /// Starts fresh if the file is missing or damaged; these are conveniences, not data.
    pub fn load(folder: &Path) -> Self {
        let file = folder.join("settings.json");
        let saved = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            file,
            saved: Mutex::new(saved),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Saved> {
        self.saved.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, saved: &Saved) -> Result<(), String> {
        let write = || -> std::io::Result<()> {
            if let Some(folder) = self.file.parent() {
                std::fs::create_dir_all(folder)?;
            }
            // Written beside the real file first, so a crash can't leave half of it.
            let part = self.file.with_extension("part");
            std::fs::write(&part, serde_json::to_vec(saved)?)?;
            std::fs::rename(&part, &self.file)
        };
        write().map_err(|e| format!("Your settings couldn't be saved: {e}"))
    }

    pub fn colour(&self, path: &Path) -> Option<String> {
        self.lock().colours.get(&key(path)).cloned()
    }

    pub fn set_colour(&self, path: &Path, colour: Option<&str>) -> Result<(), String> {
        let mut saved = self.lock();
        match colour {
            Some(c) if COLOURS.contains(&c) => {
                saved.colours.insert(key(path), c.into());
            }
            Some(_) => return Err("That isn't one of the colours.".into()),
            None => {
                saved.colours.remove(&key(path));
            }
        }
        self.save(&saved)
    }

    pub fn pins(&self) -> Vec<PathBuf> {
        self.lock().pins.clone()
    }

    pub fn pin(&self, path: &Path, on: bool) -> Result<(), String> {
        let mut saved = self.lock();
        saved.pins.retain(|p| !same(p, path));
        if on {
            saved.pins.push(path.to_path_buf());
        }
        self.save(&saved)
    }

    /// Counts a visit. A failure to save isn't worth interrupting anyone for.
    pub fn visited(&self, path: &Path, now: i64) {
        let mut saved = self.lock();
        let visit = saved.visits.entry(path.to_path_buf()).or_default();
        *visit = (visit.0 + 1, now);
        if saved.visits.len() > 400 {
            let old = now - 90 * 86_400;
            saved.visits.retain(|_, v| v.1 > old && v.0 > 1);
        }
        let _ = self.save(&saved);
    }

    /// Folders by how often they're opened, with visits from long ago counting for less.
    pub fn favourites(&self, now: i64) -> Vec<PathBuf> {
        let saved = self.lock();
        let mut all: Vec<(f64, &PathBuf)> = saved
            .visits
            .iter()
            .map(|(path, (count, last))| {
                let weeks = (now - last).max(0) as f64 / (7.0 * 86_400.0);
                (f64::from(*count) / (1.0 + weeks), path)
            })
            .collect();
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        all.into_iter().map(|(_, p)| p.clone()).collect()
    }

    /// Keeps colours and pins attached when a folder is renamed.
    pub fn renamed(&self, from: &Path, to: &Path) {
        let mut saved = self.lock();
        let shift = |path: &Path, from: &Path, to: &Path| -> Option<PathBuf> {
            within(path, from).then(|| {
                let rest: PathBuf = path.components().skip(from.components().count()).collect();
                if rest.as_os_str().is_empty() {
                    to.to_path_buf()
                } else {
                    to.join(rest)
                }
            })
        };
        saved.colours = std::mem::take(&mut saved.colours)
            .into_iter()
            .map(|(p, c)| (shift(&p, &key(from), &key(to)).unwrap_or(p), c))
            .collect();
        for pin in &mut saved.pins {
            if let Some(new) = shift(pin, from, to) {
                *pin = new;
            }
        }
        let _ = self.save(&saved);
    }
}
