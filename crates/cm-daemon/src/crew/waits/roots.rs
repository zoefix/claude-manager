//! Which folders a watch may look into: those of its goal that whoever asks has shared with it.
//! An account's Linux sees nothing else of this computer, and a watch must not either.

use std::path::{Path, PathBuf};

use cm_model::InstanceId;
use cm_proto::TeamMemberRef;
use cm_store::FolderRecord;

use crate::crew::Crew;
use crate::mcp::is_within;

/// Who reads what a watch finds.
#[derive(Clone, Copy)]
enum Reader {
    Account(InstanceId),
    /// An agent runs on this computer itself and has no shares of its own.
    Agent,
}

impl Crew {
    /// The project's folders and the goal's and task's worktrees, as far as the asker has them:
    /// the task's member, or the goal's lead without one. Nothing when who asks is not known.
    pub(in crate::crew) async fn watched_roots(
        &self,
        project: &str,
        goal: &str,
        task: Option<&str>,
    ) -> Vec<PathBuf> {
        let (roots, reader) = self.goal_roots(project, goal, task);
        match reader {
            None => Vec::new(),
            Some(Reader::Agent) => roots,
            Some(Reader::Account(account)) => {
                match self.store.call(|store| store.list_folders()).await {
                    Ok(shared) => shared_with(&roots, &shared, account),
                    Err(error) => {
                        tracing::warn!(code = %error.code, "could not read the shared folders");
                        Vec::new()
                    }
                }
            }
        }
    }

    fn goal_roots(
        &self,
        project: &str,
        goal: &str,
        task: Option<&str>,
    ) -> (Vec<PathBuf>, Option<Reader>) {
        let state = self.state();
        let found = state.goals.get(goal);
        let member = task.and_then(|task| state.tasks.get(task));
        let roots = state
            .project(project)
            .into_iter()
            .flat_map(|project| &project.view.folders)
            .chain(found.and_then(|goal| goal.worktree.as_ref()))
            .chain(member.and_then(|task| task.worktree.as_ref()))
            .map(PathBuf::from)
            .collect();
        let reader = match task {
            Some(_) => member.map(|task| match task.worker {
                TeamMemberRef::Account(account) => Reader::Account(account),
                TeamMemberRef::Agent(_) => Reader::Agent,
            }),
            None => found.and_then(|goal| goal.lead).map(Reader::Account),
        };
        (roots, reader)
    }
}

/// What of `roots` lies in a folder shared with `account`, to read or to change.
fn shared_with(roots: &[PathBuf], shared: &[FolderRecord], account: InstanceId) -> Vec<PathBuf> {
    let plain = cm_platform::without_verbatim_prefix;
    let folders: Vec<PathBuf> = shared
        .iter()
        .filter(|record| record.instances.contains(&account))
        .map(|record| plain(Path::new(&record.folder.path)))
        .collect();
    roots
        .iter()
        .flat_map(|root| {
            let root = plain(root);
            folders.iter().filter_map(move |folder| {
                if is_within(&root, folder) {
                    Some(root.clone())
                } else {
                    is_within(folder, &root).then(|| folder.clone())
                }
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use cm_model::{Folder, FolderId, FolderIdentity};
    use jiff::Timestamp;
    use pretty_assertions::assert_eq;

    use super::*;

    fn record(path: &str, account: InstanceId) -> FolderRecord {
        FolderRecord {
            folder: Folder {
                id: FolderId::generate(),
                path: path.to_owned(),
                identity: FolderIdentity {
                    file_id: 1,
                    birth_ns: 1,
                },
                created_at: Timestamp::UNIX_EPOCH,
            },
            instances: vec![account],
            read_only: Vec::new(),
        }
    }

    #[test]
    fn only_what_is_shared_with_the_account_is_looked_into() {
        let (account, other) = (InstanceId::generate(), InstanceId::generate());
        let shared = [
            record("/work/repo", account),
            record("/work/docs/part", account),
            record("/work/secret", other),
        ];
        let roots = [
            "/work/repo/.claude/worktrees/cm-a",
            "/work/docs",
            "/work/secret",
            "/work/repository",
        ]
        .map(PathBuf::from);
        let seen = ["/work/repo/.claude/worktrees/cm-a", "/work/docs/part"].map(PathBuf::from);
        assert_eq!(shared_with(&roots, &shared, account), seen);
    }
}
