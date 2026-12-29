#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! The window. It is deliberately thin: the page sends numbers, this file looks up what they stand
//! for, and the engine does the work. `API.md` lists every command.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use fingerpost_core::browse::{Listing, Reader, name_of};
use fingerpost_core::clipboard;
use fingerpost_core::index::Index;
use fingerpost_core::jobs::{self, Runner};
use fingerpost_core::settings::Settings;
use fingerpost_core::thumbs::Thumbs;
use fingerpost_core::types::{Action, Change, Clash, Item, Job, Kind, Progress, Query};
use fingerpost_core::undo::UndoLog;
use headroom_core::places::Places;
use headroom_core::sys;
use serde::Serialize;
use serde_json::{Value, json};
use tauri::http::{Response, StatusCode, header};
use tauri::{AppHandle, Emitter, Manager, State};

struct App {
    read: Reader,
    runner: Arc<Runner>,
    undo: Arc<UndoLog>,
    thumbs: Thumbs,
}

type Shared<'a> = State<'a, Arc<App>>;
type Answer<T> = Result<T, String>;

#[derive(Serialize)]
struct Part {
    kind: Kind,
    size: u64,
}

#[derive(Serialize)]
struct Drive {
    item: Item,
    letter: char,
    label: String,
    total: u64,
    free: u64,
    parts: Vec<Part>,
}

impl App {
    fn path(&self, id: u32) -> Answer<PathBuf> {
        self.read.ids.path(id)
    }

    fn paths(&self, ids: &[u32]) -> Answer<Vec<PathBuf>> {
        ids.iter().map(|&id| self.path(id)).collect()
    }

    fn visit(&self, path: &Path) -> Answer<Listing> {
        let listing = self.read.list(path)?;
        self.read.settings.visited(path, sys::now());
        Ok(listing)
    }

    fn drives(&self) -> Vec<Drive> {
        sys::drives()
            .into_iter()
            .filter_map(|d| {
                let item = self
                    .read
                    .item(&PathBuf::from(format!("{}:\\", d.letter)))
                    .ok()?;
                let parts = self
                    .read
                    .index
                    .by_kind(d.letter)
                    .into_iter()
                    .map(|(kind, size)| Part { kind, size });
                Some(Drive {
                    item,
                    letter: d.letter,
                    label: if d.label.is_empty() && d.system {
                        "Windows".into()
                    } else {
                        d.label
                    },
                    total: d.total,
                    free: d.free,
                    parts: parts.collect(),
                })
            })
            .collect()
    }

    /// Desktop, Documents, Downloads, Pictures and Videos, wherever they really are.
    fn places(&self) -> Vec<Item> {
        const SHOWN: &[&str] = &["Desktop", "Documents", "Downloads", "Pictures", "Videos"];
        let mut found: Vec<(usize, Item)> = self
            .read
            .places
            .personal
            .iter()
            .filter_map(|p| {
                Some((
                    SHOWN
                        .iter()
                        .position(|n| name_of(p).eq_ignore_ascii_case(n))?,
                    self.read.item(p).ok()?,
                ))
            })
            .collect();
        found.sort_by_key(|f| f.0);
        found.into_iter().map(|f| f.1).collect()
    }
}

#[tauri::command(async)]
fn home(app: Shared<'_>) -> Value {
    let read = &app.read;
    let own = |p: &PathBuf| {
        p.parent().is_some() && !read.places.personal.contains(p) && *p != read.places.profile
    };
    let mut folders: Vec<Item> = read
        .settings
        .favourites(sys::now())
        .iter()
        .filter(|p| own(p))
        .filter_map(|p| read.item(p).ok())
        .take(6)
        .collect();
    // Until there is a habit to go on, the usual places are a fair guess.
    for item in app.places() {
        if folders.len() < 4 {
            folders.push(item);
        }
    }
    json!({ "recent": read.lately(8), "folders": folders, "drives": app.drives() })
}

#[tauri::command(async)]
fn places(app: Shared<'_>) -> Value {
    let pinned: Vec<Item> = app
        .read
        .settings
        .pins()
        .iter()
        .filter_map(|p| app.read.item(p).ok())
        .collect();
    json!({ "places": app.places(), "pinned": pinned, "drives": app.drives() })
}

#[tauri::command(async)]
fn open(app: Shared<'_>, id: u32) -> Answer<Listing> {
    app.visit(&app.path(id)?)
}

#[tauri::command(async)]
fn open_path(app: Shared<'_>, text: &str) -> Answer<Listing> {
    app.visit(&app.read.typed(text)?)
}

#[tauri::command(async)]
fn up(app: Shared<'_>, id: u32) -> Answer<Listing> {
    let path = app.path(id)?;
    app.visit(path.parent().ok_or("You're at the top of the drive.")?)
}

#[tauri::command(async)]
fn refresh(app: Shared<'_>, id: u32) -> Answer<Listing> {
    app.read.list(&app.path(id)?)
}

#[tauri::command(async)]
fn look_inside(app: Shared<'_>, id: u32) -> Answer<Value> {
    let path = app.path(id)?;
    let inside = app
        .read
        .index
        .look_inside(&path, 6)
        .ok_or("Still reading your drives. Try again in a moment.")?;
    let pictures: Vec<Item> = inside.pictures.iter().map(|m| app.read.found(m)).collect();
    Ok(json!({
        "item": app.read.item(&path)?,
        "pictures": pictures,
        "files": inside.files,
        "folders": inside.folders,
        "size": inside.size,
        "biggest": inside.biggest.as_ref().map(|m| app.read.found(m)),
    }))
}

#[tauri::command(async)]
fn details(app: Shared<'_>, id: u32) -> Answer<Value> {
    let path = app.path(id)?;
    let open_in = if path.is_file() {
        sys::open_in(&path)
    } else {
        Vec::new()
    };
    Ok(
        json!({ "item": app.read.item(&path)?, "path": path, "opened_by_you": app.read.opened(&path), "open_in": open_in }),
    )
}

#[tauri::command(async)]
fn find(app: Shared<'_>, query: Query) -> Value {
    let start = Instant::now();
    let (total, matches) = app.read.index.find(&query);
    let items: Vec<Item> = matches.iter().map(|m| app.read.found(m)).collect();
    json!({ "total": total, "items": items, "took_ms": start.elapsed().as_secs_f64() * 1000.0 })
}

#[tauri::command(async)]
fn index_progress(app: Shared<'_>) -> Progress {
    app.read.index.progress()
}

#[tauri::command(async)]
fn launch(app: Shared<'_>, id: u32) -> Answer<()> {
    let path = app.path(id)?;
    if !path.exists() {
        return Err(format!(
            "\u{201c}{}\u{201d} isn't there any more.",
            name_of(&path)
        ));
    }
    let opened = sys::shell_open("open", &path.to_string_lossy(), "");
    opened
        .then_some(())
        .ok_or_else(|| "Windows doesn't have a program for that kind of file.".into())
}

#[tauri::command(async)]
fn reveal(app: Shared<'_>, id: u32) -> Answer<()> {
    // Names can't contain quotes on Windows, so quoting is enough.
    let args = format!("/select,\"{}\"", app.path(id)?.display());
    sys::shell_open("open", "explorer.exe", &args)
        .then_some(())
        .ok_or_else(|| "Windows' explorer wouldn't open.".into())
}

#[tauri::command(async)]
fn rename(app: Shared<'_>, id: u32, name: &str) -> Answer<Item> {
    let old = app.path(id)?;
    let new = jobs::rename(&old, name, &app.undo)?;
    app.read.settings.renamed(&old, &new);
    app.read.item(&new)
}

#[tauri::command(async)]
fn new_folder(app: Shared<'_>, id: u32, name: &str) -> Answer<Item> {
    app.read
        .item(&jobs::new_folder(&app.path(id)?, name, &app.undo)?)
}

#[tauri::command(async)]
fn check(app: Shared<'_>, ids: Vec<u32>) -> Answer<Value> {
    Ok(json!({ "warning": jobs::check(&app.paths(&ids)?, &app.read.places) }))
}

#[tauri::command(async)]
fn clashes(app: Shared<'_>, ids: Vec<u32>, target: u32) -> Answer<Vec<String>> {
    Ok(jobs::clashes(&app.paths(&ids)?, &app.path(target)?))
}

#[tauri::command(async)]
fn start(
    app: Shared<'_>,
    action: Action,
    ids: Vec<u32>,
    target: Option<u32>,
    clash: Clash,
) -> Answer<u32> {
    let target = target.map(|t| app.path(t)).transpose()?;
    app.runner.start(action, app.paths(&ids)?, target, clash)
}

#[tauri::command(async)]
fn cancel(app: Shared<'_>, job: u32) {
    app.runner.cancel(job);
}

#[tauri::command(async)]
fn retry(app: Shared<'_>, job: u32) -> Answer<u32> {
    app.runner.retry(job)
}

#[tauri::command(async)]
fn jobs_now(app: Shared<'_>) -> Vec<Job> {
    app.runner.jobs()
}

#[tauri::command(async)]
fn changes(app: Shared<'_>) -> Vec<Change> {
    app.undo.list()
}

#[tauri::command(async)]
fn undo(app: Shared<'_>, change: u32) -> Answer<()> {
    app.undo.undo(change)
}

#[tauri::command(async)]
fn clip_copy(app: Shared<'_>, ids: Vec<u32>, cut: bool) -> Answer<()> {
    clipboard::put(&app.paths(&ids)?, cut)
}

#[tauri::command(async)]
fn clip_paste(app: Shared<'_>, target: u32, clash: Clash) -> Answer<u32> {
    let (sources, cut) = clipboard::take()?;
    let action = if cut { Action::Move } else { Action::Copy };
    let job = app
        .runner
        .start(action, sources, Some(app.path(target)?), clash)?;
    if cut {
        // Cut files can only be pasted once.
        let _ = clipboard::clear();
    }
    Ok(job)
}

#[tauri::command(async)]
fn set_colour(app: Shared<'_>, id: u32, colour: Option<String>) -> Answer<()> {
    app.read
        .settings
        .set_colour(&app.path(id)?, colour.as_deref())
}

#[tauri::command(async)]
fn pin(app: Shared<'_>, id: u32, on: bool) -> Answer<()> {
    app.read.settings.pin(&app.path(id)?, on)
}

fn begin(handle: &AppHandle) -> Result<App, Box<dyn std::error::Error>> {
    let roots = sys::drives()
        .iter()
        .map(|d| PathBuf::from(format!("{}:\\", d.letter)))
        .collect();
    let (progress, changed, job) = (handle.clone(), handle.clone(), handle.clone());
    let index = Index::start(
        roots,
        move |p| {
            let _ = progress.emit("index", p);
        },
        move |folders| {
            let Some(app) = changed.try_state::<Arc<App>>() else {
                return;
            };
            for id in folders.iter().filter_map(|f| app.read.ids.known(f)) {
                let _ = changed.emit("changed", json!({ "folder": id }));
            }
        },
    );
    let undo = Arc::new(UndoLog::new());
    let runner = Runner::new(undo.clone(), move |j| {
        let _ = job.emit("job", j);
    });
    let settings = Settings::load(&handle.path().app_local_data_dir()?);
    Ok(App {
        read: Reader::new(Places::detect(), settings, index),
        runner,
        undo,
        thumbs: Thumbs::default(),
    })
}

/// Serves `http://thumb.localhost/<id>?s=<size>`.
fn picture(
    handle: &AppHandle,
    uri: &tauri::http::Uri,
    reply: impl FnOnce(Response<Vec<u8>>) + Send + 'static,
) {
    let missing = || {
        Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Vec::new())
            .unwrap_or_default()
    };
    let id = uri.path().trim_start_matches('/').parse().ok();
    let px = uri
        .query()
        .and_then(|q| q.strip_prefix("s=")?.parse().ok())
        .unwrap_or(256);
    let app = handle.try_state::<Arc<App>>();
    let Some((app, path)) = app.and_then(|app| Some((app.clone(), app.path(id?).ok()?))) else {
        return reply(missing());
    };
    app.thumbs.make(path, px, move |png| {
        reply(png.map_or_else(missing, |png| {
            Response::builder()
                .header(header::CONTENT_TYPE, "image/png")
                .header(header::CACHE_CONTROL, "max-age=30")
                .body(png.to_vec())
                .unwrap_or_default()
        }));
    });
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .register_asynchronous_uri_scheme_protocol("thumb", |context, request, responder| {
            picture(context.app_handle(), request.uri(), move |response| {
                responder.respond(response)
            });
        })
        .setup(|app| {
            let state = begin(app.handle())?;
            app.manage(Arc::new(state));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            home,
            places,
            open,
            open_path,
            up,
            refresh,
            look_inside,
            details,
            find,
            index_progress,
            launch,
            reveal,
            rename,
            new_folder,
            check,
            clashes,
            start,
            cancel,
            retry,
            jobs_now,
            changes,
            undo,
            clip_copy,
            clip_paste,
            set_colour,
            pin
        ])
        .run(tauri::generate_context!())
        .expect("Fingerpost couldn't start");
}
