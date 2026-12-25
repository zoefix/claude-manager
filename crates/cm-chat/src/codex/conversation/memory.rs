//! What a conversation takes in memory, about, for the service's bound on all of them; the
//! whole texts of its items are the first thing the service lets go of.

use super::CodexConversation;
use crate::conversation::queue::Entry;

impl CodexConversation {
    /// About how many bytes this conversation holds. It grows with what the conversation holds
    /// and shrinks with what it lets go.
    pub fn approx_bytes(&self) -> usize {
        let unnumbered = self
            .unnumbered
            .as_ref()
            .map_or(0, |(_, id, text)| id.len() + text.len());
        let streams: usize = self.streams.iter().map(super::streams::Stream::bytes).sum();
        let stored: usize = self
            .stored
            .iter()
            .map(|(image, path)| image.len() + path.len() + 32)
            .sum();
        let warned: usize = self.warned.iter().map(String::len).sum();
        let held = self.link.held.iter();
        let held: usize = held.map(crate::conversation::memory::value_bytes).sum();
        std::mem::size_of::<Self>()
            + self.log.bytes()
            + self.items.bytes()
            + self.queue.bytes()
            + self.steered_bytes()
            + self.threads.bytes()
            + self.cards.bytes()
            + self.questions.bytes()
            + self.running.bytes()
            + self.subagents.bytes()
            + self.skills.bytes()
            + warned
            + self.desktop.bytes()
            + self.keys.bytes()
            + self.desktop_keys.bytes()
            + unnumbered
            + streams
            + stored
            + held
            + self.title.len()
            + self.folder.bytes()
    }

    /// Lets go of the items' whole texts; the bytes that freed. Text still being said is kept.
    pub fn drop_full_texts(&mut self) -> usize {
        self.items.drop_full()
    }

    /// The ids of the images of every message that waits or is on its way: still needed.
    pub fn images_held(&self) -> std::collections::HashSet<&str> {
        let sent = self.steered.iter().map(|steered| &steered.sent);
        let handed = sent.chain(&self.going).flat_map(|sent| &sent.entries);
        handed
            .chain(self.queue.entries())
            .flat_map(|entry: &Entry| &entry.images)
            .map(|image| image.id.as_str())
            .collect()
    }
}
