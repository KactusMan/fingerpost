//! Sharing copied files with other programs, the same way Windows Explorer does.

use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::time::Duration;

use headroom_core::places::shown;
use headroom_core::sys;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_HDROP, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE};
use windows::Win32::UI::Shell::{DROPFILES, DragQueryFileW, HDROP};
use windows::core::w;

const BUSY: &str = "Another program is using the clipboard. Try again in a moment.";
const NO_FILES: &str = "There are no copied files to paste.";

/// Holds the clipboard open, and lets go of it however the function ends.
struct Open;

impl Open {
    fn new() -> Result<Self, String> {
        for _ in 0..20 {
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Ok(Self);
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        Err(BUSY.into())
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

fn effect_format() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) }
}

/// A `DROPFILES` header, then each path, each ended by a zero, and one more zero.
fn encode(paths: &[PathBuf]) -> Vec<u8> {
    let start = size_of::<DROPFILES>();
    let mut data = vec![0u8; start];
    data[..4].copy_from_slice(&(start as u32).to_le_bytes());
    // `fWide`, the last field: the paths are UTF-16.
    data[start - 4..].copy_from_slice(&1u32.to_le_bytes());
    for path in paths {
        let plain = PathBuf::from(shown(path));
        data.extend(
            plain
                .as_os_str()
                .encode_wide()
                .chain([0])
                .flat_map(u16::to_le_bytes),
        );
    }
    data.extend([0, 0]);
    data
}

fn set(format: u32, data: &[u8]) -> Result<(), String> {
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, data.len()).map_err(|_| BUSY)?;
        let place = GlobalLock(memory);
        if place.is_null() {
            let _ = GlobalFree(Some(memory));
            return Err(BUSY.into());
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), place.cast(), data.len());
        let _ = GlobalUnlock(memory);
        // Windows owns the memory from here on, but only if this works.
        if SetClipboardData(format, Some(HANDLE(memory.0))).is_err() {
            let _ = GlobalFree(Some(memory));
            return Err(BUSY.into());
        }
    }
    Ok(())
}

/// Puts files on the clipboard. `cut` asks whoever pastes them to move instead of copy.
pub fn put(paths: &[PathBuf], cut: bool) -> Result<(), String> {
    if paths.is_empty() {
        return Err("Nothing is selected.".into());
    }
    let effect = if cut {
        DROPEFFECT_MOVE.0
    } else {
        DROPEFFECT_COPY.0 | DROPEFFECT_LINK.0
    };
    let _open = Open::new()?;
    unsafe { EmptyClipboard() }.map_err(|_| BUSY)?;
    // The effect goes first: if the files then fail, nobody sees a cut mistaken for a copy.
    set(effect_format(), &effect.to_le_bytes())?;
    set(CF_HDROP.0.into(), &encode(paths))
}

/// The files on the clipboard, and whether they were cut. The clipboard is left as it is.
pub fn take() -> Result<(Vec<PathBuf>, bool), String> {
    let _open = Open::new()?;
    let paths: Vec<PathBuf> = unsafe {
        let drop = HDROP(GetClipboardData(CF_HDROP.0.into()).map_err(|_| NO_FILES)?.0);
        (0..DragQueryFileW(drop, u32::MAX, None))
            .map(|index| {
                let mut name = vec![0u16; DragQueryFileW(drop, index, None) as usize + 1];
                DragQueryFileW(drop, index, Some(&mut name));
                PathBuf::from(sys::from_wide(&name))
            })
            .collect()
    };
    if paths.is_empty() {
        return Err(NO_FILES.into());
    }
    let effect = unsafe { GetClipboardData(effect_format()) }.map_or(0, |handle| unsafe {
        let memory = HGLOBAL(handle.0);
        let place = GlobalLock(memory).cast::<u32>();
        if place.is_null() || GlobalSize(memory) < 4 {
            return 0;
        }
        let effect = place.read_unaligned();
        let _ = GlobalUnlock(memory);
        effect
    });
    Ok((
        paths,
        effect & DROPEFFECT_MOVE.0 != 0 && effect & DROPEFFECT_COPY.0 == 0,
    ))
}

/// Empties the clipboard. Call it once cut files have started moving, so they can't be pasted twice.
pub fn clear() -> Result<(), String> {
    let _open = Open::new()?;
    unsafe { EmptyClipboard() }.map_err(|_| BUSY.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_laid_out_the_way_windows_reads_them() {
        let data = encode(&[PathBuf::from(r"\\?\D:\a é.txt"), PathBuf::from(r"D:\b")]);
        let header = size_of::<DROPFILES>();
        assert_eq!((data[0] as usize, data[header - 4]), (header, 1));
        let units: Vec<u16> = data[header..]
            .chunks(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(
            String::from_utf16(&units).unwrap(),
            "D:\\a é.txt\0D:\\b\0\0"
        );
    }
}
