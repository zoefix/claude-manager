//! Each phone's notification preferences: what it told its sessions is saved with its row, so
//! that what a phone gets before it says them again in this daemon's life is what it said last.

use cm_remote::api::{NotificationKind, NotificationPrefs};
use cm_store::RemotePhoneRecord;

use super::Actor;

/// The push state of a phone that told its preferences since.
const REGISTERED: &str = "registered";

impl Actor {
    /// Saves the preferences phones told their sessions; telling them registers push again. Saves
    /// too what each phone's app said it can do, for the settings.
    pub(super) async fn save_prefs(&mut self) {
        for phone in self.shared.notes.take_changed() {
            let (Some(prefs), Some(row)) =
                (self.shared.notes.prefs(phone), self.rows.get_mut(&phone))
            else {
                continue;
            };
            let is_said_otherwise = row.language.as_deref() != Some(prefs.language.as_str())
                || row.notify_detailed != prefs.is_detailed;
            row.notify_needs_you = prefs.wants(NotificationKind::NeedsYou);
            row.notify_finished = prefs.wants(NotificationKind::Finished);
            row.notify_failed = prefs.wants(NotificationKind::Failed);
            row.notify_quota_reached = prefs.wants(NotificationKind::QuotaReached);
            row.notify_quota_restored = prefs.wants(NotificationKind::QuotaRestored);
            row.notify_detailed = prefs.is_detailed;
            row.language = Some(prefs.language.clone());
            row.push_state = REGISTERED.to_owned();
            let row = row.clone();
            if is_said_otherwise {
                self.force_live();
            }
            if let Err(error) = self.keep.save_phone(row).await {
                tracing::warn!(code = %error.code, "could not save a phone's notification preferences");
            }
        }
        for (phone, features) in self.shared.notes.take_features() {
            let Some(row) = self.rows.get_mut(&phone) else {
                continue;
            };
            if row.features == features {
                continue;
            }
            row.features = features;
            let row = row.clone();
            self.poke_live();
            if let Err(error) = self.keep.save_phone(row).await {
                tracing::warn!(code = %error.code, "could not save what a phone's app can do");
            }
        }
    }
}

/// What a phone gets before it said its preferences in this daemon's life: what it said last,
/// as kept with its row; without detail until it ever said.
pub(super) fn prefs_of(row: &RemotePhoneRecord) -> NotificationPrefs {
    let kinds = [
        (row.notify_needs_you, NotificationKind::NeedsYou),
        (row.notify_finished, NotificationKind::Finished),
        (row.notify_failed, NotificationKind::Failed),
        (row.notify_quota_reached, NotificationKind::QuotaReached),
        (row.notify_quota_restored, NotificationKind::QuotaRestored),
    ]
    .into_iter()
    .filter_map(|(is_wanted, kind)| is_wanted.then_some(kind))
    .collect();
    NotificationPrefs {
        language: row.language.clone().unwrap_or_else(|| "en".to_owned()),
        is_detailed: row.notify_detailed,
        kinds,
    }
}
