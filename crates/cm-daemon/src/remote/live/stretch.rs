//! One stretch of work on this computer, as the server counts one: from when anything works
//! until nothing has for 10 minutes. It keeps when each item began, since when each has needed
//! the person, and how many items were done or stopped and the last one's title.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use cm_chat_proto::ChatRef;
use tokio::time::Instant;

use super::inputs::Found;
use crate::remote::list::words::Language;
use crate::remote::push::policy::NEEDS_YOU_AFTER;

/// Nothing at work for this long ends the stretch, as the server's own count does.
pub(crate) const QUIET: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum ItemKey {
    Chat(ChatRef),
    Goal(String),
}

/// A title the same in every language, or in each phone's.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Titled {
    Plain(String),
    ByLanguage(Vec<(Language, String)>),
}

impl Titled {
    pub(crate) fn get(&self, language: Language) -> Option<&str> {
        match self {
            Self::Plain(title) => Some(title),
            Self::ByLanguage(titles) => titles
                .iter()
                .find(|(of, _)| *of == language)
                .or_else(|| titles.first())
                .map(|(_, title)| title.as_str()),
        }
    }
}

/// An item at work with what the stretch knows of it.
pub(crate) struct Ranked {
    pub(crate) found: Found,
    /// It has needed the person for five seconds.
    pub(crate) is_you: bool,
    /// When it began working in this stretch, in Unix seconds.
    pub(crate) since: u64,
}

#[derive(Default)]
pub(crate) struct Stretch {
    first_seen: HashMap<ItemKey, u64>,
    need_since: HashMap<ItemKey, Instant>,
    /// What was at work at the last look, by what it was called.
    shown: HashMap<ItemKey, Titled>,
    done: u16,
    finished: Option<Titled>,
    quiet_since: Option<Instant>,
    next_you: Option<Instant>,
}

impl Stretch {
    /// Takes what is at work now; what someone at the computer looks at is `hidden`, neither at
    /// work nor done.
    pub(crate) fn update(
        &mut self,
        found: Vec<Found>,
        hidden: &[ItemKey],
        now: Instant,
        wall: u64,
    ) -> Vec<Ranked> {
        if found.is_empty() {
            self.quiet_since.get_or_insert(now);
        } else if self
            .quiet_since
            .take()
            .is_some_and(|since| since + QUIET <= now)
        {
            self.first_seen.clear();
            self.done = 0;
            self.finished = None;
        }
        let current: HashSet<&ItemKey> = found.iter().map(|item| &item.key).collect();
        let mut gone: Vec<(u64, Titled)> = self
            .shown
            .drain()
            .filter(|(key, _)| !current.contains(key) && !hidden.contains(key))
            .map(|(key, title)| (self.first_seen.get(&key).copied().unwrap_or(0), title))
            .collect();
        gone.sort_by_key(|(since, _)| *since);
        let count = u16::try_from(gone.len()).unwrap_or(u16::MAX);
        self.done = self.done.saturating_add(count);
        if let Some((_, title)) = gone.pop() {
            self.finished = Some(title);
        }
        let needing: HashSet<&ItemKey> = found
            .iter()
            .filter(|item| item.needs)
            .map(|item| &item.key)
            .collect();
        self.need_since.retain(|key, _| needing.contains(key));
        self.next_you = None;
        let mut ranked = Vec::with_capacity(found.len());
        for item in found {
            let since = *self.first_seen.entry(item.key.clone()).or_insert(wall);
            let is_you = item.needs && {
                let at = *self.need_since.entry(item.key.clone()).or_insert(now) + NEEDS_YOU_AFTER;
                if at > now {
                    self.next_you = Some(self.next_you.map_or(at, |next| next.min(at)));
                }
                at <= now
            };
            self.shown.insert(item.key.clone(), item.title.clone());
            ranked.push(Ranked {
                found: item,
                is_you,
                since,
            });
        }
        ranked
    }

    pub(crate) fn done(&self) -> u16 {
        self.done
    }

    pub(crate) fn finished(&self) -> Option<&Titled> {
        self.finished.as_ref()
    }

    /// When a need comes to count as the person's.
    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        self.next_you
    }
}
