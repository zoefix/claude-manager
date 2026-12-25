//! How the computer reads, inside a phone's request, the types it also sends: those stay lenient
//! for older phones, so here their fields and words are held to this version's.

use cm_chat_proto::InstanceId;
use serde::de::Error;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use super::project::CrewAvatar;
use super::worker::CrewWorkerRef;

fn only<E: Error>(fields: &Map<String, Value>, allowed: &[&str]) -> Result<(), E> {
    match fields.keys().find(|key| !allowed.contains(&key.as_str())) {
        Some(_) => Err(E::custom("a field this version does not know")),
        None => Ok(()),
    }
}

pub(crate) fn worker<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<CrewWorkerRef, D::Error> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    enum Named {
        Account(InstanceId),
        Codex(InstanceId),
        Agent(String),
    }
    match Named::deserialize(deserializer)? {
        Named::Account(id) => Ok(CrewWorkerRef::Account(id)),
        Named::Codex(id) => Ok(CrewWorkerRef::Codex(id)),
        Named::Agent(id) if cm_chat_proto::limits::is_valid_key(&id) => {
            Ok(CrewWorkerRef::Agent(id))
        }
        Named::Agent(_) => Err(D::Error::custom("not an agent's id")),
    }
}

pub(crate) fn avatar<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<CrewAvatar>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    if let Some(fields) = value.as_object() {
        let allowed: &[&str] = match fields.get("kind").and_then(Value::as_str) {
            Some("icon") => &["kind", "icon", "color"],
            Some("text") => &["kind", "text", "color"],
            Some("image") => &["kind", "version"],
            _ => return Err(D::Error::custom("not a look this version knows")),
        };
        only(fields, allowed)?;
    }
    let avatar: CrewAvatar = serde_json::from_value(value).map_err(D::Error::custom)?;
    if avatar.is_known() {
        Ok(Some(avatar))
    } else {
        Err(D::Error::custom("not a look this version knows"))
    }
}
