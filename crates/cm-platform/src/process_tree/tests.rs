use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command};
use std::time::Duration;

use super::*;
use crate::{ProcessIdentity, spawn_std_child};

fn shell(script: &str) -> Child {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", script]).process_group(0);
    spawn_std_child(&mut command).unwrap()
}

fn wait_for<T>(mut check: impl FnMut() -> Option<T>) -> T {
    for _ in 0..500 {
        if let Some(found) = check() {
            return found;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out");
}

/// A process of the tree that left the leader's group.
fn away(tree: &mut ProcessTree, leader: u32) -> Option<ProcessMark> {
    tree.follow();
    tree.marks().iter().copied().find(|mark| {
        ProcessIdentity::of(mark.pid)
            .ok()
            .flatten()
            .is_some_and(|found| {
                found.process_group != leader && found.executable.ends_with(Path::new("perl"))
            })
    })
}

#[test]
fn follows_into_other_sessions_and_kills_even_after_the_parent_ended() {
    let mut root = shell(
        "(/usr/bin/perl -MPOSIX -e 'POSIX::setsid(); sleep 30' >/dev/null 2>&1 & sleep 0.5) ; \
         sleep 30",
    );
    let mut tree = ProcessTree::of(root.id());
    assert_eq!(tree.leader(), ProcessMark::of(root.id()));
    let gone_on = wait_for(|| away(&mut tree, root.id()));
    // Its parent, the subshell, ends; it stays known.
    std::thread::sleep(Duration::from_millis(700));
    tree.follow();
    assert!(tree.marks().contains(&gone_on));

    tree.kill();
    root.wait().unwrap();
    wait_for(|| (!gone_on.is_running()).then_some(()));
}

#[test]
fn lets_a_service_go_once_launchd_took_it_over_but_not_what_was_put_in_the_background() {
    // As `tmux new -d` starts its server: in a session of its own, its parent gone after.
    let mut root = shell(
        "/usr/bin/perl -MPOSIX -e 'if (fork) { sleep 1; exit } POSIX::setsid(); sleep 30' \
         >/dev/null 2>&1 & sleep 30 & sleep 30",
    );
    let mut tree = ProcessTree::of(root.id()).letting_services_go();
    let service = wait_for(|| away(&mut tree, root.id()));
    assert!(!service.is_service(), "not while its parent runs");
    let background = wait_for(|| {
        tree.follow();
        tree.marks().iter().copied().find(|mark| {
            ProcessIdentity::of(mark.pid)
                .ok()
                .flatten()
                .is_some_and(|found| {
                    found.process_group == root.id()
                        && found.executable.ends_with(Path::new("sleep"))
                })
        })
    });

    wait_for(|| service.is_service().then_some(()));
    tree.follow();
    assert!(!tree.marks().contains(&service), "let go");
    assert!(tree.marks().contains(&background));
    tree.kill();
    root.wait().unwrap();
    wait_for(|| (!background.is_running()).then_some(()));
    assert!(service.is_running(), "a service runs on");
    assert!(
        ProcessTree::noted(None, [service])
            .letting_services_go()
            .marks()
            .is_empty()
    );

    ProcessTree::noted(None, [service]).kill();
    wait_for(|| (!service.is_running()).then_some(()));
}

#[test]
fn follows_a_group_whose_leader_ended() {
    let mut root = shell("sleep 30 & sleep 0.3");
    let leader = wait_for(|| ProcessMark::of(root.id()));
    root.wait().unwrap();
    let mut tree = ProcessTree::noted(Some(leader), []);
    assert!(!tree.follow(), "not without its leader");
    assert!(tree.follow_in_group());
    let left = tree.marks().to_vec();
    assert_eq!(left.len(), 1, "{left:?}");

    tree.kill();
    wait_for(|| (!left[0].is_running()).then_some(()));
}

#[test]
fn a_group_is_gone_once_its_last_member_ended_though_nobody_waited_for_it() {
    let mut leader = shell("exec sleep 30");
    let group = leader.id();
    assert!(group_exists(group));
    leader.kill().unwrap();
    wait_for(|| (!group_exists(group)).then_some(()));
    leader.wait().unwrap();
}

#[test]
fn what_was_noted_is_only_signalled_while_it_is_the_same_process() {
    let mut sleeper = shell("sleep 30");
    let mark = ProcessMark::of(sleeper.id()).unwrap();
    let other = ProcessMark {
        start_us: mark.start_us - 1,
        ..mark
    };
    let mut tree = ProcessTree::noted(Some(other), [other]);
    assert!(tree.marks().is_empty());
    tree.kill();
    std::thread::sleep(Duration::from_millis(200));
    assert!(sleeper.try_wait().unwrap().is_none(), "left alone");

    ProcessTree::noted(Some(mark), [mark]).kill();
    sleeper.wait().unwrap();
}
