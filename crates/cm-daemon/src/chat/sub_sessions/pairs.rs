//! What is kept of a conversation and each of its sub-sessions with another agent: how often the
//! two went back and forth since the person last said something in either, how it stands between
//! them, and what is held until the person says so (`exchanges.rs`). It is kept under the
//! conversation's session, as its outbox is, so that a restart goes on where it was.

use std::collections::BTreeMap;
use std::path::Path;

use cm_model::Provider;
use serde::{Deserialize, Serialize};

use super::model::Report;
use super::outbox::{self, Parcel, as_kept};

/// How often the two go back and forth with nobody of the person's in between.
pub(super) const MOST: u32 = 10;
/// Messages held for one sub-session: its parent hears of each that it waits.
const MAX_HELD: usize = 8;

/// By the id the conversation knows each sub-session by.
pub(super) type Pairs = BTreeMap<String, Pair>;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Pair {
    /// What went from either to the other since the person said something.
    pub(super) count: u32,
    pub(super) standing: Standing,
    /// What waits for the person's word: a report for the conversation, messages for the
    /// sub-session.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) held: Vec<Parcel>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(super) enum Standing {
    #[default]
    Going,
    /// A card in the conversation asks the person whether they go on.
    Asking(Asking),
    /// The person said to stop here.
    Stopped,
}

/// The card, as it goes on asking after a restart too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Asking {
    /// Its item.
    pub(super) card: String,
    /// What the sub-session went by then.
    pub(super) title: String,
    /// Whom the sub-session is with.
    pub(super) agent: Provider,
}

impl Pair {
    /// Whether the next goes without the person.
    pub(super) fn may_go(&self) -> bool {
        self.standing == Standing::Going && self.count < MOST
    }

    pub(super) fn went(&mut self) {
        self.count = self.count.saturating_add(1).min(MOST);
    }

    /// Holds `parcel` until the person says so; false, holding nothing, when too much is held.
    pub(super) fn hold(&mut self, parcel: Parcel) -> bool {
        let is_message = matches!(parcel, Parcel::Message { .. });
        (!is_message || self.held.len() < MAX_HELD) && outbox::put(&mut self.held, parcel)
    }

    /// The sub-session's report that is held.
    pub(super) fn take_report(&mut self) -> Option<Report> {
        let is_report = |parcel: &Parcel| matches!(parcel, Parcel::Report { .. });
        let at = self.held.iter().position(is_report)?;
        match self.held.remove(at) {
            Parcel::Report { report } => Some(report),
            Parcel::Message { .. } => None,
        }
    }

    pub(super) fn asking(&self) -> Option<&Asking> {
        match &self.standing {
            Standing::Asking(asking) => Some(asking),
            Standing::Going | Standing::Stopped => None,
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Kept {
    pairs: Pairs,
}

/// The pairs kept for `session` in `folder`; none when there are none or they cannot be read.
pub(super) fn load(folder: &Path, session: &str) -> Pairs {
    outbox::read::<Kept>(folder, session)
        .unwrap_or_default()
        .pairs
}

/// Keeps `pairs` for `session` in `folder`, a held report's reply as the parent will hear of it.
pub(super) fn save(folder: &Path, session: &str, pairs: &Pairs) {
    let as_kept = |pair: &Pair| Pair {
        held: pair.held.iter().map(as_kept).collect(),
        ..pair.clone()
    };
    let pairs = pairs.iter();
    let kept = Kept {
        pairs: pairs
            .map(|(id, pair)| (id.clone(), as_kept(pair)))
            .collect(),
    };
    outbox::write(folder, session, (!kept.pairs.is_empty()).then_some(&kept));
}

/// No conversation in `folder` keeps anything any more of the sub-sessions that were deleted.
pub(super) fn part(folder: &Path, is_gone: &impl Fn(&str) -> bool) {
    let Ok(files) = std::fs::read_dir(folder) else {
        return;
    };
    for file in files.flatten() {
        let name = file.file_name();
        let session = name.to_str().and_then(|name| name.strip_suffix(".json"));
        let Some(session) = session else {
            continue;
        };
        let mut pairs = load(folder, session);
        let had = pairs.len();
        pairs.retain(|id, _| !is_gone(id));
        if pairs.len() < had {
            save(folder, session, &pairs);
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::super::model::TurnOutcome;
    use super::*;

    const SESSION: &str = "0b0e4d7c-5c55-4e07-9a43-8d2c0f1e2b3a";

    fn report(reply: &str) -> Parcel {
        Parcel::Report {
            report: Report {
                id: "a".to_owned(),
                title: "Fix the login".to_owned(),
                outcome: TurnOutcome::Answer,
                reply: reply.to_owned(),
                switch: None,
                agent: Some(Provider::Codex),
            },
        }
    }

    fn message(text: &str) -> Parcel {
        Parcel::Message {
            text: text.to_owned(),
        }
    }

    #[test]
    fn ten_go_and_the_next_waits() {
        let mut pair = Pair::default();
        for _ in 0..MOST {
            assert!(pair.may_go());
            pair.went();
        }
        assert_eq!(pair.count, 10);
        assert!(!pair.may_go());
        pair.went();
        assert_eq!(pair.count, 10, "what goes all the same counts no further");
        for standing in [
            Standing::Stopped,
            Standing::Asking(Asking {
                card: "own-exchanges-1".to_owned(),
                title: "Fix the login".to_owned(),
                agent: Provider::Codex,
            }),
        ] {
            let pair = Pair {
                standing,
                ..Pair::default()
            };
            assert!(!pair.may_go(), "{pair:?}");
        }
    }

    #[test]
    fn holds_the_last_report_and_as_many_messages_as_there_is_room_for() {
        let mut pair = Pair::default();
        assert!(pair.hold(report("one")));
        assert!(pair.hold(report("two")));
        assert_eq!(pair.held, [report("two")]);
        for nth in 1..MAX_HELD {
            assert!(pair.hold(message(&nth.to_string())));
        }
        assert!(!pair.hold(message("one too many")));
        assert!(pair.hold(report("three")), "it takes the older one's place");
        assert_eq!(pair.held.len(), MAX_HELD);
        let taken = pair.take_report().map(|report| Parcel::Report { report });
        assert_eq!(taken, Some(report("three")));
        assert_eq!(pair.take_report(), None);
        assert_eq!(pair.held.len(), MAX_HELD - 1);
    }

    #[test]
    fn is_kept_across_a_restart_and_gone_once_there_is_nothing_of_it() {
        let folder = tempfile::tempdir().expect("a folder");
        let pairs = Pairs::from([
            (
                "a".to_owned(),
                Pair {
                    count: MOST,
                    standing: Standing::Asking(Asking {
                        card: "own-exchanges-1".to_owned(),
                        title: "Fix the login".to_owned(),
                        agent: Provider::Codex,
                    }),
                    held: vec![report("Done."), message("And the logout?")],
                },
            ),
            (
                "b".to_owned(),
                Pair {
                    count: 3,
                    ..Pair::default()
                },
            ),
        ]);
        save(folder.path(), SESSION, &pairs);
        assert_eq!(load(folder.path(), SESSION), pairs);
        let bytes = std::fs::read(folder.path().join(format!("{SESSION}.json"))).expect("a file");
        let written: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
        assert_eq!(
            written["pairs"]["b"],
            json!({"count": 3, "standing": {"kind": "going"}})
        );
        assert_eq!(
            written["pairs"]["a"]["standing"],
            json!({"kind": "asking", "card": "own-exchanges-1", "title": "Fix the login", "agent": "codex"})
        );
        save(folder.path(), SESSION, &Pairs::new());
        assert_eq!(load(folder.path(), SESSION), Pairs::new());
        let left = std::fs::read_dir(folder.path()).expect("the folder");
        assert_eq!(left.count(), 0);
    }
}
