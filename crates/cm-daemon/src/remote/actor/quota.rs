//! Notifications of an account's usage limit, reached and back (remote.md, 額度通知): each one
//! the accounts' overview decided goes, sealed, to every phone that may view, wants that kind,
//! knows whose limit it is and has a push token. Whether someone sits at the computer or a phone
//! shows a conversation does not matter: the limit is about the account. Reached and back share a
//! collapse tag per account and window, so that the second replaces the first.

use std::sync::Arc;

use cm_chat_proto::Timestamp;
use cm_model::Provider;
use cm_remote::api::{NotificationKind, PhoneCapability};
use cm_remote::{PushMessage, PushTarget, PushTrigger};
use sha2::{Digest, Sha256};
use tokio::sync::broadcast;

use super::link::short_phone;
use super::push_prefs::prefs_of;
use super::{Actor, Internal};
use crate::remote::accounts::{AlertEvent, QuotaAlert, whose};
use crate::remote::push::send::{OutgoingPush, PushKind, QUOTA_TTL};
use crate::remote::push::{collapse, quota_words};
use crate::remote::secrets::PhoneId;

/// The push state of a phone the server said has no push token.
const UNREGISTERED: &str = "unregistered";

pub(super) async fn next_quota_alert(
    alerts: &mut Option<broadcast::Receiver<QuotaAlert>>,
) -> Result<QuotaAlert, broadcast::error::RecvError> {
    match alerts {
        Some(alerts) => alerts.recv().await,
        None => std::future::pending().await,
    }
}

impl Actor {
    pub(super) fn on_quota_alert(
        &mut self,
        alert: Result<QuotaAlert, broadcast::error::RecvError>,
    ) {
        match alert {
            Ok(alert) => self.push_quota(&alert),
            Err(broadcast::error::RecvError::Lagged(skipped)) => {
                tracing::warn!(skipped, "notifications missed usage limits");
            }
            Err(broadcast::error::RecvError::Closed) => self.quota_alerts = None,
        }
    }

    fn push_quota(&mut self, alert: &QuotaAlert) {
        let Some(pairings) = self.pairings() else {
            return;
        };
        let tag = collapse::collapse_tag(
            pairings.collapse_salt.as_slice(),
            &pairings.computer_id,
            &subject(alert),
        );
        let computer_id = pairings.computer_id;
        let window = alert.kind.as_str();
        let (provider, _) = whose(window);
        let until = alert.event.until();
        let (kind, trigger) = match alert.event {
            AlertEvent::Reached { .. } | AlertEvent::ReachedUndated => (
                NotificationKind::QuotaReached,
                PushTrigger::QuotaReached {
                    window,
                    until_millis: until.and_then(|at| u64::try_from(at.as_millisecond()).ok()),
                },
            ),
            AlertEvent::Restored => (
                NotificationKind::QuotaRestored,
                PushTrigger::QuotaRestored { window },
            ),
        };
        let computer = self.shared.machine.name();
        let zone = jiff::tz::TimeZone::system();
        let phones: Vec<PhoneId> = self
            .rows
            .iter()
            .filter(|(phone, row)| {
                row.push_state != UNREGISTERED
                    && pairings.phones.contains_key(phone)
                    && knows(&row.features, provider)
            })
            .map(|(phone, _)| *phone)
            .collect();
        for phone in phones {
            let (Some(row), Some(keys)) = (
                self.rows.get(&phone),
                self.pairings()
                    .and_then(|pairings| pairings.phones.get(&phone)),
            ) else {
                continue;
            };
            let prefs = self
                .shared
                .notes
                .prefs(phone)
                .unwrap_or_else(|| prefs_of(row));
            let capabilities = self.capabilities(phone);
            if !prefs.wants(kind) || !capabilities.contains(PhoneCapability::View) {
                continue;
            }
            let now = Timestamp::now();
            let target = PushTarget {
                computer: computer_id,
                account: alert.account.as_uuid().into_bytes(),
                conversation: None,
                provider: cm_proto::provider::wire(provider),
                title: &alert.name,
                collapse_tag: &tag,
                created_at_millis: u64::try_from(now.as_millisecond()).unwrap_or_default(),
                capabilities: &capabilities,
            };
            let built = PushMessage::build(trigger, &target, &prefs, |_, language| {
                quota_words::fallback(window, alert.event, language, &computer, now, &zone)
            });
            let message = match built {
                Ok(Some(message)) => message,
                Ok(None) => continue,
                Err(error) => {
                    tracing::warn!(%error, "a usage limit's notification could not be built");
                    continue;
                }
            };
            let sealed = match message.seal(keys.push.current()) {
                Ok(sealed) => sealed,
                Err(error) => {
                    tracing::warn!(%error, "a usage limit's notification could not be sealed");
                    continue;
                }
            };
            let outgoing = OutgoingPush::new(
                keys.device,
                PushKind::Alert,
                message.collapse_id.clone(),
                sealed,
                QUOTA_TTL,
            );
            tracing::debug!(phone = %short_phone(phone), kind = ?message.kind, "a usage limit's notification goes out");
            let server = Arc::clone(&self.server);
            let internal = self.internal.clone();
            tokio::spawn(async move {
                let result = server.push(&outgoing).await;
                let _ = internal.send(Internal::Pushed {
                    phone,
                    alert: None,
                    result,
                });
            });
        }
    }
}

/// Whether an app that can do `features` knows `provider`: an older one would take its limits for
/// Claude's.
pub(super) fn knows(features: &[String], provider: Provider) -> bool {
    provider.is_claude() || features.iter().any(|feature| feature == provider.as_str())
}

/// The UUID-sized subject of an account's window, keyed by the collapse salt like a
/// conversation's: nobody outside can tell which account or window it is.
fn subject(alert: &QuotaAlert) -> [u8; 16] {
    let mut hash = Sha256::new();
    hash.update(b"cm quota\0");
    hash.update(alert.account.as_uuid().as_bytes());
    hash.update(alert.kind.as_bytes());
    let digest = hash.finalize();
    let mut subject = [0u8; 16];
    subject.copy_from_slice(&digest[..16]);
    subject
}

#[cfg(test)]
mod tests {
    use cm_remote::api::PhoneFeature;

    use super::*;

    #[test]
    fn each_account_and_window_has_a_subject_of_its_own() {
        let account = cm_model::InstanceId::generate();
        let alert = |kind: &str, event| QuotaAlert {
            account,
            name: "Work".to_owned(),
            kind: kind.to_owned(),
            event,
        };
        let reached = subject(&alert(
            "five_hour",
            AlertEvent::Reached {
                until: Timestamp::UNIX_EPOCH,
            },
        ));
        assert_eq!(reached, subject(&alert("five_hour", AlertEvent::Restored)));
        assert_ne!(reached, subject(&alert("seven_day", AlertEvent::Restored)));
        assert_ne!(reached, account.as_uuid().into_bytes());
    }

    #[test]
    fn an_app_hears_of_the_providers_it_knows() {
        let word = |feature: PhoneFeature| {
            let word = serde_json::to_value(feature).unwrap();
            word.as_str().unwrap().to_owned()
        };
        let older = [word(PhoneFeature::Crew4)];
        assert!(knows(&older, Provider::Claude) && !knows(&older, Provider::Codex));
        let newer = [word(PhoneFeature::Crew4), word(PhoneFeature::Codex)];
        assert!(knows(&newer, Provider::Claude) && knows(&newer, Provider::Codex));
    }
}
