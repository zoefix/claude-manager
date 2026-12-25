//! Messages sent while Claude is busy, oldest first, handed over when the turn ends as the CLI
//! does with what is typed while it works: texts in a row go as one prompt, a message with images
//! or a slash command alone (`queue/waitingQueue.ts`).

use cm_chat_proto::limits::{MAX_SEND_CHARS, queue_preview};
use cm_chat_proto::{ChatImage, QueuedMessage, QueuedStage};

use super::typing::is_command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) id: String,
    pub(crate) key: String,
    pub(crate) text: String,
    pub(crate) images: Vec<ChatImage>,
    /// Its images could not be attached, the box would not take it, or a used-up limit keeps it:
    /// it stays first, and nothing after it goes until it is sent again.
    pub(crate) is_failed: bool,
    /// It goes into the CLI's box while the turn still runs.
    pub(crate) is_next_step: bool,
    /// A viewer sent it, not the daemon for the next step.
    pub(crate) is_person: bool,
    /// The daemon's, as the person stopped a turn: it starts none of its own.
    pub(crate) is_held: bool,
    /// How often the box would not take it.
    pub(crate) refusals: u8,
}

/// What images take: their ids and previews.
pub(crate) fn images_bytes<'a>(images: impl IntoIterator<Item = &'a ChatImage>) -> usize {
    images
        .into_iter()
        .map(|image| image.id.len() + image.thumbnail.as_ref().map_or(0, String::len) + 32)
        .sum()
}

impl Entry {
    /// With pictures the CLI reads it as words.
    pub(crate) fn is_command(&self) -> bool {
        self.images.is_empty() && is_command(&self.text)
    }

    /// What goes in first: a person's for the next step, the daemon's, then those that wait for
    /// the turn's end.
    fn rank(&self) -> u8 {
        match (self.is_next_step, self.is_person) {
            (true, true) => 0,
            (true, false) => 1,
            (false, _) => 2,
        }
    }

    /// As viewers see it while it waits.
    pub(crate) fn view(&self) -> QueuedMessage {
        QueuedMessage {
            id: self.id.clone(),
            key: self.key.clone(),
            text: queue_preview(&self.text).to_owned(),
            images: self.images.clone(),
            is_failed: self.is_failed,
            stage: (self.is_next_step && self.is_person).then_some(QueuedStage::Waiting),
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        self.id.len() + self.key.len() + self.text.len() + images_bytes(&self.images) + 32
    }
}

/// What goes next as one prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Batch {
    pub(crate) entries: Vec<Entry>,
    pub(crate) text: String,
    pub(crate) images: Vec<ChatImage>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Queue {
    entries: Vec<Entry>,
}

impl Queue {
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub(crate) fn bytes(&self) -> usize {
        self.entries.iter().map(Entry::bytes).sum()
    }

    pub(crate) fn view(&self) -> Vec<QueuedMessage> {
        self.entries.iter().map(Entry::view).collect()
    }

    /// Puts a message behind the others of its kind; its place, from 1.
    pub(crate) fn push(&mut self, entry: Entry) -> u8 {
        let at = self
            .entries
            .iter()
            .take_while(|waiting| waiting.rank() <= entry.rank())
            .count();
        self.insert(at, entry)
    }

    /// Puts a message at `at`; its place, from 1.
    pub(crate) fn insert(&mut self, at: usize, entry: Entry) -> u8 {
        self.entries.insert(at, entry);
        u8::try_from(at + 1).unwrap_or(u8::MAX)
    }

    /// A person's message for the next step waits.
    pub(crate) fn has_person(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.rank() == 0 && !entry.is_command())
    }

    /// Something of the person's waits, a command too.
    pub(crate) fn has_persons_entry(&self) -> bool {
        self.has_persons_entry_before(None)
    }

    /// The same, before `at` or anywhere.
    pub(crate) fn has_persons_entry_before(&self, at: Option<usize>) -> bool {
        let before = &self.entries[..at.unwrap_or(self.entries.len())];
        before.iter().any(|entry| entry.is_person)
    }

    pub(crate) fn is_head_next_step(&self) -> bool {
        self.entries.first().is_some_and(|entry| entry.is_next_step)
    }

    /// What the person has waiting for the turn's end goes for its next step instead, behind what
    /// does already and in the order it was written, but for what `stays` says so of.
    pub(crate) fn bring_forward(&mut self, stays: impl Fn(&Entry) -> bool) {
        for entry in &mut self.entries {
            entry.is_next_step |= entry.is_person && !stays(entry);
        }
        self.entries.sort_by_key(Entry::rank);
    }

    /// By its id, or the key it was sent with; with where it stood.
    pub(crate) fn remove(&mut self, id: &str) -> Option<(usize, Entry)> {
        let index = self
            .entries
            .iter()
            .position(|entry| entry.id == id || entry.key == id)?;
        Some((index, self.entries.remove(index)))
    }

    /// What waits for a turn's end waits for the person instead, who sends it again.
    pub(crate) fn hold(&mut self) {
        self.hold_from(0);
    }

    /// The same, but for what stands before `index`.
    pub(crate) fn hold_from(&mut self, index: usize) {
        let mut rest = self.entries.iter_mut().skip(index);
        if let Some(first) = rest.find(|entry| !entry.is_next_step) {
            first.is_failed = true;
        }
    }

    /// Where what waits for the person begins; a command may stand before it. The entry
    /// `going_again` waits for nobody.
    pub(crate) fn kept_but(&self, going_again: Option<&str>) -> Option<usize> {
        self.entries.iter().position(|entry| {
            entry.is_failed && !entry.is_next_step && going_again != Some(entry.id.as_str())
        })
    }

    /// Something waits for the person.
    pub(crate) fn is_holding(&self) -> bool {
        self.kept_but(None).is_some()
    }

    /// The person sends what waits for them, and what would not go.
    pub(crate) fn release(&mut self) {
        self.retry_head();
        self.let_go();
    }

    /// What waits for the person goes along with what they say now.
    pub(crate) fn let_go(&mut self) {
        for entry in &mut self.entries {
            entry.is_failed &= entry.is_next_step;
        }
    }

    /// The daemon's messages wait for the person's next word.
    pub(crate) fn hold_daemons(&mut self) {
        for entry in &mut self.entries {
            entry.is_held |= entry.rank() == 1;
        }
    }

    pub(crate) fn release_held(&mut self) {
        for entry in &mut self.entries {
            entry.is_held = false;
        }
    }

    pub(crate) fn is_head_held(&self) -> bool {
        self.entries.first().is_some_and(|entry| entry.is_held)
    }

    pub(crate) fn is_head_failed(&self) -> bool {
        self.entries.first().is_some_and(|entry| entry.is_failed)
    }

    /// The id of the head, while it is failed.
    pub(crate) fn failed_head(&self) -> Option<&str> {
        self.entries
            .first()
            .filter(|entry| entry.is_failed)
            .map(|entry| entry.id.as_str())
    }

    pub(crate) fn head_has_images(&self) -> bool {
        self.entries
            .first()
            .is_some_and(|entry| !entry.images.is_empty())
    }

    /// A failed head goes again.
    pub(crate) fn retry_head(&mut self) {
        if let Some(head) = self.entries.first_mut() {
            head.is_failed = false;
        }
    }

    /// Takes out what goes next: the head and the text-only entries right after it, their texts
    /// joined by a blank line; or an entry with images, or a command, alone. Those of different
    /// kinds never go together, nor does what waits for the person go with what stands before it.
    pub(crate) fn take_batch(&mut self) -> Option<Batch> {
        self.take_batch_apart(|_| false)
    }

    /// The same, but that one `is_apart` says so of goes alone as well.
    pub(crate) fn take_batch_apart(&mut self, is_apart: impl Fn(&Entry) -> bool) -> Option<Batch> {
        let is_alone =
            |entry: &Entry| !entry.images.is_empty() || entry.is_command() || is_apart(entry);
        let head = self.entries.first()?;
        if is_alone(head) {
            let entry = self.entries.remove(0);
            return Some(Batch {
                text: entry.text.clone(),
                images: entry.images.clone(),
                entries: vec![entry],
            });
        }
        let mut text = head.text.clone();
        let mut count = 1;
        for entry in &self.entries[1..] {
            let joined = format!("{text}\n\n{}", entry.text);
            if is_alone(entry)
                || entry.is_failed
                || entry.rank() != head.rank()
                || joined.chars().count() > MAX_SEND_CHARS
            {
                break;
            }
            text = joined;
            count += 1;
        }
        let entries: Vec<Entry> = self.entries.drain(..count).collect();
        Some(Batch {
            entries,
            text,
            images: Vec::new(),
        })
    }

    /// A batch comes back first and waits to go again, with no refusal counted.
    pub(crate) fn hold_head(&mut self, entries: Vec<Entry>) {
        let refusals = entries.first().map_or(0, |head| head.refusals);
        self.put_back(entries, true);
        if let Some(head) = self.entries.first_mut() {
            head.refusals = refusals;
        }
    }

    /// A batch that did not go in comes back first, its head failed.
    pub(crate) fn put_back(&mut self, mut entries: Vec<Entry>, is_failed: bool) {
        if let Some(head) = entries.first_mut() {
            head.is_failed = is_failed;
            head.refusals = head.refusals.saturating_add(u8::from(is_failed));
        }
        entries.append(&mut self.entries);
        self.entries = entries;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cm_chat_proto::ImageType;

    fn entry(id: &str, text: &str, images: usize) -> Entry {
        Entry {
            id: id.to_owned(),
            key: format!("k-{id}"),
            text: text.to_owned(),
            images: (0..images)
                .map(|index| ChatImage {
                    id: format!("{id}-{index}"),
                    media_type: ImageType::Png,
                    bytes: 1,
                    thumbnail: None,
                })
                .collect(),
            is_failed: false,
            is_next_step: false,
            is_held: false,
            is_person: true,
            refusals: 0,
        }
    }

    fn queue(entries: Vec<Entry>) -> Queue {
        Queue { entries }
    }

    #[test]
    fn joins_the_texts_in_a_row_into_one_prompt() {
        let mut waiting = queue(vec![
            entry("a", "one", 0),
            entry("b", "two", 0),
            entry("c", "three", 0),
        ]);
        let batch = waiting.take_batch().expect("a batch");
        assert_eq!(batch.text, "one\n\ntwo\n\nthree");
        assert_eq!(batch.entries.len(), 3);
        assert!(batch.images.is_empty() && waiting.is_empty());
    }

    #[test]
    fn stops_before_an_entry_with_images_and_sends_one_alone() {
        let mut waiting = queue(vec![
            entry("a", "one", 0),
            entry("b", "look", 1),
            entry("c", "three", 0),
        ]);
        let first = waiting.take_batch().expect("a batch");
        assert_eq!((first.text.as_str(), first.entries.len()), ("one", 1));
        let photo = waiting.take_batch().expect("a batch");
        assert_eq!((photo.text.as_str(), photo.images.len()), ("look", 1));
        assert_eq!(waiting.len(), 1);
    }

    #[test]
    fn sends_a_command_alone_between_the_texts_around_it() {
        let mut waiting = queue(vec![
            entry("a", "one", 0),
            entry("b", "/clear", 0),
            entry("c", "three", 0),
            entry("d", "/w/a.md look", 0),
        ]);
        let texts: Vec<String> = std::iter::from_fn(|| waiting.take_batch())
            .map(|batch| batch.text)
            .collect();
        assert_eq!(texts, ["one", "/clear", "three\n\n/w/a.md look"]);
    }

    #[test]
    fn sends_what_is_to_go_apart_alone() {
        let mut waiting = queue(vec![
            entry("a", "one", 0),
            entry("b", "apart", 0),
            entry("c", "three", 0),
            entry("d", "four", 0),
        ]);
        let mut take = || waiting.take_batch_apart(|entry| entry.text == "apart");
        let texts: Vec<String> = std::iter::from_fn(&mut take)
            .map(|batch| batch.text)
            .collect();
        assert_eq!(texts, ["one", "apart", "three\n\nfour"]);
    }

    #[test]
    fn brings_forward_what_the_person_wants_told_now() {
        let mut waiting = queue(vec![
            entry("a", "first", 0),
            entry("b", "/compact", 0),
            entry("c", "second", 1),
        ]);
        let own = Entry {
            is_person: false,
            ..entry("d", "the daemon's", 0)
        };
        waiting.push(own.clone());
        waiting.push(Entry {
            is_next_step: true,
            ..own
        });
        waiting.push(Entry {
            is_next_step: true,
            ..entry("e", "for the next step", 0)
        });
        waiting.bring_forward(|entry| entry.text == "/compact");
        let order: Vec<(&str, bool)> = waiting
            .entries()
            .iter()
            .map(|entry| (entry.text.as_str(), entry.is_next_step))
            .collect();
        assert_eq!(
            order,
            [
                ("for the next step", true),
                ("first", true),
                ("second", true),
                ("the daemon's", true),
                ("/compact", false),
                ("the daemon's", false),
            ]
        );
    }

    #[test]
    fn what_waits_for_the_person_goes_with_nothing_before_it() {
        let mut kept = entry("b", "two", 0);
        kept.is_failed = true;
        let mut waiting = queue(vec![entry("a", "one", 0), kept]);
        assert_eq!(
            waiting.take_batch().map(|batch| batch.text),
            Some("one".into())
        );
        assert!(waiting.is_head_failed());
    }

    #[test]
    fn has_nothing_for_an_empty_list() {
        assert_eq!(Queue::default().take_batch(), None);
    }

    #[test]
    fn keeps_a_joined_prompt_within_what_a_message_may_hold() {
        let long = "x".repeat(MAX_SEND_CHARS - 1);
        let mut waiting = queue(vec![entry("a", &long, 0), entry("b", "more", 0)]);
        assert_eq!(
            waiting.take_batch().map(|batch| batch.entries.len()),
            Some(1)
        );
    }

    #[test]
    fn puts_a_batch_back_first_with_its_head_failed() {
        let mut waiting = queue(vec![entry("a", "one", 0), entry("b", "two", 1)]);
        let batch = waiting.take_batch().expect("a batch");
        waiting.push(entry("c", "three", 0));
        waiting.put_back(batch.entries, true);
        let view = waiting.view();
        assert_eq!(
            view.iter()
                .map(|entry| (entry.id.as_str(), entry.is_failed))
                .collect::<Vec<_>>(),
            [("a", true), ("b", false), ("c", false)]
        );
        assert!(waiting.is_head_failed());
        waiting.retry_head();
        assert!(!waiting.is_head_failed());
    }
}
