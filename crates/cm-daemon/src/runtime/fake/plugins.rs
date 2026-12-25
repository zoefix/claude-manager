//! Receiver plugins in a simulated account: kept in memory per account, across its starts as
//! Linux keeps them on its disk. Packages are checked as Linux checks them; nothing runs.

use cm_instance::{InstallOutcome, InstalledPlugin, PluginPackage, PluginState, RemoveOutcome};
use cm_proto::{ApiError, ErrorCode};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{FakeAccount, lock};

impl FakeAccount {
    pub(crate) fn receiver_plugins(&self) -> Result<Vec<InstalledPlugin>, ApiError> {
        self.ensure_running()?;
        Ok(lock(&self.runtime.plugins)
            .get(&self.id)
            .cloned()
            .unwrap_or_default())
    }

    pub(crate) fn install_receiver_plugin(
        &self,
        plugin: &PluginPackage,
    ) -> Result<InstallOutcome, ApiError> {
        self.ensure_running()?;
        let digest: String = Sha256::digest(&plugin.zip)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let refused = if digest != plugin.sha256 {
            Some("the package does not match its SHA-256".to_owned())
        } else {
            crate::monitoring::plugins::check_package(&plugin.zip)
                .err()
                .map(|error| error.to_string())
        };
        let (state, exit_code, output) = match &refused {
            Some(reason) => (PluginState::Failed, None, reason.clone()),
            None => (PluginState::Installed, Some(0), String::new()),
        };
        let mut plugins = lock(&self.runtime.plugins);
        let installed = plugins.entry(self.id).or_default();
        installed.retain(|present| present.id != plugin.id);
        installed.push(InstalledPlugin {
            id: plugin.id,
            name: plugin.name.clone(),
            sha256: plugin.sha256.clone(),
            state,
            exit_code,
            output: output.clone(),
        });
        Ok(match refused {
            Some(_) => InstallOutcome::Failed { exit_code, output },
            None => InstallOutcome::Installed,
        })
    }

    pub(crate) fn remove_receiver_plugin(&self, id: Uuid) -> Result<RemoveOutcome, ApiError> {
        self.ensure_running()?;
        if let Some(installed) = lock(&self.runtime.plugins).get_mut(&self.id) {
            installed.retain(|present| present.id != id);
        }
        Ok(RemoveOutcome::Removed)
    }

    pub(super) fn ensure_running(&self) -> Result<(), ApiError> {
        if self.setup.borrow().is_some() {
            Ok(())
        } else {
            Err(ApiError::new(
                ErrorCode::InstanceNotRunning,
                "the simulated account is not running",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use bytes::Bytes;
    use cm_model::InstanceId;
    use cm_proto::SetupState;
    use tokio::sync::watch;

    use super::*;
    use crate::children::ChildRegistry;
    use crate::monitoring::plugins::package_testing::minimal;
    use crate::runtime::fake::FakeRuntime;

    fn account(runtime: &Arc<FakeRuntime>, id: InstanceId) -> FakeAccount {
        FakeAccount {
            runtime: Arc::clone(runtime),
            id,
            command: "claude1".into(),
            report: Arc::new(Box::new(|_| {})),
            setup: watch::Sender::new(Some(SetupState::Done)),
            has_claude: watch::Sender::new(true),
            codex: crate::runtime::fake::codex::Now::new(false),
        }
    }

    fn package(name: &str, zip: Vec<u8>) -> PluginPackage {
        let sha256 = Sha256::digest(&zip)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        PluginPackage {
            id: Uuid::new_v4(),
            name: name.to_owned(),
            sha256,
            zip: Bytes::from(zip),
        }
    }

    #[test]
    fn keeps_plugins_per_account_across_starts() {
        let runtime = Arc::new(FakeRuntime::new(
            Duration::from_millis(10),
            ChildRegistry::new(std::env::temp_dir().join("cm-fake-plugins-unused")),
        ));
        let id = InstanceId::generate();
        let work = account(&runtime, id);
        let plugin = package("cm-report", minimal("echo hi\n"));
        assert_eq!(
            work.install_receiver_plugin(&plugin).unwrap(),
            InstallOutcome::Installed
        );
        let broken = package("broken", b"not a zip".to_vec());
        assert!(matches!(
            work.install_receiver_plugin(&broken).unwrap(),
            InstallOutcome::Failed { .. }
        ));
        let states: Vec<_> = work
            .receiver_plugins()
            .unwrap()
            .into_iter()
            .map(|plugin| (plugin.name, plugin.state))
            .collect();
        assert_eq!(
            states,
            [
                ("cm-report".to_owned(), PluginState::Installed),
                ("broken".to_owned(), PluginState::Failed)
            ]
        );
        let other = account(&runtime, InstanceId::generate());
        assert!(other.receiver_plugins().unwrap().is_empty());
        assert_eq!(
            account(&runtime, id)
                .remove_receiver_plugin(broken.id)
                .unwrap(),
            RemoveOutcome::Removed
        );
        assert_eq!(work.receiver_plugins().unwrap().len(), 1);
        work.setup.send_replace(None);
        assert_eq!(
            work.receiver_plugins().unwrap_err().code,
            ErrorCode::InstanceNotRunning
        );
    }
}
