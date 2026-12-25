//! Projects between the store and the protocol.

use cm_proto::chat::ClaudeEngine;
use cm_proto::{
    CrewHandbook, CrewMember, CrewProject, DEFAULT_CREW_NEWS_MINUTES, DEFAULT_CREW_OPEN_GOALS,
    DEFAULT_CREW_WATCHES, TeamMemberRef, TeamRoleAvatar,
};
use cm_store::{CrewHandbookRecord, CrewMemberRecord, CrewProjectRecord, TeamWorkerRecord};

use super::Project;
use super::settings;
use super::validate::fitting_avatar;
use crate::crew::board::record::{from_json, from_word, json, kept_worker};

pub(in crate::crew) fn project(record: CrewProjectRecord, handbook: CrewHandbookRecord) -> Project {
    let mut view = CrewProject {
        folders: from_json(&record.folders).unwrap_or_default(),
        capacities: from_json(&record.capacities).unwrap_or_default(),
        members: record.members.into_iter().map(member).collect(),
        id: record.id,
        name: record.name,
        from_account: record.from_account,
        ask_before_landing: record.ask_before_landing,
        hand_in: None,
        keep_merged_worktrees: false,
        spare_worktrees: 0,
        member_commands: Vec::new(),
        member_read_folders: Vec::new(),
        machine_command: None,
        dashboard_command: None,
        leads_open_goals: true,
        max_open_goals: DEFAULT_CREW_OPEN_GOALS,
        board: cm_proto::CrewBoardMode::On,
        board_ignored: Vec::new(),
        default_verifier: None,
        news_minutes: DEFAULT_CREW_NEWS_MINUTES,
        max_watches: DEFAULT_CREW_WATCHES,
        switch_codex_accounts: false,
        created_at: record.created_at,
        updated_at: record.updated_at,
    };
    settings::restore(&mut view, record.settings.as_deref());
    Project {
        handbook: CrewHandbook {
            project: view.id.clone(),
            text: handbook.text,
            updated_at: handbook.updated_at,
            by: handbook.by.as_deref().and_then(from_word),
            before: handbook.before,
        },
        view,
    }
}

fn member(record: CrewMemberRecord) -> CrewMember {
    let mut member = CrewMember {
        avatar: from_json::<TeamRoleAvatar>(&record.avatar)
            .unwrap_or_else(|| fitting_avatar(&record.name, record.is_lead)),
        id: record.id,
        name: record.name,
        worker: kept_worker(record.worker),
        worker_name: record.worker_name,
        is_lead: record.is_lead,
        model: record.model,
        effort: record.effort,
        tier: record.tier,
        seats: record.seats,
        note: record.note,
        engine: record.engine.as_deref().and_then(ClaudeEngine::from_word),
        is_held: record.is_held,
        held_by: record
            .held_by
            .as_deref()
            .filter(|_| record.is_held)
            .and_then(from_json),
        spec_template: Vec::new(),
        handbook_sections: Vec::new(),
        is_verifier: false,
    };
    settings::restore_template(&mut member, record.template.as_deref());
    member
}

pub(in crate::crew) fn record(project: &Project) -> CrewProjectRecord {
    let view = &project.view;
    CrewProjectRecord {
        id: view.id.clone(),
        name: view.name.clone(),
        from_account: view.from_account,
        folders: json(&view.folders),
        capacities: json(&view.capacities),
        ask_before_landing: view.ask_before_landing,
        settings: settings::kept(view),
        members: view.members.iter().map(member_record).collect(),
        created_at: view.created_at,
        updated_at: view.updated_at,
    }
}

pub(in crate::crew) fn member_record(member: &CrewMember) -> CrewMemberRecord {
    CrewMemberRecord {
        id: member.id.clone(),
        name: member.name.clone(),
        avatar: json(&member.avatar),
        worker: match &member.worker {
            TeamMemberRef::Account(id) => TeamWorkerRecord::Account(*id),
            TeamMemberRef::Codex(id) => TeamWorkerRecord::Codex(*id),
            TeamMemberRef::Agent(id) => TeamWorkerRecord::Agent(id.clone()),
            // No card is of one (`check_worker`), and the store has no such agent.
            TeamMemberRef::Unknown => TeamWorkerRecord::Agent(String::new()),
        },
        worker_name: member.worker_name.clone(),
        is_lead: member.is_lead,
        model: member.model.clone(),
        effort: member.effort.clone(),
        tier: member.tier.clone(),
        seats: member.seats,
        note: member.note.clone(),
        engine: member.engine.map(|engine| engine.as_str().to_owned()),
        is_held: member.is_held,
        held_by: member.held_by.as_ref().filter(|_| member.is_held).map(json),
        template: settings::kept_template(member),
    }
}
