//! What the model asks in passing: it works on without an answer. The person's comes to it as a
//! message, in the official app's own form, and whatever else they say leaves the questions as
//! they were said. That goes the same way live and read back from the history.

#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::collections::BTreeSet;

use cm_chat_proto::limits::{MAX_OTHER_CHARS, MAX_QUESTIONS, MAX_TOOL_STRING_BYTES, cut_chars};
use cm_chat_proto::{
    Card, CardAnswer, CardAsk, CardState, ItemBody, Question, QuestionAnswer, QuestionOption,
    Timestamp, ViewerKind, is_report_text,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::asking::{said_in, unbroken};
use super::rows::{Row, question_lines, row_id, told_by};
use super::wire::{is_cut, list, only_words, text};

/// What stands around the answers in the message that gives them.
const HEAD: &str = "<send_user_message_question_reply>";
const TAIL: &str = "</send_user_message_question_reply>";
/// The newest so many can still be answered.
const MAX_KEPT: usize = 50;

/// The answer to one question, as the official app writes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reply {
    question_item_id: String,
    question: String,
    answer: String,
}

/// The answers that are all of `words`; none of any other message.
fn replies_in(words: &str) -> Vec<Reply> {
    let inside = words.trim().strip_prefix(HEAD);
    let inside = inside.and_then(|rest| rest.strip_suffix(TAIL));
    let replies = inside.and_then(|inside| serde_json::from_str(inside).ok());
    let mut replies: Vec<Reply> = replies.unwrap_or_default();
    replies.retain(|reply| !reply.answer.trim().is_empty());
    replies
}

pub(super) fn is_reply(words: &str) -> bool {
    !replies_in(words).is_empty()
}

/// `words` as people read them: of an answer what was said, under its question where there are
/// several.
pub(super) fn shown(words: &str) -> Cow<'_, str> {
    match replies_in(words).as_slice() {
        [] => Cow::Borrowed(words),
        [only] => Cow::Owned(only.answer.clone()),
        several => {
            let each = several
                .iter()
                .map(|reply| format!("{}\n{}", reply.question, reply.answer));
            Cow::Owned(each.collect::<Vec<_>>().join("\n\n"))
        }
    }
}

/// How the questions of one message stand.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Standing {
    /// Their card waits.
    Open,
    /// The person went on without an answer: they are there as they were said.
    Passed,
    Answered(Box<CardState>),
}

/// What one message of the model's asks.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Asked {
    row: String,
    /// What an answer names the message by.
    item: String,
    questions: Vec<Question>,
    standing: Standing,
    /// Keys of what the person had written by then: none of it goes past the questions.
    said_before: BTreeSet<String>,
}

/// Rows that show something else now.
pub(super) type Changed = Vec<(String, ItemBody)>;

impl Asked {
    /// What `item` of `turn` asks; none where a card could not say all of the item, or take an
    /// answer to all of it.
    pub(super) fn of(item: &Value, turn: &str) -> Option<Self> {
        let entries = list(item, "questions");
        let is_asking = text(item, "type") == Some("agentMessage") && !is_cut(item);
        if !is_asking || !(1..=MAX_QUESTIONS).contains(&entries.len()) {
            return None;
        }
        let questions: Vec<Question> = entries.iter().filter_map(question_of).collect();
        let titles: BTreeSet<&str> = questions.iter().map(|one| one.text.as_str()).collect();
        let words = words_of(&questions);
        let is_whole = titles.len() == entries.len()
            && words == told_by(item).trim()
            && words.len() <= MAX_TOOL_STRING_BYTES;
        let id = text(item, "id").filter(|_| is_whole)?;
        Some(Self {
            row: row_id(id, turn),
            item: id.to_owned(),
            questions,
            standing: Standing::Open,
            said_before: BTreeSet::new(),
        })
    }

    /// Asked when what is known by these `keys` was written already, and not read yet.
    pub(super) fn after(self, keys: impl Iterator<Item = String>) -> Self {
        Self {
            said_before: keys.collect(),
            ..self
        }
    }

    fn body(&self) -> ItemBody {
        let state = match &self.standing {
            Standing::Open => CardState::Pending,
            Standing::Answered(state) => (**state).clone(),
            Standing::Passed => {
                return ItemBody::Assistant {
                    text: words_of(&self.questions),
                    text_total: None,
                    is_streaming: false,
                };
            }
        };
        ItemBody::Card(Box::new(Card {
            ask: CardAsk::Question {
                questions: self.questions.clone(),
                is_in_passing: true,
            },
            state,
            words: Vec::new(),
        }))
    }

    fn stand(&mut self, standing: Standing) -> (String, ItemBody) {
        self.standing = standing;
        (self.row.clone(), self.body())
    }

    fn is_answered(&self) -> bool {
        matches!(self.standing, Standing::Answered(_))
    }

    /// Shows what was answered among the `rows` of the past. Nobody is asked there: anything else
    /// stands as it was said.
    pub(super) fn show(&self, rows: &mut [Row]) {
        let row = rows.iter_mut().find(|row| row.id == self.row);
        if let Some(row) = row.filter(|_| self.is_answered()) {
            row.body = self.body();
        }
    }

    fn bytes(&self) -> usize {
        let options = self.questions.iter().flat_map(|question| &question.options);
        let titles = self.questions.iter().map(|question| question.text.len());
        let keys = self.said_before.iter().map(String::len);
        let words: usize = titles
            .chain(options.map(|option| option.label.len()))
            .chain(keys)
            .map(|length| length + 48)
            .sum();
        self.row.len() + self.item.len() + words + 256
    }
}

/// One the desktop can ask: it knows each option by its label.
fn question_of(entry: &Value) -> Option<Question> {
    let title = text(entry, "title").filter(|title| !title.trim().is_empty())?;
    let mut seen = BTreeSet::new();
    let options = list(entry, "options").iter().map(|option| {
        let label = option.as_str().filter(|label| !label.is_empty())?;
        let is_line = unbroken(label) == label && label.chars().count() <= MAX_OTHER_CHARS;
        (is_line && seen.insert(label)).then(|| QuestionOption {
            label: label.to_owned(),
            description: None,
        })
    });
    Some(Question {
        text: title.to_owned(),
        header: None,
        options: options.collect::<Option<_>>()?,
        is_multi: false,
        is_secret: false,
    })
}

/// `questions` as the model's message has them.
fn words_of(questions: &[Question]) -> String {
    let each = questions.iter().map(|question| {
        let options = question.options.iter().map(|option| option.label.as_str());
        question_lines(&question.text, options)
    });
    each.collect::<Vec<_>>().join("\n\n")
}

/// What was asked in passing, oldest first.
#[derive(Debug, Default)]
pub(super) struct Questions(Vec<Asked>);

impl Questions {
    pub(super) fn ask(&mut self, asked: Asked) -> Changed {
        if self.0.iter().any(|known| known.row == asked.row) {
            return Changed::new();
        }
        let row = (asked.row.clone(), asked.body());
        self.0.push(asked);
        vec![row]
    }

    /// `message` stands in the conversation: an answer, or that the person goes on without one.
    /// Of one sent from here `keys` name what in it is the person's own; none are known of any
    /// other.
    pub(super) fn hear(
        &mut self,
        message: &Value,
        at: Timestamp,
        keys: Option<&[String]>,
    ) -> Changed {
        match only_words(message) {
            Some(words) if is_reply(words) => self.answer(words, at),
            // Not theirs: the app passed it on.
            Some(words) if is_report_text(words) => Changed::new(),
            _ => self.pass_after(keys),
        }
    }

    /// `words` answer what they name. Who gave them is not known.
    pub(super) fn answer(&mut self, words: &str, at: Timestamp) -> Changed {
        let mut changed = Changed::new();
        for (place, replies) in self.answered_in(words) {
            let asked = self.0.get_mut(place);
            let Some(asked) = asked.filter(|asked| !asked.is_answered()) else {
                continue;
            };
            let answer = CardAnswer::Question {
                answers: answers_to(&asked.questions, &replies),
                is_skipped: false,
            };
            let state = CardState::Answered {
                answer,
                by: ViewerKind::Unknown,
                at,
                viewer: None,
                label: None,
            };
            changed.push(asked.stand(Standing::Answered(Box::new(state))));
        }
        changed
    }

    /// The answer in `words` does not go to the model after all.
    pub(super) fn take_back(&mut self, words: &str) -> Changed {
        let mut changed = Changed::new();
        for (place, _) in self.answered_in(words) {
            let asked = self.0.get_mut(place);
            if let Some(asked) = asked.filter(|asked| asked.is_answered()) {
                changed.push(asked.stand(Standing::Open));
            }
        }
        changed
    }

    /// Nobody waits for an answer any more.
    pub(super) fn pass(&mut self) -> Changed {
        self.pass_after(None)
    }

    /// The person said what is known by `keys`, and what they had not seen then stays open.
    fn pass_after(&mut self, keys: Option<&[String]>) -> Changed {
        let is_new = |asked: &Asked| {
            keys.is_none_or(|keys| keys.iter().any(|key| !asked.said_before.contains(key)))
        };
        let asked = self.0.iter_mut();
        let open = asked.filter(|asked| asked.standing == Standing::Open && is_new(asked));
        open.map(|asked| asked.stand(Standing::Passed)).collect()
    }

    /// The person said how the questions in `row` stand.
    pub(super) fn settle(&mut self, row: &str, standing: Standing) -> Changed {
        let asked = self.0.iter_mut().find(|asked| asked.row == row);
        asked
            .map(|asked| asked.stand(standing))
            .into_iter()
            .collect()
    }

    pub(super) fn is_open(&self, row: &str) -> bool {
        self.open(row).is_some()
    }

    fn open(&self, row: &str) -> Option<&Asked> {
        let mut asked = self.0.iter();
        asked.find(|asked| asked.row == row && asked.standing == Standing::Open)
    }

    /// The message that gives `answers`, one to each question in `row`; none when they do not
    /// fit.
    pub(super) fn reply_to(&self, row: &str, answers: &[QuestionAnswer]) -> Option<String> {
        let asked = self.open(row)?;
        if answers.len() != asked.questions.len() {
            return None;
        }
        let replies = asked
            .questions
            .iter()
            .zip(answers)
            .map(|(question, given)| {
                Some(Reply {
                    question_item_id: asked.item.clone(),
                    question: question.text.clone(),
                    answer: words_to(question, given)?,
                })
            });
        let replies: Vec<Reply> = replies.collect::<Option<_>>()?;
        let replies = serde_json::to_string(&replies).ok()?;
        Some(format!("{HEAD}{replies}{TAIL}"))
    }

    /// The history was read, and `read` is what was asked in it. It says how each stands, but for
    /// what only is known here: what was answered here, and what the person put away.
    pub(super) fn read_again(&mut self, read: Vec<Asked>) -> Changed {
        let known = std::mem::take(&mut self.0);
        let (known, left): (Vec<Asked>, Vec<Asked>) = known
            .into_iter()
            .partition(|known| read.iter().any(|asked| asked.row == known.row));
        // Too far back for the history, or no longer in it.
        self.0 = left;
        let mut changed = self.pass();
        for mut asked in read {
            let was = known.iter().find(|known| known.row == asked.row);
            let is_known_here = match was.map(|was| &was.standing) {
                Some(Standing::Answered(_)) => true,
                Some(Standing::Passed) => asked.standing == Standing::Open,
                Some(Standing::Open) | None => false,
            };
            if let Some(was) = was.filter(|_| is_known_here) {
                asked.standing = was.standing.clone();
            } else if was.map(|was| &was.standing) != Some(&asked.standing) {
                changed.push((asked.row.clone(), asked.body()));
            }
            if let Some(was) = was {
                asked.said_before.clone_from(&was.said_before);
            }
            self.0.push(asked);
        }
        changed
    }

    /// Lets go of the oldest beyond what is kept.
    pub(super) fn let_go(&mut self) -> Changed {
        let surplus = self.0.len().saturating_sub(MAX_KEPT);
        let gone = self.0.drain(..surplus).collect();
        Self(gone).pass()
    }

    pub(super) fn into_asked(self) -> Vec<Asked> {
        self.0
    }

    pub(super) fn bytes(&self) -> usize {
        self.0.iter().map(Asked::bytes).sum()
    }

    /// Where what `words` answer was asked, each with the answers to it.
    fn answered_in(&self, words: &str) -> Vec<(usize, Vec<Reply>)> {
        let mut found: Vec<(usize, Vec<Reply>)> = Vec::new();
        for reply in replies_in(words) {
            let Some(place) = self.place_of(&reply) else {
                continue;
            };
            match found.iter_mut().find(|(known, _)| *known == place) {
                Some((_, replies)) => replies.push(reply),
                None => found.push((place, vec![reply])),
            }
        }
        found
    }

    /// The model counts its messages anew every turn: the newest of a name is meant, and of those
    /// one that asks just so.
    fn place_of(&self, reply: &Reply) -> Option<usize> {
        let is_named = |asked: &Asked| asked.item == reply.question_item_id;
        let asks_so = |asked: &Asked| {
            let mut titles = asked.questions.iter().map(|question| &question.text);
            is_named(asked) && titles.any(|title| *title == reply.question)
        };
        let place = self.0.iter().rposition(asks_so);
        place.or_else(|| self.0.iter().rposition(is_named))
    }
}

/// An answer in the words the model reads: the option's, then the person's own.
fn words_to(question: &Question, given: &QuestionAnswer) -> Option<String> {
    let (picked, own) = said_in(question, given)?;
    let option = picked.and_then(|index| question.options.get(index));
    let words = option.map(|option| option.label.as_str()).into_iter();
    Some(words.chain(own).collect::<Vec<_>>().join("\n"))
}

/// What `replies` answer to each of `questions`: known by its words, or else by its place where
/// there is one for each.
fn answers_to(questions: &[Question], replies: &[Reply]) -> Vec<QuestionAnswer> {
    let has_each = replies.len() == questions.len();
    let answer = |(place, question): (usize, &Question)| {
        let same = replies
            .iter()
            .find(|reply| reply.question == question.text)
            .or_else(|| replies.get(place).filter(|_| has_each));
        let words = same.map_or("", |reply| reply.answer.as_str());
        answer_in(question, words)
    };
    questions.iter().enumerate().map(answer).collect()
}

/// The answer to `question` that [`words_to`] gives as `words`.
fn answer_in(question: &Question, words: &str) -> QuestionAnswer {
    let picked = question.options.iter().find_map(|option| {
        let rest = words.strip_prefix(option.label.as_str())?;
        (rest.is_empty() || rest.starts_with('\n')).then_some((&option.label, rest))
    });
    let own = picked.map_or(words, |(_, rest)| rest).trim();
    QuestionAnswer {
        labels: picked.map(|(label, _)| label.clone()).into_iter().collect(),
        other: (!own.is_empty()).then(|| cut_chars(own, MAX_OTHER_CHARS).to_owned()),
    }
}
