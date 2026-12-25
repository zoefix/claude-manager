//! What the daemon hands a conversation on another's behalf: a sub-session's report to its parent,
//! or a parent's message to a sub-session. Each waits in its conversation's outbox, kept by its
//! session under the daemon's data so that a restart keeps it for the conversation taken up
//! again, until the conversation can take it (`delivery.rs`).
//! Reports that wait together go as one message, the latest of each sub-session's.

use std::path::Path;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::model::{Report, excerpt, report_message};
use crate::chat_host::files::replace_file;

pub(super) const MAX_PARCELS: usize = 32;
/// What a kept file may weigh, more than all it may hold; a larger one is not read.
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(super) enum Parcel {
    Report {
        report: Report,
    },
    /// A parent's message: goes as written, alone.
    Message {
        text: String,
    },
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Kept {
    parcels: Vec<Parcel>,
}

/// The words of the next delivery, and how many parcels they take.
pub(super) fn next_delivery(parcels: &[Parcel]) -> Option<(String, usize)> {
    match parcels.first()? {
        Parcel::Message { text } => Some((text.clone(), 1)),
        Parcel::Report { .. } => {
            let reports: Vec<Report> = parcels
                .iter()
                .map_while(|parcel| match parcel {
                    Parcel::Report { report } => Some(report.clone()),
                    Parcel::Message { .. } => None,
                })
                .collect();
            Some((report_message(&reports), reports.len()))
        }
    }
}

/// Adds `parcel` to `parcels`: a report takes the place of one of the same sub-session still
/// waiting, with what that one alone would have said of a switch. False, adding nothing, when
/// too much waits already.
pub(super) fn put(parcels: &mut Vec<Parcel>, mut parcel: Parcel) -> bool {
    if let Parcel::Report { report } = &mut parcel {
        parcels.retain_mut(|waiting| match waiting {
            Parcel::Report { report: older } if older.id == report.id => {
                let untold = older.switch.take();
                report.switch = report.switch.take().or(untold);
                false
            }
            _ => true,
        });
    }
    if parcels.len() >= MAX_PARCELS {
        return false;
    }
    parcels.push(parcel);
    true
}

fn file_of(folder: &Path, session: &str) -> Option<std::path::PathBuf> {
    cm_chat_proto::is_session_id(session).then(|| folder.join(format!("{session}.json")))
}

/// What `folder` keeps for `session`; none when there is nothing or it cannot be read.
pub(super) fn read<T: DeserializeOwned>(folder: &Path, session: &str) -> Option<T> {
    let path = file_of(folder, session)?;
    let is_small = std::fs::metadata(&path).is_ok_and(|meta| meta.len() <= MAX_FILE_BYTES);
    if !is_small {
        return None;
    }
    serde_json::from_slice(&std::fs::read(&path).ok()?).ok()
}

/// Keeps `kept` for `session` in `folder`, and for none nothing any more.
pub(super) fn write<T: Serialize>(folder: &Path, session: &str, kept: Option<&T>) {
    let Some(path) = file_of(folder, session) else {
        return;
    };
    let Some(kept) = kept else {
        if path.exists()
            && let Err(error) = std::fs::remove_file(&path)
        {
            tracing::warn!(%error, "could not remove what was kept for a sub-session");
        }
        return;
    };
    let name = format!("{session}.json");
    let written = std::fs::create_dir_all(folder)
        .and_then(|()| serde_json::to_vec(kept).map_err(std::io::Error::other))
        .and_then(|bytes| replace_file(folder, &name, &bytes));
    if let Err(error) = written {
        tracing::warn!(%error, "could not keep what waits for a sub-session");
    }
}

/// The outbox kept for `session` in `folder`; none when there is none or it cannot be read.
pub(super) fn load(folder: &Path, session: &str) -> Vec<Parcel> {
    let kept = read::<Kept>(folder, session).unwrap_or_default();
    kept.parcels.into_iter().take(MAX_PARCELS).collect()
}

/// `parcel` as it is kept: a report's reply as the parent will hear of it.
pub(super) fn as_kept(parcel: &Parcel) -> Parcel {
    match parcel {
        Parcel::Report { report } => Parcel::Report {
            report: Report {
                reply: excerpt(&report.reply),
                ..report.clone()
            },
        },
        Parcel::Message { .. } => parcel.clone(),
    }
}

/// Keeps `parcels` for `session` in `folder`.
pub(super) fn save(folder: &Path, session: &str, parcels: &[Parcel]) {
    let kept = Kept {
        parcels: parcels.iter().map(as_kept).collect(),
    };
    write(folder, session, (!parcels.is_empty()).then_some(&kept));
}

#[cfg(test)]
mod tests {
    use super::super::model::TurnOutcome;
    use super::*;

    fn report(id: &str) -> Parcel {
        Parcel::Report {
            report: Report {
                id: id.to_owned(),
                title: id.to_owned(),
                outcome: TurnOutcome::Answer,
                reply: format!("from {id}"),
                switch: None,
                agent: None,
            },
        }
    }

    #[test]
    fn sends_the_reports_that_wait_together_as_one_message_and_a_message_alone() {
        let parcels = vec![
            report("a"),
            report("b"),
            Parcel::Message {
                text: "hi".to_owned(),
            },
        ];
        let (text, count) = next_delivery(&parcels).expect("a delivery");
        assert_eq!(count, 2);
        assert!(text.contains("(id a)") && text.contains("(id b)"));
        assert_eq!(next_delivery(&parcels[2..]), Some(("hi".to_owned(), 1)));
        assert_eq!(next_delivery(&[]), None);
    }

    #[test]
    fn a_report_takes_the_place_of_one_of_the_same_sub_session() {
        let mut parcels = vec![report("a"), report("b")];
        let newer = Parcel::Report {
            report: Report {
                reply: "newer".to_owned(),
                ..match report("a") {
                    Parcel::Report { report } => report,
                    Parcel::Message { .. } => unreachable!("a report"),
                }
            },
        };
        assert!(put(&mut parcels, newer.clone()));
        assert_eq!(parcels, vec![report("b"), newer]);
        let mut full: Vec<Parcel> = (0..MAX_PARCELS).map(|n| report(&n.to_string())).collect();
        assert!(!put(&mut full, report("more")), "too much waits already");
    }

    #[test]
    fn a_newer_report_says_what_the_older_had_yet_to_say_of_a_switch() {
        let with = |switch: Option<&str>, reply: &str| Report {
            id: "a".to_owned(),
            title: "A".to_owned(),
            outcome: TurnOutcome::Answer,
            reply: reply.to_owned(),
            switch: switch.map(str::to_owned),
            agent: None,
        };
        let put_all = |reports: Vec<Report>| {
            let mut parcels = Vec::new();
            for report in reports {
                assert!(put(&mut parcels, Parcel::Report { report }));
            }
            parcels
        };
        let failed = Some("model Opus 5.6: not switched");
        assert_eq!(
            put_all(vec![with(failed, "one"), with(None, "two")]),
            put_all(vec![with(failed, "two")])
        );
        // Of two that failed, the later is the one that counts.
        let later = Some("effort max: not switched");
        assert_eq!(
            put_all(vec![with(failed, "one"), with(later, "two")]),
            put_all(vec![with(later, "two")])
        );
        // One kept by an app that knew of none reads the same.
        let kept =
            serde_json::json!({"id": "a", "title": "A", "outcome": "answer", "reply": "one"});
        assert_eq!(
            serde_json::from_value::<Report>(kept).expect("reads"),
            with(None, "one")
        );
    }

    #[test]
    fn is_kept_across_a_restart_and_gone_once_empty() {
        let folder = tempfile::tempdir().expect("a folder");
        let long = Parcel::Report {
            report: Report {
                id: "a".to_owned(),
                title: "A".to_owned(),
                outcome: TurnOutcome::Answer,
                reply: "x".repeat(5000),
                switch: None,
                agent: None,
            },
        };
        let session = "0b0e4d7c-5c55-4e07-9a43-8d2c0f1e2b3a";
        save(folder.path(), session, &[long, report("b")]);
        let kept = load(folder.path(), session);
        assert_eq!(kept.len(), 2);
        let Some(Parcel::Report { report: first }) = kept.first() else {
            panic!("a report")
        };
        assert!(
            first.reply.chars().count() < 1000,
            "kept as the parent will hear it"
        );
        save(folder.path(), session, &[]);
        assert!(load(folder.path(), session).is_empty());
        assert!(!folder.path().join(format!("{session}.json")).exists());
        save(folder.path(), "../x", &[report("c")]);
        assert!(
            load(folder.path(), "../x").is_empty(),
            "never a name that climbs"
        );
    }
}
