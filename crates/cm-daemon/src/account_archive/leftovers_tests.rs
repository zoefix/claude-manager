use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use cm_instance::testing::disk_location;
use cm_platform::MemoryStore;
use jiff::Timestamp;

use super::*;

/// A computer whose data folder, and other disks, exports have worked in.
struct Computer {
    data: tempfile::TempDir,
}

impl Computer {
    fn new() -> Self {
        let data = tempfile::tempdir().unwrap();
        cm_platform::create_private_dir(data.path()).unwrap();
        files::make_directory(&staging(data.path())).unwrap();
        Self { data }
    }

    fn staging(&self) -> PathBuf {
        staging(self.data.path())
    }

    /// Another disk, with a place for accounts' disks on it and an account's in there.
    fn disk(&self, name: &str) -> DiskLocation {
        let disk = self.data.path().join(name);
        fs::create_dir(&disk).unwrap();
        let place = disk_location(&disk);
        let account = place.root.join(Uuid::new_v4().to_string());
        cm_platform::create_private_dir(&account).unwrap();
        fs::write(account.join("disk.img"), b"the account's").unwrap();
        place
    }

    /// What an export leaves that was cut short: in `place`, or in the data folder without one.
    fn cut_short(&self, place: Option<&DiskLocation>) -> PathBuf {
        let export = Uuid::new_v4();
        let parent = match place {
            None => self.staging(),
            Some(place) => {
                let note = Note::write(&self.staging(), export, &place.root, Some(place.id));
                std::mem::forget(note.unwrap());
                place.root.clone()
            }
        };
        fill(&parent.join(folder_name(export)))
    }

    /// An account copy in `folder` whose export was cut short.
    fn half_written(&self, folder: &Path) -> PathBuf {
        let note = Note::of_file(&self.staging(), folder).unwrap();
        let mut file = note.create_file().unwrap();
        file.write_all(b"as far as it got").unwrap();
        std::mem::forget(note);
        file.into_temp_path().keep().unwrap()
    }

    /// The folder of a Linux among the accounts' own.
    fn linux(&self) -> PathBuf {
        let folder = self.instances().join(Uuid::new_v4().to_string());
        cm_platform::create_private_dir(&folder.join("vm")).unwrap();
        fs::write(folder.join("vm/disk.img"), b"its disk").unwrap();
        folder
    }

    fn instances(&self) -> PathBuf {
        self.data.path().join("instances")
    }

    /// What the daemon does with it all when it starts.
    fn start(&self, store: &Store) {
        super::super::recover(store, &MemoryStore::new(), self.data.path()).unwrap();
    }
}

/// Until `folder` holds nothing but `left`: everything goes on a thread of its own.
fn wait_for(folder: &Path, left: &[String]) {
    let started = Instant::now();
    while names(folder) != left {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "still there: {:?}",
            names(folder)
        );
        thread::sleep(Duration::from_millis(10));
    }
}

/// The folder of an export at `folder`, with a copy of an account's disk in it.
fn fill(folder: &Path) -> PathBuf {
    let output = folder.join("export-abc123").join("output");
    cm_platform::create_private_dir(folder).unwrap();
    cm_platform::create_private_dir(&output).unwrap();
    fs::write(output.join("disk.img"), b"nothing encrypts this").unwrap();
    folder.to_owned()
}

fn record(place: &DiskLocation) -> DiskLocationRecord {
    DiskLocationRecord {
        id: place.id.into(),
        path: place.root.to_str().unwrap().to_owned(),
        created_at: Timestamp::now(),
    }
}

fn store_with(places: &[&DiskLocation]) -> Store {
    let mut store = Store::open_in_memory().unwrap();
    for place in places {
        store.add_disk_location(&record(place)).unwrap();
    }
    store
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn finish(clearing: Vec<JoinHandle<()>>) {
    for thread in clearing {
        thread.join().unwrap();
    }
}

#[test]
fn a_start_removes_what_exports_left_and_nothing_of_another_computer() {
    let computer = Computer::new();
    let place = computer.disk("Disk");
    let of_another_computer = fill(&place.root.join(folder_name(Uuid::new_v4())));
    let before = names(&place.root);
    let on_the_disk = computer.cut_short(Some(&place));
    let in_the_data_folder = computer.cut_short(None);
    let of_an_older_version = fill(&computer.staging().join("export-old123"));

    computer.start(&store_with(&[&place]));
    wait_for(&computer.staging(), &[]);

    for folder in [on_the_disk, in_the_data_folder, of_an_older_version] {
        assert!(!folder.exists(), "{}", folder.display());
    }
    assert!(
        of_another_computer
            .join("export-abc123/output/disk.img")
            .is_file()
    );
    assert_eq!(names(&place.root), before);
    place.check().unwrap();
}

#[test]
fn a_start_removes_a_copy_that_was_never_finished_and_no_other_file() {
    let computer = Computer::new();
    let chosen = tempfile::tempdir().unwrap();
    fs::write(chosen.path().join("Work.cmaccount"), b"finished").unwrap();
    let of_another_computer = file_name(Uuid::new_v4());
    fs::write(chosen.path().join(of_another_computer), b"theirs").unwrap();
    let before = names(chosen.path());
    computer.half_written(chosen.path());
    assert_eq!(names(chosen.path()).len(), before.len() + 1);

    computer.start(&store_with(&[]));

    wait_for(&computer.staging(), &[]);
    assert_eq!(names(chosen.path()), before);
}

#[test]
fn what_has_the_name_of_such_a_copy_by_now_and_is_no_file_stays() {
    let computer = Computer::new();
    let chosen = tempfile::tempdir().unwrap();
    let folder = computer.half_written(chosen.path());
    let theirs = folder.join("theirs.txt");
    fs::remove_file(&folder).unwrap();
    fs::create_dir(&folder).unwrap();
    fs::write(&theirs, b"theirs").unwrap();
    #[cfg(unix)]
    {
        let link = computer.half_written(chosen.path());
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&theirs, link).unwrap();
    }
    let before = names(chosen.path());

    computer.start(&store_with(&[]));

    wait_for(&computer.staging(), &[]);
    assert_eq!(names(chosen.path()), before);
    assert_eq!(fs::read(theirs).unwrap(), b"theirs");
}

#[test]
fn a_copy_on_a_disk_that_is_away_goes_once_that_is_back() {
    let computer = Computer::new();
    let desk = tempfile::tempdir().unwrap();
    let disk = desk.path().join("Disk");
    fs::create_dir(&disk).unwrap();
    computer.half_written(&disk);
    let notes = names(&computer.staging());
    let away = disk.with_file_name("not connected");
    let look = || finish(clear_at_start(&store_with(&[]), computer.data.path()));

    fs::rename(&disk, &away).unwrap();
    look();
    assert!(!disk.exists(), "nothing is made in its place");
    assert_eq!(names(&computer.staging()), notes);

    fs::rename(&away, &disk).unwrap();
    look();
    assert_eq!(names(&disk), Vec::<String>::new());
    assert_eq!(names(&computer.staging()), Vec::<String>::new());
}

#[test]
fn the_folder_a_disk_was_mounted_in_is_not_that_disk() {
    let computer = Computer::new();
    let mount = tempfile::tempdir().unwrap();
    let left = computer.half_written(mount.path());
    let notes = names(&computer.staging());
    let note = computer.staging().join(&notes[0]);
    let mut noted: Noted = serde_json::from_slice(&fs::read(&note).unwrap()).unwrap();
    noted.mount = Some(mount.path().to_owned());
    fs::write(&note, serde_json::to_vec(&noted).unwrap()).unwrap();
    fs::remove_file(left).unwrap();

    finish(clear_at_start(&store_with(&[]), computer.data.path()));

    assert_eq!(names(&computer.staging()), notes);
}

#[test]
fn each_copy_that_is_being_written_has_a_note_of_its_own() {
    let computer = Computer::new();
    let chosen = tempfile::tempdir().unwrap();
    let begin = || {
        let note = Note::of_file(&computer.staging(), chosen.path()).unwrap();
        let file = note.create_file().unwrap();
        (note, file)
    };
    let (finished, file) = begin();
    let (cancelled, unfinished) = begin();
    assert_eq!(names(&computer.staging()).len(), 2);

    file.persist(chosen.path().join("Work.cmaccount")).unwrap();
    drop(finished);
    let of_the_other = cancelled.path.file_name().unwrap().to_str().unwrap();
    assert_eq!(names(&computer.staging()), [of_the_other]);
    assert!(unfinished.path().is_file());

    drop(unfinished);
    drop(cancelled);
    assert_eq!(names(&computer.staging()), Vec::<String>::new());
    assert_eq!(names(chosen.path()), ["Work.cmaccount"]);
}

#[test]
fn a_start_removes_the_linux_that_ran_for_an_export_and_no_accounts() {
    let computer = Computer::new();
    let account = computer.linux();
    fs::write(account.join("instance.json"), b"{}").unwrap();
    let account = account.file_name().unwrap().to_str().unwrap().to_owned();
    let left = computer.linux();
    let worker = left.file_name().unwrap().to_str().unwrap();
    let mark = format!(r#"{{"format":1,"worker":"{worker}"}}"#);
    fs::write(left.join(".worker"), mark).unwrap();

    computer.start(&store_with(&[]));

    wait_for(&computer.instances(), std::slice::from_ref(&account));
    let disk = computer.instances().join(account).join("vm/disk.img");
    assert_eq!(fs::read(disk).unwrap(), b"its disk");
}

#[test]
fn the_next_export_has_the_room_an_earlier_one_took_before_it_starts() {
    let computer = Computer::new();
    let place = computer.disk("Disk");
    let other = computer.disk("Other disk");
    let known = vec![record(&place), record(&other)];
    let in_the_way = [computer.cut_short(Some(&place)), computer.cut_short(None)];
    let elsewhere = computer.cut_short(Some(&other));

    let clearing = make_room(&computer.staging(), Some(&place), known);

    for folder in in_the_way {
        assert!(!folder.exists(), "{}", folder.display());
    }
    finish(clearing);
    assert!(!elsewhere.exists());
    assert_eq!(names(&computer.staging()), Vec::<String>::new());
}

#[test]
fn what_is_on_a_disk_that_is_away_goes_once_that_is_back() {
    let computer = Computer::new();
    let place = computer.disk("Disk");
    let before = names(&place.root);
    let left = computer.cut_short(Some(&place));
    let notes = names(&computer.staging());
    let disk = place.root.parent().unwrap().to_owned();
    let away = disk.with_file_name("not connected");
    fs::rename(&disk, &away).unwrap();
    let known = || vec![record(&place)];

    finish(make_room(&computer.staging(), None, known()));
    assert!(!disk.exists(), "nothing is made in its place");
    assert_eq!(names(&computer.staging()), notes);

    // Another disk at that path, with a folder of the same name.
    let other = computer.disk("Disk");
    assert_eq!(other.root, place.root);
    let on_the_other = fill(&left);
    finish(make_room(&computer.staging(), None, known()));
    assert!(on_the_other.is_dir());
    assert_eq!(names(&computer.staging()), notes);

    // It comes back at another path, which the user then points the app to.
    let back = DiskLocation {
        root: away.join(place.root.file_name().unwrap()),
        ..place.clone()
    };
    finish(make_room(&computer.staging(), None, vec![record(&back)]));
    assert_eq!(names(&back.root), before);
    assert_eq!(names(&computer.staging()), Vec::<String>::new());
    assert!(on_the_other.is_dir());
}

#[test]
fn a_note_that_was_never_finished_goes_and_one_of_another_version_stays() {
    let computer = Computer::new();
    let unfinished = computer.staging().join(format!("{}.json", Uuid::new_v4()));
    fs::write(&unfinished, br#"{"format":1,"exp"#).unwrap();
    let newer = computer.staging().join(format!("{}.json", Uuid::new_v4()));
    fs::write(&newer, br#"{"format":2,"where":"elsewhere"}"#).unwrap();

    assert!(find(&computer.staging()).is_empty());

    assert!(!unfinished.exists());
    assert!(newer.exists());
}

#[test]
fn a_disk_that_does_not_answer_holds_up_nothing_else() {
    let computer = Computer::new();
    let stuck = computer.disk("Stuck");
    let fine = computer.disk("Fine");
    computer.cut_short(Some(&stuck));
    computer.cut_short(Some(&fine));
    let (answer, waiting) = mpsc::channel::<()>();
    let waiting = Arc::new(Mutex::new(waiting));
    let (sender, cleared) = mpsc::channel();

    let clearing = in_background(find(&computer.staging()), move |leftover| {
        let Leftover::Elsewhere(_, noted) = leftover else {
            return;
        };
        if noted.place == Some(stuck.id) {
            let _ = waiting.lock().unwrap().recv();
        }
        sender.send(noted.place).unwrap();
    });

    let first = cleared.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(first, Some(fine.id));
    drop(answer);
    finish(clearing);
}
