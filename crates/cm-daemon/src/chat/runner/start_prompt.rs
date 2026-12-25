//! What holds Claude Code in its terminal before it begins at all, where nobody may be looking:
//! in a folder it was never in it first asks whether to trust it. Until its plugin says `hello`
//! the runner looks at the screen, and for as long as the question shows the conversation needs
//! the person there. The runner only reads: what to answer is theirs, and what they sent goes in
//! by itself once Claude Code went on.
//!
//! - The person's own new conversation says so, and a sub-session that a conversation with
//!   another agent started (`is_told`). One taken up again, a fork, and a sub-session Claude
//!   started of its own kind leave it to whoever looks at the terminal, as they always did.
//! - Those, and a team's 駕駛員 (`lead_start.rs`, which answers what it knows itself), may stop
//!   at something no one here can read. One that has not begun after a while (`patience`), its
//!   screen standing still, says that it stays in its terminal, without a title for what it asks.
//! - A team's member says nothing: its task does, once it did not get going.
//! - A plugin's conversation ends at the question instead (`plugin_start.rs`).

use std::time::Duration;

use cm_chat::conversation::{Input, Observation};
use cm_chat_proto::{TerminalOption, TerminalPrompt};
use cm_chat_screen::trust_prompt::{self, TrustPrompt};
use tokio::time::Instant;

use super::Runner;
use super::config::{LaunchStart, OwnServer, RunnerConfig};

/// How often the screen is looked at while `claude` gets going.
const LOOK_EVERY: Duration = Duration::from_millis(150);
/// The same once the person is asked: they may take their time.
const LOOK_ASKED: Duration = Duration::from_secs(1);
/// How long something unknown may be on its screen before that is said to hold it there.
const STAYS: Duration = Duration::from_secs(30);
/// The same of one that makes a worktree first: a large repository takes minutes.
const STAYS_MAKING: Duration = Duration::from_secs(5 * 60);
/// How long the screen has not changed by then: one that still draws is at work.
const STILL: Duration = Duration::from_secs(3);

/// What the terminal of a `claude` that has not begun shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Shown {
    /// It cannot be read, as just after it took another size.
    Unreadable,
    /// Nothing yet, or what the runner answers itself.
    Nothing,
    /// The question whether to trust the folder.
    Question(TerminalPrompt),
    /// Something else.
    Other,
}

impl Shown {
    /// What the `tail` of the screen shows, where it can be read.
    pub(super) fn of(tail: Option<&str>) -> Self {
        let Some(tail) = tail else {
            return Self::Unreadable;
        };
        match trust_question(tail) {
            Some(asked) => Self::Question(told(&asked)),
            None if tail.contains(char::is_alphanumeric) => Self::Other,
            None => Self::Nothing,
        }
    }
}

/// The question whether to trust the folder, once its options are there too: a row like it alone
/// may be half of it, or out of an earlier turn.
fn trust_question(tail: &str) -> Option<TrustPrompt> {
    trust_prompt::trust_prompt(tail).filter(|asked| !asked.options.is_empty())
}

/// The question as viewers show what the terminal waits for.
fn told(asked: &TrustPrompt) -> TerminalPrompt {
    let options = asked.options.iter().zip(1..).enumerate();
    TerminalPrompt {
        title: asked.question().to_owned(),
        options: options
            .map(|(at, (text, number))| TerminalOption {
                number,
                text: text.clone(),
                is_selected: asked.cursor == Some(at),
            })
            .collect(),
    }
}

/// What nobody here can read.
fn unread() -> TerminalPrompt {
    TerminalPrompt {
        title: String::new(),
        options: Vec::new(),
    }
}

/// How a `claude` that has not begun is looked at.
#[derive(Debug, Default)]
pub(crate) struct StartPrompt {
    next_look: Option<Instant>,
    /// Since when something unknown has been on its screen.
    unknown_since: Option<Instant>,
    /// How long that may be before the person is told.
    patience: Duration,
}

impl StartPrompt {
    /// What the person is told it waits for, now that it shows `shown`; `before` is what they
    /// were told last, and `is_still` whether the screen has stood still for a while.
    fn next(
        &mut self,
        shown: Shown,
        is_still: bool,
        before: Option<&TerminalPrompt>,
        now: Instant,
    ) -> Option<TerminalPrompt> {
        let asked = match shown {
            Shown::Unreadable => before.cloned(),
            Shown::Nothing => {
                self.unknown_since = None;
                None
            }
            Shown::Question(asked) => {
                self.unknown_since = None;
                Some(asked)
            }
            Shown::Other => {
                let since = *self.unknown_since.get_or_insert(now);
                let stays = is_still && now.saturating_duration_since(since) >= self.patience;
                let is_told = before == Some(&unread());
                (stays || is_told).then(unread)
            }
        };
        let wait = asked.as_ref().map_or(LOOK_EVERY, |_| LOOK_ASKED);
        self.next_look = Some(now + wait);
        asked
    }
}

/// Whether the person is told where one started so waits for them before it begins.
fn is_told(config: &RunnerConfig) -> bool {
    if let Some(owned) = &config.owned {
        return matches!(owned.server, OwnServer::Lead(_));
    }
    let is_new = matches!(config.start, LaunchStart::New { .. });
    let is_persons = config.launch.plugin.is_none() && !config.is_sub_session;
    config.tells_trust || (is_new && is_persons)
}

/// How long something unknown may be on the screen of one started so.
fn patience(config: &RunnerConfig) -> Duration {
    if let Some(owned) = &config.owned {
        // It has longer where its Linux is busy, and so may stand still for longer.
        return owned.ready_within / 3;
    }
    let worktree = config.launch.worktree.as_ref();
    let is_made = config.made_worktree.is_some();
    if worktree.is_some_and(|worktree| !worktree.is_existing && !is_made) {
        STAYS_MAKING
    } else {
        STAYS
    }
}

impl Runner {
    /// `claude` started in a new terminal: its screen is looked at until `hello`, where anything
    /// is made of it.
    pub(super) fn start_prompt_opened(&mut self) {
        let is_looked_at = self.config.launch.plugin.is_some() || is_told(&self.config);
        self.start_prompt = StartPrompt {
            next_look: is_looked_at.then(|| Instant::now() + LOOK_EVERY),
            unknown_since: None,
            patience: patience(&self.config),
        };
    }

    /// When one that has not begun is looked at next: never once its plugin said `hello`, its
    /// terminal ended or the conversation did. A 駕駛員's has its own time (`lead_start.rs`).
    pub(super) fn start_prompt_due(&self) -> Option<Instant> {
        let is_running = self.terminal.as_ref().is_some_and(|link| !link.is_over);
        let is_beginning = !self.is_hello && is_running && !self.conversation.is_ended();
        self.start_prompt
            .next_look
            .filter(|_| is_beginning && self.lead_start.is_none())
    }

    /// Looks at the screen of one that has not begun.
    pub(super) async fn look_at_start_prompt(&mut self) {
        let tail = self
            .screen
            .read_tail(trust_prompt::TAIL_ROWS, trust_prompt::is_fresh_enough);
        let terminal = self.tap.borrow().terminal;
        let shown = if terminal.is_some_and(|role| role.awaits_records) {
            // Not started yet.
            Shown::Nothing
        } else {
            Shown::of(tail.as_deref())
        };
        if self.config.launch.plugin.is_none() {
            self.tell_start_prompt(shown).await;
        } else if matches!(shown, Shown::Question(_)) {
            self.start_prompt.next_look = None;
            self.end_untrusted().await;
        } else {
            self.start_prompt.next_look = Some(Instant::now() + LOOK_EVERY);
        }
    }

    /// The conversation needs the person in its terminal for as long as `shown` holds it there.
    pub(super) async fn tell_start_prompt(&mut self, shown: Shown) {
        if !is_told(&self.config) {
            return;
        }
        let now = Instant::now();
        let last_output = self.screen.last_output().map(Instant::from_std);
        let is_still = last_output.is_none_or(|at| now.saturating_duration_since(at) >= STILL);
        let before = self.conversation.trust_asked();
        let asked = self.start_prompt.next(shown, is_still, before, now);
        if before == asked.as_ref() {
            return;
        }
        if let (None, Some(asked)) = (before, &asked) {
            tracing::info!(host = %self.host.id, is_known = !asked.title.is_empty(), "Claude Code has not begun: it waits for the person in its terminal");
        }
        self.feed(Input::Screen(Observation::Trust(asked))).await;
        self.after_input();
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::super::config::{LaunchChoice, OwnedLaunch, WorktreeLaunch};
    use super::*;
    use crate::chat::plugin_tier::PluginLaunch;

    const SESSION: &str = "33333333-2222-4333-8444-555555555555";
    const ASKED: &str = " Trust this folder?\n\n /work/app\n\n ❯ No, exit\n   Yes, I trust this \
                         folder\n\n enter to confirm · esc to cancel";
    const OTHER: &str = " Something nobody here has seen\n\n ❯ Go on\n   Stop";

    fn new() -> LaunchStart {
        LaunchStart::New {
            session: SESSION.to_owned(),
        }
    }

    fn config(start: LaunchStart) -> RunnerConfig {
        RunnerConfig::new(start, LaunchChoice::default())
    }

    #[test]
    fn the_persons_own_new_one_says_so_and_what_others_run_does_not() {
        assert!(is_told(&config(new())));
        let session = SESSION.to_owned();
        assert!(!is_told(&config(LaunchStart::Resume {
            session: session.clone()
        })));
        assert!(!is_told(&config(LaunchStart::Fork { session })));

        let mut claudes = config(new());
        claudes.is_sub_session = true;
        assert!(!is_told(&claudes), "a sub-session Claude started");
        claudes.tells_trust = true;
        assert!(is_told(&claudes), "one that another agent started");

        let mut plugins = config(new());
        plugins.launch.plugin = Some(PluginLaunch::new(cm_proto::PluginActor {
            id: "p-tidy".to_owned(),
            slug: "tidy".to_owned(),
            name: "Tidy".to_owned(),
        }));
        assert!(!is_told(&plugins));
    }

    #[test]
    fn a_lead_says_so_and_a_member_does_not() {
        let crews = |server: OwnServer, seconds| {
            let mut crews = config(new());
            crews.owned = Some(OwnedLaunch {
                server,
                env: Vec::new(),
                person: Default::default(),
                instructions: String::new(),
                ready_within: Duration::from_secs(seconds),
                fallback_mode: None,
            });
            crews
        };
        let lead = OwnServer::Lead("builtin:crew/lead/otest1/k0123456789ab".to_owned());
        assert!(is_told(&crews(lead.clone(), 90)));
        assert_eq!(patience(&crews(lead.clone(), 90)), STAYS);
        assert_eq!(patience(&crews(lead, 300)), Duration::from_secs(100));
        let member = OwnServer::Member("builtin:task/ttest1/k0123456789ab".to_owned());
        assert!(!is_told(&crews(member, 90)));
    }

    #[test]
    fn the_question_counts_once_its_options_are_there() {
        let Shown::Question(asked) = Shown::of(Some(ASKED)) else {
            panic!("the question");
        };
        assert_eq!(asked.title, "Trust this folder?");
        let options: Vec<_> = asked
            .options
            .iter()
            .map(|option| (option.number, option.text.as_str(), option.is_selected))
            .collect();
        assert_eq!(
            options,
            [
                (1, "No, exit", true),
                (2, "Yes, I trust this folder", false)
            ]
        );
        assert_eq!(Shown::of(Some(" Trust this folder?\n")), Shown::Other);
        assert_eq!(Shown::of(Some("\n ──────\n │    │\n")), Shown::Nothing);
        assert_eq!(Shown::of(None), Shown::Unreadable);
    }

    #[test]
    fn one_that_makes_a_worktree_is_given_minutes() {
        let mut making = config(new());
        assert_eq!(patience(&making), STAYS);
        making.launch.worktree = Some(WorktreeLaunch::default());
        assert_eq!(patience(&making), STAYS_MAKING);
        making.made_worktree = Some("/work/app/.claude/worktrees/tidy".to_owned());
        assert_eq!(patience(&making), STAYS, "it is there already");
    }

    #[test]
    fn the_question_stays_while_the_screen_cannot_be_read() {
        let mut start = StartPrompt::default();
        let now = Instant::now();
        let asked = start.next(Shown::of(Some(ASKED)), false, None, now);
        assert!(asked.is_some());
        assert_eq!(start.next_look, Some(now + LOOK_ASKED));
        let again = start.next(Shown::Unreadable, false, asked.as_ref(), now);
        assert_eq!(again, asked);
        assert_eq!(start.next(Shown::Unreadable, false, None, now), None);
        let went_on = Shown::of(Some("> Fix the login page"));
        assert_eq!(start.next(went_on, false, asked.as_ref(), now), None);
        assert_eq!(start.next_look, Some(now + LOOK_EVERY));
    }

    /// The person is told that it stays in its terminal, though not at what.
    #[test]
    fn what_nobody_can_read_is_told_once_it_has_stood_there_for_a_while() {
        let mut start = StartPrompt {
            patience: STAYS,
            ..StartPrompt::default()
        };
        let begun = Instant::now();
        let other = || Shown::of(Some(OTHER));
        assert_eq!(start.next(Shown::Nothing, true, None, begun), None);
        let drawn = begun + STAYS;
        assert_eq!(start.next(other(), true, None, drawn), None, "only now");
        let nearly = drawn + STAYS - LOOK_EVERY;
        assert_eq!(start.next(other(), true, None, nearly), None);
        let later = drawn + STAYS;
        assert_eq!(start.next(other(), false, None, later), None, "at work");
        assert_eq!(start.next(other(), true, None, later), Some(unread()));

        // Still so while the person moves in it, and over once it asks something known or goes.
        let told = Some(unread());
        assert_eq!(start.next(other(), false, told.as_ref(), later), told);
        assert_eq!(
            start.next(Shown::Unreadable, true, told.as_ref(), later),
            told
        );
        let known = start.next(Shown::of(Some(ASKED)), true, told.as_ref(), later);
        assert!(known.is_some_and(|asked| !asked.title.is_empty()));
        assert_eq!(start.next(other(), true, None, later), None, "from anew");
        assert_eq!(start.next(Shown::Nothing, true, told.as_ref(), later), None);
    }
}
