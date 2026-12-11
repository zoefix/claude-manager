//! 協作 as a phone reads it: each thing made anew, field by field, from the crew's own view of
//! it. No path of this computer, worktree, host, address or credential is among the fields; words
//! go through [`text::Places`] and are cut to a phone's limits.

mod board;
pub(crate) mod folder;
mod goal;
mod inbox;
mod lineup;
mod notes;
mod project;
mod runs;
mod task;
pub(crate) mod text;
mod third;
mod transcript;
pub(crate) mod words;
mod work;
mod worker;

use std::path::PathBuf;
use std::sync::Arc;

use cm_chat_proto::InstanceId;
use cm_proto::{CrewTask, TeamMemberRef, TeamsPauseState};
use cm_remote::api::{
    CrewFolder, CrewPause, CrewWiderFolder, CrewWorkerName, CrewWorkerRef, ForCrew2Phone,
    ForOlderPhone,
};

use self::text::Places;
use crate::crew::Crew;

pub(crate) use board::Titles;
pub(crate) use goal::need_of;
pub(crate) use project::new_member;
pub(crate) use work::{diff_file_id, job_from, worktree_id};
pub(crate) use worker::host_usage;

/// Files in conflict, or in the way, a phone is shown.
const MAX_FILES: usize = 20;
/// Longest name of a file.
const MAX_FILE_BYTES: usize = 400;
/// Longest name of a person's, a worker's or a branch.
const MAX_NAME_BYTES: usize = 256;

/// Makes what a phone reads of `crew`.
#[derive(Clone)]
pub(crate) struct View {
    pub(crate) crew: Arc<Crew>,
    pub(crate) home: PathBuf,
    /// The phone asked for `crew2` (remote.md, 第二期契約): without it, each thing made is as
    /// the first version made it ([`ForOlderPhone`]).
    pub(crate) crew2: bool,
    /// The phone asked for `crew3` (remote.md, 第三期契約): without it, each thing made is as
    /// the second version made it ([`ForCrew2Phone`]).
    pub(crate) crew3: bool,
    /// The phone asked for `crew4` (`docs/crew-board.md`): without it, a board thread for the
    /// person and a wait for an answer read as kinds it does not know.
    pub(crate) crew4: bool,
}

/// What of 協作 a phone asked for and was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Sight {
    pub(crate) crew2: bool,
    pub(crate) crew3: bool,
    pub(crate) crew4: bool,
}

pub(crate) fn account(id: cm_model::InstanceId) -> InstanceId {
    InstanceId::from(id.as_uuid())
}

pub(crate) fn account_from(id: InstanceId) -> cm_model::InstanceId {
    cm_model::InstanceId::from(id.as_uuid())
}

pub(crate) fn worker(worker: &TeamMemberRef) -> CrewWorkerRef {
    match worker {
        TeamMemberRef::Account(id) => CrewWorkerRef::Account(account(*id)),
        TeamMemberRef::Agent(id) => CrewWorkerRef::Agent(id.clone()),
    }
}

/// `None` for a kind this version does not know, which strict reading refused already.
pub(crate) fn worker_from(worker: &CrewWorkerRef) -> Option<TeamMemberRef> {
    match worker {
        CrewWorkerRef::Account(id) => Some(TeamMemberRef::Account(account_from(*id))),
        CrewWorkerRef::Agent(id) => Some(TeamMemberRef::Agent(id.clone())),
        CrewWorkerRef::Unknown => None,
    }
}

pub(crate) fn pause(state: TeamsPauseState) -> CrewPause {
    let TeamsPauseState {
        paused,
        since,
        held,
        waiting,
    } = state;
    CrewPause {
        is_paused: paused,
        since,
        held,
        waiting,
    }
}

impl View {
    /// The same, for a phone that asked for what `sight` says.
    pub(crate) fn for_phone(mut self, sight: Sight) -> Self {
        self.see(sight);
        self
    }

    pub(crate) fn see(&mut self, sight: Sight) {
        self.crew2 = sight.crew2;
        self.crew3 = sight.crew2 && sight.crew3;
        self.crew4 = self.crew3 && sight.crew4;
    }

    /// `value` as this phone reads it: made as for `crew3`, then as each older version made it.
    pub(crate) fn shown<T: ForOlderPhone + ForCrew2Phone>(&self, value: T) -> T {
        let mut value = self.shown_to_crew2(value);
        if !self.crew2 {
            value.for_older_phone();
        }
        value
    }

    /// A value of the second version's own methods, which only a phone with `crew2` calls, as
    /// this phone reads it.
    pub(crate) fn shown_to_crew2<T: ForCrew2Phone>(&self, mut value: T) -> T {
        if !self.crew3 {
            value.for_crew2_phone();
        }
        value
    }

    /// Places of this computer in general.
    fn places(&self) -> Places {
        Places::home(&self.home)
    }

    /// Places the words of a project's goals and tasks may name: any of its folders.
    fn places_in(&self, project: &str) -> Places {
        let folders = self.crew.folders_of(project);
        folders
            .iter()
            .fold(self.places(), |places, folder| places.and_folder(folder))
    }

    /// Places a goal's words may name; its folder may be the project's no more.
    pub(crate) fn places_of_goal(&self, project: &str, folder: &str) -> Places {
        self.places_in(project).and_folder(folder)
    }

    /// Places a task's words may name.
    pub(crate) fn places_of(&self, task: &CrewTask) -> Places {
        let folder = self.crew.goal_view(&task.goal).ok().map(|goal| goal.folder);
        let places = match folder {
            Some(folder) => self.places_of_goal(&task.project, &folder),
            None => self.places_in(&task.project),
        };
        places.and_worktree(task.worktree.as_deref())
    }

    pub(crate) fn folder(&self, path: &str) -> CrewFolder {
        folder::folder(path, &self.home)
    }

    fn wider(&self, wider: &cm_proto::CrewWiderFolder) -> CrewWiderFolder {
        let cm_proto::CrewWiderFolder {
            folder: _,
            path,
            account: id,
            name,
        } = wider;
        CrewWiderFolder {
            folder: self.folder(path),
            account: account(*id),
            name: name_of(name),
        }
    }

    fn files(&self, files: &[String]) -> Vec<String> {
        let places = self.places();
        files
            .iter()
            .take(MAX_FILES)
            .map(|file| places.line(file, MAX_FILE_BYTES))
            .collect()
    }
}

fn worker_name(named: &cm_proto::TeamMemberName) -> CrewWorkerName {
    CrewWorkerName {
        worker: worker(&named.worker),
        name: name_of(&named.name),
    }
}

fn name_of(name: &str) -> String {
    cm_chat_proto::limits::cut_bytes(name, MAX_NAME_BYTES).to_owned()
}

#[cfg(all(test, unix))]
#[path = "crew2_bytes.rs"]
mod crew2_bytes;
#[cfg(all(test, unix))]
#[path = "crew2_tests.rs"]
mod crew2_tests;
#[cfg(all(test, unix))]
#[path = "crew3_inputs.rs"]
mod crew3_inputs;
#[cfg(all(test, unix))]
#[path = "crew3_tests.rs"]
mod crew3_tests;
#[cfg(all(test, unix))]
mod tests;
