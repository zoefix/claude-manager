use super::*;

/// With a disk in its folder.
fn worker(instances: &Path) -> Worker {
    let worker = Worker::create(instances).unwrap();
    worker.dir().create_private_dirs().unwrap();
    fs::write(worker.dir().disk(), b"temporary").unwrap();
    worker
}

#[tokio::test]
async fn a_worker_takes_its_own_folder_along_and_nothing_beside_it() {
    let instances = tempfile::tempdir().unwrap();
    let sentinel = instances.path().join("sentinel");
    fs::write(&sentinel, b"preserve").unwrap();

    let mut removed = worker(instances.path());
    removed.remove().await.unwrap();
    removed.remove().await.unwrap();
    assert!(!removed.dir().root().exists());

    let dropped = worker(instances.path());
    let folder = dropped.dir().root().to_owned();
    drop(dropped);
    assert!(!folder.exists());
    assert_eq!(fs::read(sentinel).unwrap(), b"preserve");
}

/// Windows moves no folder with an open file in it.
#[cfg(unix)]
#[tokio::test]
async fn a_folder_put_in_the_place_of_a_workers_is_left_alone() {
    let instances = tempfile::tempdir().unwrap();
    let mut worker = worker(instances.path());
    let path = worker.dir().root().to_owned();
    let original = instances.path().join("original");
    fs::rename(&path, &original).unwrap();
    fs::create_dir(&path).unwrap();
    fs::write(path.join("sentinel"), b"preserve").unwrap();

    assert!(worker.remove().await.is_err());
    assert_eq!(fs::read(path.join("sentinel")).unwrap(), b"preserve");
    assert!(original.is_dir());
}

#[cfg(windows)]
#[tokio::test]
async fn a_file_that_windows_still_holds_is_waited_for() {
    use std::os::windows::fs::OpenOptionsExt;

    let instances = tempfile::tempdir().unwrap();
    let mut worker = worker(instances.path());
    let handle = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(worker.dir().disk())
        .unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        drop(handle);
    });
    worker.remove().await.unwrap();
    release.join().unwrap();
    assert!(!worker.dir().root().exists());
}
