//! Every kind of undo, on real files inside a fresh temporary folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use fingerpost_core::jobs::{Rig, Runner, new_folder, rename};
use fingerpost_core::types::{Action, Clash, State};
use fingerpost_core::undo::UndoLog;
use headroom_core::places::shown;
use tempfile::TempDir;

struct Desk {
    dir: TempDir,
    runner: Arc<Runner>,
    undo: Arc<UndoLog>,
}

impl Desk {
    fn new(across: bool) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("fingerpost-")
            .tempdir()
            .unwrap();
        fs::create_dir(dir.path().join("from")).unwrap();
        fs::create_dir(dir.path().join("to")).unwrap();
        let undo = Arc::new(UndoLog::new());
        Self {
            runner: Runner::rigged(
                undo.clone(),
                |_| {},
                Rig {
                    across,
                    ..Rig::default()
                },
            ),
            undo,
            dir,
        }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn put(&self, name: &str, text: &str) -> PathBuf {
        let path = self.at(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.at(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn run(&self, action: Action, sources: &[&str], clash: Clash) {
        let paths = sources.iter().map(|s| self.at(s)).collect();
        let id = self
            .runner
            .start(action, paths, Some(self.at("to")), clash)
            .unwrap();
        let start = Instant::now();
        loop {
            let job = self.runner.jobs().into_iter().find(|j| j.id == id).unwrap();
            if job.state != State::Running {
                assert!(job.problems.is_empty(), "{:?}", job.problems);
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn title(&self) -> String {
        self.undo.list()[0].title.clone()
    }

    fn undo(&self) -> Result<(), String> {
        self.undo.undo(self.undo.list()[0].id)
    }
}

fn names(folder: &Path) -> Vec<String> {
    let mut all: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    all.sort();
    all
}

#[test]
fn a_rename_goes_back_even_when_only_the_case_changed() {
    let desk = Desk::new(false);
    let path = desk.put("notes.txt", "n");
    let path = rename(&path, "Notes.TXT", &desk.undo).unwrap();
    assert!(names(desk.dir.path()).contains(&"Notes.TXT".into()));
    rename(&path, "ideas.txt", &desk.undo).unwrap();
    assert_eq!(desk.title(), "Renamed Notes.TXT to ideas.txt");
    desk.undo().unwrap();
    desk.undo().unwrap();
    assert!(names(desk.dir.path()).contains(&"notes.txt".into()));
    // Folders too.
    rename(&desk.at("from"), "FROM", &desk.undo).unwrap();
    desk.undo().unwrap();
    assert!(names(desk.dir.path()).contains(&"from".into()));
    assert!(desk.undo.list().is_empty());
}

#[test]
fn a_blocked_undo_says_so_changes_nothing_and_stays() {
    let desk = Desk::new(false);
    desk.put(r"from\a.txt", "a");
    desk.put(r"from\b.txt", "b");
    desk.run(Action::Move, &[r"from\a.txt", r"from\b.txt"], Clash::Skip);
    assert_eq!(desk.title(), "Moved 2 files to to");
    desk.put(r"from\a.txt", "in the way");
    let why = desk.undo().unwrap_err();
    assert_eq!(
        why,
        "There's already something called a.txt in from, so nothing was changed."
    );
    assert_eq!(desk.read(r"from\a.txt"), "in the way");
    assert_eq!(names(&desk.at("to")), ["a.txt", "b.txt"]);
    assert_eq!(desk.undo.list().len(), 1);

    fs::remove_file(desk.at(r"from\a.txt")).unwrap();
    desk.undo().unwrap();
    assert_eq!(
        (desk.read(r"from\a.txt"), desk.read(r"from\b.txt")),
        ("a".into(), "b".into())
    );
    assert!(names(&desk.at("to")).is_empty() && desk.undo.list().is_empty());
}

#[test]
fn a_moved_folder_goes_back_on_one_drive_and_across_two() {
    for across in [false, true] {
        let desk = Desk::new(across);
        desk.put(r"from\p\deep\a.txt", "a");
        desk.put(r"from\p\b.txt", "b");
        fs::create_dir(desk.at(r"from\p\empty")).unwrap();
        desk.run(Action::Move, &[r"from\p"], Clash::Skip);
        assert_eq!(desk.title(), "Moved p to to");
        assert!(!desk.at(r"from\p").exists());
        assert_eq!(desk.read(r"to\p\deep\a.txt"), "a");
        desk.undo().unwrap();
        assert_eq!(names(&desk.at(r"from\p")), ["b.txt", "deep", "empty"]);
        assert_eq!(desk.read(r"from\p\deep\a.txt"), "a");
        assert!(names(&desk.at("to")).is_empty());
    }
}

#[test]
fn undoing_a_copy_recycles_only_what_has_not_changed() {
    let desk = Desk::new(false);
    desk.put(r"from\p\a.txt", "a");
    desk.put(r"from\p\b.txt", "b");
    desk.run(Action::Copy, &[r"from\p"], Clash::Skip);
    desk.put(r"to\p\b.txt", "edited since");
    let why = desk.undo().unwrap_err();
    assert!(why.contains("b.txt") && why.contains("changed"), "{why}");
    assert_eq!(names(&desk.at(r"to\p")), ["b.txt"]);
    assert_eq!(desk.read(r"to\p\b.txt"), "edited since");
    assert_eq!(names(&desk.at(r"from\p")), ["a.txt", "b.txt"]);

    let desk = Desk::new(false);
    desk.put(r"from\p\deep\a.txt", "a");
    desk.put(r"from\c.txt", "c");
    desk.run(Action::Copy, &[r"from\p", r"from\c.txt"], Clash::Skip);
    assert_eq!(desk.title(), "Copied 2 items to to");
    desk.undo().unwrap();
    assert!(names(&desk.at("to")).is_empty());
    // In the bin, not gone.
    let to = PathBuf::from(shown(&fs::canonicalize(desk.at("to")).unwrap()));
    headroom_core::recycle::restore(&to.join("p")).unwrap();
    assert_eq!(desk.read(r"to\p\deep\a.txt"), "a");
}

#[test]
fn something_added_to_a_copied_folder_is_kept() {
    let desk = Desk::new(false);
    desk.put(r"from\p\a.txt", "a");
    desk.run(Action::Copy, &[r"from\p"], Clash::Skip);
    desk.put(r"to\p\mine.txt", "mine");
    desk.undo().unwrap();
    assert_eq!(names(&desk.at(r"to\p")), ["mine.txt"]);
}

#[test]
fn replacing_twice_can_be_undone_twice() {
    let desk = Desk::new(false);
    desk.put(r"from\1\n.txt", "one");
    desk.put(r"from\2\n.txt", "two");
    desk.put(r"to\n.txt", "zero");
    desk.run(Action::Copy, &[r"from\1\n.txt"], Clash::Replace);
    desk.run(Action::Copy, &[r"from\2\n.txt"], Clash::Replace);
    let first = desk.undo.list()[1].id;
    let why = desk.undo.undo(first).unwrap_err();
    assert!(why.contains("first"), "{why}");
    assert_eq!(desk.read(r"to\n.txt"), "two");
    desk.undo().unwrap();
    assert_eq!(desk.read(r"to\n.txt"), "one");
    desk.undo().unwrap();
    assert_eq!(desk.read(r"to\n.txt"), "zero");
    assert_eq!(names(&desk.at("to")), ["n.txt"]);
}

#[test]
fn a_new_folder_is_removed_only_while_empty() {
    let desk = Desk::new(false);
    let made = new_folder(&desk.at("to"), "Contracts", &desk.undo).unwrap();
    assert_eq!(desk.title(), "Made the folder Contracts");
    let file = desk.put(r"to\Contracts\a.txt", "a");
    assert!(desk.undo().unwrap_err().contains("isn't empty"));
    assert!(file.exists() && desk.undo.list().len() == 1);
    fs::remove_file(file).unwrap();
    desk.undo().unwrap();
    assert!(!made.exists());
}

#[test]
fn recycled_things_come_back_unless_something_is_in_the_way() {
    let desk = Desk::new(false);
    let file = desk.put(r"from\a.txt", "a");
    desk.put(r"from\p\b.txt", "b");
    desk.run(Action::Recycle, &[r"from\a.txt", r"from\p"], Clash::Skip);
    assert_eq!(desk.title(), "Moved 2 items to the Recycle Bin");
    assert!(names(&desk.at("from")).is_empty());
    fs::write(&file, "newer").unwrap();
    assert!(
        desk.undo()
            .unwrap_err()
            .contains("already something called a.txt")
    );
    assert_eq!(desk.read(r"from\a.txt"), "newer");
    assert!(!desk.at(r"from\p").exists());
    fs::remove_file(&file).unwrap();
    desk.undo().unwrap();
    assert_eq!(
        (desk.read(r"from\a.txt"), desk.read(r"from\p\b.txt")),
        ("a".into(), "b".into())
    );
}

#[test]
fn a_partly_undone_change_can_be_finished_later() {
    let desk = Desk::new(true);
    desk.put(r"from\a.txt", "a");
    desk.put(r"from\b.txt", "b");
    desk.run(Action::Move, &[r"from\a.txt", r"from\b.txt"], Clash::Skip);
    let held = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(desk.at(r"to\a.txt"))
            .unwrap()
    };
    let why = desk.undo().unwrap_err();
    assert!(why.contains("open in"), "{why}");
    assert_eq!(
        (desk.read(r"to\a.txt"), desk.read(r"from\b.txt")),
        ("a".into(), "b".into())
    );
    assert!(!desk.at(r"from\a.txt").exists());
    drop(held);
    desk.undo().unwrap();
    assert_eq!(desk.read(r"from\a.txt"), "a");
}

#[test]
fn only_the_last_fifty_changes_are_kept() {
    let desk = Desk::new(false);
    for n in 0..53 {
        new_folder(&desk.at("to"), &format!("f{n}"), &desk.undo).unwrap();
    }
    let list = desk.undo.list();
    assert_eq!(
        (list.len(), list[0].title.as_str()),
        (50, "Made the folder f52")
    );
    assert!(desk.undo.undo(1).is_err());
}
