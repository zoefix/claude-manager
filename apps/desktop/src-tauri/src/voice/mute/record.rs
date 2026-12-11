//! What the app muted, kept in a file until it is turned back on, so that a crash or a forced
//! quit while recording is undone at the next start. A list: an output device unplugged while
//! muted waits there for its return while later recordings mute others.

use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

const MAX_FILE_BYTES: u64 = 8 * 1024;
const MAX_DEVICE_CHARS: usize = 512;
const MAX_ELEMENTS: usize = 64;
/// Devices waiting at most; the oldest are dropped past this.
pub(crate) const MAX_RECORDS: usize = 16;

/// The mute controls the app switched on, on one output device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Record {
    /// macOS: the device's UID; Windows: the endpoint's id.
    pub(crate) device: String,
    /// macOS: the elements whose mute was off; Windows: empty, an endpoint has one switch.
    pub(crate) elements: Vec<u32>,
}

impl Record {
    fn is_valid(&self) -> bool {
        !self.device.is_empty()
            && self.device.chars().count() <= MAX_DEVICE_CHARS
            && !self.device.chars().any(char::is_control)
            && self.elements.len() <= MAX_ELEMENTS
    }
}

/// Where the records wait while their output is muted.
pub(crate) trait Store: Send {
    fn load(&self) -> Vec<Record>;
    /// Replaces what is kept; nothing left removes the file.
    fn save(&self, records: &[Record]) -> io::Result<()>;
}

/// The record as a file in the app's data folder.
pub(crate) struct FileStore {
    path: PathBuf,
}

impl FileStore {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// Next to the app's other records (`app-update`); `None` when there is no data folder.
    pub(crate) fn in_data_folder() -> Option<Self> {
        let paths = cm_platform::Paths::from_env().ok()?;
        Some(Self::new(
            paths.data_dir().join("app-voice").join("muted-output.json"),
        ))
    }
}

impl Store for FileStore {
    fn load(&self) -> Vec<Record> {
        let mut bytes = Vec::new();
        let file = match fs::File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
            Err(error) => {
                tracing::warn!(%error, "could not read what voice input muted");
                return Vec::new();
            }
        };
        if let Err(error) = file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes) {
            tracing::warn!(%error, "could not read what voice input muted");
            return Vec::new();
        }
        let records = if bytes.len() as u64 > MAX_FILE_BYTES {
            None
        } else {
            serde_json::from_slice::<Vec<Record>>(&bytes)
                .ok()
                .filter(|records| {
                    records.len() <= MAX_RECORDS && records.iter().all(Record::is_valid)
                })
        };
        records.unwrap_or_else(|| {
            tracing::warn!("what voice input muted was recorded unreadably; forgetting it");
            self.remove();
            Vec::new()
        })
    }

    fn save(&self, records: &[Record]) -> io::Result<()> {
        if records.is_empty() {
            self.remove();
            return Ok(());
        }
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        let bytes = serde_json::to_vec(records).map_err(io::Error::other)?;
        let partial = self.path.with_extension("json.partial");
        fs::write(&partial, bytes)?;
        fs::rename(&partial, &self.path)
    }
}

impl FileStore {
    fn remove(&self) {
        if let Err(error) = fs::remove_file(&self.path)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "could not forget what voice input muted");
        }
    }
}

/// No data folder: nothing survives the app.
pub(crate) struct NoStore;

impl Store for NoStore {
    fn load(&self) -> Vec<Record> {
        Vec::new()
    }

    fn save(&self, _records: &[Record]) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> Record {
        Record {
            device: "BuiltInSpeakerDevice".into(),
            elements: vec![0],
        }
    }

    #[test]
    fn keeps_the_records_until_none_are_left() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("app-voice").join("muted-output.json");
        let store = FileStore::new(path.clone());
        assert_eq!(store.load(), []);
        let other = Record {
            device: "AirPods".into(),
            elements: vec![1, 2],
        };
        store.save(&[record(), other.clone()]).unwrap();
        assert_eq!(store.load(), [record(), other]);
        store.save(&[]).unwrap();
        assert!(!path.exists());
        assert_eq!(store.load(), []);
        // Nothing to remove is fine.
        store.save(&[]).unwrap();
    }

    #[test]
    fn forgets_records_it_cannot_trust() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("muted-output.json");
        let store = FileStore::new(path.clone());
        let many: Vec<String> = (0..=MAX_RECORDS)
            .map(|index| format!(r#"{{"device":"d{index}","elements":[0]}}"#))
            .collect();
        for bad in [
            "not json".to_owned(),
            r#"{"device":"x","elements":[0]}"#.to_owned(),
            r#"[{"device":"","elements":[]}]"#.to_owned(),
            r#"[{"device":"a\nb","elements":[0]}]"#.to_owned(),
            r#"[{"device":"x","elements":[0],"other":1}]"#.to_owned(),
            format!(
                r#"[{{"device":"{}","elements":[]}}]"#,
                "x".repeat(MAX_DEVICE_CHARS + 1)
            ),
            format!(
                r#"[{{"device":"x","elements":{:?}}}]"#,
                vec![0; MAX_ELEMENTS + 1]
            ),
            format!("[{}]", many.join(",")),
            format!(r#"[{{"device":"{}","elements":[]}}]"#, "x".repeat(9_000)),
        ] {
            fs::write(&path, &bad).unwrap();
            assert_eq!(store.load(), [], "{bad:.40}");
            assert!(!path.exists(), "{bad:.40}");
        }
    }

    #[test]
    fn reads_the_wire_names() {
        let records: Vec<Record> =
            serde_json::from_str(r#"[{"device":"{0.0.0.00000000}.{abc}","elements":[]}]"#).unwrap();
        assert!(records[0].is_valid());
        assert_eq!(
            serde_json::to_value(record()).unwrap(),
            serde_json::json!({"device": "BuiltInSpeakerDevice", "elements": [0]})
        );
    }
}
