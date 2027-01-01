//! Tests of copying, moving and deleting, with real files.

use super::*;
use std::os::unix::fs::symlink;

const TIME: &str = "2026-04-20T17:00:00";

/// A new folder that is removed at the end of the test.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        Folder::within(&std::env::temp_dir())
    }

    /// On a drive of its own, which every Linux has in memory.
    fn on_another_drive() -> Folder {
        Folder::within(Path::new("/dev/shm"))
    }

    fn within(parent: &Path) -> Folder {
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!("aptus-change-{}-{number}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Folder(fs::canonicalize(path).unwrap())
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn text(&self, name: &str) -> String {
        text_of(&self.path(name))
    }

    fn write(&self, name: &str, contents: &str) {
        fs::create_dir_all(self.path(name).parent().unwrap()).unwrap();
        fs::write(self.path(name), contents).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap_or_else(|_| "nothing".to_string())
    }

    /// Everything in the folder, hidden files included.
    fn all(&self) -> Vec<String> {
        fn add(folder: &Path, top: &Path, names: &mut Vec<String>) {
            for item in fs::read_dir(folder).unwrap().flatten() {
                names.push(text_of(item.path().strip_prefix(top).unwrap()));
                if item.file_type().unwrap().is_dir() {
                    add(&item.path(), top, names);
                }
            }
        }
        let mut names = Vec::new();
        add(&self.0, &self.0, &mut names);
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn mounts() -> Vec<Mount> {
    linux_places::mounts(&fs::read("/proc/self/mountinfo").unwrap())
}

/// Performs an operation, giving the same answer to every question.  Returns
/// how many there were too.
fn run(operation: &Operation, choice: Choice) -> (Outcome, usize) {
    let mut count = 0;
    let mut ask = |_| {
        count += 1;
        (choice, false)
    };
    let outcome = perform(operation, &Progress::default(), &mut ask, &mounts(), TIME);
    (outcome, count)
}

fn copy(from: &[String], to: String) -> Operation {
    Operation::Copy { items: from.to_vec(), folder: to }
}

fn move_to(from: &[String], to: String) -> Operation {
    Operation::Move { items: from.to_vec(), folder: to }
}

fn undo(operation: &Operation, outcome: &Outcome) -> Outcome {
    use aptus_core::operation::{Done, Undo};
    match Done::after(operation, outcome).unwrap().undo() {
        Undo::Operate(operation) => run(&operation, Choice::Cancel).0,
        Undo::Rename(_) => unreachable!("these tests do not rename"),
    }
}

/// A folder with one of everything.
fn with_tree() -> Folder {
    let folder = Folder::new();
    folder.write("from/a.txt", "a");
    folder.write("from/tree/b.txt", "b");
    folder.write("from/tree/deep/.c", "c");
    symlink("b.txt", folder.path("from/tree/link")).unwrap();
    symlink("/missing", folder.path("from/tree/broken")).unwrap();
    fs::create_dir(folder.path("to")).unwrap();
    folder
}

const TREE: [&str; 6] =
    ["tree", "tree/b.txt", "tree/broken", "tree/deep", "tree/deep/.c", "tree/link"];

fn has_tree(folder: &Folder, within: &str) -> bool {
    let all = folder.all();
    TREE.iter().all(|name| all.contains(&format!("{within}{name}")))
}

#[test]
fn copies_everything_and_changes_nothing_else() {
    let folder = with_tree();
    let old = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    let file = File::options().write(true).open(folder.path("from/a.txt")).unwrap();
    file.set_modified(old).unwrap();
    file.set_permissions(fs::Permissions::from_mode(0o640)).unwrap();
    let before = folder.all().len();
    let items = [folder.text("from/a.txt"), folder.text("from/tree")];
    let (outcome, questions) = run(&copy(&items, folder.text("to")), Choice::Cancel);
    assert_eq!((outcome.failure, questions), (None, 0));
    assert_eq!(outcome.changes.len(), 2);
    assert!(has_tree(&folder, "to/") && has_tree(&folder, "from/"));
    assert_eq!(folder.all().len(), before + 1 + TREE.len());
    assert_eq!(fs::read_link(folder.path("to/tree/link")).unwrap(), Path::new("b.txt"));
    let details = fs::metadata(folder.path("to/a.txt")).unwrap();
    assert_eq!((details.modified().unwrap(), details.mode() & 0o777), (old, 0o640));
}

#[test]
fn copying_to_the_same_folder_makes_another() {
    let folder = with_tree();
    let items = [folder.text("from/a.txt"), folder.text("from/tree")];
    let (outcome, questions) = run(&copy(&items, folder.text("from")), Choice::Cancel);
    assert_eq!((outcome.failure, questions), (None, 0));
    assert_eq!(folder.read("from/a (2).txt"), "a");
    assert_eq!(folder.read("from/tree (2)/b.txt"), "b");
}

#[test]
fn a_folder_cannot_go_into_itself() {
    let folder = with_tree();
    symlink(folder.path("from/tree/deep"), folder.path("way")).unwrap();
    let before = folder.all();
    for to in ["from/tree", "from/tree/deep", "way"] {
        for operation in [copy, move_to] {
            let operation = operation(&[folder.text("from/tree")], folder.text(to));
            let (outcome, _) = run(&operation, Choice::Replace);
            assert!(outcome.failure.is_some() && outcome.changes.is_empty(), "{to}");
            assert_eq!(folder.all(), before);
        }
    }
}

#[test]
fn nothing_is_replaced_without_asking() {
    for operation in [copy, move_to] {
        for (choice, old, new) in [
            (Choice::Skip, "old", "nothing"),
            (Choice::Cancel, "old", "nothing"),
            (Choice::KeepBoth, "old", "a"),
            (Choice::Replace, "a", "nothing"),
        ] {
            let folder = with_tree();
            folder.write("to/a.txt", "old");
            let operation = operation(&[folder.text("from/a.txt")], folder.text("to"));
            let (outcome, questions) = run(&operation, choice);
            assert_eq!((outcome.failure, questions), (None, 1));
            assert_eq!(folder.read("to/a.txt"), old, "{choice:?}");
            assert_eq!(folder.read("to/a (2).txt"), new, "{choice:?}");
            let is_gone = !folder.path("from/a.txt").exists();
            let has_moved = matches!(choice, Choice::KeepBoth | Choice::Replace);
            assert_eq!(is_gone, has_moved && matches!(operation, Operation::Move { .. }));
        }
    }
}

#[test]
fn a_folder_never_replaces_a_file() {
    let folder = with_tree();
    folder.write("to/tree", "precious");
    for operation in [copy, move_to] {
        let operation = operation(&[folder.text("from/tree")], folder.text("to"));
        let (outcome, questions) = run(&operation, Choice::Replace);
        assert_eq!((outcome, questions), (Outcome::default(), 1));
        assert_eq!(folder.read("to/tree"), "precious");
        assert!(has_tree(&folder, "from/"));
    }
}

#[test]
fn one_answer_can_be_for_all() {
    let folder = with_tree();
    for name in ["to/tree/b.txt", "to/tree/link", "to/tree/deep/.c"] {
        folder.write(name, "old");
    }
    let mut questions = 0;
    let mut ask = |_| {
        questions += 1;
        (Choice::Skip, true)
    };
    let operation = copy(&[folder.text("from/tree")], folder.text("to"));
    perform(&operation, &Progress::default(), &mut ask, &mounts(), TIME);
    assert_eq!(questions, 1);
    assert_eq!(folder.read("to/tree/b.txt"), "old");
}

#[test]
fn undoing_a_merge_leaves_what_was_there() {
    for operation in [copy, move_to] {
        let folder = with_tree();
        folder.write("to/tree/precious.txt", "precious");
        folder.write("to/tree/deep/other.txt", "other");
        let before = folder.all();
        let operation = operation(&[folder.text("from/tree")], folder.text("to"));
        let (outcome, questions) = run(&operation, Choice::Cancel);
        assert_eq!((outcome.failure.clone(), questions), (None, 0));
        assert!(has_tree(&folder, "to/"));
        let undone = undo(&operation, &outcome);
        assert_eq!(undone.failure, None);
        assert_eq!(folder.all(), before);
    }
}

#[test]
fn moves_to_another_drive_and_back() {
    let (folder, other) = (with_tree(), Folder::on_another_drive());
    let is_other = fs::metadata(&folder.0).unwrap().dev() != fs::metadata(&other.0).unwrap().dev();
    assert!(is_other, "this test needs two drives");
    let before = folder.all();
    let items = [folder.text("from/a.txt"), folder.text("from/tree")];
    let operation = move_to(&items, text_of(&other.0));
    let (outcome, questions) = run(&operation, Choice::Cancel);
    assert_eq!((outcome.failure.clone(), questions), (None, 0));
    assert_eq!(outcome.changes.len(), 2);
    assert_eq!(folder.all(), ["from", "to"]);
    assert!(has_tree(&other, "") && (other.read("a.txt") == "a"));
    assert_eq!(undo(&operation, &outcome).failure, None);
    assert_eq!(folder.all(), before);
    assert!(other.all().is_empty());
}

#[test]
fn a_move_that_fails_keeps_the_original() {
    let (folder, other) = (with_tree(), Folder::on_another_drive());
    // A pipe cannot be copied.
    let pipe = folder.path("from/tree/pipe");
    rustix::fs::mknodat(
        CWD,
        &pipe,
        rustix::fs::FileType::Fifo,
        rustix::fs::Mode::from_raw_mode(0o600),
        0,
    )
    .unwrap();
    let before = folder.all();
    let operation = move_to(&[folder.text("from/tree")], text_of(&other.0));
    let (outcome, _) = run(&operation, Choice::Cancel);
    assert!(outcome.failure.is_some() && outcome.changes.is_empty());
    assert_eq!(folder.all(), before);
}

#[test]
fn replaces_on_another_drive() {
    let (folder, other) = (with_tree(), Folder::on_another_drive());
    other.write("a.txt", "old");
    let operation = move_to(&[folder.text("from/a.txt")], text_of(&other.0));
    let (outcome, questions) = run(&operation, Choice::Replace);
    assert_eq!((outcome.failure, questions), (None, 1));
    assert_eq!(other.read("a.txt"), "a");
    assert!(!folder.path("from/a.txt").exists());
}

#[test]
fn cancelling_keeps_the_original() {
    let (folder, other) = (with_tree(), Folder::on_another_drive());
    let before = folder.all();
    let progress = Progress::default();
    progress.is_cancelled.store(true, Ordering::Relaxed);
    let items = [folder.text("from/a.txt"), folder.text("from/tree")];
    for operation in [
        copy(&items, text_of(&other.0)),
        move_to(&items, text_of(&other.0)),
        Operation::Delete { items: items.to_vec() },
        Operation::Recycle { items: items.to_vec() },
    ] {
        let mut ask = |_| unreachable!("nothing should be asked");
        let outcome = perform(&operation, &progress, &mut ask, &mounts(), TIME);
        assert_eq!(outcome, Outcome::default());
        assert_eq!(folder.all(), before);
        assert!(other.all().is_empty());
    }
}

#[test]
fn deleting_leaves_what_links_lead_to() {
    let folder = with_tree();
    symlink(folder.path("from"), folder.path("to/way")).unwrap();
    folder.write("to/more/x", "x");
    symlink(folder.path("from"), folder.path("to/more/way")).unwrap();
    let before: Vec<String> =
        folder.all().into_iter().filter(|name| name.starts_with("from")).collect();
    let items = vec![folder.text("to/way"), folder.text("to/more")];
    let (outcome, _) = run(&Operation::Delete { items }, Choice::Cancel);
    assert_eq!(outcome.failure, None);
    let after = folder.all();
    assert_eq!(after.iter().filter(|name| name.starts_with("from")).count(), before.len());
    assert!(!after.iter().any(|name| name.starts_with("to/")));
}

#[test]
fn drives_cannot_be_deleted_or_moved() {
    let folder = Folder::new();
    // `/dev` holds several drives, and nothing may happen to it even if this
    // fails, so look at the check alone.
    let (progress, mounts) = (Progress::default(), mounts());
    let mut ask = |_| (Choice::Cancel, false);
    let work = Work {
        progress: &progress,
        ask: &mut ask,
        mounts: &mounts,
        is_moving: false,
        choice: None,
        changes: Vec::new(),
        failure: None,
        other_failures: 0,
    };
    for path in ["/", "/dev", "/dev/shm", "/proc"] {
        assert!(matches!(work.check_no_drives(Path::new(path)), Err(Problem::HoldsDrive)));
    }
    assert!(work.check_no_drives(&folder.0).is_ok());
}

#[test]
fn the_wastebasket_gives_everything_back() {
    // One folder is probably on the drive of the home folder, and the other is
    // not, so this covers both kinds.
    for folder in [Folder::new(), Folder::on_another_drive()] {
        folder.write("tree/a%20 é.txt", "a");
        folder.write("other.txt", "b");
        if !has_wastebasket(&folder.text("other.txt"), &mounts()) {
            continue;
        }
        let before = folder.all();
        let operation =
            Operation::Recycle { items: vec![folder.text("tree"), folder.text("other.txt")] };
        let (outcome, _) = run(&operation, Choice::Cancel);
        assert_eq!(outcome.failure, None);
        assert!(folder.all().is_empty());
        let infos: Vec<PathBuf> = outcome
            .changes
            .iter()
            .filter_map(|change| Wastebasket::info_of(&path_of(&change.to)))
            .collect();
        assert_eq!(infos.len(), 2);
        let record = fs::read_to_string(&infos[1]).unwrap();
        assert!(record.contains("other.txt\nDeletionDate=2026-04-20T17:00:00\n"), "{record}");
        assert_eq!(undo(&operation, &outcome).failure, None);
        assert_eq!(folder.all(), before);
        assert!(infos.iter().all(|info| !info.exists()));
    }
}

#[test]
fn restoring_never_replaces() {
    let folder = with_tree();
    folder.write("to/a.txt", "newer");
    let change = Change { from: folder.text("from/a.txt"), to: folder.text("to/a.txt") };
    let (outcome, _) = run(&Operation::Restore { changes: vec![change] }, Choice::Replace);
    assert!(outcome.failure.is_some());
    assert_eq!((folder.read("to/a.txt"), folder.read("from/a.txt")), ("newer".into(), "a".into()));
}

#[test]
fn renaming_never_replaces() {
    let folder = with_tree();
    folder.write("from/b.txt", "b");
    let (a, b) = (folder.path("from/a.txt"), folder.path("from/b.txt"));
    assert!(rename(&a, &b).is_err());
    assert!(rename(&a, &folder.path("from/A.txt")).is_ok());
    assert_eq!((folder.read("from/A.txt"), folder.read("from/b.txt")), ("a".into(), "b".into()));
    // Two names of the same file are still two files to the user.
    fs::hard_link(&b, folder.path("from/B.txt")).unwrap();
    assert!(rename(&b, &folder.path("from/B.txt")).is_err());
}

#[test]
fn names_that_are_not_text() {
    use std::os::unix::ffi::OsStrExt;
    let folder = with_tree();
    let name = std::ffi::OsStr::from_bytes(b"caf\xe9.txt");
    fs::write(folder.path("from").join(name), "odd").unwrap();
    let items = [text_of(&folder.path("from").join(name))];
    let (outcome, _) = run(&copy(&items, folder.text("to")), Choice::Cancel);
    assert_eq!(outcome.failure, None);
    assert_eq!(fs::read_to_string(folder.path("to").join(name)).unwrap(), "odd");
}

#[test]
fn large_files_are_copied_exactly() {
    let (folder, other) = (Folder::new(), Folder::on_another_drive());
    let contents: Vec<u8> =
        (0..((CHUNK as usize * 2) + 12_345)).map(|number| (number % 251) as u8).collect();
    fs::write(folder.path("large"), &contents).unwrap();
    let (outcome, _) = run(&copy(&[folder.text("large")], text_of(&other.0)), Choice::Cancel);
    assert_eq!(outcome.failure, None);
    assert!(fs::read(other.path("large")).unwrap() == contents);
}
