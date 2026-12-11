//! A command several tasks ask to run is shown once in a telling: whoever else asks it follows
//! the first that does, with its own reason, so that the lead decides them together.

use std::collections::HashMap;

use super::{MAX_WORDS_CHARS, News, cut, data, quoted};

/// The entries of one telling, each with the one that showed its command, if another did.
#[derive(Default)]
pub(super) struct Entries<'a> {
    entries: Vec<(String, Option<usize>)>,
    /// Commands shown whole, and where.
    shown: Vec<(&'a str, usize)>,
}

impl<'a> Entries<'a> {
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entry that showed the command `news` asks to run, if one did.
    pub(super) fn shown(&self, news: &News) -> Option<usize> {
        let command = command(news)?;
        self.shown
            .iter()
            .find(|(shown, _)| *shown == command)
            .map(|(_, at)| *at)
    }

    /// `entry` of `news`, after the one that showed its command (`shown`).
    pub(super) fn push(&mut self, news: &'a News, shown: Option<usize>, entry: String) {
        if shown.is_none()
            && let Some(command) = command(news)
        {
            self.shown.push((command, self.entries.len()));
        }
        self.entries.push((entry, shown));
    }

    /// In the order they came, but each command's other askers right after its first.
    pub(super) fn in_order(self) -> Vec<String> {
        let mut after: HashMap<usize, Vec<String>> = HashMap::new();
        let mut firsts = Vec::new();
        for (at, (entry, shown)) in self.entries.into_iter().enumerate() {
            match shown {
                Some(first) => after.entry(first).or_default().push(entry),
                None => firsts.push((at, entry)),
            }
        }
        firsts
            .into_iter()
            .flat_map(|(at, entry)| {
                std::iter::once(entry).chain(after.remove(&at).unwrap_or_default())
            })
            .collect()
    }
}

fn command(news: &News) -> Option<&str> {
    match news {
        News::Question {
            command: Some(command),
            ..
        } => Some(command),
        _ => None,
    }
}

/// A task that asks to run the command shown just above: its reason and how to decide it.
pub(super) fn entry(news: &News, boundary: &str) -> String {
    let News::Question {
        task,
        title,
        member,
        question,
        asked,
        summary,
        ..
    } = news
    else {
        return super::entry(news, boundary);
    };
    let asked = asked
        .as_deref()
        .map(|id| format!(", question {id}"))
        .unwrap_or_default();
    let summary = summary
        .as_deref()
        .map(|summary| {
            format!(
                "\nIts summary, as the person reads it first:\n{}",
                data(summary, boundary)
            )
        })
        .unwrap_or_default();
    format!(
        "{member} asks to run the same command for {} ({task}).\nWhy:\n{}{summary}\nNext: decide it with the one above (task {task}{asked}); answer with decisions takes them in one call.",
        quoted(title),
        data(&cut(question, MAX_WORDS_CHARS), boundary)
    )
}
