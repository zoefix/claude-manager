//! The screen watcher on the recorded terminal tapes: what it says over the mock CLI's whole
//! session and over the real CLI's, that cutting the output anywhere changes nothing, and that
//! across every recorded resize nothing it says differs from what the app reads off xterm at the
//! same moment.

use std::time::Duration;

use cm_chat_proto::PermissionModeId;
use cm_chat_screen::{
    confirm_dialog, fast_mode, image_marker, menu_prompt, mode_footer, model_dialog, ultracode,
};
use proptest::prelude::*;

use super::support::{Cutter, Event, Played, Tape, Whole, every_fact, play, xterm_tail};
use crate::conversation::{Observation, UltracodeOutcome};

const CLI_TAPES: [&str; 2] = ["cli-fullscreen-120x40-100x36", "cli-inline-120x40-100x36"];

fn mode_named(name: &str) -> PermissionModeId {
    match name {
        "default" => PermissionModeId::Default,
        "acceptEdits" => PermissionModeId::AcceptEdits,
        "plan" => PermissionModeId::Plan,
        "auto" => PermissionModeId::Auto,
        "bypass" => PermissionModeId::Bypass,
        other => panic!("no mode {other:?}"),
    }
}

/// No fact is said twice in a row with the same value, except outcomes drawn again.
fn assert_said_once_per_change(said: &[Observation]) {
    for kind in 0..4 {
        let values: Vec<&Observation> = said
            .iter()
            .filter(|observation| {
                let index = match observation {
                    Observation::Mode(_) => 0,
                    Observation::Dialog(_) => 1,
                    Observation::ModelDialog(_) => 2,
                    Observation::ImageMarkers(_) => 3,
                    _ => 4,
                };
                index == kind
            })
            .collect();
        assert!(
            values.windows(2).all(|pair| pair[0] != pair[1]),
            "{values:?}"
        );
    }
}

/// Everything said over `tape`, whose checkpoints' mode and images must hold.
fn said_meeting_the_checkpoints(tape: &Tape, played: &Played) -> Vec<Observation> {
    let expects = tape.events.iter().filter_map(|event| match event {
        Event::Checkpoint { expect, .. } => Some(expect),
        _ => None,
    });
    let mut mode = None;
    let mut images = 0;
    let mut said = Vec::new();
    for ((label, now), expect) in played.said.iter().zip(expects) {
        for observation in now {
            match observation {
                Observation::Mode(seen) => mode = *seen,
                Observation::ImageMarkers(count) => images = *count,
                _ => {}
            }
        }
        said.extend(now.iter().cloned());
        let at = format!("{} at {label}", tape.name);
        if let Some(expected) = &expect.mode {
            assert_eq!(mode, Some(mode_named(expected)), "{at}");
        }
        if let Some(count) = expect.images_at_least {
            assert!(images as usize >= count, "{at}");
        }
    }
    said
}

#[test]
fn says_what_the_mock_clis_session_shows_once_per_change() {
    let tape = Tape::read("session-80x24");
    let played = play(&tape, every_fact(), &mut Whole);
    let said = said_meeting_the_checkpoints(&tape, &played);
    assert_said_once_per_change(&said);
    let models: Vec<Vec<String>> = said
        .iter()
        .filter_map(|observation| match observation {
            Observation::ModelDialog(choices) => {
                Some(choices.iter().map(|choice| choice.label.clone()).collect())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        models,
        [["Opus 5.5", "Sonnet 5.5", "Fable 5.2", "Haiku 5.5"]]
    );
    let outcomes: Vec<&Observation> = said
        .iter()
        .filter(|observation| {
            matches!(
                observation,
                Observation::Ultracode(_) | Observation::Fast(_)
            )
        })
        .collect();
    let refusal = "Ultracode needs dynamic workflows enabled in /config.".to_owned();
    assert_eq!(
        outcomes,
        [
            &Observation::Ultracode(UltracodeOutcome::On),
            &Observation::Ultracode(UltracodeOutcome::Off),
            &Observation::Ultracode(UltracodeOutcome::Refused(refusal)),
            &Observation::Fast(true),
            &Observation::Fast(false),
        ]
    );
    assert_eq!(
        said.iter()
            .filter(|observation| matches!(observation, Observation::Dialog(_)))
            .collect::<Vec<_>>(),
        [&Observation::Dialog(None)],
        "the session shows no confirmation"
    );
}

/// Claude Code 2.1.337 itself, in its full screen and inline: after a resize it takes a pasted
/// picture and changes mode.
#[test]
fn reads_the_real_cli_after_a_resize() {
    for name in CLI_TAPES {
        let tape = Tape::read(name);
        let played = play(&tape, every_fact(), &mut Whole);
        assert_said_once_per_change(&said_meeting_the_checkpoints(&tape, &played));
    }
}

/// Pieces of 1 to `largest` bytes, a millisecond or two apart, at most 40 ms for one output: the
/// pauses at checkpoints are the only ones longer than `QUIET`.
struct Random {
    sizes: Vec<usize>,
    gaps: Vec<u64>,
    at: usize,
}

impl Cutter for Random {
    fn pieces(&mut self, bytes: &[u8]) -> Vec<(Duration, Vec<u8>)> {
        let mut pieces = Vec::new();
        let mut spent = 0;
        let mut start = 0;
        while start < bytes.len() {
            let size = self.sizes[self.at % self.sizes.len()];
            let gap = if spent < 40 {
                self.gaps[self.at % self.gaps.len()]
            } else {
                0
            };
            self.at += 1;
            spent += gap;
            let end = (start + size).min(bytes.len());
            pieces.push((Duration::from_millis(gap), bytes[start..end].to_vec()));
            start = end;
        }
        pieces
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    #[test]
    fn says_the_same_however_the_output_is_cut_and_whenever_it_is_polled(
        sizes in prop::collection::vec(1usize..64, 1..32),
        gaps in prop::collection::vec(0u64..3, 1..8),
        tape in prop::sample::select(vec![
            "session-80x24",
            "resize-80x24-120x40-80x24-60x20",
            "ink-redraw-80x24",
            CLI_TAPES[0],
            CLI_TAPES[1],
        ]),
    ) {
        let tape = Tape::read(tape);
        let whole = play(&tape, every_fact(), &mut Whole).said;
        let cut = play(&tape, every_fact(), &mut Random { sizes, gaps, at: 0 }).said;
        prop_assert_eq!(whole, cut);
    }
}

/// Whether `observation` says what the app concludes from xterm's `rows` there.
fn agrees_with_the_app(observation: &Observation, rows: &[String]) -> bool {
    let tail = |count| xterm_tail(rows, count);
    match observation {
        Observation::Mode(mode) => {
            let app = mode_footer::parse_mode(&tail(mode_footer::TAIL_ROWS));
            format!("{mode:?}").to_lowercase() == format!("{app:?}").to_lowercase()
        }
        Observation::Dialog(dialog) => {
            let app = confirm_dialog::dialog_at_bottom(&tail(confirm_dialog::TAIL_ROWS));
            dialog.as_ref().map(|dialog| dialog.title.clone())
                == app.map(|rows| rows.first().cloned().unwrap_or_default())
        }
        Observation::ModelDialog(choices) => {
            let app = model_dialog::parse_model_dialog(&tail(model_dialog::TAIL_ROWS));
            choices
                .iter()
                .map(|choice| &choice.id)
                .eq(app.iter().map(|choice| &choice.value))
        }
        Observation::ImageMarkers(count) => {
            *count as usize <= image_marker::attached_images(&tail(image_marker::TAIL_ROWS))
        }
        Observation::Fast(is_on) => {
            fast_mode::fast_words(&tail(fast_mode::TAIL_ROWS)).last() == Some(is_on)
        }
        Observation::FastRefused(sentence) => fast_mode::fast_refusals(&tail(fast_mode::TAIL_ROWS))
            .last()
            .is_some_and(|refusal| {
                fast_mode::first_sentence(refusal).unwrap_or_else(|| refusal.clone()) == *sentence
            }),
        Observation::Ultracode(outcome) => {
            let app = ultracode::parse_ultracode_outcome(&tail(ultracode::TAIL_ROWS));
            match (outcome, app) {
                (UltracodeOutcome::On, Some(ultracode::UltracodeOutcome::On))
                | (UltracodeOutcome::Off, Some(ultracode::UltracodeOutcome::Off)) => true,
                (
                    UltracodeOutcome::Refused(sentence),
                    Some(ultracode::UltracodeOutcome::Refused { sentence: app }),
                ) => *sentence == app,
                _ => false,
            }
        }
        // The app reads no menu: what the same parser reads off xterm.
        Observation::Menu(prompt) => {
            let app = menu_prompt::menu_at_bottom(&tail(menu_prompt::TAIL_ROWS));
            prompt.as_ref().map(|prompt| &prompt.title) == app.as_ref().map(|menu| &menu.title)
        }
    }
}

#[test]
fn never_says_what_the_app_would_not_read_there_across_every_recorded_resize() {
    let mut said = 0;
    let mut after_resize = 0;
    for name in [
        "resize-80x24-120x40-80x24-60x20",
        "resize-120x40-80x24",
        "resize-200x50-200x30-120x50-200x50",
        "redraw-120x40-80x24",
        "resize-history-120x30-60x30",
        "ink-redraw-80x24",
        CLI_TAPES[0],
        CLI_TAPES[1],
    ] {
        let tape = Tape::read(name);
        let oracle = tape.oracle();
        let played = play(&tape, every_fact(), &mut Whole);
        let mut is_resized = false;
        let checkpoints = tape.events.iter().filter_map(|event| match event {
            Event::Checkpoint { expect, .. } => Some(expect.before_redraw),
            _ => None,
        });
        for (((label, now), rows), is_before_redraw) in
            played.said.iter().zip(&oracle).zip(checkpoints)
        {
            is_resized |= is_before_redraw;
            for observation in now {
                assert!(
                    agrees_with_the_app(observation, rows),
                    "{name} at {label:?}: said {observation:?}"
                );
                said += 1;
                after_resize += usize::from(is_resized);
            }
            if is_before_redraw {
                assert!(
                    now.is_empty(),
                    "{name} at {label:?}: said {now:?} before the redraw"
                );
            }
        }
    }
    assert!(after_resize >= 40, "{after_resize} of {said}");
}
