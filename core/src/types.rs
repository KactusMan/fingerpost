//! Shapes shared by the engine, the window and the website's demo. `API.md` documents them as JSON.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Folder,
    Picture,
    Video,
    Audio,
    Document,
    Archive,
    Program,
    Other,
}

impl Kind {
    pub fn of(name: &str) -> Self {
        let ext = name
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "heic" | "avif"
            | "svg" | "ico" | "psd" | "ai" | "raw" | "cr2" | "cr3" | "nef" | "arw" | "dng" => {
                Self::Picture
            }
            "mp4" | "mkv" | "mov" | "avi" | "wmv" | "webm" | "m4v" | "mpg" | "mpeg" => Self::Video,
            "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg" | "wma" | "opus" => Self::Audio,
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "csv" | "ppt" | "pptx" | "txt" | "md"
            | "rtf" | "odt" | "epub" => Self::Document,
            "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "xz" | "iso" => Self::Archive,
            "exe" | "msi" | "msix" | "bat" | "cmd" | "ps1" | "lnk" | "dll" => Self::Program,
            _ => Self::Other,
        }
    }
}

/// One file or folder, as the window sees it. `id` is the only way the window can name it back.
#[derive(Clone, Debug, Serialize)]
pub struct Item {
    pub id: u32,
    pub name: String,
    /// The folder it sits in, for showing only.
    pub folder: String,
    pub kind: Kind,
    pub is_dir: bool,
    /// `None` for a folder whose size isn't known yet.
    pub size: Option<u64>,
    pub modified: i64,
    pub created: i64,
    /// Latest sign of use, in Unix seconds. `None` when Windows isn't recording it.
    pub used: Option<i64>,
    pub hidden: bool,
    /// A folder's chosen colour: coral, green, sun, sky, or none for grey.
    pub colour: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Clash {
    /// Add " (2)" to the new one.
    KeepBoth,
    /// Send the old one to the Recycle Bin first.
    Replace,
    Skip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Copy,
    Move,
    Recycle,
}

/// Something that could not be done, with the reason in plain words.
#[derive(Clone, Debug, Serialize)]
pub struct Problem {
    pub name: String,
    pub why: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Running,
    Done,
    Cancelled,
}

/// A copy, move or delete in progress or just finished.
#[derive(Clone, Debug, Serialize)]
pub struct Job {
    pub id: u32,
    pub action: Action,
    pub state: State,
    /// Such as "Copying 2 folders to Archive".
    pub title: String,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub done_files: u64,
    pub total_files: u64,
    pub seconds_left: Option<u64>,
    pub problems: Vec<Problem>,
}

/// One line in the undo list, newest first.
#[derive(Clone, Debug, Serialize)]
pub struct Change {
    pub id: u32,
    /// Such as "Renamed notes.txt to ideas.txt".
    pub title: String,
    pub when: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Query {
    pub text: String,
    pub kind: Option<Kind>,
    pub min_size: u64,
    /// Only things not used for at least this many days.
    pub idle_days: u32,
    pub limit: usize,
}

/// A raw match from the index, before it is given an id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: u64,
    pub modified: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Progress {
    pub ready: bool,
    pub files: u64,
}
