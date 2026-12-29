//! Small pictures of files, made by Windows itself, so every format it knows works here too.

use std::collections::{HashMap, VecDeque};
use std::fs::{FileTimes, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use headroom_core::places::verbatim;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, ReleaseDC,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
    SIIGBF_THUMBNAILONLY,
};
use windows::core::HSTRING;

use crate::types::Kind;

type Picture = Option<Arc<Vec<u8>>>;
type Reply = Box<dyn FnOnce(Picture) + Send>;
type Key = (PathBuf, i64, i32);

const HELD_BYTES: usize = 48 << 20;

#[derive(Default)]
struct Cache {
    pictures: HashMap<Key, Arc<Vec<u8>>>,
    order: VecDeque<Key>,
    bytes: usize,
}

impl Cache {
    fn keep(&mut self, key: Key, picture: Arc<Vec<u8>>) {
        self.bytes += picture.len();
        self.order.push_back(key.clone());
        self.pictures.insert(key, picture);
        while self.bytes > HELD_BYTES {
            let Some(old) = self.order.pop_front() else {
                break;
            };
            if let Some(gone) = self.pictures.remove(&old) {
                self.bytes -= gone.len();
            }
        }
    }
}

pub struct Thumbs {
    work: Mutex<Sender<(PathBuf, i32, Reply)>>,
}

impl Default for Thumbs {
    fn default() -> Self {
        let (work, jobs) = channel::<(PathBuf, i32, Reply)>();
        let (jobs, cache) = (
            Arc::new(Mutex::new(jobs)),
            Arc::new(Mutex::new(Cache::default())),
        );
        for _ in 0..3 {
            let (jobs, cache) = (jobs.clone(), cache.clone());
            std::thread::spawn(move || {
                let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                while let Some((path, px, reply)) = next(&jobs) {
                    reply(get(&path, px, &cache));
                }
            });
        }
        Self {
            work: Mutex::new(work),
        }
    }
}

fn next(jobs: &Mutex<Receiver<(PathBuf, i32, Reply)>>) -> Option<(PathBuf, i32, Reply)> {
    jobs.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .recv()
        .ok()
}

impl Thumbs {
    /// Makes a PNG no larger than `px` on its longer side, then calls `reply` from another thread.
    pub fn make(&self, path: PathBuf, px: i32, reply: impl FnOnce(Picture) + Send + 'static) {
        let work = self.work.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = work.send((path, px.clamp(32, 1024), Box::new(reply)));
    }
}

fn get(path: &Path, px: i32, cache: &Mutex<Cache>) -> Picture {
    let meta = std::fs::metadata(verbatim(path)).ok()?;
    let modified = meta.modified().map(headroom_core::sys::unix).unwrap_or(0);
    let key = (path.to_path_buf(), modified, px);
    if let Some(held) = cache
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .pictures
        .get(&key)
    {
        return Some(held.clone());
    }
    let icon = Kind::of(&path.to_string_lossy()) == Kind::Program;
    let picture = Arc::new(unsafe { draw(path, px, icon) }?);
    if let Ok(read) = meta.accessed() {
        put_back_read_date(path, read);
    }
    cache
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .keep(key, picture.clone());
    Some(picture)
}

/// Looking at a folder isn't using the files in it. Making a picture reads the file, which would
/// otherwise make a forgotten video look recently used, here and in Headroom.
fn put_back_read_date(path: &Path, read: std::time::SystemTime) {
    const WRITE_ATTRIBUTES: u32 = 0x100;
    if let Ok(file) = OpenOptions::new()
        .access_mode(WRITE_ATTRIBUTES)
        .open(verbatim(path))
    {
        let _ = file.set_times(FileTimes::new().set_accessed(read));
    }
}

unsafe fn draw(path: &Path, px: i32, icon: bool) -> Option<Vec<u8>> {
    unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let how = if icon {
            SIIGBF_ICONONLY
        } else {
            SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK
        };
        let bitmap = factory.GetImage(SIZE { cx: px, cy: px }, how).ok()?;
        let png = encode(bitmap);
        let _ = DeleteObject(bitmap.into());
        png
    }
}

unsafe fn encode(bitmap: HBITMAP) -> Option<Vec<u8>> {
    let mut about = BITMAP::default();
    let size = size_of::<BITMAP>() as i32;
    if unsafe { GetObjectW(bitmap.into(), size, Some((&raw mut about).cast())) } == 0 {
        return None;
    }
    let (width, height) = (about.bmWidth, about.bmHeight.abs());
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // top row first
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    let lines = unsafe {
        let screen = GetDC(None);
        let out = Some(pixels.as_mut_ptr().cast());
        let lines = GetDIBits(
            screen,
            bitmap,
            0,
            height as u32,
            out,
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, screen);
        lines
    };
    if lines != height {
        return None;
    }
    // Some sources leave transparency empty, meaning "none", rather than "invisible".
    let solid = pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 0);
    for p in pixels.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
        let alpha = u16::from(p[3]);
        if solid {
            p[3] = 255;
        } else if alpha > 0 && alpha < 255 {
            // Windows stores colours already multiplied by their transparency; PNG doesn't.
            for c in &mut p[..3] {
                *c = (u16::from(*c) * 255 / alpha).min(255) as u8;
            }
        }
    }
    let mut out = Vec::new();
    let mut png = png::Encoder::new(&mut out, width as u32, height as u32);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.set_compression(png::Compression::Fast);
    png.write_header().ok()?.write_image_data(&pixels).ok()?;
    Some(out)
}
