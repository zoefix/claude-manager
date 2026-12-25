//! Role-based teams (old teams, `docs/data-model.md`〈舊協作的資料表〉): teams, their roles, the members of each role with
//! the concurrency of each assignment, the team memory, task numbers, the review policy and
//! the check commands of each project. Avatars, rules and folders are kept as the daemon gives
//! them; it checks them first.

use std::collections::HashMap;

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, Transaction, params};

use crate::Store;
use crate::convert::{millis, optional_timestamp, parsed_optional, timestamp};
use crate::error::StoreError;
use crate::team::require_account;
use crate::team_checks::TeamReviewPolicyRecord;

/// The preset roles in their order, with the avatar (`TeamRolePreset::default_avatar` as
/// JSON) the migration gives each team made from an account's collaboration.
pub const PRESET_AVATARS: [(&str, &str); 12] = [
    ("lead", r#"{"kind":"icon","icon":"lead","color":"amber"}"#),
    (
        "research",
        r#"{"kind":"icon","icon":"research","color":"teal"}"#,
    ),
    (
        "product",
        r#"{"kind":"icon","icon":"product","color":"violet"}"#,
    ),
    (
        "architecture",
        r#"{"kind":"icon","icon":"architecture","color":"indigo"}"#,
    ),
    (
        "ui_design",
        r#"{"kind":"icon","icon":"design","color":"pink"}"#,
    ),
    ("coding", r#"{"kind":"icon","icon":"code","color":"blue"}"#),
    (
        "code_review",
        r#"{"kind":"icon","icon":"review","color":"orange"}"#,
    ),
    (
        "testing",
        r#"{"kind":"icon","icon":"test","color":"green"}"#,
    ),
    (
        "debugging",
        r#"{"kind":"icon","icon":"debug","color":"red"}"#,
    ),
    (
        "acceptance",
        r#"{"kind":"icon","icon":"acceptance","color":"teal"}"#,
    ),
    (
        "operations",
        r#"{"kind":"icon","icon":"operations","color":"slate"}"#,
    ),
    ("docs", r#"{"kind":"icon","icon":"docs","color":"violet"}"#),
];

/// A member: an account's Claude, an account's Codex (never in an old team) or an agent on this
/// computer.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TeamWorkerRecord {
    Account(InstanceId),
    Codex(InstanceId),
    Agent(String),
}

/// After the account in a key: its Codex. An account alone is its Claude, as in every key from
/// before Codex.
const CODEX: &str = "#codex";

impl TeamWorkerRecord {
    /// `account:<uuid>`, `account:<uuid>#codex` or `agent:<id>`, as `crew_tasks.worker` and the
    /// holds name it.
    pub fn key(&self) -> String {
        match self {
            Self::Account(id) => format!("account:{id}"),
            Self::Codex(id) => format!("account:{id}{CODEX}"),
            Self::Agent(id) => format!("agent:{id}"),
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        if let Some(account) = key.strip_prefix("account:") {
            return match account.strip_suffix(CODEX) {
                Some(id) => id.parse().ok().map(Self::Codex),
                None => account.parse().ok().map(Self::Account),
            };
        }
        key.strip_prefix("agent:")
            .filter(|id| !id.is_empty())
            .map(|id| Self::Agent(id.to_owned()))
    }
}

/// One team, whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamRecord {
    pub id: String,
    /// `None` for a team made from an account's collaboration and not renamed since.
    pub name: Option<String>,
    /// Read only: set when the migration made the team, cleared when the account goes.
    pub from_account: Option<InstanceId>,
    pub folders: Vec<String>,
    pub five_hour_switches: bool,
    pub failures_switch: bool,
    pub failures_before_switch: u8,
    /// 合併前問我: 駕駛員 asks the person before it lands a goal.
    pub ask_before_landing: bool,
    pub factory_running: bool,
    /// In order, `lead` first.
    pub roles: Vec<TeamRoleRecord>,
    pub dispatch: TeamDispatchRecord,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// A team's dispatch policy; the daemon checks the words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamDispatchRecord {
    /// `saving`, `balanced` or `quality`.
    pub cost: String,
    pub allow_borrowing: bool,
    /// `off`, `risky_or_large` or `all`.
    pub cross_review: String,
    pub lead_does_small: bool,
    /// 1–60.
    pub lead_max_minutes: u32,
    /// 1–1,024; `None` for no cap.
    pub max_running: Option<u32>,
    /// 1–1,000 hours of task runs a day; `None` for no limit.
    pub daily_run_hours: Option<u32>,
    /// 1–2,000 tasks 駕駛員 may hand out in a goal; `None` for no limit.
    pub goal_max_tasks: Option<u32>,
}

impl Default for TeamDispatchRecord {
    /// The owner's defaults (2026-11-28), as the migration gives every team.
    fn default() -> Self {
        Self {
            cost: "balanced".to_owned(),
            allow_borrowing: true,
            cross_review: "risky_or_large".to_owned(),
            lead_does_small: true,
            lead_max_minutes: 10,
            max_running: None,
            daily_run_hours: None,
            goal_max_tasks: None,
        }
    }
}

/// One role of a team.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamRoleRecord {
    pub id: String,
    /// The preset's id, the same as `id`, for a preset role.
    pub preset: Option<String>,
    pub name: Option<String>,
    pub duty: Option<String>,
    /// A `TeamRoleAvatar` as JSON.
    pub avatar: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// `None` follows the team.
    pub five_hour_switches: Option<bool>,
    pub failures_switch: Option<bool>,
    /// The kinds of work it covers (`WorkKind` names), main kind first; `None` is the preset's
    /// own, or none for a role the person added.
    pub kinds: Option<Vec<String>>,
    /// In switching order.
    pub members: Vec<TeamMemberRecord>,
}

/// One assignment: a member in one role, with its own concurrency, model and effort.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamMemberRecord {
    pub worker: TeamWorkerRecord,
    /// The account's or agent's name as it is now; ignored when saving.
    pub name: String,
    pub concurrency: u32,
    /// `None` follows the role's default, then the member's own.
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// A team's memory; revision 0 and empty before it was first written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamMemoryRecord {
    pub team: String,
    pub text: String,
    pub revision: u32,
    pub updated_at: Option<Timestamp>,
    /// `user` or `lead`.
    pub updated_by: Option<String>,
}

/// One project of one team: its check command (驗收指令).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamCheckRecord {
    pub team: String,
    /// The repository folder, a path on this computer.
    pub folder: String,
    pub check_command: Option<String>,
    pub check_timeout_minutes: u32,
}

const TEAM_COLUMNS: &str = "id, name, from_account, folders, five_hour_switches, \
    failures_switch, failures_before_switch, factory_running, created_at, updated_at, \
    dispatch_cost, allow_borrowing, cross_review, lead_does_small, lead_max_minutes, max_running, \
    daily_run_hours, goal_max_tasks, ask_before_landing";

impl Store {
    /// Every team, in the order they were made, with roles and members in order.
    pub fn list_teams(&self) -> Result<Vec<TeamRecord>, StoreError> {
        load_teams(&self.conn, None)
    }

    pub fn team(&self, id: &str) -> Result<Option<TeamRecord>, StoreError> {
        Ok(load_teams(&self.conn, Some(id))?.pop())
    }

    /// Adds a team with its roles and members; every account and agent named must exist.
    pub fn create_team(&mut self, team: &TeamRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            &format!(
                "INSERT INTO teams ({TEAM_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, \
                 ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)"
            ),
            params![
                team.id,
                team.name,
                team.from_account.map(|id| id.to_string()),
                encode_folders(&team.folders)?,
                team.five_hour_switches,
                team.failures_switch,
                team.failures_before_switch,
                team.factory_running,
                millis(team.created_at),
                millis(team.updated_at),
                team.dispatch.cost,
                team.dispatch.allow_borrowing,
                team.dispatch.cross_review,
                team.dispatch.lead_does_small,
                team.dispatch.lead_max_minutes,
                team.dispatch.max_running,
                team.dispatch.daily_run_hours,
                team.dispatch.goal_max_tasks,
                team.ask_before_landing,
            ],
        )?;
        write_roles(&tx, team)?;
        tx.commit()?;
        Ok(())
    }

    /// Replaces a team's settings, roles and members with `team`'s; roles left out go with
    /// their members. `from_account` and `created_at` stay as they are.
    pub fn save_team(&mut self, team: &TeamRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        let changed = tx.execute(
            "UPDATE teams SET name = ?2, folders = ?3, five_hour_switches = ?4, \
             failures_switch = ?5, failures_before_switch = ?6, factory_running = ?7, \
             updated_at = ?8, dispatch_cost = ?9, allow_borrowing = ?10, cross_review = ?11, \
             lead_does_small = ?12, lead_max_minutes = ?13, max_running = ?14, \
             daily_run_hours = ?15, goal_max_tasks = ?16, ask_before_landing = ?17 WHERE id = ?1",
            params![
                team.id,
                team.name,
                encode_folders(&team.folders)?,
                team.five_hour_switches,
                team.failures_switch,
                team.failures_before_switch,
                team.factory_running,
                millis(team.updated_at),
                team.dispatch.cost,
                team.dispatch.allow_borrowing,
                team.dispatch.cross_review,
                team.dispatch.lead_does_small,
                team.dispatch.lead_max_minutes,
                team.dispatch.max_running,
                team.dispatch.daily_run_hours,
                team.dispatch.goal_max_tasks,
                team.ask_before_landing,
            ],
        )?;
        if changed == 0 {
            return Err(team_not_found(&team.id));
        }
        write_roles(&tx, team)?;
        tx.commit()?;
        Ok(())
    }

    /// Names the teams still called after `account` (made from its collaboration, never
    /// renamed), before the account goes: they would have no name left.
    pub fn name_teams_of_account(
        &mut self,
        account: InstanceId,
        name: &str,
    ) -> Result<Vec<String>, StoreError> {
        let tx = self.conn.transaction()?;
        let ids: Vec<String> = {
            let mut statement =
                tx.prepare("SELECT id FROM teams WHERE from_account = ?1 AND name IS NULL")?;
            statement
                .query_map([account.to_string()], |row| row.get(0))?
                .collect::<Result<_, _>>()?
        };
        tx.execute(
            "UPDATE teams SET name = ?2 WHERE from_account = ?1 AND name IS NULL",
            params![account.to_string(), name],
        )?;
        tx.commit()?;
        Ok(ids)
    }

    /// Reserves `count` task numbers of a team and returns the first. Numbers never repeat,
    /// even for tasks deleted since.
    pub fn take_team_task_numbers(&mut self, team: &str, count: u32) -> Result<u32, StoreError> {
        let tx = self.conn.transaction()?;
        let saved: u32 = tx
            .query_row(
                "SELECT next_number FROM teams WHERE id = ?1",
                [team],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| team_not_found(team))?;
        let highest: Option<u32> = tx.query_row(
            "SELECT MAX(number) FROM team_jobs WHERE team_id = ?1",
            [team],
            |row| row.get(0),
        )?;
        let first = saved.max(highest.map_or(1, |highest| highest.saturating_add(1)));
        tx.execute(
            "UPDATE teams SET next_number = ?2 WHERE id = ?1",
            params![team, first.saturating_add(count)],
        )?;
        tx.commit()?;
        Ok(first)
    }

    /// The team's memory; empty at revision 0 before it was first written.
    pub fn team_memory(&self, team: &str) -> Result<TeamMemoryRecord, StoreError> {
        require_team(&self.conn, team)?;
        let saved = self
            .conn
            .query_row(
                "SELECT text, revision, updated_at, updated_by FROM team_memory WHERE team_id = ?1",
                [team],
                |row| {
                    Ok(TeamMemoryRecord {
                        team: team.to_owned(),
                        text: row.get("text")?,
                        revision: row.get("revision")?,
                        updated_at: optional_timestamp(row, "updated_at")?,
                        updated_by: row.get("updated_by")?,
                    })
                },
            )
            .optional()?;
        Ok(saved.unwrap_or_else(|| TeamMemoryRecord {
            team: team.to_owned(),
            text: String::new(),
            revision: 0,
            updated_at: None,
            updated_by: None,
        }))
    }

    /// Replaces the memory while it is still at `revision`; `None` (and nothing changed) when
    /// it is not. `author` is `user` or `lead`.
    pub fn set_team_memory(
        &mut self,
        team: &str,
        text: &str,
        revision: u32,
        author: &str,
        at: Timestamp,
    ) -> Result<Option<TeamMemoryRecord>, StoreError> {
        let tx = self.conn.transaction()?;
        require_team(&tx, team)?;
        let current: u32 = tx
            .query_row(
                "SELECT revision FROM team_memory WHERE team_id = ?1",
                [team],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(0);
        if current != revision {
            return Ok(None);
        }
        let next = revision.saturating_add(1);
        let at = crate::convert::to_millis(at);
        tx.execute(
            "INSERT INTO team_memory (team_id, text, revision, updated_at, updated_by) \
             VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(team_id) DO UPDATE SET \
             text = excluded.text, revision = excluded.revision, \
             updated_at = excluded.updated_at, updated_by = excluded.updated_by",
            params![team, text, next, millis(at), author],
        )?;
        tx.commit()?;
        Ok(Some(TeamMemoryRecord {
            team: team.to_owned(),
            text: text.to_owned(),
            revision: next,
            updated_at: Some(at),
            updated_by: Some(author.to_owned()),
        }))
    }

    /// How often the team's 駕駛員 is woken for review.
    pub fn teams_review_policy(&self, team: &str) -> Result<TeamReviewPolicyRecord, StoreError> {
        self.conn
            .query_row(
                "SELECT check_rounds, digest_minutes, digest_tasks FROM teams WHERE id = ?1",
                [team],
                |row| {
                    Ok(TeamReviewPolicyRecord {
                        check_rounds: row.get(0)?,
                        digest_minutes: row.get(1)?,
                        digest_tasks: row.get(2)?,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| team_not_found(team))
    }

    /// The team's projects with settings, by folder.
    pub fn teams_checks(&self, team: &str) -> Result<Vec<TeamCheckRecord>, StoreError> {
        require_team(&self.conn, team)?;
        let mut statement = self.conn.prepare(
            "SELECT folder, check_command, check_timeout_minutes FROM team_checks \
             WHERE team_id = ?1 ORDER BY folder",
        )?;
        let checks = statement
            .query_map([team], |row| check_from_row(team, row))?
            .collect::<Result<_, _>>()?;
        Ok(checks)
    }

    /// The check of the team's project in `folder`, when it has settings.
    pub fn teams_check(
        &self,
        team: &str,
        folder: &str,
    ) -> Result<Option<TeamCheckRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT folder, check_command, check_timeout_minutes FROM team_checks \
                 WHERE team_id = ?1 AND folder = ?2",
                params![team, folder],
                |row| check_from_row(team, row),
            )
            .optional()?)
    }
}

/// Deletes a team with its tasks and everything kept beside them.
pub(crate) fn delete_team_rows(tx: &Transaction<'_>, team: &str) -> Result<(), StoreError> {
    let jobs: Vec<String> = {
        let mut statement = tx.prepare("SELECT id FROM team_jobs WHERE team_id = ?1")?;
        statement
            .query_map([team], |row| row.get(0))?
            .collect::<Result<_, _>>()?
    };
    for job in &jobs {
        crate::team::delete_job_rows(tx, job)?;
    }
    tx.execute("DELETE FROM teams WHERE id = ?1", [team])?;
    Ok(())
}

/// What an account's deletion takes from the teams, in its transaction: its old tasks (as the
/// account's references used to) and its hold. Its assignments go with the account's row;
/// team tasks stay, and the daemon hands over the ones it was running.
pub(crate) fn forget_account(tx: &Transaction<'_>, account: InstanceId) -> Result<(), StoreError> {
    let id = account.to_string();
    let jobs: Vec<String> = {
        let mut statement = tx.prepare(
            "SELECT id FROM team_jobs WHERE (is_legacy = 1 OR team_id IS NULL) \
             AND (leader_id = ?1 OR helper_id = ?1)",
        )?;
        statement
            .query_map([&id], |row| row.get(0))?
            .collect::<Result<_, _>>()?
    };
    for job in &jobs {
        crate::team::delete_job_rows(tx, job)?;
    }
    tx.execute(
        "DELETE FROM team_worker_holds WHERE worker = ?1",
        [TeamWorkerRecord::Account(account).key()],
    )?;
    Ok(())
}

pub(crate) fn require_team(conn: &rusqlite::Connection, team: &str) -> Result<(), StoreError> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM teams WHERE id = ?1)",
        [team],
        |row| row.get(0),
    )?;
    if exists {
        Ok(())
    } else {
        Err(team_not_found(team))
    }
}

pub(crate) fn team_not_found(team: &str) -> StoreError {
    StoreError::NotFound {
        what: "team",
        id: team.to_owned(),
    }
}

fn encode_folders(folders: &[String]) -> Result<String, StoreError> {
    serde_json::to_string(folders).map_err(StoreError::Encode)
}

fn write_roles(tx: &Transaction<'_>, team: &TeamRecord) -> Result<(), StoreError> {
    let kept: Vec<&str> = team.roles.iter().map(|role| role.id.as_str()).collect();
    let stored: Vec<String> = {
        let mut statement = tx.prepare("SELECT id FROM team_roles WHERE team_id = ?1")?;
        statement
            .query_map([&team.id], |row| row.get(0))?
            .collect::<Result<_, _>>()?
    };
    for gone in stored.iter().filter(|id| !kept.contains(&id.as_str())) {
        tx.execute(
            "DELETE FROM team_roles WHERE team_id = ?1 AND id = ?2",
            params![team.id, gone],
        )?;
    }
    tx.execute("DELETE FROM team_members WHERE team_id = ?1", [&team.id])?;
    for (position, role) in team.roles.iter().enumerate() {
        tx.execute(
            "INSERT INTO team_roles (team_id, id, preset, name, duty, avatar, model, effort, \
             five_hour_switches, failures_switch, position, kinds) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12) \
             ON CONFLICT(team_id, id) DO UPDATE SET preset = excluded.preset, \
             name = excluded.name, duty = excluded.duty, avatar = excluded.avatar, \
             model = excluded.model, effort = excluded.effort, \
             five_hour_switches = excluded.five_hour_switches, \
             failures_switch = excluded.failures_switch, position = excluded.position, \
             kinds = excluded.kinds",
            params![
                team.id,
                role.id,
                role.preset,
                role.name,
                role.duty,
                role.avatar,
                role.model,
                role.effort,
                role.five_hour_switches,
                role.failures_switch,
                position as i64,
                role.kinds
                    .as_ref()
                    .map(|kinds| serde_json::to_string(kinds).map_err(StoreError::Encode))
                    .transpose()?,
            ],
        )?;
        for (position, member) in role.members.iter().enumerate() {
            let (account, agent) = match &member.worker {
                TeamWorkerRecord::Account(id) => {
                    require_account(tx, *id)?;
                    (Some(id.to_string()), None)
                }
                // Teams are from before an account could have one.
                TeamWorkerRecord::Codex(_) => return Err(StoreError::Corrupt("team member")),
                TeamWorkerRecord::Agent(id) => {
                    crate::team::require_agent(tx, id)?;
                    (None, Some(id.as_str()))
                }
            };
            tx.execute(
                "INSERT INTO team_members (team_id, role_id, instance_id, agent_id, \
                 concurrency, position, model, effort) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    team.id,
                    role.id,
                    account,
                    agent,
                    member.concurrency,
                    position as i64,
                    member.model,
                    member.effort,
                ],
            )?;
        }
    }
    Ok(())
}

fn load_teams(
    conn: &rusqlite::Connection,
    only: Option<&str>,
) -> Result<Vec<TeamRecord>, StoreError> {
    let filter = if only.is_some() { "WHERE id = ?1" } else { "" };
    let mut statement = conn.prepare(&format!(
        "SELECT {TEAM_COLUMNS} FROM teams {filter} ORDER BY created_at, id"
    ))?;
    let mut teams: Vec<TeamRecord> = match only {
        Some(id) => statement.query_map([id], team_from_row)?,
        None => statement.query_map([], team_from_row)?,
    }
    .collect::<Result<_, _>>()?;
    if teams.is_empty() {
        return Ok(teams);
    }
    let role_filter = if only.is_some() {
        "WHERE team_id = ?1"
    } else {
        ""
    };
    let mut statement = conn.prepare(&format!(
        "SELECT team_id, id, preset, name, duty, avatar, model, effort, five_hour_switches, \
         failures_switch, kinds FROM team_roles {role_filter} ORDER BY team_id, position, id"
    ))?;
    let role_rows = match only {
        Some(id) => statement.query_map([id], role_from_row)?,
        None => statement.query_map([], role_from_row)?,
    }
    .collect::<Result<Vec<_>, _>>()?;
    let member_filter = if only.is_some() {
        "WHERE m.team_id = ?1"
    } else {
        ""
    };
    let mut statement = conn.prepare(&format!(
        "SELECT m.team_id, m.role_id, m.instance_id, m.agent_id, m.concurrency, m.model, \
         m.effort, COALESCE(i.name, a.name, '') AS name FROM team_members m \
         LEFT JOIN instances i ON i.id = m.instance_id \
         LEFT JOIN host_agents a ON a.id = m.agent_id {member_filter} \
         ORDER BY m.team_id, m.role_id, m.position"
    ))?;
    let member_rows = match only {
        Some(id) => statement.query_map([id], member_from_row)?,
        None => statement.query_map([], member_from_row)?,
    }
    .collect::<Result<Vec<_>, _>>()?;
    let mut members: HashMap<(String, String), Vec<TeamMemberRecord>> = HashMap::new();
    for (team, role, member) in member_rows {
        members.entry((team, role)).or_default().push(member);
    }
    let mut roles: HashMap<String, Vec<TeamRoleRecord>> = HashMap::new();
    for (team, mut role) in role_rows {
        role.members = members
            .remove(&(team.clone(), role.id.clone()))
            .unwrap_or_default();
        roles.entry(team).or_default().push(role);
    }
    for team in &mut teams {
        team.roles = roles.remove(&team.id).unwrap_or_default();
    }
    Ok(teams)
}

fn team_from_row(row: &Row<'_>) -> rusqlite::Result<TeamRecord> {
    let folders: String = row.get("folders")?;
    Ok(TeamRecord {
        id: row.get("id")?,
        name: row.get("name")?,
        from_account: parsed_optional(row, "from_account", str::parse::<InstanceId>)?,
        // Written by this store from a list of strings; anything else reads as none.
        folders: serde_json::from_str(&folders).unwrap_or_default(),
        five_hour_switches: row.get("five_hour_switches")?,
        failures_switch: row.get("failures_switch")?,
        failures_before_switch: row.get("failures_before_switch")?,
        ask_before_landing: row.get("ask_before_landing")?,
        factory_running: row.get("factory_running")?,
        roles: Vec::new(),
        dispatch: TeamDispatchRecord {
            cost: row.get("dispatch_cost")?,
            allow_borrowing: row.get("allow_borrowing")?,
            cross_review: row.get("cross_review")?,
            lead_does_small: row.get("lead_does_small")?,
            lead_max_minutes: row.get("lead_max_minutes")?,
            max_running: row.get("max_running")?,
            daily_run_hours: row.get("daily_run_hours")?,
            goal_max_tasks: row.get("goal_max_tasks")?,
        },
        created_at: timestamp(row, "created_at")?,
        updated_at: timestamp(row, "updated_at")?,
    })
}

fn role_from_row(row: &Row<'_>) -> rusqlite::Result<(String, TeamRoleRecord)> {
    let kinds: Option<String> = row.get("kinds")?;
    Ok((
        row.get("team_id")?,
        TeamRoleRecord {
            id: row.get("id")?,
            preset: row.get("preset")?,
            name: row.get("name")?,
            duty: row.get("duty")?,
            avatar: row.get("avatar")?,
            model: row.get("model")?,
            effort: row.get("effort")?,
            five_hour_switches: row.get("five_hour_switches")?,
            failures_switch: row.get("failures_switch")?,
            // Written by this store from a list of words; anything else reads as the preset's.
            kinds: kinds.and_then(|kinds| serde_json::from_str(&kinds).ok()),
            members: Vec::new(),
        },
    ))
}

fn member_from_row(row: &Row<'_>) -> rusqlite::Result<(String, String, TeamMemberRecord)> {
    let account = parsed_optional(row, "instance_id", str::parse::<InstanceId>)?;
    let agent: Option<String> = row.get("agent_id")?;
    let worker = match (account, agent) {
        (Some(id), _) => TeamWorkerRecord::Account(id),
        (None, Some(id)) => TeamWorkerRecord::Agent(id),
        // The schema keeps exactly one of them.
        (None, None) => TeamWorkerRecord::Agent(String::new()),
    };
    Ok((
        row.get("team_id")?,
        row.get("role_id")?,
        TeamMemberRecord {
            worker,
            name: row.get("name")?,
            concurrency: row.get("concurrency")?,
            model: row.get("model")?,
            effort: row.get("effort")?,
        },
    ))
}

fn check_from_row(team: &str, row: &Row<'_>) -> rusqlite::Result<TeamCheckRecord> {
    Ok(TeamCheckRecord {
        team: team.to_owned(),
        folder: row.get(0)?,
        check_command: row.get(1)?,
        check_timeout_minutes: row.get(2)?,
    })
}

#[cfg(test)]
#[path = "teams_tests.rs"]
pub(crate) mod tests;
