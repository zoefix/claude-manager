use cm_chat_proto::limits::cut_chars;
use cm_proto::TeamRoleAvatar;
use cm_remote::api as phone;
use cm_remote::api::CrewCommandText;
use cm_remote::api::limits::{
    MAX_CREW_HANDBOOK_SECTIONS, MAX_CREW_MEMBER_COMMANDS, MAX_CREW_READ_FOLDERS,
    MAX_CREW_TEMPLATE_CHARS, MAX_CREW_TEMPLATE_PARTS,
};

use super::text::Places;
use super::{View, account, name_of, words};

impl View {
    pub(crate) fn project(&self, project: &cm_proto::CrewProject) -> phone::CrewProject {
        let cm_proto::CrewProject {
            id,
            name,
            from_account,
            folders,
            members,
            capacities,
            ask_before_landing,
            created_at,
            updated_at,
            hand_in,
            keep_merged_worktrees,
            spare_worktrees,
            member_commands,
            machine_command,
            member_read_folders,
            dashboard_command,
            leads_open_goals,
            max_open_goals,
            // The board's settings are the computer's only (`docs/crew-board.md`).
            board: _,
            board_ignored: _,
            // The computer's only, like the board's settings.
            default_verifier: _,
            // The person's own, on this computer: a phone neither reads nor changes it.
            news_minutes: _,
            max_watches,
            // The person turns it on where they read what it means: on this computer.
            switch_codex_accounts: _,
        } = project;
        let places = self.places();
        // What runs on this computer is shown verbatim, and set only there.
        let workflow = phone::CrewWorkflow {
            hand_in: hand_in
                .as_ref()
                .map(|commands| CrewCommandText::of(&commands.command)),
            hand_in_status: hand_in
                .as_ref()
                .and_then(|commands| commands.status.as_deref())
                .map(CrewCommandText::of),
            member_commands: member_commands
                .iter()
                .take(MAX_CREW_MEMBER_COMMANDS)
                .map(|command| CrewCommandText::of(command))
                .collect(),
            machine_command: machine_command.as_deref().map(CrewCommandText::of),
            keep_merged_worktrees: *keep_merged_worktrees,
            spare_worktrees: *spare_worktrees,
            dashboard: dashboard_command.as_deref().map(CrewCommandText::of),
        };
        self.shown(phone::CrewProject {
            id: id.clone(),
            name: name.as_deref().map(name_of),
            from_account: from_account.map(account),
            from_account_name: from_account
                .and_then(|id| self.crew.account_name(id))
                .map(|name| name_of(&name)),
            folders: folders.iter().map(|path| self.folder(path)).collect(),
            members: members
                .iter()
                .map(|card| self.member(card, &places))
                .collect(),
            capacities: capacities
                .iter()
                .map(|capacity| phone::CrewCapacity {
                    name: name_of(&capacity.name),
                    limit: capacity.limit,
                })
                .collect(),
            ask_before_landing: *ask_before_landing,
            handbook_changed_at: self.handbook_changed_at(id),
            created_at: *created_at,
            updated_at: *updated_at,
            workflow: Some(Box::new(workflow)),
            leads_open_goals: Some(*leads_open_goals),
            max_open_goals: Some(*max_open_goals),
            max_watches: Some(*max_watches),
            // Paths of this computer: a phone reads each as any folder, and changes none.
            read_folders: member_read_folders
                .iter()
                .take(MAX_CREW_READ_FOLDERS)
                .map(|path| self.folder(path))
                .collect(),
        })
    }

    /// When 駕駛員 changed the handbook, unless the person wrote it since.
    fn handbook_changed_at(&self, project: &str) -> Option<jiff::Timestamp> {
        let handbook = self.crew.handbook(project).ok()?;
        handbook
            .updated_at
            .filter(|_| handbook.by == Some(cm_proto::TeamActor::Lead))
    }

    /// The words `said` as they are kept: a phone that sends `kept` back as it read it changes
    /// nothing of it, though places read shorter there.
    pub(crate) fn as_kept(&self, said: String, kept: &str) -> String {
        if self.places().words(kept) == said {
            kept.to_owned()
        } else {
            said
        }
    }

    /// What 駕駛員 and the person wrote; a phone shows it whole.
    pub(crate) fn handbook(&self, handbook: cm_proto::CrewHandbook) -> phone::CrewHandbook {
        let cm_proto::CrewHandbook {
            project,
            text,
            updated_at,
            by,
            before,
        } = handbook;
        let places = self.places();
        phone::CrewHandbook {
            project,
            text: places.words(&text),
            updated_at,
            by: by.map(words::actor),
            before: before.map(|before| places.words(&before)),
        }
    }

    fn member(&self, member: &cm_proto::CrewMember, places: &Places) -> phone::CrewMember {
        let cm_proto::CrewMember {
            id,
            name,
            avatar: look,
            worker: who,
            worker_name,
            is_lead,
            model,
            effort,
            tier,
            seats,
            note,
            engine,
            is_held,
            // Phones have no word yet for the plugin that holds it: they show it held.
            held_by: _,
            spec_template,
            handbook_sections,
            // Read on a task's `verification`, not on its card (`docs/crew-board.md`〈驗證員〉).
            is_verifier: _,
        } = member;
        phone::CrewMember {
            id: id.clone(),
            name: name_of(name),
            avatar: avatar(look),
            worker: self.worker_ref(who),
            worker_name: name_of(worker_name),
            is_lead: *is_lead,
            model: model.clone(),
            effort: effort.clone(),
            tier: tier.clone(),
            seats: *seats,
            note: note.as_deref().map(|note| places.words(note)),
            engine: engine.map(words::engine),
            is_held: *is_held,
            spec_template: titles(spec_template, MAX_CREW_TEMPLATE_PARTS),
            handbook_sections: titles(handbook_sections, MAX_CREW_HANDBOOK_SECTIONS),
        }
    }

    /// A card as a lineup says it; whether it verifies only to a phone given `crew4`.
    pub(super) fn draft(
        &self,
        card: &cm_proto::NewCrewMember,
        places: &Places,
    ) -> phone::CrewMemberDraft {
        let cm_proto::NewCrewMember {
            name,
            worker: who,
            avatar: look,
            is_lead,
            model,
            effort,
            tier,
            seats,
            note,
            engine,
            spec_template: _,
            handbook_sections: _,
            is_verifier,
        } = card;
        phone::CrewMemberDraft {
            name: name_of(name),
            worker: self.worker_ref(who),
            avatar: look.as_ref().map(avatar),
            is_lead: *is_lead,
            model: model.clone(),
            effort: effort.clone(),
            tier: tier.clone(),
            seats: *seats,
            note: note.as_deref().map(|note| places.words(note)),
            engine: engine.map(words::engine),
            is_verifier: is_verifier.filter(|_| self.crew4),
        }
    }
}

/// `##` titles a card names, each as long as a phone takes one.
fn titles(titles: &[String], most: usize) -> Vec<String> {
    titles
        .iter()
        .take(most)
        .map(|title| cut_chars(title, MAX_CREW_TEMPLATE_CHARS).to_owned())
        .collect()
}

pub(super) fn avatar(avatar: &TeamRoleAvatar) -> phone::CrewAvatar {
    match avatar {
        TeamRoleAvatar::Icon { icon, color } => phone::CrewAvatar::Icon {
            icon: words::icon(*icon),
            color: words::color(*color),
        },
        TeamRoleAvatar::Text { text, color } => phone::CrewAvatar::Text {
            text: text.clone(),
            color: words::color(*color),
        },
        TeamRoleAvatar::Image { version } => phone::CrewAvatar::Image {
            version: version.clone(),
        },
    }
}

/// A card as a phone wrote it; `None` where strict reading already refused it. Whether it
/// verifies is read only from a phone given `crew4`.
pub(crate) fn new_member(
    card: phone::NewCrewMember,
    crew4: bool,
) -> Option<cm_proto::NewCrewMember> {
    let phone::NewCrewMember {
        name,
        worker: who,
        avatar,
        is_lead,
        model,
        effort,
        tier,
        seats,
        note,
        engine,
        spec_template,
        handbook_sections,
        is_verifier,
    } = card;
    let is_verifier = is_verifier.filter(|_| crew4);
    let avatar = match avatar {
        None => None,
        Some(phone::CrewAvatar::Icon { icon, color }) => Some(TeamRoleAvatar::Icon {
            icon: words::icon_from(icon)?,
            color: words::color_from(color)?,
        }),
        Some(phone::CrewAvatar::Text { text, color }) => Some(TeamRoleAvatar::Text {
            text,
            color: words::color_from(color)?,
        }),
        Some(phone::CrewAvatar::Image { version }) => Some(TeamRoleAvatar::Image { version }),
        Some(phone::CrewAvatar::Unknown) => return None,
    };
    let engine = match engine {
        None => None,
        Some(engine) => Some(words::engine_from(engine)?),
    };
    Some(cm_proto::NewCrewMember {
        name,
        worker: super::worker_from(&who)?,
        avatar,
        is_lead,
        model,
        effort,
        tier,
        seats,
        note,
        engine,
        // Absent: the card keeps its own.
        spec_template,
        handbook_sections,
        is_verifier,
    })
}
