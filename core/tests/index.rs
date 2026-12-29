//! These touch the real disk, always inside a fresh temporary folder.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, FileTimes, OpenOptions};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::FileTimesExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime};

use fingerpost_core::index::Index;
use fingerpost_core::types::{Kind, Progress, Query};
use tempfile::TempDir;

const KINDS: [Kind; 8] = [
    Kind::Folder,
    Kind::Picture,
    Kind::Video,
    Kind::Audio,
    Kind::Document,
    Kind::Archive,
    Kind::Program,
    Kind::Other,
];

fn temp() -> TempDir {
    tempfile::Builder::new()
        .prefix("fingerpost-")
        .tempdir()
        .unwrap()
}

fn put(path: &Path, len: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![7u8; len]).unwrap();
}

fn age(path: &Path, created: u64, modified: u64, read: u64) {
    let ago = |days: u64| SystemTime::now() - Duration::from_secs(days * 86_400);
    let times = FileTimes::new()
        .set_created(ago(created))
        .set_modified(ago(modified))
        .set_accessed(ago(read));
    OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_times(times)
        .unwrap();
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < end, "gave up waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn index_all(roots: Vec<PathBuf>) -> Arc<Index> {
    let index = Index::start(roots, |_| {}, |_| {});
    wait_for("the index", || index.progress().ready);
    index
}

fn index(root: &Path) -> Arc<Index> {
    index_all(vec![root.to_path_buf()])
}

fn text(text: &str) -> Query {
    Query {
        text: text.into(),
        ..Query::default()
    }
}

/// Paths found, relative to the root, in order.
fn found(index: &Index, root: &Path, query: &Query) -> Vec<String> {
    let (total, matches) = index.find(query);
    assert!(
        matches.len() == total
            || matches.len() == query.limit.max(200).min(total)
            || query.limit > 0
    );
    matches
        .iter()
        .map(|m| {
            m.path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

/// Everything in the index, by path.
fn everything(index: &Index) -> BTreeMap<PathBuf, (bool, u64)> {
    KINDS
        .into_iter()
        .flat_map(|kind| {
            index
                .find(&Query {
                    kind: Some(kind),
                    limit: 1_000_000,
                    ..Query::default()
                })
                .1
        })
        .map(|m| (m.path, (m.is_dir, m.size)))
        .collect()
}

/// The same, straight from the disk.
fn truth(folder: &Path, all: &mut BTreeMap<PathBuf, (bool, u64)>) -> u64 {
    let mut total = 0;
    for entry in fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let is_dir = entry.file_type().unwrap().is_dir();
        let size = if is_dir {
            truth(&entry.path(), all)
        } else {
            entry.metadata().unwrap().len()
        };
        all.insert(entry.path(), (is_dir, size));
        total += size;
    }
    total
}

fn matches_disk(index: &Index, root: &Path) -> bool {
    let mut all = BTreeMap::new();
    let total = truth(root, &mut all);
    index.folder_size(root) == Some(total) && everything(index) == all
}

#[test]
fn adds_up_folders_whatever_the_capitals() {
    let temp = temp();
    let root = temp.path();
    put(&root.join(r"Photos\Summer\Beach.JPG"), 100);
    put(&root.join(r"Photos\Summer\clip.mp4"), 50);
    put(&root.join(r"Photos\cover.png"), 7);
    put(&root.join(r"Work\report.pdf"), 1000);
    fs::create_dir(root.join("Empty")).unwrap();
    let index = index(root);

    assert_eq!(index.folder_size(root), Some(1157));
    assert_eq!(index.folder_size(&root.join("PHOTOS")), Some(157));
    assert_eq!(index.folder_size(&root.join(r"photos\sUMMER\")), Some(150));
    assert_eq!(index.folder_size(&root.join("Empty")), Some(0));
    assert_eq!(
        index.folder_size(&PathBuf::from(format!(r"\\?\{}\work", root.display()))),
        Some(1000)
    );
    assert_eq!(index.folder_size(&root.join("nowhere")), None);
    assert_eq!(index.folder_size(&root.join(r"Photos\cover.png")), None);
    assert_eq!(index.folder_size(&root.join(r"Photos\..\Work")), None);
    assert_eq!(index.folder_size(root.parent().unwrap()), None);

    let sizes = index.child_sizes(root);
    assert_eq!(sizes.len(), 3);
    assert_eq!(
        (sizes["photos"], sizes["work"], sizes["empty"]),
        (157, 1000, 0)
    );
    assert!(matches_disk(&index, root));
    assert_eq!(index.progress().files, 4);
}

#[test]
fn looks_inside() {
    let temp = temp();
    let root = temp.path();
    for (days, name) in ["new.jpg", "mid.mp4", "old.png"].iter().enumerate() {
        let path = root.join("pics").join(name);
        put(&path, 10);
        age(&path, 100, days as u64 + 1, 1);
    }
    put(&root.join(r"pics\deep\big.zip"), 500);
    let index = index(root);

    let inside = index.look_inside(&root.join("PICS"), 2).unwrap();
    assert_eq!((inside.files, inside.folders, inside.size), (4, 1, 530));
    let biggest = inside.biggest.unwrap();
    assert_eq!(
        (biggest.path, biggest.size),
        (root.join(r"pics\deep\big.zip"), 500)
    );
    let names: Vec<_> = inside
        .pictures
        .iter()
        .map(|m| m.path.file_name().unwrap())
        .collect();
    assert_eq!(names, ["new.jpg", "mid.mp4"]);
    assert!(
        index
            .look_inside(&root.join("PICS"), 0)
            .unwrap()
            .pictures
            .is_empty()
    );
    assert!(index.look_inside(&root.join("nowhere"), 2).is_none());
}

#[test]
fn best_matches_come_first() {
    let temp = temp();
    let root = temp.path();
    put(&root.join(r"node_modules\pkg\budget"), 1);
    put(&root.join(r"Windows\budget"), 1);
    put(&root.join("mybudget.txt"), 1);
    put(&root.join("my budget.txt"), 1);
    put(&root.join("budget-old.txt"), 1);
    put(&root.join("Budget-new.txt"), 1);
    put(&root.join(r"$Recycle.Bin\budget"), 1);
    put(&root.join(r"System Volume Information\budget"), 1);
    put(&root.join(r"x\BUDGET"), 1);
    fs::create_dir(root.join("budget")).unwrap();
    fs::create_dir(root.join("budgets")).unwrap();
    age(&root.join("budget-old.txt"), 50, 40, 1);
    let index = index(root);

    let names = found(&index, root, &text("  budget "));
    assert_eq!(
        names[..7],
        [
            "budget",
            r"x\BUDGET",
            "budgets",
            "Budget-new.txt",
            "budget-old.txt",
            "my budget.txt",
            "mybudget.txt"
        ]
    );
    let mut quiet = names[7..].to_vec();
    quiet.sort();
    assert_eq!(quiet, [r"Windows\budget", r"node_modules\pkg\budget"]);

    let (total, best) = index.find(&Query {
        limit: 3,
        ..text("budget")
    });
    assert_eq!((total, best.len()), (9, 3));
    assert_eq!(best[2].path, root.join("budgets"));
}

#[test]
fn every_word_counts() {
    let temp = temp();
    let root = temp.path();
    put(&root.join(r"Taxes\2024\invoice march.pdf"), 1);
    put(&root.join(r"Taxes\2023\invoice.pdf"), 1);
    put(&root.join(r"other\march invoice.pdf"), 1);
    let index = index(root);

    let mut both = found(&index, root, &text("march INVOICE"));
    assert_eq!(both.remove(0), r"other\march invoice.pdf");
    assert_eq!(both, [r"Taxes\2024\invoice march.pdf"]);
    // One word from the name, one from a folder further up.
    let mut taxes = found(&index, root, &text("invoice taxes"));
    taxes.sort();
    assert_eq!(
        taxes,
        [r"Taxes\2023\invoice.pdf", r"Taxes\2024\invoice march.pdf"]
    );
    assert_eq!(found(&index, root, &text("taxes 2023")), [r"Taxes\2023"]);
    // Folder names alone don't bring in everything inside.
    assert_eq!(found(&index, root, &text("taxes")), ["Taxes"]);
    assert!(found(&index, root, &text("invoice nothing")).is_empty());
    assert!(found(&index, root, &text("pdf\0other")).len() == 1);
    assert_eq!(index.find(&text("")).0, 0);
    assert_eq!(index.find(&text("   ")).0, 0);
}

#[test]
fn understands_other_alphabets_and_odd_names() {
    let temp = temp();
    let root = temp.path();
    put(&root.join("Žluťoučký KŮŇ.txt"), 3);
    put(&root.join("ΟΔΟΣ.jpg"), 4);
    put(&root.join("写真 旅行.png"), 5);
    put(&root.join("party 🎉.mp4"), 6);
    let odd = OsString::from_wide(&[0x61, 0xD800, 0x62, 0x51]);
    put(&root.join(&odd).join("inside.txt"), 8);
    let index = index(root);

    assert_eq!(
        found(&index, root, &text("žluťoučký kůň")),
        ["Žluťoučký KŮŇ.txt"]
    );
    assert_eq!(found(&index, root, &text("οδος")), ["ΟΔΟΣ.jpg"]);
    assert_eq!(found(&index, root, &text("旅行")), ["写真 旅行.png"]);
    assert_eq!(found(&index, root, &text("🎉")), ["party 🎉.mp4"]);
    assert_eq!(index.folder_size(&root.join(&odd)), Some(8));
    let inside = index.find(&text("inside")).1;
    assert_eq!(fs::read(&inside[0].path).unwrap().len(), 8);
    assert!(matches_disk(&index, root));
}

#[test]
fn reads_very_long_paths() {
    let temp = temp();
    let root = temp.path();
    let mut deep = PathBuf::from(format!(r"\\?\{}", root.display()));
    for _ in 0..8 {
        deep.push("a rather long folder name that goes on and on, well past what is sensible");
    }
    put(&deep.join("bottom.txt"), 12);
    let index = index(root);
    assert_eq!(index.folder_size(root), Some(12));
    assert_eq!(index.folder_size(&deep), Some(12));
    assert_eq!(index.find(&text("bottom")).0, 1);
    put(&deep.join("second.txt"), 5);
    wait_for("the second file", || index.folder_size(root) == Some(17));
}

#[test]
fn filters() {
    let temp = temp();
    let root = temp.path();
    put(&root.join(r"old\a.jpg"), 2000);
    put(&root.join(r"old\b.jpg"), 10);
    put(&root.join(r"mixed\a.zip"), 3000);
    put(&root.join(r"mixed\fresh.txt"), 1);
    for name in [r"old\a.jpg", r"old\b.jpg", r"mixed\a.zip"] {
        age(&root.join(name), 100, 90, 80);
    }
    // Read recently, though never changed.
    put(&root.join(r"mixed\read.zip"), 3000);
    age(&root.join(r"mixed\read.zip"), 100, 90, 1);
    let index = index(root);

    let sorted = |query: &Query| {
        let mut names = found(&index, root, query);
        names.sort();
        names
    };
    let any = Query::default();
    let pictures = Query {
        kind: Some(Kind::Picture),
        ..any.clone()
    };
    assert_eq!(sorted(&pictures), [r"old\a.jpg", r"old\b.jpg"]);
    assert_eq!(
        sorted(&Query {
            min_size: 1000,
            ..pictures
        }),
        [r"old\a.jpg"]
    );
    assert_eq!(
        sorted(&Query {
            kind: Some(Kind::Folder),
            ..any.clone()
        }),
        ["mixed", "old"]
    );
    assert_eq!(
        sorted(&Query {
            min_size: 2500,
            ..any.clone()
        }),
        ["mixed", r"mixed\a.zip", r"mixed\read.zip"]
    );
    let idle = Query {
        idle_days: 30,
        ..any
    };
    assert_eq!(sorted(&idle), [r"mixed\a.zip", r"old\a.jpg", r"old\b.jpg"]);
    assert_eq!(
        sorted(&Query {
            text: "zip".into(),
            ..idle.clone()
        }),
        [r"mixed\a.zip"]
    );
    assert!(
        sorted(&Query {
            idle_days: 85,
            ..idle
        })
        .is_empty()
    );
}

#[test]
fn adds_up_kinds_per_drive() {
    let temp = temp();
    let root = temp.path();
    put(&root.join("a.jpg"), 10);
    put(&root.join("b.png"), 20);
    put(&root.join("c.zip"), 500);
    let index = index(root);
    let letter = root.to_string_lossy().chars().next().unwrap();
    let expected = [(Kind::Archive, 500), (Kind::Picture, 30)];
    assert_eq!(index.by_kind(letter.to_ascii_lowercase()), expected);
    assert!(index.by_kind('?').is_empty());
    fs::remove_file(root.join("c.zip")).unwrap();
    wait_for("the total to drop", || {
        index.by_kind(letter) == [(Kind::Picture, 30)]
    });
}

#[test]
fn does_not_follow_links() {
    let temp = temp();
    let (root, outside) = (temp.path().join("root"), temp.path().join("outside"));
    put(&outside.join("secret.txt"), 900);
    put(&root.join("own.txt"), 5);
    let link = |name: &str, to: &Path| {
        let link = root.join(name);
        assert!(
            Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(link)
                .arg(to)
                .output()
                .unwrap()
                .status
                .success()
        );
    };
    link("out", &outside);
    link("loop", &root);
    let index = index(&root);
    assert_eq!(index.folder_size(&root), Some(5));
    assert_eq!(index.find(&text("secret")).0, 0);
    // One made later isn't followed either.
    link("later", &outside);
    put(&root.join("marker.txt"), 1);
    wait_for("the marker", || index.find(&text("marker")).0 == 1);
    assert_eq!(index.folder_size(&root), Some(6));
    assert_eq!(index.find(&text("secret")).0, 0);
}

#[test]
fn leaves_last_read_dates_alone() {
    let temp = temp();
    let file = temp.path().join("old.txt");
    put(&file, 5);
    age(&file, 100, 90, 80);
    let before = fs::metadata(&file).unwrap().accessed().unwrap();
    let index = index(temp.path());
    put(&temp.path().join("new.txt"), 5);
    wait_for("the new file", || index.find(&text("new")).0 == 1);
    assert_eq!(fs::metadata(&file).unwrap().accessed().unwrap(), before);
}

#[test]
fn follows_changes() {
    let (temp, elsewhere) = (temp(), temp());
    let root = temp.path();
    put(&root.join(r"docs\notes.txt"), 10);
    let (sender, changes) = mpsc::channel();
    let index = Index::start(
        vec![root.to_path_buf()],
        |_| {},
        move |c| drop(sender.send(c)),
    );
    wait_for("the index", || index.progress().ready);
    let told = |folder: &Path| {
        let end = Instant::now() + Duration::from_secs(20);
        while let Ok(folders) = changes.recv_timeout(end.saturating_duration_since(Instant::now()))
        {
            if folders.iter().any(|f| f == folder) {
                return;
            }
        }
        panic!("never told about a change");
    };

    put(&root.join(r"docs\new\deep\plan.txt"), 100);
    wait_for("a new file", || matches_disk(&index, root));
    told(&root.join("docs"));

    let mut file = OpenOptions::new()
        .append(true)
        .open(root.join(r"docs\notes.txt"))
        .unwrap();
    std::io::Write::write_all(&mut file, &[1; 90]).unwrap();
    drop(file);
    wait_for("the file to grow", || {
        index.folder_size(&root.join("docs")) == Some(200)
    });

    fs::rename(root.join(r"docs\notes.txt"), root.join(r"docs\Ideas.txt")).unwrap();
    wait_for("the new name", || matches_disk(&index, root));
    assert_eq!(index.find(&text("notes")).0, 0);
    fs::rename(root.join(r"docs\Ideas.txt"), root.join(r"docs\IDEAS.txt")).unwrap();
    wait_for("the new capitals", || matches_disk(&index, root));

    // A whole tree out and back in again, under another name.
    let away = elsewhere.path().join("away");
    fs::rename(root.join("docs"), &away).unwrap();
    wait_for("the folder to leave", || {
        index.folder_size(root) == Some(0) && everything(&index).is_empty()
    });
    told(&root.join("docs"));
    fs::rename(&away, root.join("back")).unwrap();
    wait_for("the folder to return", || {
        index.folder_size(&root.join(r"back\new")) == Some(100)
    });
    assert!(matches_disk(&index, root));

    fs::remove_dir_all(root.join("back")).unwrap();
    wait_for("the folder to go", || everything(&index).is_empty());
    assert_eq!(index.progress().files, 0);
}

#[test]
fn notices_folders_swapping_names() {
    let temp = temp();
    let root = temp.path();
    put(&root.join(r"a\first.txt"), 1);
    put(&root.join(r"b\second.txt"), 20);
    let index = index(root);
    fs::rename(root.join("a"), root.join("c")).unwrap();
    fs::rename(root.join("b"), root.join("a")).unwrap();
    fs::rename(root.join("c"), root.join("b")).unwrap();
    wait_for("the swap", || matches_disk(&index, root));
    assert_eq!(index.folder_size(&root.join("a")), Some(20));
}

#[test]
fn misses_nothing_while_building() {
    let temp = temp();
    let root = temp.path();
    for i in 0..300 {
        put(&root.join(format!(r"{}\{i}\file.txt", i % 10)), i);
    }
    let index = Index::start(vec![root.to_path_buf()], |_| {}, |_| {});
    for i in 0..300 {
        match i % 3 {
            0 => fs::remove_dir_all(root.join(format!(r"{}\{i}", i % 10))).unwrap(),
            1 => put(&root.join(format!(r"{}\{i}\more\extra.txt", i % 10)), 9),
            _ => {
                let from = root.join(format!(r"{}\{i}", i % 10));
                // Windows refuses while the walk has the folder open.
                wait_for("a rename", || {
                    fs::rename(&from, root.join(format!("moved {i}"))).is_ok()
                });
            }
        }
    }
    wait_for("everything to settle", || {
        index.progress().ready && matches_disk(&index, root)
    });
}

#[test]
fn stays_right_through_random_changes() {
    let (temp, elsewhere) = (temp(), temp());
    let root = temp.path();
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 16) as usize % below
    };
    for i in 0..60 {
        put(
            &root.join(format!(r"d{}\e{}\f{i}.txt", i % 5, i % 3)),
            i * 10,
        );
    }
    let index = index(root);
    let extensions = ["txt", "JPG", "mp4", "zip", "dat"];
    let mut done = 0;
    for step in 0..600 {
        let mut all = BTreeMap::new();
        truth(root, &mut all);
        let mut folders = vec![root.to_path_buf()];
        folders.extend(all.iter().filter(|(_, v)| v.0).map(|(k, _)| k.clone()));
        let files: Vec<_> = all
            .iter()
            .filter(|(_, v)| !v.0)
            .map(|(k, _)| k.clone())
            .collect();
        let folder = folders[random(folders.len())].clone();
        // Few names, so that they get used again for different things.
        let name = format!("N{}", random(12));
        let file = folder.join(format!("{name}.{}", extensions[random(5)]));
        let some_file = (!files.is_empty()).then(|| files[random(files.len().max(1))].clone());
        let result = match (random(10), some_file) {
            (0..=2, _) => fs::write(file, vec![1; random(5000)]),
            (3, _) => fs::create_dir(folder.join(name)),
            (4, Some(old)) => fs::remove_file(old),
            (5, Some(old)) => fs::write(old, vec![2; random(9000)]),
            (6, Some(old)) => fs::rename(old, file),
            (7, _) if folder != root => fs::rename(&folder, folders[0].join(name)),
            (8, _) if folder != root && random(4) == 0 => fs::remove_dir_all(&folder),
            (9, _) if folder != root => {
                let away = elsewhere.path().join("away");
                fs::rename(&folder, &away)
                    .and_then(|()| fs::rename(&away, folders[random(folders.len())].join(&name)))
                    .or_else(|_| fs::remove_dir_all(&away))
            }
            _ => continue,
        };
        done += usize::from(result.is_ok());
        if step % 60 == 0 {
            wait_for("a check along the way", || matches_disk(&index, root));
        }
    }
    assert!(done > 200, "only {done} changes went through");
    wait_for("everything to settle", || matches_disk(&index, root));

    let fresh = self::index(root);
    assert_eq!(everything(&index), everything(&fresh));
    assert_eq!(
        index.look_inside(root, 0).unwrap().size,
        fresh.look_inside(root, 0).unwrap().size
    );
    assert_eq!(index.progress().files, fresh.progress().files);
    let letter = root.to_string_lossy().chars().next().unwrap();
    assert_eq!(index.by_kind(letter), fresh.by_kind(letter));
}

#[test]
fn reports_progress_once_ready() {
    let temp = temp();
    put(&temp.path().join("a.txt"), 1);
    let seen = Arc::new(Mutex::new(Vec::<Progress>::new()));
    let ours = seen.clone();
    let roots = vec![temp.path().to_path_buf(), temp.path().join("not there")];
    let index = Index::start(roots, move |p| ours.lock().unwrap().push(p), |_| {});
    wait_for("the last report", || {
        seen.lock().unwrap().iter().any(|p| p.ready)
    });
    std::thread::sleep(Duration::from_millis(500));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.iter().filter(|p| p.ready).count(), 1);
    assert_eq!(seen.last().unwrap().files, 1);
    assert!(index.progress().ready);
}

#[test]
fn searches_several_roots_at_once() {
    let (one, two) = (temp(), temp());
    put(&one.path().join(r"sub\same.txt"), 1);
    put(&two.path().join("same.txt"), 2);
    let missing = two.path().with_extension("missing");
    // A folder inside another root must not be counted twice.
    let index = index_all(vec![
        one.path().join("sub"),
        one.path().to_path_buf(),
        two.path().to_path_buf(),
        missing.clone(),
    ]);
    assert_eq!(index.find(&text("same")).0, 2);
    assert_eq!(index.folder_size(one.path()), Some(1));
    assert_eq!(index.folder_size(&missing), None);
}

#[test]
fn stopping_ends_every_thread() {
    let temp = temp();
    put(&temp.path().join("a.txt"), 1);
    // The callbacks are let go of only once no thread can call them any more.
    let alive = Arc::new(());
    let (a, b) = (alive.clone(), alive.clone());
    let index = Index::start(
        vec![temp.path().to_path_buf()],
        move |_| drop(a.clone()),
        move |_| drop(b.clone()),
    );
    wait_for("the index", || index.progress().ready);
    index.stop();
    assert_eq!(Arc::strong_count(&alive), 1);
    assert_eq!(index.find(&text("a.txt")).0, 1);
    index.stop();
    drop(index);

    // Dropped in the middle of building.
    let b = alive.clone();
    let index = Index::start(
        vec![temp.path().to_path_buf()],
        |_| {},
        move |_| drop(b.clone()),
    );
    drop(index);
    assert_eq!(Arc::strong_count(&alive), 1);
}

#[test]
fn survives_its_root_being_deleted() {
    let temp = temp();
    let root = temp.path().join("root");
    put(&root.join("a.txt"), 1);
    let index = index(&root);
    fs::remove_dir_all(&root).unwrap();
    wait_for("the root to empty", || index.folder_size(&root) == Some(0));
    assert_eq!(index.find(&text("a.txt")).0, 0);
}
