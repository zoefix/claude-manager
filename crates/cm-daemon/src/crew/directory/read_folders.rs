//! Folders members may read without asking (`memberReadFolders`, the person's only): each a
//! whole path without `..` to a folder there is, its links resolved, inside the project's folders
//! or a shared folder. Reading them is a convention members are told, not a sandbox.

use std::path::{Component, Path, PathBuf};

use cm_proto::{ApiError, MAX_CREW_FOLDER_CHARS, MAX_CREW_READ_FOLDERS};
use cm_store::FolderRecord;

use super::validate::invalid;
use crate::mcp::is_within;
use crate::teams::validate::plain;

const FIELD: &str = "memberReadFolders";

/// The folders as they are kept: resolved, without repeats; empty lines are none. Blocking.
pub(super) fn checked(
    folders: &[String],
    project: &[String],
    shared: &[FolderRecord],
) -> Result<Vec<String>, ApiError> {
    if folders.len() > MAX_CREW_READ_FOLDERS {
        return Err(invalid(
            FIELD,
            "too_many",
            format!("members may read at most {MAX_CREW_READ_FOLDERS} folders"),
        )
        .with_param("limit", MAX_CREW_READ_FOLDERS));
    }
    let mut kept: Vec<String> = Vec::with_capacity(folders.len());
    for folder in folders.iter().map(|folder| folder.trim()) {
        if folder.is_empty() {
            continue;
        }
        let resolved = resolved(FIELD, folder, project, shared)?
            .display()
            .to_string();
        if !kept.contains(&resolved) {
            kept.push(resolved);
        }
    }
    Ok(kept)
}

/// `folder` as members may be let read it, under `field`'s name when it may not. Blocking.
pub(in crate::crew) fn resolved(
    field: &str,
    folder: &str,
    project: &[String],
    shared: &[FolderRecord],
) -> Result<PathBuf, ApiError> {
    let shown = crate::team::stream::clean(folder, MAX_CREW_FOLDER_CHARS);
    let refused = |reason: &str, why: &str| {
        invalid(field, reason, format!("{shown}: {why}")).with_param("folder", &shown)
    };
    if folder.chars().count() > MAX_CREW_FOLDER_CHARS {
        let why = format!("a folder is at most {MAX_CREW_FOLDER_CHARS} characters");
        return Err(refused("too_long", &why).with_param("limit", MAX_CREW_FOLDER_CHARS));
    }
    let path = Path::new(folder);
    if folder.contains('\0') || !path.is_absolute() {
        return Err(refused("relative", "give the whole path, from the root"));
    }
    if path.components().any(|part| part == Component::ParentDir) {
        return Err(refused("parent", "a folder may not go up with .."));
    }
    let resolved = cm_platform::inspect_folder(path)
        .map(|info| plain(Path::new(&info.path)))
        .map_err(|_| refused("missing", "there is no such folder"))?;
    let is_inside = project
        .iter()
        .map(|own| plain(Path::new(own)))
        .chain(
            shared
                .iter()
                .map(|record| plain(Path::new(&record.folder.path))),
        )
        .any(|around| is_within(&resolved, &around));
    if !is_inside {
        return Err(refused(
            "outside",
            "it is not inside the project's folders or a shared folder",
        ));
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use cm_model::{Folder, FolderId, FolderIdentity};

    use super::*;

    fn shared(path: &Path) -> Vec<FolderRecord> {
        vec![FolderRecord {
            folder: Folder {
                id: FolderId::generate(),
                path: path.display().to_string(),
                identity: FolderIdentity {
                    file_id: 1,
                    birth_ns: 0,
                },
                created_at: jiff::Timestamp::UNIX_EPOCH,
            },
            instances: Vec::new(),
            read_only: Vec::new(),
        }]
    }

    #[test]
    fn only_folders_inside_what_the_project_uses_are_kept_resolved() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let inside = root.join("shared").join("docs");
        let outside = root.join("private");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let shared = shared(&root.join("shared"));
        let folders = vec![
            inside.display().to_string(),
            format!("  {}  ", inside.display()),
            String::new(),
        ];
        let kept = checked(&folders, &[], &shared).unwrap();
        assert_eq!(kept, [inside.display().to_string()]);
        let reason = |folder: String, project: &[String]| {
            checked(&[folder], project, &shared)
                .unwrap_err()
                .param("reason")
                .map(str::to_owned)
        };
        let outside_text = outside.display().to_string();
        assert_eq!(
            reason(outside_text.clone(), &[]).as_deref(),
            Some("outside")
        );
        let around = [outside_text.clone()];
        assert!(checked(&around, &around, &shared).is_ok());
        assert_eq!(reason("docs".into(), &[]).as_deref(), Some("relative"));
        let up = format!("{}/../private", inside.display());
        assert_eq!(reason(up, &[]).as_deref(), Some("parent"));
        let missing = root.join("shared").join("gone").display().to_string();
        assert_eq!(reason(missing, &[]).as_deref(), Some("missing"));
        let long = format!("/{}", "a".repeat(MAX_CREW_FOLDER_CHARS));
        assert_eq!(reason(long, &[]).as_deref(), Some("too_long"));
        let many = vec![inside.display().to_string(); MAX_CREW_READ_FOLDERS + 1];
        let error = checked(&many, &[], &shared).unwrap_err();
        assert_eq!(error.param("reason"), Some("too_many"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_followed_before_it_is_checked() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let outside = root.join("private");
        std::fs::create_dir_all(root.join("shared")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let link = root.join("shared").join("keys");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let error = checked(
            &[link.display().to_string()],
            &[],
            &shared(&root.join("shared")),
        )
        .unwrap_err();
        assert_eq!(error.param("reason"), Some("outside"));
    }
}
