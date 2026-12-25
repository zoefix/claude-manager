//! Finding accounts from the references clients send.

use cm_model::{Instance, InstanceRef};
use cm_proto::ApiError;

use crate::daemon::Daemon;
use crate::instance::InstanceHandle;

const MAX_REFERENCE_LEN: usize = 200;

/// Resolves a UUID, slot (`2`), command (`claude2`, `codex2`), or name.
pub(crate) async fn instance(daemon: &Daemon, reference: &str) -> Result<Instance, ApiError> {
    if reference.len() > MAX_REFERENCE_LEN {
        return Err(ApiError::invalid_request(
            "the account reference is too long",
        ));
    }
    let parsed = InstanceRef::parse(reference);
    let found = daemon
        .store
        .call(move |store| match parsed {
            InstanceRef::Id(id) => store.instance(id),
            InstanceRef::Slot(slot) => store.instance_by_slot(slot),
            InstanceRef::NameOrSlot(name, slot) => match store.instance_by_name(&name)? {
                Some(named) => Ok(Some(named)),
                None => store.instance_by_slot(slot),
            },
            InstanceRef::Name(name) => store.instance_by_name(&name),
        })
        .await?;
    found.ok_or_else(|| ApiError::not_found("account", reference.trim()))
}

pub(crate) async fn instances(
    daemon: &Daemon,
    references: &[String],
) -> Result<Vec<Instance>, ApiError> {
    let mut found: Vec<Instance> = Vec::with_capacity(references.len());
    for reference in references {
        let instance = instance(daemon, reference).await?;
        if !found.iter().any(|known| known.id == instance.id) {
            found.push(instance);
        }
    }
    Ok(found)
}

/// The account and its actor.
pub(crate) async fn handle(
    daemon: &Daemon,
    reference: &str,
) -> Result<(Instance, InstanceHandle), ApiError> {
    let instance = instance(daemon, reference).await?;
    let handle = daemon
        .instances
        .get(instance.id)
        .ok_or_else(|| ApiError::not_found("account", reference.trim()))?;
    Ok((instance, handle))
}
