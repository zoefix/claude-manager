use uuid::Uuid;

use super::*;

struct Fixture {
    _scratch: tempfile::TempDir,
    root: PathBuf,
    instances: PathBuf,
    dir: InstanceDir,
    base: PathBuf,
    target: File,
}

impl Fixture {
    fn new() -> Self {
        Self::with_disk_in(|_| None)
    }

    fn with_disk_in(place: impl FnOnce(&Path) -> Option<crate::DiskLocation>) -> Self {
        let scratch = tempfile::tempdir().unwrap();
        let private = scratch.path().join("private");
        cm_platform::create_private_dir(&private).unwrap();
        let root = private.canonicalize().unwrap();
        let instances = root.join("instances");
        let dir = InstanceDir::new(&instances, Uuid::new_v4()).at(place(&root));
        dir.create_private_dirs().unwrap();
        std::fs::write(dir.creating_marker(), dir.creating_marker_text()).unwrap();
        let base = root.join("base.raw");
        disk::create_sparse_disk(&base, 4 << 20).unwrap();
        let target = disk::create_sparse_disk(&dir.disk(), 4 << 20).unwrap();
        Self {
            _scratch: scratch,
            root,
            instances,
            dir,
            base,
            target,
        }
    }

    fn inputs(&self) -> Inputs {
        Inputs {
            base_image: self.base.clone(),
            dir: self.dir.clone(),
            user: GuestUser::from_host("fixture", 1000, 1000, Path::new("/home/fixture")).unwrap(),
            bridge: None,
        }
    }
}

fn assert_sparse(file: &File) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        assert!(file.metadata().unwrap().blocks() * 512 <= 1 << 20);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        assert_ne!(file.metadata().unwrap().file_attributes() & 0x200, 0);
    }
}

#[tokio::test]
async fn prepares_sparse_1tib_and_the_resource_maximum_without_allocating_them() {
    let fixture = Fixture::new();
    for size in [1024 << 30, u64::from(cm_model::Resources::DISK_GIB.1) << 30] {
        fixture.target.set_len(size).unwrap();
        assert_sparse(&fixture.target);
        let mut plan = prepare(fixture.inputs()).unwrap();
        assert_eq!(plan.target.size, size);
        plan.target.verify(&fixture.dir).unwrap();
        plan.base.verify().unwrap();
        plan.worker.remove().await.unwrap();
        assert_eq!(std::fs::read_dir(&fixture.instances).unwrap().count(), 1);
        assert_sparse(&fixture.target);
    }
}

#[tokio::test]
async fn a_disk_in_a_location_is_prepared_there_by_a_worker_in_the_data_folder() {
    let fixture = Fixture::with_disk_in(|root| Some(crate::testing::disk_location(root)));
    let mut plan = prepare(fixture.inputs()).unwrap();
    let shared: Vec<_> = plan
        .spec
        .shares
        .0
        .values()
        .map(|share| cm_platform::without_verbatim_prefix(&share.host_path))
        .collect();
    assert_eq!(shared, [fixture.dir.vm()]);
    let worker = &plan.spec;
    for own in [&worker.root_disk, &worker.seed_disk, &worker.state_dir] {
        assert!(own.starts_with(&fixture.instances), "{}", own.display());
    }
    plan.target.verify(&fixture.dir).unwrap();
    plan.worker.remove().await.unwrap();
    assert_eq!(std::fs::read_dir(&fixture.instances).unwrap().count(), 1);
    let location = fixture.root.join("Claude Manager Linux");
    assert_eq!(std::fs::read_dir(location).unwrap().count(), 2);
}

#[test]
fn refuses_zero_unaligned_and_larger_than_the_resource_maximum() {
    let fixture = Fixture::new();
    let maximum = u64::from(cm_model::Resources::DISK_GIB.1) << 30;
    for size in [0, (4 << 20) - 512, (1024 << 30) + 1, maximum + 512] {
        fixture.target.set_len(size).unwrap();
        assert_sparse(&fixture.target);
        let error = prepare(fixture.inputs()).err().unwrap();
        assert!(matches!(error, InstanceError::GuestCommand { .. }));
        assert!(error.to_string().ends_with("invalid new disk size"));
        assert_eq!(std::fs::read_dir(&fixture.instances).unwrap().count(), 1);
    }
}

#[cfg(unix)]
#[test]
fn python_accepts_and_refuses_real_sparse_files_at_the_model_resource_boundary() {
    use std::process::Command;

    let fixture = Fixture::new();
    let maximum = u64::from(cm_model::Resources::DISK_GIB.1) << 30;
    let mut cases = Vec::new();
    for (index, (size, accepted)) in [(1024 << 30, true), (maximum, true), (maximum + 512, false)]
        .into_iter()
        .enumerate()
    {
        let path = fixture.root.join(format!("python-{index}.raw"));
        let file = disk::create_sparse_disk(&path, size).unwrap();
        assert_sparse(&file);
        cases.push((path, accepted));
    }
    let program = r#"
import importlib.util, json, sys
from pathlib import Path
script = Path(sys.argv[1])
sys.path.insert(0, str(script.parent))
spec = importlib.util.spec_from_file_location("disk_identity", script)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
for path, accepted in json.loads(sys.argv[2]):
    with open(path, "rb") as disk:
        try:
            module.new_disk_info(disk.fileno())
        except module.Refused as error:
            assert not accepted and str(error) == "invalid_new_disk", str(error)
        else:
            assert accepted, "Python accepted a disk above the model resource maximum"
"#;
    let mut command = Command::new("python3");
    command
        .arg("-B")
        .arg("-c")
        .arg(program)
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/cm-disk-identity.py"))
        .arg(serde_json::to_string(&cases).unwrap());
    let output = cm_platform::std_child_output(&mut command).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
