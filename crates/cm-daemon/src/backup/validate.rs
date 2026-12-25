//! Checks on a decrypted backup that its types alone can't express: references, uniqueness,
//! and ranges. The encryption already proves the file is unaltered, so a failure means it was
//! made by something other than Claude Manager, or by a buggy version.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use cm_model::{MAX_FOLDERS, Preferences, ProxyId};

use super::error::BackupError;
use super::file::is_plain_absolute;
use super::format::{BackupProxy, Payload};
use super::plan::name_key;
use crate::proxy_route::MAX_FRONTS;

impl Payload {
    pub(super) fn check(&self) -> Result<(), BackupError> {
        let proxies = unique(
            self.proxies.iter().map(|proxy| proxy.id),
            "two proxy servers share an id",
        )?;
        unique(
            self.proxies
                .iter()
                .map(|proxy| name_key(proxy.name.as_str())),
            "two proxy servers share a name",
        )?;
        for credentials in self
            .proxies
            .iter()
            .filter_map(|proxy| proxy.credentials.as_ref())
        {
            credentials.validate().map_err(BackupError::rule(
                "a proxy server's credentials are out of range",
            ))?;
        }
        for proxy in &self.proxies {
            let is_consistent = match &proxy.core {
                // Only a SOCKS5 server works without a node.
                None => proxy.protocol.is_native(),
                Some(core) => proxy.credentials.is_none() && core.is_node_of(proxy.protocol)?,
            };
            if !is_consistent {
                return Err(BackupError::invalid(
                    "a proxy server's protocol does not match its settings",
                ));
            }
            if proxy.needed_version() > self.version {
                return Err(BackupError::invalid(
                    "a proxy server needs a newer version of the backup format",
                ));
            }
            if proxy
                .detail
                .as_deref()
                .is_some_and(|detail| !cm_model::Proxy::is_valid_detail(detail))
            {
                return Err(BackupError::invalid(
                    "a proxy server's description is invalid",
                ));
            }
        }
        self.check_fronts()?;

        let instances = unique(
            self.instances.iter().map(|instance| instance.id),
            "two accounts share an id",
        )?;
        unique(
            self.instances.iter().map(|instance| instance.slot),
            "two accounts share a slot",
        )?;
        unique(
            self.instances
                .iter()
                .map(|instance| name_key(instance.name.as_str())),
            "two accounts share a name",
        )?;
        for instance in &self.instances {
            if instance.slot >= self.next_slot {
                return Err(BackupError::invalid(
                    "an account's slot is not below the next slot",
                ));
            }
            instance
                .resources
                .validate()
                .map_err(BackupError::rule("an account's resources are out of range"))?;
            if let Some(hardware) = &instance.hardware {
                hardware.validate().map_err(|_| {
                    BackupError::invalid("an account's hardware profile is invalid")
                })?;
            }
            if !instance.has_claude && !instance.has_codex {
                return Err(BackupError::invalid(
                    "an account has neither Claude nor Codex",
                ));
            }
            if instance.needed_version() > self.version {
                return Err(BackupError::invalid(
                    "an account needs a newer version of the backup format",
                ));
            }
            if instance.proxy_id.is_some_and(|id| !proxies.contains(&id)) {
                return Err(BackupError::invalid(
                    "an account uses a proxy server that is not in the backup",
                ));
            }
        }

        if !crate::port_forward::archive::valid(&self.port_forwards, &instances) {
            return Err(BackupError::invalid("invalid TCP forwarding rules"));
        }
        if self.folders.len() > MAX_FOLDERS {
            return Err(BackupError::invalid("there are too many shared folders"));
        }
        unique(
            self.folders.iter().map(|folder| folder.path.as_str()),
            "a shared folder is listed twice",
        )?;
        for folder in &self.folders {
            if !is_plain_absolute(&folder.path) {
                return Err(BackupError::invalid(
                    "a shared folder's path is not absolute",
                ));
            }
            if folder.accounts.iter().any(|id| !instances.contains(id)) {
                return Err(BackupError::invalid(
                    "a folder is shared with an account that is not in the backup",
                ));
            }
            if let Some(Some(writer)) = folder.writer
                && !folder.accounts.contains(&writer)
            {
                return Err(BackupError::invalid(
                    "a folder's writer is not among the accounts that see it",
                ));
            }
            if let Some(read_only) = &folder.read_only
                && read_only.iter().any(|id| !folder.accounts.contains(id))
            {
                return Err(BackupError::invalid(
                    "a folder is read-only for an account that does not see it",
                ));
            }
        }
        self.preferences_over(&Preferences::default()).map(drop)
    }

    /// Every proxy that goes through others finds them all here: restored without one of them,
    /// it would be dialed past it.
    fn check_fronts(&self) -> Result<(), BackupError> {
        let proxies: HashMap<ProxyId, &BackupProxy> =
            self.proxies.iter().map(|proxy| (proxy.id, proxy)).collect();
        for proxy in &self.proxies {
            let mut passed = vec![proxy.id];
            let mut last = proxy;
            while let Some(id) = last.front {
                let Some(front) = proxies.get(&id).copied() else {
                    return Err(BackupError::invalid(
                        "a proxy server goes through one that is not in the backup",
                    ));
                };
                if last.is_hidden() || front.is_hidden() {
                    return Err(BackupError::invalid("a route has a hidden proxy server"));
                }
                if passed.contains(&id) {
                    return Err(BackupError::invalid("a proxy server goes through itself"));
                }
                if passed.len() > MAX_FRONTS {
                    return Err(BackupError::invalid(
                        "a proxy server goes through too many others",
                    ));
                }
                passed.push(id);
                last = front;
            }
        }
        Ok(())
    }
}

impl BackupProxy {
    /// Backups leave hidden proxies out; one made by hand may hold the row of one.
    fn is_hidden(&self) -> bool {
        (self.host.clone(), self.port) == cm_store::hidden_proxy_address()
    }
}

fn unique<T: Eq + Hash>(
    items: impl Iterator<Item = T>,
    reason: &'static str,
) -> Result<HashSet<T>, BackupError> {
    let mut seen = HashSet::new();
    for item in items {
        if !seen.insert(item) {
            return Err(BackupError::invalid(reason));
        }
    }
    Ok(seen)
}

#[cfg(test)]
mod tests {
    use cm_model::InstanceId;
    use serde_json::json;

    use crate::backup::error::BackupError;
    use crate::backup::fixtures::{decode_value, json_of, payload};

    #[test]
    fn inconsistent_contents_are_damage() {
        let original = json_of(&payload());
        let broken = |change: &dyn Fn(&mut serde_json::Value)| {
            let mut json = original.clone();
            change(&mut json);
            matches!(decode_value(&json), Err(BackupError::Corrupt(_)))
        };
        assert!(broken(&|json| json["nextSlot"] = json!(2)));
        assert!(broken(&|json| json["proxies"] = json!([])));
        assert!(broken(
            &|json| json["folders"][0]["accounts"] = json!([InstanceId::generate()])
        ));
        assert!(broken(
            &|json| json["folders"][0]["path"] = json!("relative/path")
        ));
        assert!(broken(
            &|json| json["folders"][0]["writer"] = json!(InstanceId::generate())
        ));
        assert!(broken(
            &|json| json["folders"][0]["readOnly"] = json!([InstanceId::generate()])
        ));
        assert!(broken(
            &|json| json["instances"][0]["resources"]["cpus"] = json!(0)
        ));
        assert!(broken(
            &|json| json["instances"][0]["hardware"]["version"] = json!(255)
        ));
        assert!(broken(
            &|json| json["instances"][0]["hardware"]["system"]["serial"] = json!("bad\nserial")
        ));
        assert!(broken(
            &|json| json["instances"][0]["name"] = json!("claude7")
        ));
        assert!(broken(
            &|json| json["preferences"]["idleStopMinutes"] = json!(99_999)
        ));
        assert!(broken(&|json| {
            let copy = json["instances"][0].clone();
            json["instances"].as_array_mut().unwrap().push(copy);
        }));
    }

    #[test]
    fn errors_never_quote_the_contents() {
        let mut json = json_of(&payload());
        json["proxies"][0]["credentials"]["password"] = json!(73_190_731_907_u64);
        let error = decode_value(&json).unwrap_err();
        let chain = crate::errors::Chain(&error).to_string();
        assert!(!chain.contains("73190731907"), "{chain}");
    }
}
