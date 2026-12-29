//! Reading folders, settings and pictures, against real files in temporary folders.

use std::fs::{self, FileTimes, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant, SystemTime};

use fingerpost_core::browse::Reader;
use fingerpost_core::index::Index;
use fingerpost_core::settings::Settings;
use fingerpost_core::thumbs::Thumbs;
use fingerpost_core::types::Kind;
use headroom_core::places::Places;

fn temp() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("fingerpost-")
        .tempdir()
        .unwrap()
}

fn places(root: &Path) -> Places {
    let me = root.join("me");
    Places {
        local: me.join(r"AppData\Local"),
        roaming: me.join(r"AppData\Roaming"),
        windows: root.join("Windows"),
        program_data: root.join("ProgramData"),
        personal: vec![me.join("Documents")],
        downloads: me.join("Downloads"),
        profile: me,
    }
}

/// A reader over `root`, once its index is ready.
fn reader(root: &Path) -> Reader {
    let index = Index::start(vec![root.to_path_buf()], |_| {}, |_| {});
    let end = Instant::now() + Duration::from_secs(20);
    while !index.progress().ready {
        assert!(Instant::now() < end, "the index never finished");
        std::thread::sleep(Duration::from_millis(10));
    }
    Reader::new(places(root), Settings::load(&root.join("settings")), index)
}

#[test]
fn lists_a_folder_with_sizes_and_leaves_out_hidden_files() {
    let dir = temp();
    let root = dir.path().join("root");
    fs::create_dir_all(root.join(r"Photos\2025")).unwrap();
    fs::write(root.join(r"Photos\2025\a.jpg"), vec![0; 3000]).unwrap();
    fs::write(root.join("notes.txt"), "hello").unwrap();
    fs::write(root.join("secret.ini"), "x").unwrap();
    assert!(
        Command::new("attrib")
            .arg("+h")
            .arg(root.join("secret.ini"))
            .status()
            .unwrap()
            .success()
    );

    let read = reader(&root);
    let l = read.list(&root).unwrap();
    let mut seen: Vec<_> = l
        .items
        .iter()
        .map(|i| (i.name.as_str(), i.kind, i.size))
        .collect();
    seen.sort_by_key(|s| s.0.to_string());
    assert_eq!(
        seen,
        [
            ("Photos", Kind::Folder, Some(3000)),
            ("notes.txt", Kind::Document, Some(5))
        ]
    );
    // The folder is as big as everything in it, hidden files included.
    assert_eq!(l.size, Some(3006));
    assert_eq!(l.trail.last().unwrap().id, l.here.id);
    assert!(l.trail.len() > 2 && l.trail[0].name.ends_with(':'));
    assert!(
        read.list(&root.join("missing"))
            .err()
            .unwrap()
            .contains("isn't there")
    );
}

#[test]
fn a_link_to_a_folder_opens_like_one() {
    let dir = temp();
    let root = dir.path().join("root");
    fs::create_dir_all(root.join("real")).unwrap();
    let made = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(root.join("link"))
        .arg(root.join("real"))
        .output();
    assert!(made.unwrap().status.success());
    let l = reader(&root).list(&root).unwrap();
    assert!(l.items.iter().all(|i| i.is_dir) && l.items.len() == 2);
}

#[test]
fn numbers_are_steady_and_unknown_ones_are_refused() {
    let dir = temp();
    fs::write(dir.path().join("a.txt"), "a").unwrap();
    let read = reader(dir.path());
    let first = read.list(dir.path()).unwrap().items[0].id;
    assert_eq!(read.list(dir.path()).unwrap().items[0].id, first);
    assert_eq!(read.ids.path(first).unwrap(), dir.path().join("a.txt"));
    assert!(read.ids.path(first + 1000).is_err());
    assert_eq!(read.ids.known(Path::new(r"C:\never seen")), None);
}

#[test]
fn understands_what_people_type() {
    let dir = temp();
    let root = dir.path().join("My Files");
    fs::create_dir_all(root.join("in")).unwrap();
    fs::write(root.join("a.txt"), "a").unwrap();
    let read = reader(dir.path());
    let text = root.to_string_lossy().into_owned();
    assert_eq!(read.typed(&format!("  \"{text}\" ")).unwrap(), root);
    assert_eq!(read.typed(&text.replace('\\', "/")).unwrap(), root);
    assert_eq!(read.typed(&format!(r"{text}\in\..")).unwrap(), root);
    assert_eq!(
        read.typed(&format!(r"{text}\a.txt")).unwrap(),
        root,
        "a file leads to its folder"
    );
    assert_eq!(
        read.typed("%TEMP%").unwrap(),
        PathBuf::from(std::env::var("TEMP").unwrap())
    );
    assert_eq!(read.typed("d:").unwrap(), PathBuf::from(r"d:\"));
    for odd in [
        "",
        "Documents",
        "%",
        "%NOPE_NOT_SET%",
        r"D:\no\such\folder",
        "?",
    ] {
        assert!(read.typed(odd).is_err(), "{odd}");
    }
}

#[test]
fn settings_last_and_follow_a_renamed_folder() {
    let dir = temp();
    let (home, trip) = (dir.path().join("cfg"), PathBuf::from(r"D:\Trips\Lisbon"));
    let s = Settings::load(&home);
    s.set_colour(&trip, Some("green")).unwrap();
    s.set_colour(&trip.join("Day 1"), Some("sun")).unwrap();
    assert!(s.set_colour(&trip, Some("url(x)")).is_err());
    s.pin(&trip, true).unwrap();
    s.pin(Path::new(r"d:\trips\LISBON"), true).unwrap();
    assert_eq!(s.pins().len(), 1, "the same folder isn't pinned twice");
    s.renamed(Path::new(r"D:\Trips\Lisbon"), Path::new(r"D:\Trips\Porto"));

    let again = Settings::load(&home);
    assert_eq!(
        again.colour(Path::new(r"d:\trips\porto")).as_deref(),
        Some("green")
    );
    assert_eq!(
        again.colour(Path::new(r"D:\Trips\Porto\Day 1")).as_deref(),
        Some("sun")
    );
    assert_eq!(again.colour(&trip), None);
    assert_eq!(again.pins().len(), 1);
    assert!(again.pins()[0].ends_with("Porto") || again.pins()[0].ends_with("porto"));

    fs::write(home.join("settings.json"), "{ half").unwrap();
    assert!(
        Settings::load(&home).pins().is_empty(),
        "a damaged file starts fresh"
    );
}

#[test]
fn favourites_put_recent_habits_first() {
    let dir = temp();
    let s = Settings::load(dir.path());
    let now = 1_800_000_000;
    for _ in 0..10 {
        s.visited(Path::new(r"D:\old habit"), now - 300 * 86_400);
    }
    for _ in 0..3 {
        s.visited(Path::new(r"D:\new habit"), now);
    }
    assert_eq!(s.favourites(now)[0], PathBuf::from(r"D:\new habit"));
}

#[test]
fn makes_a_picture_without_marking_the_file_as_used() {
    let dir = temp();
    let file = dir.path().join("red.png");
    let mut png = Vec::new();
    let mut e = png::Encoder::new(&mut png, 300, 200);
    e.set_color(png::ColorType::Rgb);
    e.write_header()
        .unwrap()
        .write_image_data(&[220u8, 20, 20].repeat(300 * 200))
        .unwrap();
    fs::write(&file, png).unwrap();
    let old = SystemTime::now() - Duration::from_secs(400 * 86_400);
    let dates = FileTimes::new().set_accessed(old).set_modified(old);
    OpenOptions::new()
        .write(true)
        .open(&file)
        .unwrap()
        .set_times(dates)
        .unwrap();

    let thumbs = Thumbs::default();
    let (send, receive) = channel();
    thumbs.make(file.clone(), 128, move |p| send.send(p).unwrap());
    let made = receive
        .recv_timeout(Duration::from_secs(20))
        .unwrap()
        .expect("Windows made no picture");
    let mut image = png::Decoder::new(std::io::Cursor::new(&*made))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; image.output_buffer_size().unwrap()];
    image.next_frame(&mut pixels).unwrap();
    let middle = &pixels[pixels.len() / 2..][..4];
    let shown = pixels
        .chunks(4)
        .filter(|p| p[0] > 180 && p[1] < 70 && p[2] < 70 && p[3] == 255)
        .count();
    assert!(shown > 1000, "the picture isn't red: {middle:?}");
    let read = fs::metadata(&file).unwrap().accessed().unwrap();
    assert!(
        read < SystemTime::now() - Duration::from_secs(399 * 86_400),
        "looking counted as using"
    );

    let (send, receive) = channel();
    fs::write(dir.path().join("broken.jpg"), "not a picture").unwrap();
    thumbs.make(dir.path().join("broken.jpg"), 128, move |p| {
        send.send(p.is_none()).unwrap()
    });
    assert!(receive.recv_timeout(Duration::from_secs(20)).unwrap());
}
