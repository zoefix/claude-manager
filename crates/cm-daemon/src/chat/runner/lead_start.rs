//! How a team's 駕駛員 conversation (`config.lead`) gets going without a person at its terminal
//! (owner decision of 2026-11-27):
//!
//! - Claude Code's folder trust prompt is answered "Yes, I trust this folder" by the daemon: the
//!   team's members already run `claude -p` in the same folder, which never asks, and a lead
//!   switch nobody watches must not stall on it. The prompt refuses keys for a moment after it
//!   opens, so it is answered only once it has shown for [`SETTLE`] on a screen quiet for
//!   [`QUIET`]: arrow keys onto Yes, then Enter once the cursor is seen there, then the prompt
//!   must go. At most [`MAX_TRIES`] times, each logged. One whose Yes would trust the home folder
//!   as well is the person's to answer: the lead is stuck there.
//! - Its question whether to turn on Code Mode is the person's, and nobody is there: the runner
//!   says so at once, and whoever started it decides (`crew::lead::code_mode`).
//! - A `claude` whose plugin did not say `hello` within `LeadLaunch::ready_within` of its
//!   terminal opening, or whose trust prompt could not be answered, is stuck: the runner says
//!   so in its status, and the goal waits with the reason (`crew::lead::live`). The terminal
//!   opens once its tools are ready, which has a bound of its own (`mcp::session`).
//!
//! An ordinary chat's prompt is left to the person in the terminal.

use std::time::Duration;

use cm_chat_screen::code_mode_prompt;
use cm_chat_screen::trust_prompt::{self, TrustPrompt};
use tokio::time::Instant;

use super::Runner;
use super::start_prompt::Shown;
use crate::chat::effects::typing::TrustKey;
use crate::chat::handle::ClaudeStuck;
use crate::chat_host::TapRole;
use crate::mcp::session::CREW_LIMIT;

/// How long the prompt must have shown before a key goes in.
pub(crate) const SETTLE: Duration = Duration::from_millis(600);
/// How long the screen must not have changed before a key goes in.
pub(crate) const QUIET: Duration = Duration::from_millis(200);
/// How often the screen is looked at while `claude` gets going.
const LOOK_EVERY: Duration = Duration::from_millis(150);
/// How long after the arrow keys the cursor must show on Yes.
const MOVE_WAIT: Duration = Duration::from_secs(2);
/// How long after Enter the prompt must be gone.
const ENTER_WAIT: Duration = Duration::from_secs(3);
/// A prompt whose Yes or cursor cannot be found is not one this answers, after this long.
const UNKNOWN_WAIT: Duration = Duration::from_secs(5);
pub(crate) const MAX_TRIES: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Looking for the prompt; since when it showed, if it does.
    Watching { since: Option<Instant> },
    /// The arrow keys went in then.
    Moved { at: Instant },
    /// Enter went in then.
    Entered { at: Instant },
}

#[derive(Debug)]
pub(crate) struct LeadStart {
    ready_within: Duration,
    /// When its terminal opened, for the bound; while that `is_opening`, when it began to.
    opened_at: Option<Instant>,
    is_opening: bool,
    /// When the screen is looked at next.
    next_look: Option<Instant>,
    step: Step,
    tries: u32,
    /// Since when it asks whether to turn on Code Mode.
    asks_code_mode: Option<Instant>,
    pub(crate) stuck: Option<ClaudeStuck>,
    is_linked: bool,
}

impl LeadStart {
    pub(crate) fn new(ready_within: Duration) -> Self {
        Self {
            ready_within,
            opened_at: None,
            is_opening: false,
            next_look: None,
            step: Step::Watching { since: None },
            tries: 0,
            asks_code_mode: None,
            stuck: None,
            is_linked: false,
        }
    }

    fn is_watching(&self) -> bool {
        !self.is_linked && self.stuck.is_none() && self.opened_at.is_some()
    }

    /// When to look at the screen next.
    pub(crate) fn due(&self) -> Option<Instant> {
        self.next_look.filter(|_| self.is_watching())
    }

    /// `claude` started in a new terminal: the bound starts again.
    pub(crate) fn opened(&mut self, now: Instant) {
        if !self.is_linked {
            self.opened_at = Some(now);
            self.next_look = Some(now + LOOK_EVERY);
            self.step = Step::Watching { since: None };
            self.asks_code_mode = None;
        }
    }

    /// Whether its terminal still opens: the bound starts again once it is open.
    fn opening(&mut self, is_opening: bool, now: Instant) {
        if self.is_opening && !is_opening {
            self.opened(now);
        }
        self.is_opening = is_opening;
    }

    fn is_late(&self, now: Instant) -> bool {
        let bound = match self.is_opening {
            true => CREW_LIMIT + self.ready_within,
            false => self.ready_within,
        };
        self.opened_at
            .is_some_and(|opened| now.saturating_duration_since(opened) >= bound)
    }

    /// The plugin said `hello`: it got going.
    pub(crate) fn linked(&mut self) {
        self.is_linked = true;
    }

    /// `Err` once the screen has asked about Code Mode for a moment.
    fn code_mode(&mut self, is_asked: bool, now: Instant) -> Result<(), ClaudeStuck> {
        if !is_asked {
            self.asks_code_mode = None;
            return Ok(());
        }
        let since = *self.asks_code_mode.get_or_insert(now);
        if now.saturating_duration_since(since) >= SETTLE {
            return Err(ClaudeStuck::CodeMode);
        }
        Ok(())
    }

    /// What to type now, from what the screen shows; `Err` once it is stuck.
    fn next(
        &mut self,
        prompt: Option<&TrustPrompt>,
        last_output: Option<Instant>,
        now: Instant,
    ) -> Result<Option<Vec<TrustKey>>, ClaudeStuck> {
        self.next_look = Some(now + LOOK_EVERY);
        if self.is_late(now) {
            return Err(ClaudeStuck::NotReady);
        }
        let is_quiet = last_output.is_none_or(|at| now.saturating_duration_since(at) >= QUIET);
        let Some(prompt) = prompt else {
            if matches!(self.step, Step::Entered { .. } | Step::Moved { .. }) {
                tracing::info!(
                    tries = self.tries,
                    "a 駕駛員's Claude Code trusts its folder now"
                );
            }
            self.step = Step::Watching { since: None };
            return Ok(None);
        };
        match self.step {
            Step::Watching { since } => {
                if prompt.options.is_empty() {
                    // Not drawn yet, or a row like its question out of an earlier turn.
                    self.step = Step::Watching { since: None };
                    return Ok(None);
                }
                let since = since.unwrap_or(now);
                self.step = Step::Watching { since: Some(since) };
                let shown = now.saturating_duration_since(since);
                if shown < SETTLE || !is_quiet {
                    return Ok(None);
                }
                let Some(moves) = prompt.moves_to_trust() else {
                    if shown >= UNKNOWN_WAIT {
                        tracing::warn!(options = ?prompt.options, has_cursor = prompt.cursor.is_some(), "a 駕駛員's Claude Code asks to trust its folder in a way Claude Manager cannot answer");
                        return Err(ClaudeStuck::TrustPrompt);
                    }
                    return Ok(None);
                };
                if self.tries >= MAX_TRIES {
                    tracing::warn!(
                        tries = self.tries,
                        "a 駕駛員's Claude Code still asks to trust its folder"
                    );
                    return Err(ClaudeStuck::TrustPrompt);
                }
                self.tries += 1;
                if moves.is_empty() {
                    tracing::info!(
                        try_number = self.tries,
                        "answering a 駕駛員's folder trust prompt: Enter on Yes"
                    );
                    self.step = Step::Entered { at: now };
                    return Ok(Some(vec![TrustKey::Enter]));
                }
                tracing::info!(
                    try_number = self.tries,
                    moves = moves.len(),
                    "answering a 駕駛員's folder trust prompt: moving onto Yes"
                );
                self.step = Step::Moved { at: now };
                Ok(Some(
                    moves
                        .into_iter()
                        .map(|key| {
                            if key == cm_chat_screen::input::ARROW_UP {
                                TrustKey::Up
                            } else {
                                TrustKey::Down
                            }
                        })
                        .collect(),
                ))
            }
            Step::Moved { at } => {
                if prompt.is_on_trust() && is_quiet {
                    tracing::info!(
                        try_number = self.tries,
                        "answering a 駕駛員's folder trust prompt: Enter on Yes"
                    );
                    self.step = Step::Entered { at: now };
                    return Ok(Some(vec![TrustKey::Enter]));
                }
                if now.saturating_duration_since(at) >= MOVE_WAIT {
                    tracing::info!(
                        try_number = self.tries,
                        "a 駕駛員's folder trust prompt did not move onto Yes; trying again"
                    );
                    self.step = Step::Watching { since: Some(now) };
                }
                Ok(None)
            }
            Step::Entered { at } => {
                if now.saturating_duration_since(at) >= ENTER_WAIT {
                    tracing::info!(
                        try_number = self.tries,
                        "a 駕駛員's folder trust prompt is still there after Enter; trying again"
                    );
                    self.step = Step::Watching { since: Some(now) };
                }
                Ok(None)
            }
        }
    }
}

impl Runner {
    /// When a 駕駛員's `claude` that has not got going is looked at next.
    pub(crate) fn lead_start_due(&self) -> Option<Instant> {
        self.lead_start.as_ref()?.due()
    }

    /// Looks at a 駕駛員's screen while its `claude` gets going: answers its trust prompt, or
    /// says it is stuck.
    pub(crate) async fn look_at_lead_start(&mut self) {
        let Some(start) = self.lead_start.as_mut() else {
            return;
        };
        let now = Instant::now();
        let terminal = self.tap.borrow().terminal;
        if terminal.is_some_and(|role| role.awaits_records) {
            // Not started yet: the bound begins once it is.
            start.opened(now);
            return;
        }
        start.opening(
            terminal.is_some_and(|role| role.state == TapRole::Starting),
            now,
        );
        let tail = self
            .screen
            .read_tail(trust_prompt::TAIL_ROWS, trust_prompt::is_fresh_enough);
        let prompt = tail.as_deref().and_then(trust_prompt::trust_prompt);
        let asks_code_mode = self
            .screen
            .read_tail(code_mode_prompt::TAIL_ROWS, code_mode_prompt::is_shown)
            .is_some_and(|tail| code_mode_prompt::is_shown(&tail));
        let last_output = self.screen.last_output().map(Instant::from_std);
        let next = start
            .code_mode(asks_code_mode, now)
            .and_then(|()| start.next(prompt.as_ref(), last_output, now));
        match next {
            Ok(Some(keys)) => {
                let terminal = self.terminal.as_ref().filter(|link| !link.is_over);
                for key in keys {
                    crate::chat::effects::typing::press(terminal, key);
                }
            }
            Ok(None) => {}
            Err(stuck) => {
                start.stuck = Some(stuck);
                tracing::warn!(host = %self.host.id, ?stuck, "a 駕駛員's Claude Code did not get going");
                self.refresh_status();
                return;
            }
        }
        // What it asks that is known is answered here; anything else may need the person.
        let shown = match Shown::of(tail.as_deref()) {
            Shown::Other if !asks_code_mode => Shown::Other,
            Shown::Unreadable => Shown::Unreadable,
            _ => Shown::Nothing,
        };
        self.tell_start_prompt(shown).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cm_chat_screen::trust_prompt::TrustWording;

    fn prompt(cursor: usize) -> TrustPrompt {
        TrustPrompt {
            wording: TrustWording::Current,
            options: vec!["No, exit".into(), "Yes, I trust this folder".into()],
            cursor: Some(cursor),
        }
    }

    #[test]
    fn the_question_about_code_mode_is_left_to_the_person() {
        let start = Instant::now();
        let mut lead = LeadStart::new(Duration::from_secs(90));
        lead.opened(start);
        assert_eq!(lead.code_mode(true, start), Ok(()));
        assert_eq!(lead.code_mode(false, start + SETTLE), Ok(()), "gone again");
        assert_eq!(lead.code_mode(true, start + SETTLE), Ok(()));
        assert_eq!(
            lead.code_mode(true, start + 2 * SETTLE),
            Err(ClaudeStuck::CodeMode)
        );
    }

    #[test]
    fn answers_only_once_the_prompt_settled_then_checks_each_step() {
        let start = Instant::now();
        let mut lead = LeadStart::new(Duration::from_secs(90));
        lead.opened(start);
        let at = |ms: u64| start + Duration::from_millis(ms);
        let shown = prompt(0);
        assert_eq!(lead.next(Some(&shown), None, at(0)), Ok(None));
        assert_eq!(lead.next(Some(&shown), None, at(500)), Ok(None), "too soon");
        assert_eq!(
            lead.next(Some(&shown), Some(at(550)), at(650)),
            Ok(None),
            "the screen still changes"
        );
        assert_eq!(
            lead.next(Some(&shown), Some(at(550)), at(800)),
            Ok(Some(vec![TrustKey::Down]))
        );
        assert_eq!(
            lead.next(Some(&shown), None, at(900)),
            Ok(None),
            "not on Yes yet"
        );
        assert_eq!(
            lead.next(Some(&prompt(1)), None, at(1000)),
            Ok(Some(vec![TrustKey::Enter]))
        );
        assert_eq!(lead.next(None, None, at(1300)), Ok(None), "it went");
        assert_eq!(lead.tries, 1);
    }

    #[test]
    fn tries_a_bounded_number_of_times_then_is_stuck() {
        let start = Instant::now();
        let mut lead = LeadStart::new(Duration::from_secs(90));
        lead.opened(start);
        let on_yes = prompt(1);
        let mut now = start;
        let mut enters = 0;
        let outcome = loop {
            now += Duration::from_millis(250);
            match lead.next(Some(&on_yes), None, now) {
                Ok(Some(keys)) => {
                    assert_eq!(keys, [TrustKey::Enter]);
                    enters += 1;
                }
                Ok(None) => {}
                Err(stuck) => break stuck,
            }
            assert!(now < start + Duration::from_secs(60), "it gives up");
        };
        assert_eq!(outcome, ClaudeStuck::TrustPrompt);
        assert_eq!(enters, MAX_TRIES);
    }

    /// Taken up again, a conversation may show a row like the question out of an earlier turn.
    #[test]
    fn a_row_like_the_question_without_its_options_asks_nothing() {
        let start = Instant::now();
        let mut lead = LeadStart::new(Duration::from_secs(90));
        lead.opened(start);
        let row = TrustPrompt {
            wording: TrustWording::Titled("Trust this folder?".into()),
            options: Vec::new(),
            cursor: None,
        };
        for after in [Duration::ZERO, SETTLE, UNKNOWN_WAIT, 2 * UNKNOWN_WAIT] {
            assert_eq!(lead.next(Some(&row), None, start + after), Ok(None));
        }
        // Once they are there, it has to settle like any other.
        let drawn = start + 2 * UNKNOWN_WAIT + LOOK_EVERY;
        assert_eq!(lead.next(Some(&prompt(1)), None, drawn), Ok(None));
        assert_eq!(
            lead.next(Some(&prompt(1)), None, drawn + SETTLE),
            Ok(Some(vec![TrustKey::Enter]))
        );
    }

    #[test]
    fn a_prompt_it_cannot_read_and_a_claude_that_never_gets_going_are_stuck() {
        let start = Instant::now();
        let mut lead = LeadStart::new(Duration::from_secs(90));
        lead.opened(start);
        let unknown = TrustPrompt {
            options: vec!["Trust it".into()],
            ..prompt(0)
        };
        assert_eq!(lead.next(Some(&unknown), None, start), Ok(None));
        assert_eq!(
            lead.next(Some(&unknown), None, start + UNKNOWN_WAIT),
            Err(ClaudeStuck::TrustPrompt)
        );
        // Its Yes would trust the home folder too: nothing goes in, wherever the cursor is.
        let mut wide = LeadStart::new(Duration::from_secs(90));
        wide.opened(start);
        let home = TrustPrompt {
            options: vec![
                "No, exit".into(),
                "Yes, I trust this repository and my home folder".into(),
            ],
            ..prompt(1)
        };
        assert_eq!(wide.next(Some(&home), None, start), Ok(None));
        assert_eq!(wide.next(Some(&home), None, start + SETTLE), Ok(None));
        assert_eq!(
            wide.next(Some(&home), None, start + UNKNOWN_WAIT),
            Err(ClaudeStuck::TrustPrompt)
        );
        let mut late = LeadStart::new(Duration::from_secs(90));
        late.opened(start);
        assert_eq!(
            late.next(None, None, start + Duration::from_secs(89)),
            Ok(None)
        );
        assert_eq!(
            late.next(None, None, start + Duration::from_secs(90)),
            Err(ClaudeStuck::NotReady)
        );
        let mut opening = LeadStart::new(Duration::from_secs(90));
        opening.opened(start);
        opening.opening(true, start);
        let at = |s: u64| start + Duration::from_secs(s);
        assert_eq!(opening.next(None, None, at(179)), Ok(None), "its tools");
        opening.opening(false, at(179));
        assert_eq!(opening.next(None, None, at(268)), Ok(None), "it runs");
        assert_eq!(
            opening.next(None, None, at(269)),
            Err(ClaudeStuck::NotReady)
        );
        let mut linked = LeadStart::new(Duration::from_secs(90));
        linked.opened(start);
        linked.linked();
        assert_eq!(linked.due(), None, "it got going");
    }
}
