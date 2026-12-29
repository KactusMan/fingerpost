//! Real files, always inside a fresh temporary folder.

use std::fs::{self, File, FileTimes, OpenOptions};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use fingerpost_core::jobs::{Rig, Runner, check, clashes, new_folder, refuse, rename, rename_in};
use fingerpost_core::types::{Action, Clash, Job, State};
use fingerpost_core::undo::UndoLog;
use fingerpost_core::{clipboard, jobs};
use headroom_core::places::{Places, verbatim};
use tempfile::TempDir;

fn temp() -> TempDir {
    tempfile::Builder::new()
        .prefix("fingerpost-")
        .tempdir()
        .unwrap()
}

/// Folders `from` and `to`, ready to use.
fn pair() -> (TempDir, PathBuf, PathBuf) {
    let dir = temp();
    let (from, to) = (dir.path().join("from"), dir.path().join("to"));
    fs::create_dir(&from).unwrap();
    fs::create_dir(&to).unwrap();
    (dir, from, to)
}

fn put(path: &Path, text: &str) {
    fs::create_dir_all(verbatim(path.parent().unwrap())).unwrap();
    fs::write(verbatim(path), text).unwrap();
}

fn read(path: &Path) -> String {
    fs::read_to_string(verbatim(path)).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn names(folder: &Path) -> Vec<String> {
    let mut all: Vec<_> = fs::read_dir(verbatim(folder))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    all.sort();
    all
}

fn junction(link: &Path, to: &Path) {
    let made = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(link)
        .arg(to)
        .output()
        .unwrap();
    assert!(made.status.success());
}

/// Holds a file open so that nobody can move or delete it.
fn hold(path: &Path, share: u32) -> File {
    OpenOptions::new()
        .read(true)
        .share_mode(share)
        .open(path)
        .unwrap()
}

struct Desk {
    runner: Arc<Runner>,
    undo: Arc<UndoLog>,
}

fn desk(rig: Rig) -> Desk {
    let undo = Arc::new(UndoLog::new());
    Desk {
        runner: Runner::rigged(undo.clone(), |_| {}, rig),
        undo,
    }
}

fn across() -> Desk {
    desk(Rig {
        across: true,
        ..Rig::default()
    })
}

impl Desk {
    fn wait(&self, id: u32) -> Job {
        let start = Instant::now();
        loop {
            let job = self.runner.jobs().into_iter().find(|j| j.id == id).unwrap();
            if job.state != State::Running {
                return job;
            }
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "never finished: {job:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn run(&self, action: Action, sources: &[&Path], target: &Path, clash: Clash) -> Job {
        let sources = sources.iter().map(|p| p.to_path_buf()).collect();
        self.wait(
            self.runner
                .start(action, sources, Some(target.into()), clash)
                .unwrap(),
        )
    }

    /// Runs a job that must go through without a hitch.
    fn clean(&self, action: Action, sources: &[&Path], target: &Path, clash: Clash) -> Job {
        let job = self.run(action, sources, target, clash);
        assert!(job.problems.is_empty(), "{:?}", job.problems);
        assert_eq!(job.state, State::Done);
        assert_eq!(
            (job.done_files, job.done_bytes),
            (job.total_files, job.total_bytes),
            "{job:?}"
        );
        job
    }

    fn undo_last(&self) -> Result<(), String> {
        self.undo.undo(self.undo.list()[0].id)
    }
}

#[test]
fn copying_a_folder_keeps_contents_dates_and_flags() {
    let (_dir, from, to) = pair();
    put(&from.join(r"trip\one.txt"), "one");
    put(&from.join(r"trip\deep\two.txt"), "two");
    fs::create_dir(from.join(r"trip\empty")).unwrap();
    let old = SystemTime::now() - Duration::from_secs(400 * 86_400);
    let file = OpenOptions::new()
        .write(true)
        .open(from.join(r"trip\one.txt"))
        .unwrap();
    file.set_times(FileTimes::new().set_modified(old)).unwrap();
    drop(file);
    let folder = OpenOptions::new()
        .access_mode(0x100)
        .custom_flags(0x0200_0000)
        .open(from.join("trip"))
        .unwrap();
    folder
        .set_times(FileTimes::new().set_modified(old))
        .unwrap();
    drop(folder);
    let mut lock = fs::metadata(from.join(r"trip\deep\two.txt"))
        .unwrap()
        .permissions();
    lock.set_readonly(true);
    fs::set_permissions(from.join(r"trip\deep\two.txt"), lock).unwrap();

    let desk = desk(Rig::default());
    let job = desk.clean(Action::Copy, &[&from.join("trip")], &to, Clash::Skip);
    assert_eq!(job.title, "Copying trip to to");
    assert_eq!((job.total_files, job.total_bytes), (2, 6));
    assert_eq!(read(&to.join(r"trip\one.txt")), "one");
    assert_eq!(names(&to.join("trip")), ["deep", "empty", "one.txt"]);
    for name in ["trip", r"trip\one.txt"] {
        let time = |root: &Path| fs::metadata(root.join(name)).unwrap().last_write_time();
        assert_eq!(time(&from), time(&to), "{name}");
    }
    assert!(
        fs::metadata(to.join(r"trip\deep\two.txt"))
            .unwrap()
            .permissions()
            .readonly()
    );
    assert_eq!(read(&from.join(r"trip\one.txt")), "one");
}

#[test]
fn the_three_kinds_of_clash() {
    for (clash, kept, expected) in [
        (Clash::KeepBoth, "old", vec!["photo (2).jpg", "photo.jpg"]),
        (Clash::Skip, "old", vec!["photo.jpg"]),
        (Clash::Replace, "new", vec!["photo.jpg"]),
    ] {
        for action in [Action::Copy, Action::Move] {
            for forced in [false, true] {
                let (_dir, from, to) = pair();
                put(&from.join("photo.jpg"), "new");
                put(&to.join("photo.jpg"), "old");
                assert_eq!(
                    clashes(&[from.join("photo.jpg"), from.join("none")], &to),
                    ["photo.jpg"]
                );
                let desk = desk(Rig {
                    across: forced,
                    ..Rig::default()
                });
                desk.clean(action, &[&from.join("photo.jpg")], &to, clash);
                assert_eq!(names(&to), expected, "{clash:?} {action:?}");
                assert_eq!(read(&to.join("photo.jpg")), kept);
                if clash == Clash::KeepBoth {
                    assert_eq!(read(&to.join("photo (2).jpg")), "new");
                }
                let gone = action == Action::Move && clash != Clash::Skip;
                assert_eq!(from.join("photo.jpg").exists(), !gone);
                if clash == Clash::Replace {
                    // The old one is in the bin, and undo finds the right one.
                    desk.undo_last().unwrap();
                    assert_eq!(read(&to.join("photo.jpg")), "old");
                    assert_eq!(read(&from.join("photo.jpg")), "new");
                }
            }
        }
    }
}

#[test]
fn a_replaced_file_that_cannot_be_recycled_leaves_both_alone() {
    for forced in [false, true] {
        for action in [Action::Copy, Action::Move] {
            let (_dir, from, to) = pair();
            put(&from.join("a.txt"), "new");
            put(&to.join("a.txt"), "old");
            let held = hold(&to.join("a.txt"), 1);
            let desk = desk(Rig {
                across: forced,
                ..Rig::default()
            });
            let job = desk.run(action, &[&from.join("a.txt")], &to, Clash::Replace);
            assert_eq!(job.problems.len(), 1);
            assert!(
                job.problems[0].why.contains("open in"),
                "{}",
                job.problems[0].why
            );
            drop(held);
            assert_eq!(
                (read(&from.join("a.txt")), read(&to.join("a.txt"))),
                ("new".into(), "old".into())
            );
            assert_eq!(names(&to), ["a.txt"]);
            assert!(desk.undo.list().is_empty());
            // And then it works.
            let again = desk.wait(desk.runner.retry(job.id).unwrap());
            assert!(again.problems.is_empty());
            assert_eq!(read(&to.join("a.txt")), "new");
        }
    }
}

#[test]
fn copying_into_the_same_folder_always_keeps_both() {
    let (_dir, from, _) = pair();
    put(&from.join("a.txt"), "a");
    put(&from.join(r"sub.v1\b.txt"), "b");
    let desk = desk(Rig::default());
    assert!(clashes(&[from.join("a.txt")], &from).is_empty());
    for clash in [Clash::Replace, Clash::Skip, Clash::KeepBoth] {
        desk.clean(
            Action::Copy,
            &[&from.join("a.txt"), &from.join("sub.v1")],
            &from,
            clash,
        );
    }
    assert_eq!(
        names(&from),
        [
            "a (2).txt",
            "a (3).txt",
            "a (4).txt",
            "a.txt",
            "sub.v1",
            "sub.v1 (2)",
            "sub.v1 (3)",
            "sub.v1 (4)"
        ]
    );
    assert_eq!(read(&from.join(r"sub.v1 (4)\b.txt")), "b");
}

#[test]
fn folders_merge_and_the_rule_applies_inside() {
    for (clash, a, count) in [
        (Clash::Replace, "new", 3),
        (Clash::Skip, "old", 3),
        (Clash::KeepBoth, "old", 4),
    ] {
        for (action, forced) in [
            (Action::Copy, false),
            (Action::Move, false),
            (Action::Move, true),
        ] {
            let (_dir, from, to) = pair();
            put(&from.join(r"p\in\a.txt"), "new");
            put(&from.join(r"p\in\b.txt"), "b");
            put(&to.join(r"p\in\a.txt"), "old");
            put(&to.join(r"p\in\c.txt"), "c");
            let desk = desk(Rig {
                across: forced,
                ..Rig::default()
            });
            desk.clean(action, &[&from.join("p")], &to, clash);
            let inside = to.join(r"p\in");
            assert_eq!(read(&inside.join("a.txt")), a);
            assert_eq!(
                (read(&inside.join("b.txt")), read(&inside.join("c.txt"))),
                ("b".into(), "c".into())
            );
            assert_eq!(names(&inside).len(), count);
            match (action, clash) {
                (Action::Copy, _) => assert_eq!(names(&from.join(r"p\in")), ["a.txt", "b.txt"]),
                (_, Clash::Skip) => assert_eq!(names(&from.join(r"p\in")), ["a.txt"]),
                _ => assert!(!from.join("p").exists()),
            }
            desk.undo_last().unwrap();
            assert_eq!(names(&inside), ["a.txt", "c.txt"]);
            assert_eq!(read(&inside.join("a.txt")), "old");
            assert_eq!(read(&from.join(r"p\in\a.txt")), "new");
            assert_eq!(read(&from.join(r"p\in\b.txt")), "b");
        }
    }
}

#[test]
fn a_file_never_takes_the_place_of_a_folder() {
    let (_dir, from, to) = pair();
    put(&from.join("x"), "file");
    put(&to.join(r"x\keep.txt"), "keep");
    let desk = desk(Rig::default());
    let job = desk.run(Action::Move, &[&from.join("x")], &to, Clash::Replace);
    assert_eq!(job.problems.len(), 1);
    assert_eq!(
        (read(&from.join("x")), read(&to.join(r"x\keep.txt"))),
        ("file".into(), "keep".into())
    );
}

#[test]
fn two_chosen_files_with_one_name_never_replace_each_other() {
    let (_dir, from, to) = pair();
    put(&from.join(r"a\n.txt"), "first");
    put(&from.join(r"b\n.txt"), "second");
    let desk = desk(Rig::default());
    desk.clean(
        Action::Move,
        &[&from.join(r"a\n.txt"), &from.join(r"b\n.txt")],
        &to,
        Clash::Replace,
    );
    assert_eq!(
        (read(&to.join("n.txt")), read(&to.join("n (2).txt"))),
        ("first".into(), "second".into())
    );
}

#[test]
fn a_folder_moved_onto_its_own_parents_name_survives() {
    let dir = temp();
    put(&dir.path().join(r"x\x\x\f.txt"), "deepest");
    put(&dir.path().join(r"x\x\f.txt"), "deep");
    put(&dir.path().join(r"x\f.txt"), "top");
    for action in [Action::Copy, Action::Move] {
        desk(Rig::default()).run(
            action,
            &[&dir.path().join(r"x\x")],
            dir.path(),
            Clash::Replace,
        );
        let mut texts = Vec::new();
        let mut waiting = vec![dir.path().to_path_buf()];
        while let Some(folder) = waiting.pop() {
            for name in names(&folder) {
                let path = folder.join(name);
                if path.is_dir() {
                    waiting.push(path)
                } else {
                    texts.push(read(&path))
                }
            }
        }
        assert!(
            ["deepest", "deep"]
                .iter()
                .all(|t| texts.iter().any(|x| x == t)),
            "{action:?} {texts:?}"
        );
    }
}

#[test]
fn cancelling_a_large_copy_leaves_nothing_behind() {
    let (_dir, from, to) = pair();
    let big = from.join("film.mkv");
    let length = 200u64 << 20;
    fs::write(&big, vec![7u8; length as usize]).unwrap();
    for (action, rig) in [(Action::Copy, false), (Action::Move, true)] {
        let undo = Arc::new(UndoLog::new());
        let holder: Arc<Mutex<Option<Arc<Runner>>>> = Arc::default();
        let inside = holder.clone();
        let seen = Arc::new(AtomicUsize::new(0));
        let count = seen.clone();
        // Cancels itself as soon as part of the file has been copied.
        let on_change = move |job: Job| {
            if job.state == State::Running && job.done_bytes > 0 {
                count.fetch_add(1, Ordering::Relaxed);
                inside.lock().unwrap().as_ref().unwrap().cancel(job.id);
            }
        };
        let runner = Runner::rigged(
            undo.clone(),
            on_change,
            Rig {
                across: rig,
                all_news: true,
                ..Rig::default()
            },
        );
        *holder.lock().unwrap() = Some(runner.clone());
        let desk = Desk { runner, undo };
        let id = desk
            .runner
            .start(action, vec![big.clone()], Some(to.clone()), Clash::Skip)
            .unwrap();
        let job = desk.wait(id);
        *holder.lock().unwrap() = None;
        assert_eq!(job.state, State::Cancelled, "{job:?}");
        assert!(seen.load(Ordering::Relaxed) > 0);
        assert!(names(&to).is_empty(), "{:?}", names(&to));
        assert_eq!(fs::metadata(&big).unwrap().len(), length);
        assert!(job.problems.is_empty() && desk.undo.list().is_empty());
    }
}

#[test]
fn moving_across_drives_leaves_only_the_locked_file() {
    let (_dir, from, to) = pair();
    put(&from.join(r"p\a.txt"), "a");
    put(&from.join(r"p\deep\locked.txt"), "locked");
    put(&from.join(r"p\deep\z.txt"), "z");
    // Others may read it but not delete it, so it could be copied yet not removed.
    let held = hold(&from.join(r"p\deep\locked.txt"), 1);
    let desk = across();
    let job = desk.run(Action::Move, &[&from.join("p")], &to, Clash::Skip);
    assert_eq!(job.problems.len(), 1, "{:?}", job.problems);
    assert_eq!(job.problems[0].name, "locked.txt");
    assert!(
        job.problems[0].why.starts_with("It's open in "),
        "{}",
        job.problems[0].why
    );
    assert!(
        !job.problems[0].why.contains("another program"),
        "should name it: {}",
        job.problems[0].why
    );
    assert_eq!(names(&from.join("p")), ["deep"]);
    assert_eq!(names(&from.join(r"p\deep")), ["locked.txt"]);
    assert_eq!(names(&to.join(r"p\deep")), ["z.txt"]);
    assert_eq!((job.done_files, job.total_files), (2, 3));

    drop(held);
    let again = desk.wait(desk.runner.retry(job.id).unwrap());
    assert!(again.problems.is_empty());
    assert_eq!(again.total_files, 1);
    assert_eq!(read(&to.join(r"p\deep\locked.txt")), "locked");
    assert!(!from.join("p").exists());
    assert!(desk.runner.retry(job.id).is_err());

    // Both halves come back.
    desk.undo_last().unwrap();
    desk.undo_last().unwrap();
    assert_eq!(read(&from.join(r"p\deep\locked.txt")), "locked");
    assert_eq!(names(&from.join(r"p\deep")), ["locked.txt", "z.txt"]);
    assert!(names(&to).is_empty());
}

#[test]
fn moving_a_folder_with_an_open_file_names_the_problem() {
    let (_dir, from, to) = pair();
    put(&from.join(r"p\a.txt"), "a");
    let held = hold(&from.join(r"p\a.txt"), 1);
    let desk = desk(Rig::default());
    let job = desk.run(Action::Move, &[&from.join("p")], &to, Clash::Skip);
    assert!(
        job.problems[0].why.starts_with("It's open in "),
        "{:?}",
        job.problems
    );
    drop(held);
    assert_eq!(read(&from.join(r"p\a.txt")), "a");
    assert!(names(&to).is_empty());
}

#[test]
fn one_failure_does_not_stop_the_rest() {
    let (_dir, from, to) = pair();
    for name in ["a.txt", "b.txt", "c.txt"] {
        put(&from.join(name), name);
    }
    let held = hold(&from.join("b.txt"), 0);
    let desk = desk(Rig::default());
    let all = [
        from.join("a.txt"),
        from.join("b.txt"),
        from.join("c.txt"),
        from.join("gone.txt"),
    ];
    let job = desk.run(
        Action::Copy,
        &all.each_ref().map(|p| p.as_path()),
        &to,
        Clash::Skip,
    );
    assert_eq!(job.title, "Copying 4 files to to");
    assert_eq!(
        job.problems
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["b.txt", "gone.txt"]
    );
    assert_eq!(names(&to), ["a.txt", "c.txt"]);
    assert_eq!(desk.undo.list()[0].title, "Copied 2 files to to");
    drop(held);
    fs::remove_file(from.join("a.txt")).unwrap();
    let again = desk.wait(desk.runner.retry(job.id).unwrap());
    assert_eq!(again.problems.len(), 1);
    assert_eq!(names(&to), ["a.txt", "b.txt", "c.txt"]);
}

#[test]
fn links_are_reported_and_never_followed() {
    let (dir, from, to) = pair();
    let outside = dir.path().join("outside");
    put(&outside.join("precious.txt"), "precious");
    put(&from.join(r"p\a.txt"), "a");
    junction(&from.join(r"p\link"), &outside);
    junction(&from.join("top"), &outside);

    let copy = desk(Rig::default()).run(
        Action::Copy,
        &[&from.join("p"), &from.join("top")],
        &to,
        Clash::Skip,
    );
    assert_eq!(
        copy.problems
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["link", "top"]
    );
    assert_eq!(names(&to), ["p"]);
    assert_eq!(names(&to.join("p")), ["a.txt"]);

    let other = dir.path().join("other");
    fs::create_dir(&other).unwrap();
    let moved = across().run(
        Action::Move,
        &[&from.join("p"), &from.join("top")],
        &other,
        Clash::Skip,
    );
    assert_eq!(moved.problems.len(), 2);
    assert_eq!(names(&from.join("p")), ["link"]);
    assert_eq!(names(&other.join("p")), ["a.txt"]);

    let desk = desk(Rig::default());
    let paths = vec![from.join("top"), from.join("p")];
    let id = desk
        .runner
        .start(Action::Recycle, paths, None, Clash::Skip)
        .unwrap();
    let job = desk.wait(id);
    assert_eq!(
        job.problems
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["top"]
    );
    assert!(!from.join("p").exists());
    assert_eq!(read(&outside.join("precious.txt")), "precious");
}

#[test]
fn paths_beyond_260_characters_work() {
    let (_dir, from, to) = pair();
    let mut deep = from.join("p");
    for _ in 0..8 {
        deep = deep.join("a".repeat(50));
    }
    let long_name = format!("{}.txt", "n".repeat(240));
    put(&deep.join(&long_name), "long");
    assert!(deep.as_os_str().len() > 400);
    let tail = deep.strip_prefix(&from).unwrap().to_path_buf();
    desk(Rig::default()).clean(Action::Copy, &[&from.join("p")], &to, Clash::Skip);
    assert_eq!(read(&to.join(&tail).join(&long_name)), "long");

    let desk = across();
    desk.clean(Action::Move, &[&deep.join(&long_name)], &to, Clash::Skip);
    assert_eq!(read(&to.join(&long_name)), "long");
    desk.undo_last().unwrap();
    let renamed = rename(&deep.join(&long_name), "short.txt", &desk.undo).unwrap();
    assert_eq!(read(&renamed), "long");
    new_folder(&deep, "new", &desk.undo).unwrap();

    // The bin may refuse a path this long. Either way the file is never lost.
    let id = desk
        .runner
        .start(Action::Recycle, vec![renamed.clone()], None, Clash::Skip)
        .unwrap();
    let job = desk.wait(id);
    if job.problems.is_empty() {
        desk.undo_last().unwrap();
    }
    println!("recycling a long path: {:?}", job.problems);
    assert_eq!(read(&renamed), "long");
}

#[test]
fn read_only_files_move_across_drives() {
    let (_dir, from, to) = pair();
    put(&from.join("a.txt"), "a");
    let mut lock = fs::metadata(from.join("a.txt")).unwrap().permissions();
    lock.set_readonly(true);
    fs::set_permissions(from.join("a.txt"), lock).unwrap();
    across().clean(Action::Move, &[&from.join("a.txt")], &to, Clash::Skip);
    assert!(names(&from).is_empty());
    assert!(
        fs::metadata(to.join("a.txt"))
            .unwrap()
            .permissions()
            .readonly()
    );
}

#[test]
fn a_full_drive_is_noticed_before_starting() {
    let (_dir, from, to) = pair();
    put(&from.join("a.txt"), "12345");
    let desk = desk(Rig {
        free_space: Some(4),
        ..Rig::default()
    });
    let job = desk.run(Action::Copy, &[&from.join("a.txt")], &to, Clash::Skip);
    assert_eq!(
        job.problems[0].why,
        "There isn't enough room: this needs 5 bytes and 4 bytes is free."
    );
    assert!(names(&to).is_empty());
}

#[test]
fn impossible_requests_are_refused_at_once() {
    let (dir, from, to) = pair();
    put(&from.join(r"p\in\a.txt"), "a");
    put(&from.join("b.txt"), "b");
    let desk = desk(Rig::default());
    let start = |action, source: &Path, target: Option<&Path>| {
        desk.runner.start(
            action,
            vec![source.into()],
            target.map(Into::into),
            Clash::Replace,
        )
    };
    for action in [Action::Copy, Action::Move] {
        assert!(start(action, &from.join("p"), Some(&from.join("p"))).is_err());
        assert!(start(action, &from.join("P"), Some(&from.join(r"p\in"))).is_err());
        assert!(start(action, &from.join("p"), Some(&from.join("b.txt"))).is_err());
        assert!(start(action, &from.join("p"), Some(&from.join("missing"))).is_err());
        assert!(start(action, &from.join("p"), None).is_err());
        assert!(start(action, Path::new("b.txt"), Some(&to)).is_err());
        assert!(start(action, &from.join(r"p\..\b.txt"), Some(&to)).is_err());
        assert!(
            desk.runner
                .start(action, vec![], Some(to.clone()), Clash::Skip)
                .is_err()
        );
    }
    // The same through a link.
    junction(&dir.path().join("way"), &from.join("p"));
    assert!(
        start(
            Action::Move,
            &from.join("p"),
            Some(&dir.path().join(r"way\in"))
        )
        .is_err()
    );
    assert!(start(Action::Move, &from.join("b.txt"), Some(&from)).is_err());
    assert!(desk.runner.jobs().is_empty());
    assert_eq!(read(&from.join(r"p\in\a.txt")), "a");
}

/// A made-up laptop inside a temporary folder.
fn laptop(root: &Path) -> Places {
    let me = root.join(r"Users\me");
    for folder in [
        r"Users\me\AppData\Local\App",
        r"Users\me\Desktop",
        r"Users\me\Cloud\Documents",
        r"Windows\Web",
        "Program Files",
        "ProgramData",
    ] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    Places {
        local: me.join(r"AppData\Local"),
        roaming: me.join(r"AppData\Roaming"),
        windows: root.join("Windows"),
        program_data: root.join("ProgramData"),
        personal: vec![me.join("Desktop"), me.join(r"Cloud\Documents")],
        downloads: me.join("Downloads"),
        profile: me,
    }
}

#[test]
fn important_folders_cannot_be_changed() {
    let dir = temp();
    let root = dir.path();
    let places = laptop(root);
    put(&root.join(r"Windows\Web\w.jpg"), "w");
    put(&root.join(r"Users\me\Desktop\mine.txt"), "mine");
    junction(&root.join("sneaky"), &root.join("Windows"));
    let desk = desk(Rig {
        places: Some(places.clone()),
        ..Rig::default()
    });
    let protected = [
        "Windows",
        r"Windows\Web\w.jpg",
        r"sneaky\Web\w.jpg",
        "Users",
        r"USERS\me",
        r"Users\me\Desktop",
        r"Users\me\Cloud\Documents",
        r"Users\me\Cloud",
        r"Users\me\AppData",
        "Program Files",
        "ProgramData",
    ];
    for name in protected {
        let path = root.join(name);
        let start = |action, target| {
            desk.runner
                .start(action, vec![path.clone()], target, Clash::Skip)
        };
        assert!(start(Action::Recycle, None).is_err(), "{name}");
        assert!(
            start(Action::Move, Some(root.join(r"Users\me\Desktop"))).is_err(),
            "{name}"
        );
        assert!(
            rename_in(&path, "other", &desk.undo, &places).is_err(),
            "{name}"
        );
        assert!(fs::exists(&path).unwrap());
    }
    // Nothing goes into Windows, but its files may be copied out.
    let mine = root.join(r"Users\me\Desktop\mine.txt");
    for target in ["Windows", "sneaky"] {
        assert!(
            desk.runner
                .start(
                    Action::Copy,
                    vec![mine.clone()],
                    Some(root.join(target)),
                    Clash::Skip
                )
                .is_err()
        );
    }
    desk.clean(
        Action::Copy,
        &[&root.join(r"Windows\Web\w.jpg")],
        &root.join(r"Users\me\Desktop"),
        Clash::Skip,
    );
    assert!(rename_in(&mine, "yours.txt", &desk.undo, &places).is_ok());
    // These only ask; nothing is touched.
    let real = Places::detect();
    for path in [
        r"C:\",
        r"D:\",
        r"C:\Windows\System32",
        r"C:\Users",
        r"C:\Program Files (x86)",
    ] {
        assert!(refuse(Path::new(path), &real).is_some(), "{path}");
    }
}

#[test]
fn a_main_folder_kept_elsewhere_is_protected_there_too() {
    let dir = temp();
    let root = dir.path();
    let mut places = laptop(root);
    put(&root.join(r"Big drive\Papers\will.txt"), "mine");
    let linked = root.join(r"Users\me\Documents");
    junction(&linked, &root.join(r"Big drive\Papers"));
    places.personal.push(linked.clone());
    let desk = desk(Rig {
        places: Some(places.clone()),
        ..Rig::default()
    });
    for name in [r"Big drive\Papers", "Big drive", r"Users\me\Documents"] {
        let path = root.join(name);
        let start = desk
            .runner
            .start(Action::Recycle, vec![path.clone()], None, Clash::Skip);
        assert!(start.is_err(), "{name}");
        assert!(rename_in(&path, "other", &desk.undo, &places).is_err());
    }
    // What's inside is still yours to change.
    let inside = root.join(r"Big drive\Papers\will.txt");
    assert!(rename_in(&inside, "new.txt", &desk.undo, &places).is_ok());
}

#[test]
fn risky_things_ask_first() {
    // Not the usual temporary folder: that is inside AppData, where everything belongs to an app.
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let places = laptop(dir.path());
    let ask = |path: &Path| check(&[path.to_path_buf()], &places);
    put(&dir.path().join(r"tool\core.dll"), "");
    put(&dir.path().join(r"Users\me\Desktop\setup.dll"), "");
    put(&dir.path().join(r"Users\me\Desktop\notes.txt"), "");
    assert!(ask(&dir.path().join("Windows")).is_some());
    assert!(
        ask(&dir.path().join(r"Users\me\AppData\Local\App"))
            .unwrap()
            .contains("one of your apps")
    );
    assert!(
        ask(&dir.path().join("tool"))
            .unwrap()
            .contains("installed program")
    );
    assert_eq!(ask(&dir.path().join(r"Users\me\Desktop\notes.txt")), None);
    assert!(
        ask(Path::new(r"C:\Program Files\Some App"))
            .unwrap()
            .contains("installed program")
    );
    assert!(ask(Path::new(r"C:\pagefile.sys")).is_some());
}

#[test]
fn names_are_checked() {
    let dir = temp();
    let undo = UndoLog::new();
    let file = dir.path().join("a.txt");
    put(&file, "a");
    put(&dir.path().join("b.txt"), "b");
    let long = "x".repeat(256);
    for bad in [
        "", "  ", r"a\b", "a/b", "a:b", "a*", "a?", "a\"", "<a", "a>", "a|b", "a.", "a ", ".",
        "..", "CON", "nul", "NUL.txt", "com1", "LPT9.log", "aux .txt", "COM¹", "a\nb", &long,
    ] {
        assert!(rename(&file, bad, &undo).is_err(), "{bad:?}");
        assert!(new_folder(dir.path(), bad, &undo).is_err(), "{bad:?}");
    }
    assert_eq!(
        rename(&file, "b.txt", &undo).unwrap_err(),
        "There's already something called b.txt here."
    );
    assert!(new_folder(dir.path(), "B.TXT", &undo).is_err());
    assert_eq!(
        (read(&file), read(&dir.path().join("b.txt"))),
        ("a".into(), "b".into())
    );
    assert!(undo.list().is_empty());
    for good in ["COM10", "console.txt", ".gitignore", "naïve 日本.txt"] {
        let to = rename(&file, good, &undo).unwrap();
        assert_eq!(read(&to), "a");
        rename(&to, "a.txt", &undo).unwrap();
    }
}

#[test]
fn news_is_rationed_and_ends_with_the_result() {
    let (_dir, from, to) = pair();
    for n in 0..300 {
        put(&from.join(format!(r"p\{n}.txt")), "text");
    }
    let news: Arc<Mutex<Vec<Job>>> = Arc::default();
    let into = news.clone();
    let undo = Arc::new(UndoLog::new());
    let runner = Runner::new(undo.clone(), move |job| into.lock().unwrap().push(job));
    let desk = Desk { runner, undo };
    let start = Instant::now();
    desk.clean(Action::Copy, &[&from.join("p")], &to, Clash::Skip);
    let most = start.elapsed().as_millis() as usize / 125 + 2;
    std::thread::sleep(Duration::from_millis(50));
    let news = news.lock().unwrap();
    assert!(news.len() <= most, "{} > {most}", news.len());
    assert_eq!(news.last().unwrap().state, State::Done);
    assert_eq!(news.iter().filter(|j| j.state == State::Done).count(), 1);
}

#[test]
fn a_panic_does_not_leave_a_job_running() {
    let (_dir, from, to) = pair();
    fs::write(from.join("big.bin"), vec![1u8; 60 << 20]).unwrap();
    for n in 0..200 {
        put(&from.join(format!("{n}.txt")), "text");
    }
    let undo = Arc::new(UndoLog::new());
    let runner = Runner::new(undo.clone(), |_| panic!("on purpose"));
    let desk = Desk { runner, undo };
    let job = desk.run(Action::Copy, &[&from], &to, Clash::Skip);
    assert_eq!(job.state, State::Done);
    assert!(!job.problems.is_empty());
    let left: Vec<_> = names(&to.join("from"))
        .into_iter()
        .filter(|n| n.contains("fingerpost-part"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn only_the_last_twenty_jobs_are_kept() {
    let (_dir, from, to) = pair();
    put(&from.join("a.txt"), "a");
    let desk = desk(Rig::default());
    let mut last = 0;
    for _ in 0..23 {
        let source = from.join("a.txt");
        last = desk
            .clean(Action::Copy, &[&source], &to, Clash::KeepBoth)
            .id;
    }
    let jobs = desk.runner.jobs();
    assert_eq!((jobs.len(), jobs[0].id), (20, last));
    assert_eq!(names(&to).len(), 23);
}

#[test]
fn a_stray_part_file_is_neither_used_nor_removed() {
    let (_dir, from, to) = pair();
    put(&from.join("a.txt"), "a");
    put(&to.join("a.txt.fingerpost-part"), "someone's");
    desk(Rig::default()).clean(Action::Copy, &[&from.join("a.txt")], &to, Clash::Skip);
    assert_eq!(names(&to), ["a.txt", "a.txt.fingerpost-part"]);
    assert_eq!(read(&to.join("a.txt.fingerpost-part")), "someone's");
}

#[test]
fn recycling_a_folder_with_an_open_file_loses_nothing() {
    let (_dir, from, _) = pair();
    for name in ["a.txt", "m.txt", "z.txt"] {
        put(&from.join("p").join(name), name);
    }
    let held = hold(&from.join(r"p\m.txt"), 1);
    let desk = desk(Rig::default());
    let id = desk
        .runner
        .start(Action::Recycle, vec![from.join("p")], None, Clash::Skip)
        .unwrap();
    let job = desk.wait(id);
    drop(held);
    assert_eq!(job.problems.len(), 1);
    assert!(
        job.problems[0].why.starts_with("It's open in "),
        "{:?}",
        job.problems
    );
    assert_eq!(names(&from.join("p")), ["a.txt", "m.txt", "z.txt"]);
    let again = desk.wait(desk.runner.retry(id).unwrap());
    assert!(again.problems.is_empty() && !from.join("p").exists());
}

/// Uses the real clipboard, so it only runs when asked: `cargo test --test jobs -- --ignored`.
#[test]
#[ignore = "changes the clipboard of whoever is using the laptop"]
fn the_clipboard_round_trip() {
    let shell = |script: &str| {
        let out = Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", script])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim_end().to_string()
    };
    let safe = "Add-Type -A System.Windows.Forms; $c=[Windows.Forms.Clipboard]; ";
    // Anything but text couldn't be put back.
    if shell(&format!(
        "{safe} $d=$c::GetDataObject(); if ($d -and $d.GetFormats().Count -and -not $c::ContainsText()) {{'other'}}"
    )) == "other"
    {
        println!("skipped: the clipboard holds something that isn't text");
        return;
    }
    let before = shell(&format!(
        "{safe} [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($c::GetText()))"
    ));
    let dir = temp();
    let paths = vec![dir.path().join("a é.txt"), dir.path().join("b")];
    put(&paths[0], "a");
    let results: Vec<_> = [true, false]
        .map(|cut| (cut, clipboard::put(&paths, cut), clipboard::take()))
        .into();
    // Windows' own reader sees the same files.
    let seen = shell(&format!("{safe} $c::GetFileDropList().Count"));
    // And we can read what another program puts there.
    shell(&format!(
        "{safe} $l=New-Object Collections.Specialized.StringCollection; [void]$l.Add('{}'); $c::SetFileDropList($l)",
        paths[1].display()
    ));
    let theirs = clipboard::take();
    let cleared = clipboard::clear();
    let nothing = clipboard::take();
    if !before.is_empty() {
        shell(&format!(
            "{safe} $c::SetText([Text.Encoding]::Unicode.GetString([Convert]::FromBase64String('{before}')))"
        ));
    }
    for (cut, wrote, read) in results {
        wrote.unwrap();
        assert_eq!(read.unwrap(), (paths.clone(), cut));
    }
    assert_eq!(seen, "2");
    assert_eq!(theirs.unwrap(), (vec![paths[1].clone()], false));
    cleared.unwrap();
    assert!(nothing.is_err());
    let _ = jobs::clashes(&paths, dir.path());
}
