//! Every conversation of every recording of the official server, played to the engine: the screen
//! is the one written down in `fixtures/codex/pictures`, it is what the history gives when it is
//! read back, and nothing is left in the middle of a turn that ended.
//!
//! `UPDATE_CODEX_PICTURES=1` writes the pictures anew; a person then looks at what changed.

mod codex_support;

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use codex_support::{
    Harness, Part, Player, Records, Sample, assert_history_is_what_was_seen, folder, names,
    otherwise, parts_of, why_it_fails,
};
use pretty_assertions::{Comparison, StrComparison, assert_eq};
use serde_json::Value;

/// One test for each recording.
macro_rules! recordings {
    ($($name:ident),+ $(,)?) => {
        const RECORDINGS: &[&str] = &[$(stringify!($name)),+];

        mod the_screen_is_the_one_written_down {
            $(
                #[test]
                fn $name() {
                    super::replay(stringify!($name));
                }
            )+
        }

        mod the_history_reads_back_as_it_was_seen {
            $(
                #[test]
                fn $name() {
                    super::read_back(stringify!($name));
                }
            )+
        }
    };
}

recordings!(
    ask,
    ask_async,
    ask_async_reply,
    ask_secret,
    bad_config,
    bypass,
    closing,
    codemode,
    compact_review,
    daemon,
    deleting,
    ending,
    engine_foreign_turn,
    engine_fork,
    engine_forms,
    engine_more,
    engine_race,
    engine_race_lost,
    engine_resume,
    engine_stop_subagent,
    errors,
    hooks,
    image_sizes,
    images,
    item_ids,
    mcp,
    memory,
    moving,
    permissions,
    plan,
    plan_words,
    plan_yes,
    project,
    reconnect,
    refused,
    relay_asks,
    relay_close,
    relay_copied,
    relay_engine,
    relay_fork_kept,
    relay_killed,
    relay_large,
    relay_reconnect,
    relay_say,
    relay_stop,
    relay_two,
    revert,
    running,
    skills,
    slash,
    slash_more,
    stop_rule,
    stopping,
    subagents,
    subagents_past,
    system_config,
    telling,
    thread_env,
    tiers,
);

#[test]
fn every_recording_is_played() {
    assert_eq!(names(), RECORDINGS);
}

/// What the history is compared with is the server's own: wherever a client asked for it, it is
/// what was put together from the messages before. What it has otherwise is written down with the
/// pictures: the clients that heard the rest were gone, the record was just being moved or
/// written, a turn was stopped before it told what it began with, a review was not told as the two
/// turns it was, the server had been killed, or only the first 64 KiB of an output were kept.
#[test]
fn the_history_put_together_is_the_one_the_server_gives() {
    let known = written("told_otherwise").unwrap_or_default();
    let (mut count, mut lines, mut news) = (0, String::new(), Vec::new());
    for &name in RECORDINGS {
        let sample = Sample::read(name);
        let mut records = Records::default();
        let mut number = 0;
        for (at, line) in sample.lines.iter().enumerate() {
            if let Some((mut told, mut heard)) = records.compared(&sample, at) {
                number += 1;
                told.iter_mut()
                    .chain(&mut heard)
                    .for_each(drop_what_nobody_reads);
                let words: String = otherwise(&told, &heard)
                    .iter()
                    .map(|words| format!("{name}, history {number}: {words}\n"))
                    .collect();
                if !known.contains(&words) {
                    let whole = Comparison::new(&told, &heard);
                    news.push(format!("{name}, line {}\n{whole}", line.number));
                }
                lines.push_str(&words);
            }
            records.play(&sample, at);
        }
        count += number;
    }
    assert!(count > 40, "only {count} histories");
    if let Some(difference) = difference("told_otherwise", &lines) {
        panic!("{}\n\n{difference}", news.join("\n\n"));
    }
}

fn drop_what_nobody_reads(turn: &mut Value) {
    if let Some(turn) = turn.as_object_mut() {
        turn.remove("metadata");
        turn.remove("rootTurnId");
    }
}

/// The daemon's conversation outlives its connections: it goes on over each that takes it up.
#[test]
fn one_conversation_goes_on_over_connection_after_connection() {
    let sample = Sample::read("reconnect");
    let parts = parts_of(&sample);
    let mut player = Player::new(&sample, &parts[0]);
    let mut count = 0;
    for part in parts[1..]
        .iter()
        .filter(|part| part.thread == parts[0].thread)
    {
        player.play_to(part.request - 1);
        player.go_on_as(part);
        count += 1;
    }
    player.play();
    assert!(count > 3, "only {count} connections");
    assert!(player.is_open);
    assert_history_is_what_was_seen(&player, "reconnect");
}

/// The recordings' client ended what a stop is to end, a subagent's commands as well as those of
/// the conversation itself, and left the rest running.
#[test]
fn a_stop_ends_the_commands_it_is_meant_to_end() {
    for name in ["stop_rule", "engine_stop_subagent"] {
        let sample = Sample::read(name);
        let mut count = 0;
        for part in parts_of(&sample) {
            let mut player = Player::new(&sample, &part);
            player.play();
            let own = part.own.iter().map(|at| &sample.lines[*at]);
            let ends = own.filter(|line| {
                !line.is_servers && line.method() == Some("thread/backgroundTerminals/terminate")
            });
            let meant = ends.filter_map(|line| line.params()["processId"].as_str());
            let meant: BTreeSet<String> = meant.map(str::to_owned).collect();
            assert_eq!(player.ended, meant, "{name}.{}", part.number);
            count += meant.len();
        }
        assert!(count > 5, "{name}: only {count} commands");
    }
}

#[test]
fn what_the_server_tells_everybody_changes_no_conversation() {
    let mut harness = Harness::started();
    let before = harness.items();
    for line in &Sample::read("daemon").lines {
        if line.is_note() {
            harness.feed(line.message.clone());
        }
    }
    harness.advance(10_000);
    assert_eq!(harness.items(), before);
    assert_eq!(harness.take_sent(), Vec::<Value>::new());
}

fn replay(name: &str) {
    play_each_part(name, |sample, part, whole_name| {
        let mut player = Player::new(sample, part);
        player.play();
        let picture = player.harness.picture();
        let difference = difference(whole_name, &picture);
        if part.thread.is_some() {
            assert!(player.is_open, "never opened");
            let is_unfinished = player.is_left_in_a_turn();
            assert_eq!(player.is_busy(), is_unfinished, "busy:\n{picture}");
        } else {
            let conversation = &player.harness.conversation;
            assert!(conversation.is_ended(), "not refused:\n{picture}");
            assert!(conversation.refusal().is_some(), "no reason:\n{picture}");
        }
        difference
    });
}

fn read_back(name: &str) {
    play_each_part(name, |sample, part, whole_name| {
        if part.thread.is_some() {
            let mut player = Player::new(sample, part);
            player.play();
            assert_history_is_what_was_seen(&player, whole_name);
        }
        None
    });
}

/// Looks at every part, and only then says what is wrong with any of them.
fn play_each_part(name: &str, look: impl Fn(&Sample, &Part, &str) -> Option<String>) {
    let sample = Sample::read(name);
    let mut wrong = Vec::new();
    for part in parts_of(&sample) {
        let whole_name = format!("{name}.{}", part.number);
        match why_it_fails(|| look(&sample, &part, &whole_name)) {
            Ok(difference) => wrong.extend(difference),
            Err(why) => wrong.push(format!("{whole_name}: {why}")),
        }
    }
    let count = wrong.len();
    assert!(wrong.is_empty(), "{count} wrong\n\n{}", wrong.join("\n\n"));
}

/// How the picture differs from the one written down; writes it down where that is asked.
fn difference(name: &str, picture: &str) -> Option<String> {
    if std::env::var_os("UPDATE_CODEX_PICTURES").is_some() {
        fs::create_dir_all(folder().join("pictures")).expect("a folder for the pictures");
        fs::write(path_of(name), picture).expect("the picture written");
        return None;
    }
    let Some(written) = written(name) else {
        return Some(format!(
            "{name} has no picture yet: UPDATE_CODEX_PICTURES=1 writes one"
        ));
    };
    (written != picture).then(|| format!("{name}\n{}", StrComparison::new(&written, picture)))
}

fn written(name: &str) -> Option<String> {
    let text = fs::read_to_string(path_of(name)).ok()?;
    Some(text.replace("\r\n", "\n"))
}

fn path_of(name: &str) -> PathBuf {
    folder().join("pictures").join(format!("{name}.txt"))
}
