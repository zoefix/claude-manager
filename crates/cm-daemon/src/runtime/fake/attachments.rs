//! Files attached to messages in a simulated account: nothing is written, the newest are
//! remembered in memory under the paths a real account's Linux would give them.

use bytes::Bytes;
use cm_instance::{InstanceError, attachment_space_needed};
use cm_proto::ApiError;

use super::desktop::FAKE_HOME;
use super::{FakeAccount, lock};
use crate::runtime::real::mapping;

const KEPT: usize = 8;

impl FakeAccount {
    pub(crate) fn save_attachment(
        &self,
        folder: &str,
        name: &str,
        content: Bytes,
    ) -> Result<String, ApiError> {
        self.ensure_running()?;
        let free = lock(&self.runtime.free_space).get(&self.id).copied();
        let needed = attachment_space_needed(content.len());
        if let Some(available) = free.filter(|available| *available < needed) {
            let full = InstanceError::NotEnoughLinuxDisk { available, needed };
            return Err(mapping::instance_error(full, &self.command()));
        }
        let path = format!("{FAKE_HOME}/.cache/cm/attachments/{folder}/{name}");
        let mut attachments = lock(&self.runtime.attachments);
        let kept = attachments.entry(self.id).or_default();
        if kept.len() == KEPT {
            kept.remove(0);
        }
        kept.push((path.clone(), content));
        Ok(path)
    }

    /// Leaves the simulated disk with `bytes` free for the files to come.
    pub(crate) fn set_free_space(&self, bytes: u64) {
        lock(&self.runtime.free_space).insert(self.id, bytes);
    }

    /// The files remembered, oldest first.
    pub(crate) fn attachments(&self) -> Vec<(String, Bytes)> {
        lock(&self.runtime.attachments)
            .get(&self.id)
            .cloned()
            .unwrap_or_default()
    }
}
