//! What the model asked in passing, as cards. They wait through whatever it does meanwhile, also
//! past the end of its turn, and nothing stands still for them. An answer goes to the model at its
//! next step, or begins a turn, and counts from the moment it is given.

use cm_chat_proto::{CardAnswer, CardState, ChatCommandResult, ViewerKind, ViewerRef};
use serde_json::Value;

use super::CodexConversation;
use super::link::or_now;
use crate::codex::in_passing::{Asked, Changed, Standing, is_reply};
use crate::codex::wire::{millis, text};
use crate::conversation::{CommandOutcome, CommandRefused};

impl CodexConversation {
    /// `item` of the turn that runs is over.
    pub(super) fn note_question(&mut self, turn: &str, item: &Value) {
        if let Some(asked) = Asked::of(item, turn) {
            let written = self.unread_entries().filter(|entry| entry.is_person);
            let asked = asked.after(written.map(|entry| entry.key.clone()));
            let changed = self.questions.ask(asked);
            self.show_questions(changed);
        }
    }

    /// `item` begins in the turn that runs: a message of the person's answers what was asked, or
    /// goes past it.
    pub(super) fn note_answer(&mut self, item: &Value) {
        if text(item, "type") == Some("userMessage") {
            let at = or_now(millis(item, "startedAtMs"), self.now);
            let keys = self.keys_in(item);
            let changed = self.questions.hear(item, at, keys.as_deref());
            self.show_questions(changed);
        }
    }

    /// The keys of what the person wrote that went as the message `item`; none for one that was
    /// not sent from here.
    fn keys_in(&self, item: &Value) -> Option<Vec<String>> {
        let key = text(item, "clientId").filter(|key| !key.is_empty())?;
        let steered = self.steered.iter().map(|steered| &steered.sent);
        let mut sent = self.going.iter().chain(steered);
        let entries = if let Some(sent) = sent.find(|sent| sent.key() == key) {
            sent.entries.as_slice()
        } else {
            // It went, and nobody heard so: it waits still.
            let mut waiting = self.queue.entries().iter();
            std::slice::from_ref(waiting.find(|entry| entry.key == key)?)
        };
        let own = entries.iter().filter(|entry| entry.is_person);
        Some(own.map(|entry| entry.key.clone()).collect())
    }

    /// The history was read: `asked` is what was asked in it.
    pub(super) fn follow_questions(&mut self, asked: Vec<Asked>) {
        let changed = self.questions.read_again(asked);
        self.show_questions(changed);
        self.note_unread_answers();
    }

    /// An answer that has yet to get through is one all the same.
    pub(super) fn note_unread_answers(&mut self) {
        let unread = self.unread_entries().map(|entry| &entry.text);
        let answers: Vec<String> = unread.filter(|words| is_reply(words)).cloned().collect();
        for words in answers {
            let changed = self.questions.answer(&words, self.now);
            self.show_questions(changed);
        }
    }

    /// The message `words` goes nowhere: what it answered is asked again.
    pub(super) fn take_back_answer(&mut self, words: &str) {
        let changed = self.questions.take_back(words);
        self.show_questions(changed);
    }

    /// The conversation ends here: nobody hears an answer any more.
    pub(super) fn leave_questions(&mut self) {
        let changed = self.questions.pass();
        self.show_questions(changed);
    }

    /// The person answers what `row` asks, or puts its card away.
    pub(super) fn answer_question(
        &mut self,
        key: &str,
        viewer: &ViewerRef,
        kind: ViewerKind,
        row: &str,
        answer: CardAnswer,
    ) -> CommandOutcome {
        let CardAnswer::Question {
            answers,
            is_skipped,
        } = &answer
        else {
            return Err(CommandRefused::AnswerMismatch);
        };
        let standing = if *is_skipped {
            Standing::Passed
        } else {
            let words = self.questions.reply_to(row, answers);
            let words = words.ok_or(CommandRefused::AnswerMismatch)?;
            self.send_words(key, &words)?;
            Standing::Answered(Box::new(CardState::Answered {
                answer,
                by: kind,
                at: self.now,
                viewer: Some(viewer.clone()),
                label: None,
            }))
        };
        let changed = self.questions.settle(row, standing);
        self.show_questions(changed);
        Ok(ChatCommandResult::Done)
    }

    fn show_questions(&mut self, mut changed: Changed) {
        changed.extend(self.questions.let_go());
        for (row, body) in changed {
            self.change_item(&row, |entry| entry.item.body = body);
        }
    }
}
