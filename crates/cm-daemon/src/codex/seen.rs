//! What an account's Codex showed last, kept for while its Linux is stopped, over the daemon's
//! restarts too.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use cm_chat_proto::ModelChoice;
use cm_model::InstanceId;
use cm_proto::{CodexQuota, CodexSignIn};
use cm_store::{CodexAccountRecord, CodexSeen, StagedRestore, StoreError};
use jiff::Timestamp;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::store_handle::StoreHandle;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Seen {
    pub(super) version: Option<String>,
    pub(super) sign_in: CodexSignIn,
    pub(super) models: Option<Arc<KeptModels>>,
    pub(super) quota: Option<CodexQuota>,
}

impl Default for Seen {
    fn default() -> Self {
        Self {
            version: None,
            sign_in: CodexSignIn::Unread,
            models: None,
            quota: None,
        }
    }
}

/// The models as Codex last listed them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct KeptModels {
    pub(super) models: Vec<ModelChoice>,
    pub(super) default_model: Option<String>,
    /// The effort Codex takes with each when a conversation names none, by the model's id.
    pub(super) default_efforts: BTreeMap<String, String>,
    pub(super) read_at: Option<Timestamp>,
}

impl From<CodexAccountRecord> for Seen {
    fn from(record: CodexAccountRecord) -> Self {
        let sign_in = parsed(record.sign_in).unwrap_or(CodexSignIn::Unread);
        Self {
            version: record.version,
            // What a later version of the app knew of is not known here.
            sign_in: match sign_in {
                CodexSignIn::Unknown => CodexSignIn::Unread,
                sign_in => sign_in,
            },
            models: parsed(record.models).map(Arc::new),
            quota: parsed(record.quota),
        }
    }
}

impl Seen {
    /// Of an account that came from a copy, which has no sign-in to Codex.
    pub(super) fn left_behind() -> Self {
        Self {
            sign_in: CodexSignIn::LeftBehind,
            ..Self::default()
        }
    }

    /// What of this is not as it was `before`, each as the database keeps it.
    fn changes(&self, before: &Self) -> Vec<(CodexSeen, Option<String>)> {
        let mut changes = Vec::new();
        if self.version != before.version {
            changes.push((CodexSeen::Version, self.version.clone()));
        }
        if self.sign_in != before.sign_in {
            let is_read = self.sign_in != CodexSignIn::Unread;
            let sign_in = is_read.then_some(&self.sign_in).and_then(written);
            changes.push((CodexSeen::SignIn, sign_in));
        }
        if self.models != before.models {
            changes.push((CodexSeen::Models, self.models.as_deref().and_then(written)));
        }
        if self.quota != before.quota {
            changes.push((CodexSeen::Quota, self.quota.as_ref().and_then(written)));
        }
        changes
    }
}

fn parsed<T: DeserializeOwned>(text: Option<String>) -> Option<T> {
    serde_json::from_str(&text?).ok()
}

fn written(value: &impl Serialize) -> Option<String> {
    serde_json::to_string(value).ok()
}

/// Saves with an account that a copy brings that somebody has to sign in to its Codex once more.
pub(crate) fn save_left_behind(
    restore: &mut StagedRestore<'_>,
    id: InstanceId,
) -> Result<(), StoreError> {
    for (what, value) in Seen::left_behind().changes(&Seen::default()) {
        restore.save_codex_seen(id, what, value.as_deref())?;
    }
    Ok(())
}

pub(super) async fn load(store: &StoreHandle) -> HashMap<InstanceId, Seen> {
    match store.call(|store| store.codex_accounts()).await {
        Ok(saved) => saved
            .into_iter()
            .map(|record| (record.instance, record.into()))
            .collect(),
        Err(error) => {
            tracing::warn!(code = %error.code, "what the accounts' Codex showed last could not be read");
            HashMap::new()
        }
    }
}

/// Keeps what of `now` is not as it was `before`, which is what the database has.
pub(super) async fn save(store: &StoreHandle, id: InstanceId, before: &Seen, now: &Seen) {
    for (what, value) in now.changes(before) {
        let saved = store
            .call(move |store| store.save_codex_seen(id, what, value.as_deref()))
            .await;
        if let Err(error) = saved {
            tracing::warn!(instance = %id, ?what, code = %error.code, "what an account's Codex shows could not be kept");
        }
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::{CodexQuotaWindow, CodexWindowKind};

    use super::*;

    fn seen() -> Seen {
        Seen {
            version: Some("0.180.0".into()),
            sign_in: CodexSignIn::SignedIn {
                email: Some("zoe@example.com".into()),
                plan: Some("plus".into()),
                is_key: false,
            },
            models: Some(Arc::new(KeptModels {
                models: vec![ModelChoice {
                    id: "gpt-5.5".into(),
                    label: "GPT-5.5".into(),
                    efforts: Some(vec!["low".into(), "high".into()]),
                    ..ModelChoice::default()
                }],
                default_model: Some("gpt-5.5".into()),
                default_efforts: [("gpt-5.5".to_owned(), "low".to_owned())].into(),
                read_at: Some(Timestamp::UNIX_EPOCH),
            })),
            quota: Some(CodexQuota {
                windows: vec![CodexQuotaWindow {
                    kind: CodexWindowKind::FiveHour,
                    percent: 44,
                    resets_at: None,
                    minutes: Some(300),
                }],
                is_reached: false,
                is_workspace_limit: false,
                plan: Some("plus".into()),
                read_at: Some(Timestamp::UNIX_EPOCH),
            }),
        }
    }

    /// `seen` after the database had it.
    fn kept(seen: &Seen) -> Seen {
        let mut record = CodexAccountRecord {
            instance: InstanceId::generate(),
            version: None,
            sign_in: None,
            models: None,
            quota: None,
        };
        for (what, value) in seen.changes(&Seen::default()) {
            match what {
                CodexSeen::Version => record.version = value,
                CodexSeen::SignIn => record.sign_in = value,
                CodexSeen::Models => record.models = value,
                CodexSeen::Quota => record.quota = value,
            }
        }
        record.into()
    }

    #[test]
    fn it_comes_back_as_it_was() {
        assert_eq!(kept(&seen()), seen());
        assert_eq!(kept(&Seen::default()), Seen::default());
        assert_eq!(kept(&Seen::left_behind()), Seen::left_behind());
    }

    #[test]
    fn only_what_changed_is_written() {
        let before = seen();
        assert!(before.changes(&before).is_empty());
        let now = Seen {
            sign_in: CodexSignIn::SignedOut,
            quota: None,
            ..before.clone()
        };
        let expected = vec![
            (
                CodexSeen::SignIn,
                Some(r#"{"kind":"signedOut"}"#.to_owned()),
            ),
            (CodexSeen::Quota, None),
        ];
        assert_eq!(now.changes(&before), expected);
        let forgotten = Seen {
            sign_in: CodexSignIn::Unread,
            ..before.clone()
        };
        assert_eq!(forgotten.changes(&before), [(CodexSeen::SignIn, None)]);
    }

    #[test]
    fn what_cannot_be_read_was_not_seen() {
        let record = CodexAccountRecord {
            instance: InstanceId::generate(),
            version: Some("0.180.0".into()),
            sign_in: Some(r#"{"kind":"borrowed"}"#.into()),
            models: Some("[".into()),
            quota: Some("{}".into()),
        };
        let expected = Seen {
            version: Some("0.180.0".into()),
            ..Seen::default()
        };
        assert_eq!(Seen::from(record), expected);
    }
}
