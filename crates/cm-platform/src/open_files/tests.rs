#![allow(unsafe_code)]

use std::fs::File;

use super::*;

#[test]
fn reads_this_macs_open_files_against_its_limit() {
    let count = open_file_count().unwrap();
    assert!(count.limit >= 1024, "{count:?}");
    // This test's own process holds a few.
    assert!(count.open > 0 && count.open <= count.limit, "{count:?}");
}

#[test]
fn counts_the_files_a_program_holds() {
    let folder = tempfile::tempdir().unwrap();
    let held: Vec<File> = (0..200)
        .map(|index| File::create(folder.path().join(index.to_string())).unwrap())
        .collect();
    let me = std::process::id();
    let holders = open_file_holders(usize::MAX).unwrap();
    let mine = holders
        .iter()
        .find(|holder| holder.pid == me)
        .expect("this process is among the user's programs");
    // Other tests in this process open and close files of their own meanwhile.
    assert!(mine.open >= 200, "{mine:?}");
    let program = std::env::current_exe().unwrap();
    let program = program.file_name().unwrap().to_string_lossy();
    assert!(
        program.starts_with(&mine.name),
        "{} is not {program}",
        mine.name
    );
    drop(held);
}

#[test]
fn lists_only_this_users_programs_the_most_first() {
    // SAFETY: geteuid takes no arguments and cannot fail.
    let user = unsafe { libc::geteuid() };
    let top = open_file_holders(5).unwrap();
    assert!(!top.is_empty() && top.len() <= 5, "{top:?}");
    assert!(
        top.windows(2).all(|pair| pair[0].open >= pair[1].open),
        "{top:?}"
    );
    for holder in &top {
        assert!(
            !holder.name.is_empty() && !holder.name.contains('/'),
            "{holder:?}"
        );
        let raw = libc::pid_t::try_from(holder.pid).unwrap();
        if let Ok(Some(info)) = crate::process::bsd_info(raw) {
            assert_eq!(info.pbi_uid, user, "{holder:?}");
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn names_stop_at_the_end_and_hide_control_characters() {
    let raw: Vec<libc::c_char> = b"co\ndex\0junk"
        .iter()
        .map(|byte| *byte as libc::c_char)
        .collect();
    assert_eq!(name(&raw), "co?dex");
    assert_eq!(name(&[0; 4]), "");
}
