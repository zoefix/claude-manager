use super::*;

#[test]
fn reports_the_installed_memory() {
    assert!(physical_memory_bytes().unwrap() >= 1 << 30);
}

#[test]
fn available_memory_is_part_of_the_installed() {
    let available = available_memory_bytes().unwrap();
    assert!(available > 0);
    assert!(available <= physical_memory_bytes().unwrap());
}

#[test]
fn footprint_grows_with_memory_this_process_writes() {
    let before = process_footprint(std::process::id()).unwrap().unwrap();
    let size = 256 << 20;
    let mut block = vec![0u8; size];
    for page in block.chunks_mut(4096) {
        page[0] = 1;
    }
    let after = process_footprint(std::process::id()).unwrap().unwrap();
    std::hint::black_box(&block);
    assert!(after >= before + (size as u64) / 2, "{before} -> {after}");
}

#[test]
fn a_process_that_is_gone_has_no_footprint() {
    let mut child =
        crate::spawn_std_child(&mut std::process::Command::new("/usr/bin/true")).unwrap();
    let pid = child.id();
    child.wait().unwrap();
    assert_eq!(process_footprint(pid).unwrap(), None);
}

#[test]
fn refuses_pids_that_name_no_single_process() {
    for pid in [0, u32::MAX] {
        assert_eq!(
            process_footprint(pid).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
}
