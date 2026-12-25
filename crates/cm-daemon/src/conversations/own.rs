//! An account's own conversations with Claude go with its Claude when the person deletes the
//! records too: what this computer keeps of them, the last list Linux gave, and what the app keeps
//! beside each. Those in shared folders are of every account that sees the folder, and stay.

use std::collections::HashSet;
use std::io;
use std::path::Path;

use cm_model::InstanceId;
use cm_proto::ApiError;

use super::index::{forget_guests, pause_host_reads};
use super::labels::changed;
use crate::account_files::erase_folders;
use crate::daemon::Daemon;
use crate::errors::internal;

/// The projects only this account sees (`cm_instance::DataPaths`). Last of the folders to go: until
/// then it tells which conversations they are.
const PRIVATE: &str = "conversations";
/// With what earlier versions kept, and what was set aside as the conversations went to the
/// library.
const FOLDERS: [&str; 3] = ["host-project-sessions", "conversations-merged", PRIVATE];

/// Linux has none of them any more, and does not see the folders either.
pub(crate) async fn delete_own(daemon: &Daemon, id: InstanceId) -> Result<(), ApiError> {
    let private = daemon.paths.instance_dir(id).join(PRIVATE);
    let mut sessions = tokio::task::spawn_blocking(move || sessions_in(&private))
        .await
        .map_err(|error| internal("reading an account's conversations stopped", &error))?
        .map_err(|error| internal("could not read an account's conversations", &error))?;
    {
        let _reads = pause_host_reads(daemon, id).await;
        erase_folders(daemon, id, &FOLDERS).await?;
    }
    sessions.extend(forget_guests(daemon, id).await?);
    let count = sessions.len();
    super::between::forget(daemon, id, sessions.clone()).await;
    let sessions: Vec<String> = sessions.into_iter().collect();
    daemon
        .store
        .call(move |store| store.forget_claude(id, &sessions))
        .await?;
    changed(daemon, id).await?;
    tracing::info!(instance = %id, count, "deleted an account's own conversations with Claude");
    Ok(())
}

/// The conversations in the projects of `folder`. Blocking.
fn sessions_in(folder: &Path) -> io::Result<HashSet<String>> {
    let mut sessions = HashSet::new();
    for project in entries(folder)? {
        for file in entries(&project?.path())? {
            let name = file?.file_name();
            sessions.extend(
                name.to_str()
                    .and_then(cm_conversations::session_of)
                    .map(str::to_ascii_lowercase),
            );
        }
    }
    Ok(sessions)
}

/// None where there is no folder.
fn entries(
    folder: &Path,
) -> io::Result<impl Iterator<Item = io::Result<std::fs::DirEntry>> + use<>> {
    let found = match std::fs::read_dir(folder) {
        Ok(found) => Some(found),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            None
        }
        Err(error) => return Err(error),
    };
    Ok(found.into_iter().flatten())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_conversations_are_those_of_every_project() {
        let dir = tempfile::tempdir().unwrap();
        let private = dir.path().join(PRIVATE);
        assert!(sessions_in(&private).unwrap().is_empty(), "never made");
        let first = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
        let second = "1C8D7A3F-9E2B-4D4C-8F60-2B3C4D5E6F70";
        for (project, name) in [
            ("-Users-me-app", format!("{first}.jsonl")),
            ("-Users-me-app", "notes.txt".to_owned()),
            ("-home-me-work", format!("{second}.jsonl")),
        ] {
            let project = private.join(project);
            std::fs::create_dir_all(project.join(first)).unwrap();
            std::fs::write(project.join(name), "{}").unwrap();
        }
        std::fs::write(private.join("sessions-index.json"), "{}").unwrap();
        let expected = HashSet::from([first.to_owned(), second.to_ascii_lowercase()]);
        assert_eq!(sessions_in(&private).unwrap(), expected);
    }
}
