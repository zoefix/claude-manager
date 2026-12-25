//! When a sub-session may start without a card. `person_asked` is only the model's word, and a
//! conversation's own messages may come from the daemon (a sub-session's report, whose words a
//! sub-session wrote) or from elsewhere (a schedule, another session), so the daemon keeps its
//! own count: each message the person sent in a conversation lets one start of that message's
//! turn go without a card. Any other message lets none, and a turn's end takes back what was not
//! used. A switch of open sub-sessions' model goes only in such a turn too, and uses nothing up.
//! Conversations are named by their host.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use cm_chat_proto::REPORT_HEAD;
use tokio::time::Instant;

/// How long after a delivery of the daemon's the next message heard is taken for it, whatever
/// its words.
const RELAY: Duration = Duration::from_secs(30);
/// Deliveries not heard back that are remembered for one conversation.
const MAX_RELAYS: usize = 16;
/// Enough of a message to know it again by.
const KNOWN_CHARS: usize = 120;

/// A message the daemon handed a conversation, which has yet to say it back.
#[derive(Debug)]
struct Relay {
    at: Instant,
    /// How it begins: a conversation that is still starting may say it back much later.
    words: String,
}

#[derive(Debug, Default)]
pub(super) struct Consent {
    /// Conversations whose current turn the person started, and that have not used it yet.
    granted: HashSet<String>,
    /// Those whose current turn the person started, used or not.
    persons: HashSet<String>,
    relays: HashMap<String, VecDeque<Relay>>,
}

/// How a message begins, white space as single spaces: Claude Code may give that back otherwise.
fn first_words(text: &str) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    words.chars().take(KNOWN_CHARS).collect()
}

impl Consent {
    /// The daemon is about to hand the conversation `text`, which is not the person's.
    pub(super) fn expect_relayed(&mut self, host: &str, text: &str, now: Instant) {
        let relays = self.relays.entry(host.to_owned()).or_default();
        if relays.len() >= MAX_RELAYS {
            relays.pop_front();
        }
        relays.push_back(Relay {
            at: now,
            words: first_words(text),
        });
    }

    /// Whether a message that reached the conversation is one the daemon handed it: by its
    /// words, however late, or the first one shortly after.
    fn is_relayed(&mut self, host: &str, text: &str, now: Instant) -> bool {
        let Some(relays) = self.relays.get_mut(host) else {
            return false;
        };
        let heard = first_words(text);
        let is_it = |relay: &Relay| !relay.words.is_empty() && heard.starts_with(&relay.words);
        let is_recent = |relay: &Relay| now.saturating_duration_since(relay.at) < RELAY;
        let found = relays.iter().position(is_it);
        let found = found.or_else(|| relays.iter().position(is_recent));
        found.and_then(|at| relays.remove(at)).is_some()
    }

    /// That message did not go in after all.
    pub(super) fn drop_relayed(&mut self, host: &str) {
        if let Some(relays) = self.relays.get_mut(host) {
            relays.pop_back();
        }
    }

    /// A message reached the conversation: the person's unless it was nobody's (`is_automatic`,
    /// as Claude Code said where it came from) or the daemon typed it in on another's behalf.
    /// Whether it is the person's.
    pub(super) fn note_prompt(
        &mut self,
        host: &str,
        text: &str,
        is_automatic: bool,
        now: Instant,
    ) -> bool {
        let mut is_person = !is_automatic;
        if is_person && self.is_relayed(host, text, now) {
            is_person = false;
        }
        // The daemon's own words read the same however they came back.
        if text.trim_start().starts_with(REPORT_HEAD) {
            is_person = false;
        }
        if is_person {
            self.granted.insert(host.to_owned());
            self.persons.insert(host.to_owned());
        } else {
            self.note_turn_end(host);
        }
        is_person
    }

    /// The turn ended: what the person's message allowed goes with it.
    pub(super) fn note_turn_end(&mut self, host: &str) {
        self.granted.remove(host);
        self.persons.remove(host);
    }

    /// Whether the person's own message began the turn that runs. Only looks: a start of the
    /// same turn may still go without a card.
    pub(super) fn is_persons(&self, host: &str) -> bool {
        self.persons.contains(host)
    }

    /// Takes the one start without a card the person's message allows; false when there is none.
    pub(super) fn take(&mut self, host: &str) -> bool {
        self.granted.remove(host)
    }

    pub(super) fn forget(&mut self, host: &str) {
        self.note_turn_end(host);
        self.relays.remove(host);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "h1";

    #[test]
    fn goes_once_for_each_message_the_person_sent_and_no_more() {
        let mut consent = Consent::default();
        let now = Instant::now();
        assert!(!consent.take(HOST));
        consent.note_prompt(HOST, "split this up", false, now);
        assert!(consent.take(HOST));
        assert!(!consent.take(HOST), "one start for one message");
        consent.note_prompt(HOST, "and this", false, now);
        assert!(consent.take(HOST));
    }

    #[test]
    fn is_taken_back_when_the_turn_ends_unused() {
        let mut consent = Consent::default();
        consent.note_prompt(HOST, "go", false, Instant::now());
        consent.note_turn_end(HOST);
        assert!(!consent.take(HOST));
    }

    #[test]
    fn never_comes_from_a_message_the_daemon_passed_on_or_from_elsewhere() {
        let mut consent = Consent::default();
        let now = Instant::now();
        consent.note_prompt(HOST, "go", false, now);
        consent.expect_relayed(HOST, "a parent's message", now);
        consent.note_prompt(HOST, "a parent's message", false, now);
        assert!(
            !consent.take(HOST),
            "the relayed message took back what was left"
        );
        consent.note_prompt(HOST, "a schedule", true, now);
        assert!(!consent.take(HOST));
        consent.note_prompt(
            HOST,
            &format!("{REPORT_HEAD}\n\n\"A\" (id x) …"),
            false,
            now,
        );
        assert!(!consent.take(HOST), "a report is never the person's");
    }

    #[test]
    fn comes_from_the_person_again_once_a_delivery_that_did_not_go_in_is_let_go() {
        let mut consent = Consent::default();
        let now = Instant::now();
        consent.expect_relayed(HOST, "a parent's message", now);
        consent.drop_relayed(HOST);
        consent.note_prompt(HOST, "go", false, now);
        assert!(consent.take(HOST));
    }

    #[test]
    fn forgets_a_delivery_that_never_came_back() {
        let mut consent = Consent::default();
        let now = Instant::now();
        consent.expect_relayed(HOST, "a parent's message", now);
        consent.note_prompt(HOST, "go", false, now + RELAY + Duration::from_secs(1));
        assert!(consent.take(HOST));
    }

    /// The brief of a sub-session waits until its Claude Code is up, however long that takes.
    #[test]
    fn knows_a_delivery_again_by_its_words_however_late_it_comes() {
        let brief = format!("Docs\n\nTidy  up the docs.\n\n{}", "word ".repeat(100));
        let mut consent = Consent::default();
        let now = Instant::now();
        let late = now + RELAY * 10;
        consent.expect_relayed(HOST, &brief, now);
        consent.note_prompt(HOST, "go", false, late);
        assert!(consent.is_persons(HOST), "that was the person's own");
        // With the white space Claude Code gives back, and what the person added below it.
        let heard = format!("{} And this.", brief.replace("\n\n", "\n"));
        consent.note_prompt(HOST, &heard, false, late);
        assert!(!consent.is_persons(HOST));
        assert!(!consent.take(HOST));
        // Heard once: the same words again are the person's.
        consent.note_prompt(HOST, &brief, false, late);
        assert!(consent.is_persons(HOST));
    }

    #[test]
    fn a_turn_is_the_persons_to_its_end_whatever_it_was_used_for() {
        let mut consent = Consent::default();
        let now = Instant::now();
        assert!(!consent.is_persons(HOST));
        consent.note_prompt(HOST, "start one and switch them all", false, now);
        assert!(consent.is_persons(HOST));
        assert!(consent.take(HOST), "looking used nothing up");
        assert!(consent.is_persons(HOST), "and neither does a start");
        assert!(!consent.is_persons("h2"));
        consent.note_turn_end(HOST);
        assert!(!consent.is_persons(HOST));
        // Another's message into the person's turn makes it that one's.
        consent.note_prompt(HOST, "go", false, now);
        consent.note_prompt(HOST, "a schedule", true, now);
        assert!(!consent.is_persons(HOST));
        consent.note_prompt(HOST, "go", false, now);
        consent.forget(HOST);
        assert!(!consent.is_persons(HOST));
    }

    #[test]
    fn is_the_conversations_own() {
        let mut consent = Consent::default();
        consent.note_prompt(HOST, "go", false, Instant::now());
        assert!(!consent.take("h2"));
        assert!(consent.take(HOST));
    }
}
