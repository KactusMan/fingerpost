//! Measures the index on this computer's own drives: `cargo run --release --example find -- "text"`.
//! Prints counts and timings only, never file names.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use fingerpost_core::index::Index;
use fingerpost_core::types::{Kind, Query};
use windows::Win32::Foundation::{FILETIME, HANDLE};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::core::{BOOL, HSTRING};

#[repr(C)]
#[derive(Default)]
struct Memory {
    cb: u32,
    page_faults: u32,
    peak_working_set: usize,
    working_set: usize,
    pools: [usize; 4],
    private: usize,
    peak_private: usize,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn K32GetProcessMemoryInfo(process: HANDLE, memory: *mut Memory, size: u32) -> BOOL;
}

fn print_memory(when: &str) {
    let size = size_of::<Memory>() as u32;
    let mut memory = Memory {
        cb: size,
        ..Default::default()
    };
    // SAFETY: `memory` is laid out as PROCESS_MEMORY_COUNTERS and its size is passed along.
    let _ = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut memory, size) };
    let mb = |bytes: usize| bytes >> 20;
    println!(
        "memory {when}: {} MB in use ({} at most), {} MB reserved ({} at most)",
        mb(memory.working_set),
        mb(memory.peak_working_set),
        mb(memory.private),
        mb(memory.peak_private)
    );
}

fn cpu() -> Duration {
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    // SAFETY: all four are valid to write to.
    let _ = unsafe { GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user) };
    let ticks = |t: &FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}

fn main() {
    const FIXED: u32 = 3;
    // SAFETY: plain calls with a valid string.
    let mask = unsafe { GetLogicalDrives() };
    let drives: Vec<PathBuf> = (0..26u8)
        .filter(|bit| mask & (1 << bit) != 0)
        .map(|bit| format!(r"{}:\", (b'A' + bit) as char))
        // SAFETY: as above.
        .filter(|root| unsafe { GetDriveTypeW(&HSTRING::from(root)) } == FIXED)
        .map(PathBuf::from)
        .collect();

    let started = Instant::now();
    let (ready, built) = mpsc::channel();
    let changes = Arc::new(AtomicUsize::new(0));
    let ours = changes.clone();
    let index = Index::start(
        drives.clone(),
        move |p| {
            if p.ready {
                let _ = ready.send(());
            }
        },
        move |folders| {
            ours.fetch_add(folders.len(), Relaxed);
        },
    );
    let mut waiting = drives.clone();
    while !waiting.is_empty() && !index.progress().ready {
        waiting.retain(|drive| {
            let ready = index.folder_size(drive).is_some();
            if ready {
                println!(
                    "{} searchable after {:.1?}",
                    drive.display(),
                    started.elapsed()
                );
            }
            !ready
        });
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = built.recv();
    println!(
        "{} files in {:.1?}",
        index.progress().files,
        started.elapsed()
    );
    print_memory("after building");

    let text = |text: &str| Query {
        text: text.into(),
        ..Query::default()
    };
    let mut queries = vec![
        ("one letter", text("e")),
        ("two letters", text("in")),
        ("short word", text("report")),
        ("long", text("configuration settings")),
        ("three short words", text("a e i")),
        ("extension", text(".dll")),
        ("no match", text("zqxjkvbzzqpw")),
        (
            "pictures",
            Query {
                kind: Some(Kind::Picture),
                ..Query::default()
            },
        ),
        (
            "over 100 MB",
            Query {
                min_size: 100 << 20,
                ..Query::default()
            },
        ),
        (
            "idle for a year",
            Query {
                idle_days: 365,
                ..Query::default()
            },
        ),
        (
            "idle, with text",
            Query {
                idle_days: 180,
                min_size: 1 << 20,
                ..text("a")
            },
        ),
    ];
    queries.extend(std::env::args().nth(1).map(|t| ("yours", text(&t))));
    for (name, query) in &queries {
        let mut times = Vec::new();
        let mut total = 0;
        for _ in 0..15 {
            let started = Instant::now();
            total = index.find(query).0;
            times.push(started.elapsed());
        }
        times.sort();
        println!(
            "{name:>18}: {total:>8} matches, {:>7.1?} typical, {:>7.1?} worst",
            times[7], times[14]
        );
    }
    for drive in &drives {
        let started = Instant::now();
        let files = index.look_inside(drive, 6).map_or(0, |i| i.files);
        println!(
            "looking inside all of {}: {files} files, {:.1?}",
            drive.display(),
            started.elapsed()
        );
        let started = Instant::now();
        let folders = index.child_sizes(drive).len();
        println!("its folder sizes: {folders}, {:.1?}", started.elapsed());
    }

    let before = cpu();
    std::thread::sleep(Duration::from_secs(30));
    println!(
        "30 s of keeping up: {} folders changed, {:.1?} of processor time",
        changes.load(Relaxed),
        cpu() - before
    );
    print_memory("at the end");
    let started = Instant::now();
    drop(index);
    println!("stopped in {:.1?}", started.elapsed());
}
