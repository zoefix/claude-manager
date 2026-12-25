//! The installer as Linux runs it, against a download server on this computer. Whatever happens
//! on the way, what counts is what it leaves behind.
#![allow(clippy::unwrap_used)]

mod guest;
mod package;
mod server;

pub(super) use self::guest::MV;

use std::fs;
use std::net::{Ipv4Addr, TcpListener};
use std::ops::Range;

use self::guest::{Guest, Run, wait_until};
use self::package::{PACKAGE, UNPACKED_BYTES, place};
use self::server::Manners;

/// How much is asked for at once.
const PIECE: usize = 4_000_000;
const OLD: &str = "0.179.0";
const NOTHING: [&str; 0] = [];

/// The parts of the package asked for since the server had `earlier` requests, by their place.
fn asked_since(guest: &Guest, earlier: usize) -> Vec<Range<usize>> {
    let requests = guest.server.requests().split_off(earlier);
    let mut ranges: Vec<_> = requests
        .into_iter()
        .map(|request| request.range)
        .filter(|range| !range.is_empty())
        .collect();
    ranges.sort_by_key(|range| range.start);
    ranges
}

/// What the `bytes` lines say, one after another.
fn progress(run: &Run) -> Vec<usize> {
    let all = format!(" {}", PACKAGE.bytes.len());
    run.stdout
        .lines()
        .filter_map(|line| line.strip_prefix("bytes "))
        .map(|line| line.strip_suffix(&all).unwrap().parse().unwrap())
        .collect()
}

fn size_of(guest: &Guest, piece: &str) -> usize {
    fs::metadata(guest.received(piece)).map_or(0, |file| usize::try_from(file.len()).unwrap())
}

#[test]
fn the_package_comes_in_pieces_and_the_release_is_put_in_place() {
    let guest = Guest::new();
    let run = guest.install();
    assert_eq!(run.code, Some(0), "{run:?}");
    guest.assert_installed(&[]);

    let all = PACKAGE.bytes.len();
    assert_eq!(
        asked_since(&guest, 0),
        [0..PIECE, PIECE..2 * PIECE, 2 * PIECE..all]
    );
    let progress = progress(&run);
    assert_eq!(progress.first(), Some(&0));
    assert!(progress.is_sorted(), "{progress:?}");
    assert_eq!(progress.last(), Some(&all));
    let others: Vec<_> = run.stdout.lines().skip(progress.len()).collect();
    assert_eq!(others, ["unpacking", "installed 0.180.0"]);
}

#[test]
fn linux_with_zstd_takes_the_package_made_for_it() {
    let guest = Guest::with_zstd();
    let run = guest.install();
    assert_eq!(run.code, Some(0), "{run:?}");
    guest.assert_installed(&[]);
    for request in guest.server.requests() {
        assert!(request.path.ends_with(".tar.zst"), "{request:?}");
    }
}

#[test]
fn a_connection_that_breaks_off_costs_nothing_that_was_received() {
    let guest = Guest::new();
    guest.server.behaves(Manners {
        cuts: 5,
        ..Manners::default()
    });
    let mut run = guest.install();
    if run.code != Some(0) {
        assert!(run.is_worth_another(), "{run:?}");
        assert_eq!(guest.unpacked(), NOTHING);
        run = guest.install();
    }
    assert_eq!(run.code, Some(0), "{run:?}");
    guest.assert_installed(&[]);

    let requests = guest.server.requests();
    let sent: usize = requests.iter().map(|request| request.sent).sum();
    let all = PACKAGE.bytes.len();
    assert!(sent <= all + all / 100, "{sent} of {all}");
}

#[test]
fn after_a_power_cut_only_what_is_missing_is_fetched() {
    let guest = Guest::new();
    guest.server.behaves(Manners {
        holds_from: Some(PIECE),
        ..Manners::default()
    });
    let running = guest.start();
    let has_come = wait_until(|| {
        size_of(&guest, "piece-0000") == PIECE
            && size_of(&guest, "piece-0001.part") > 0
            && size_of(&guest, "piece-0002.part") > 0
    });
    assert!(has_come, "{:?}", guest.files());
    running.cut_off();
    assert_eq!(guest.unpacked(), NOTHING);
    let halves = [
        size_of(&guest, "piece-0001.part"),
        size_of(&guest, "piece-0002.part"),
    ];

    guest.server.behaves(Manners::default());
    let earlier = guest.server.requests().len();
    let run = guest.install();
    assert_eq!(run.code, Some(0), "{run:?}");
    guest.assert_installed(&[]);
    let all = PACKAGE.bytes.len();
    assert_eq!(
        asked_since(&guest, earlier),
        [PIECE + halves[0]..2 * PIECE, 2 * PIECE + halves[1]..all]
    );
    assert_eq!(progress(&run)[0], PIECE + halves[0] + halves[1]);
}

#[test]
fn a_piece_that_only_lacks_its_new_name_is_not_fetched_again() {
    let guest = Guest::new();
    let second = &PACKAGE.bytes[PIECE..2 * PIECE];
    place(&guest.received("piece-0001.part"), second);
    let run = guest.install();
    assert_eq!(run.code, Some(0), "{run:?}");
    guest.assert_installed(&[]);
    let all = PACKAGE.bytes.len();
    assert_eq!(asked_since(&guest, 0), [0..PIECE, 2 * PIECE..all]);
}

#[test]
fn what_a_power_cut_left_half_unpacked_is_not_in_the_release() {
    let guest = Guest::new();
    place(&guest.codex(".unpack/bin/codex"), b"half of it");
    place(&guest.codex(".unpack/bin/left-over"), b"");
    let run = guest.install();
    assert_eq!(run.code, Some(0), "{run:?}");
    guest.assert_installed(&[]);
}

#[test]
fn a_package_that_is_not_the_expected_one_is_deleted_and_never_unpacked() {
    let guest = Guest::new();
    guest.server.behaves(Manners {
        is_damaged: true,
        ..Manners::default()
    });
    let run = guest.install();
    assert!(run.is_worth_another(), "{run:?}");
    assert!(!run.stdout.contains("unpacking"), "{run:?}");
    assert_eq!(guest.files(), NOTHING);

    guest.server.behaves(Manners::default());
    let run = guest.install();
    assert_eq!(run.code, Some(0), "{run:?}");
    guest.assert_installed(&[]);
}

#[test]
fn the_old_release_is_in_use_until_the_new_one_is_in_place() {
    let guest = Guest::new();
    guest.had(OLD);
    let before = guest.files();
    guest.server.behaves(Manners {
        is_damaged: true,
        ..Manners::default()
    });
    let run = guest.install();
    assert!(run.is_worth_another(), "{run:?}");
    assert_eq!(guest.files(), before);
    assert_eq!(guest.current().as_deref(), Some(OLD));

    guest.server.behaves(Manners::default());
    let run = guest.install();
    assert_eq!(run.code, Some(0), "{run:?}");
    guest.assert_installed(&[OLD]);
    assert!(guest.codex(OLD).join("bin/codex").is_file());
}

/// Nobody waits for the new one then, and `codex-renew` changes to it.
#[test]
fn an_earlier_release_that_will_do_stays_in_use() {
    let guest = Guest::new().works_with(OLD);
    guest.had(OLD);
    for _ in 0..2 {
        let run = guest.install();
        assert_eq!(run.code, Some(0), "{run:?}");
        assert_eq!(run.stdout.lines().next_back(), Some("installed 0.180.0"));
        guest.assert_installed_beside(OLD);
    }
    // Each piece was asked for once: the second time nothing was.
    assert_eq!(asked_since(&guest, 0).len(), 3);

    // One that is not whole will not do.
    fs::remove_file(guest.codex(OLD).join("bin/codex")).unwrap();
    let run = guest.install();
    assert_eq!(run.code, Some(0), "{run:?}");
    guest.assert_installed(&[OLD]);
}

#[test]
fn a_release_that_is_in_place_is_not_fetched_again() {
    let guest = Guest::new();
    assert_eq!(guest.install().code, Some(0));
    let earlier = guest.server.requests().len();

    let run = guest.install();
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(run.stdout.lines().next_back(), Some("installed 0.180.0"));
    guest.assert_installed(&[]);

    // The computer went off before `current` was changed.
    guest.had(OLD);
    let run = guest.install();
    assert_eq!(run.code, Some(0), "{run:?}");
    guest.assert_installed(&[OLD]);
    assert_eq!(guest.server.requests().len(), earlier);
}

#[test]
fn without_room_for_all_of_it_nothing_is_fetched() {
    let guest = Guest::new();
    // Enough for the package and enough for what is in it, but not for both.
    guest.leaves_free(UNPACKED_BYTES / 1024 + 1);
    let run = guest.install();
    assert_eq!(run.code, Some(20), "{run:?}");
    let megabytes = (UNPACKED_BYTES + PACKAGE.bytes.len() as u64) / 1_000_000;
    let mut numbers = run.reason().split(' ').filter_map(|word| word.parse().ok());
    let needed: Option<u64> = numbers.next();
    assert!(needed >= Some(megabytes), "{run:?}");
    assert!(guest.server.requests().is_empty());
    assert_eq!(guest.files(), NOTHING);
}

#[test]
fn what_somebody_mounted_where_it_goes_is_left_alone() {
    for name in ["", ".unpack"] {
        let guest = Guest::new();
        guest.has_mounted(name);
        let before = guest.files();
        assert_eq!(before.len(), 1);
        let run = guest.install();
        assert_eq!(run.code, Some(22), "{run:?}");
        assert!(run.reason().contains("is mounted at /"), "{run:?}");
        assert!(guest.server.requests().is_empty());
        assert_eq!(guest.files(), before);
    }
}

#[test]
fn a_server_that_sends_something_else_is_not_asked_for_long() {
    for (ignores_ranges, is_a_page) in [(true, false), (false, true)] {
        let guest = Guest::new();
        guest.server.behaves(Manners {
            ignores_ranges,
            is_a_page,
            ..Manners::default()
        });
        let run = guest.install();
        assert!(run.is_worth_another(), "{run:?}");
        assert!(run.reason().starts_with("the server sends "), "{run:?}");
        // Once for each piece, and where that is kept.
        assert!(guest.server.requests().len() <= 6);
        assert_eq!(guest.unpacked(), NOTHING);

        guest.server.behaves(Manners::default());
        let run = guest.install();
        assert_eq!(run.code, Some(0), "{run:?}");
        guest.assert_installed(&[]);
    }
}

#[test]
fn with_nobody_at_the_address_it_ends_and_says_why() {
    let guest = Guest::new();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let downloads = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let run = guest.start_from(&downloads).finish();
    assert!(run.is_worth_another(), "{run:?}");
    assert!(run.reason().contains("connect"), "{run:?}");
    assert_eq!(guest.unpacked(), NOTHING);
}

#[test]
fn a_machine_there_is_no_package_for_is_told_so() {
    let guest = Guest::new();
    guest.poses_as("riscv64");
    let run = guest.install();
    assert_eq!(run.code, Some(21), "{run:?}");
    assert!(run.reason().contains("riscv64"), "{run:?}");
    assert!(guest.server.requests().is_empty());
    assert_eq!(guest.files(), NOTHING);
}
