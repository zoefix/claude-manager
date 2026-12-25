//! 協作 projects with their member cards and handbook (`docs/crew.md`). Bodies the protocol
//! defines (avatars, capacities) are JSON the daemon writes and reads.

use cm_model::{InstanceId, Provider};
use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, Transaction, params};

use crate::Store;
use crate::convert::{millis, optional_timestamp, parsed, parsed_optional, timestamp};
use crate::error::StoreError;
use crate::teams::TeamWorkerRecord;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewProjectRecord {
    pub id: String,
    pub name: Option<String>,
    pub from_account: Option<InstanceId>,
    /// JSON arrays.
    pub folders: String,
    pub capacities: String,
    pub ask_before_landing: bool,
    /// Leads first, then in the person's order.
    pub members: Vec<CrewMemberRecord>,
    /// JSON the daemon writes: what only the person sets beyond the columns.
    pub settings: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewMemberRecord {
    pub id: String,
    pub name: String,
    /// A `TeamRoleAvatar` as JSON.
    pub avatar: String,
    pub worker: TeamWorkerRecord,
    /// The account's or agent's name as it is now, as [`Provider::worker_name`] tells an account's
    /// two apart; ignored when saving.
    pub worker_name: String,
    pub is_lead: bool,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub tier: Option<String>,
    pub seats: u32,
    pub note: Option<String>,
    /// `cli` or `desktop`.
    pub engine: Option<String>,
    pub is_held: bool,
    /// With `is_held`: the plugin that holds it, as JSON the daemon writes; `None`: the person.
    pub held_by: Option<String>,
    /// JSON the daemon writes: its spec template and handbook sections.
    pub template: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CrewHandbookRecord {
    pub text: String,
    pub updated_at: Option<Timestamp>,
    /// `user` or `lead`.
    pub by: Option<String>,
    /// What it said before leads changed it.
    pub before: Option<String>,
}

const PROJECT_COLUMNS: &str = "id, name, from_account, folders, capacities, ask_before_landing, \
    created_at, updated_at, settings";

impl Store {
    /// Every project with its members, in the order they were made.
    pub fn crew_projects(&self) -> Result<Vec<CrewProjectRecord>, StoreError> {
        let mut projects: Vec<CrewProjectRecord> = {
            let mut statement = self.conn.prepare(&format!(
                "SELECT {PROJECT_COLUMNS} FROM crew_projects ORDER BY created_at, id"
            ))?;
            statement
                .query_map([], project_from_row)?
                .collect::<Result<_, _>>()?
        };
        for project in &mut projects {
            project.members = self.crew_members(&project.id)?;
        }
        Ok(projects)
    }

    pub fn crew_project(&self, id: &str) -> Result<Option<CrewProjectRecord>, StoreError> {
        let found = self
            .conn
            .query_row(
                &format!("SELECT {PROJECT_COLUMNS} FROM crew_projects WHERE id = ?1"),
                [id],
                project_from_row,
            )
            .optional()?;
        let Some(mut project) = found else {
            return Ok(None);
        };
        project.members = self.crew_members(id)?;
        Ok(Some(project))
    }

    fn crew_members(&self, project: &str) -> Result<Vec<CrewMemberRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT m.id, m.name, m.avatar, m.instance_id, m.agent_id, m.provider, m.is_lead, \
             m.model, m.effort, m.tier, m.seats, m.note, m.engine, m.is_held, m.held_by, \
             m.template, COALESCE(i.name, a.name, '') AS worker_name, \
             COALESCE(i.has_claude, 0) AS has_claude, COALESCE(i.has_codex, 0) AS has_codex \
             FROM crew_members m LEFT JOIN instances i ON i.id = m.instance_id \
             LEFT JOIN host_agents a ON a.id = m.agent_id \
             WHERE m.project_id = ?1 ORDER BY m.is_lead DESC, m.position, m.id",
        )?;
        let members = statement
            .query_map([project], member_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(members)
    }

    /// Adds a project, or replaces its settings and members; its handbook stays.
    pub fn save_crew_project(&mut self, project: &CrewProjectRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        write_project(&tx, project)?;
        tx.commit()?;
        Ok(())
    }

    /// Gives the projects still called after `account` (no name, no folder) `name`; how many.
    pub fn name_crew_projects_of_account(
        &mut self,
        account: InstanceId,
        name: &str,
    ) -> Result<usize, StoreError> {
        let named = self.conn.execute(
            "UPDATE crew_projects SET name = ?2 \
             WHERE from_account = ?1 AND name IS NULL AND folders = '[]'",
            params![account.to_string(), name],
        )?;
        Ok(named)
    }

    /// Deletes a project with all it keeps, and the old team it came from; whether there was
    /// one.
    pub fn delete_crew_project(&mut self, id: &str) -> Result<bool, StoreError> {
        let tx = self.conn.transaction()?;
        crate::teams::delete_team_rows(&tx, id)?;
        tx.execute(
            "DELETE FROM crew_meta WHERE key = ?1 || ?2",
            [crate::crew_tasks::OLD_AGREED, id],
        )?;
        tx.execute("DELETE FROM crew_meta WHERE key = ?1", [before_key(id)])?;
        crate::crew_sessions::forget_sessions(&tx, id)?;
        let is_there = tx.execute("DELETE FROM crew_projects WHERE id = ?1", [id])? > 0;
        tx.commit()?;
        Ok(is_there)
    }

    pub fn crew_handbook(&self, project: &str) -> Result<Option<CrewHandbookRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT handbook, handbook_at, handbook_by, \
                 (SELECT value FROM crew_meta WHERE key = ?2) AS before_leads \
                 FROM crew_projects WHERE id = ?1",
                [project, &before_key(project)],
                |row| {
                    Ok(CrewHandbookRecord {
                        text: row.get("handbook")?,
                        updated_at: optional_timestamp(row, "handbook_at")?,
                        by: row.get("handbook_by")?,
                        before: row.get("before_leads")?,
                    })
                },
            )
            .optional()?)
    }

    /// Whether there was such a project. What stood there before leads changed it is kept until
    /// the person writes it.
    pub fn set_crew_handbook(
        &mut self,
        project: &str,
        text: &str,
        by: &str,
        at: Timestamp,
    ) -> Result<bool, StoreError> {
        let tx = self.conn.transaction()?;
        if by == "lead" {
            tx.execute(
                "INSERT INTO crew_meta (key, value) \
                 SELECT ?2, handbook FROM crew_projects WHERE id = ?1 AND handbook <> ?3 \
                 ON CONFLICT(key) DO NOTHING",
                params![project, before_key(project), text],
            )?;
        } else {
            tx.execute(
                "DELETE FROM crew_meta WHERE key = ?1",
                [before_key(project)],
            )?;
        }
        let was_there = tx.execute(
            "UPDATE crew_projects SET handbook = ?2, handbook_at = ?3, handbook_by = ?4 \
             WHERE id = ?1",
            params![project, text, millis(at), by],
        )? > 0;
        tx.commit()?;
        Ok(was_there)
    }

    /// Every project id, team id and member id in use.
    pub fn crew_ids(&self) -> Result<std::collections::HashSet<String>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id FROM crew_projects UNION SELECT id FROM teams \
             UNION SELECT id FROM crew_members UNION SELECT id FROM crew_goals \
             UNION SELECT id FROM team_goals UNION SELECT id FROM crew_lineups",
        )?;
        let ids = statement
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(ids)
    }
}

/// Where a project's handbook from before leads changed it is kept.
fn before_key(project: &str) -> String {
    format!("handbook_before:{project}")
}

pub(crate) fn write_project(
    tx: &Transaction<'_>,
    project: &CrewProjectRecord,
) -> Result<(), StoreError> {
    tx.execute(
        &format!(
            "INSERT INTO crew_projects ({PROJECT_COLUMNS}) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT(id) DO UPDATE SET \
             name = excluded.name, folders = excluded.folders, capacities = excluded.capacities, \
             ask_before_landing = excluded.ask_before_landing, updated_at = excluded.updated_at, \
             settings = excluded.settings"
        ),
        params![
            project.id,
            project.name,
            project.from_account.map(|id| id.to_string()),
            project.folders,
            project.capacities,
            project.ask_before_landing,
            millis(project.created_at),
            millis(project.updated_at),
            project.settings,
        ],
    )?;
    tx.execute(
        "DELETE FROM crew_members WHERE project_id = ?1",
        [&project.id],
    )?;
    for (position, member) in project.members.iter().enumerate() {
        let (instance, provider, agent) = match &member.worker {
            TeamWorkerRecord::Account(id) => (Some(id.to_string()), Provider::Claude, None),
            TeamWorkerRecord::Codex(id) => (Some(id.to_string()), Provider::Codex, None),
            // An agent has none: its row reads as one from before there were two.
            TeamWorkerRecord::Agent(id) => (None, Provider::default(), Some(id.as_str())),
        };
        tx.execute(
            "INSERT INTO crew_members (id, project_id, name, avatar, instance_id, agent_id, \
             is_lead, model, effort, tier, seats, note, engine, is_held, position, template, \
             held_by, provider) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, \
             ?18)",
            params![
                member.id,
                project.id,
                member.name,
                member.avatar,
                instance,
                agent,
                member.is_lead,
                member.model,
                member.effort,
                member.tier,
                member.seats,
                member.note,
                member.engine,
                member.is_held,
                i64::try_from(position).unwrap_or(i64::MAX),
                member.template,
                member
                    .is_held
                    .then_some(member.held_by.as_deref())
                    .flatten(),
                provider.as_str(),
            ],
        )?;
    }
    Ok(())
}

fn project_from_row(row: &Row<'_>) -> rusqlite::Result<CrewProjectRecord> {
    Ok(CrewProjectRecord {
        id: row.get("id")?,
        name: row.get("name")?,
        from_account: parsed_optional(row, "from_account", str::parse::<InstanceId>)?,
        folders: row.get("folders")?,
        capacities: row.get("capacities")?,
        ask_before_landing: row.get("ask_before_landing")?,
        members: Vec::new(),
        settings: row.get("settings")?,
        created_at: timestamp(row, "created_at")?,
        updated_at: timestamp(row, "updated_at")?,
    })
}

fn member_from_row(row: &Row<'_>) -> rusqlite::Result<CrewMemberRecord> {
    let account = parsed_optional(row, "instance_id", str::parse::<InstanceId>)?;
    let provider = parsed(row, "provider", str::parse::<Provider>)?;
    let name: String = row.get("worker_name")?;
    let (worker, worker_name) = match (account, provider) {
        (Some(id), Provider::Claude) => (
            TeamWorkerRecord::Account(id),
            provider.worker_name(&name, row.get("has_codex")?),
        ),
        (Some(id), Provider::Codex) => (
            TeamWorkerRecord::Codex(id),
            provider.worker_name(&name, row.get("has_claude")?),
        ),
        (None, _) => (TeamWorkerRecord::Agent(row.get("agent_id")?), name),
    };
    Ok(CrewMemberRecord {
        id: row.get("id")?,
        name: row.get("name")?,
        avatar: row.get("avatar")?,
        worker,
        worker_name,
        is_lead: row.get("is_lead")?,
        model: row.get("model")?,
        effort: row.get("effort")?,
        tier: row.get("tier")?,
        seats: row.get("seats")?,
        note: row.get("note")?,
        engine: row.get("engine")?,
        is_held: row.get("is_held")?,
        held_by: row.get("held_by")?,
        template: row.get("template")?,
    })
}
