//! A project's settings that only the person writes (hand-in, worktrees, member commands and
//! read folders, the machine status and dashboard commands, the goals its leads may open, how
//! far apart its leads hear news that can wait, the watches each lead keeps, whether work goes on
//! with another account's Codex by itself) and a card's spec template: as the store keeps them,
//! and checked.

use cm_proto::{
    ApiError, CrewBoardMode, CrewHandInCommands, CrewMember, CrewProject,
    DEFAULT_CREW_NEWS_MINUTES, DEFAULT_CREW_OPEN_GOALS, DEFAULT_CREW_WATCHES,
    MAX_CREW_BOARD_IGNORED, MAX_CREW_COMMAND_CHARS, MAX_CREW_HANDBOOK_SECTIONS,
    MAX_CREW_MEMBER_COMMANDS, MAX_CREW_NEWS_MINUTES, MAX_CREW_OPEN_GOALS, MAX_CREW_SPARE_WORKTREES,
    MAX_CREW_TEMPLATE_CHARS, MAX_CREW_TEMPLATE_PARTS, MAX_CREW_WATCHES, MIN_CREW_WATCHES,
    UpdateCrewProject,
};
use serde::{Deserialize, Serialize};

use super::validate::{self, invalid};
use crate::crew::board::record::{from_json, json};

const MAX_SECTION_CHARS: usize = 80;
const MAX_IGNORED_CHARS: usize = 200;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    hand_in: Option<CrewHandInCommands>,
    keep_merged_worktrees: bool,
    spare_worktrees: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    member_commands: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    member_read_folders: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    machine_command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dashboard_command: Option<String>,
    /// Kept only once the person changed it: `None` is the default.
    #[serde(skip_serializing_if = "Option::is_none")]
    leads_open_goals: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_open_goals: Option<u32>,
    /// Kept only once the person changed it: `None` is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    board: Option<CrewBoardMode>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    board_ignored: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    default_verifier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    news_minutes: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_watches: Option<u32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    switch_codex_accounts: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Template {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    spec_template: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    handbook_sections: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    is_verifier: bool,
}

pub(super) fn kept(view: &CrewProject) -> Option<String> {
    Some(json(&Settings {
        hand_in: view.hand_in.clone(),
        keep_merged_worktrees: view.keep_merged_worktrees,
        spare_worktrees: view.spare_worktrees,
        member_commands: view.member_commands.clone(),
        member_read_folders: view.member_read_folders.clone(),
        machine_command: view.machine_command.clone(),
        dashboard_command: view.dashboard_command.clone(),
        leads_open_goals: (!view.leads_open_goals).then_some(false),
        max_open_goals: (view.max_open_goals != DEFAULT_CREW_OPEN_GOALS)
            .then_some(view.max_open_goals),
        board: (!view.board.is_on()).then_some(view.board),
        board_ignored: view.board_ignored.clone(),
        default_verifier: view.default_verifier.clone(),
        news_minutes: (view.news_minutes != DEFAULT_CREW_NEWS_MINUTES).then_some(view.news_minutes),
        max_watches: (view.max_watches != DEFAULT_CREW_WATCHES).then_some(view.max_watches),
        switch_codex_accounts: view.switch_codex_accounts,
    }))
}

pub(super) fn restore(view: &mut CrewProject, kept: Option<&str>) {
    let settings: Settings = kept.and_then(from_json).unwrap_or_default();
    view.hand_in = settings.hand_in;
    view.keep_merged_worktrees = settings.keep_merged_worktrees;
    view.spare_worktrees = settings.spare_worktrees.min(MAX_CREW_SPARE_WORKTREES);
    view.member_commands = settings.member_commands;
    view.member_read_folders = settings.member_read_folders;
    view.machine_command = settings.machine_command;
    view.dashboard_command = settings.dashboard_command;
    view.leads_open_goals = settings.leads_open_goals.unwrap_or(true);
    view.max_open_goals = settings
        .max_open_goals
        .unwrap_or(DEFAULT_CREW_OPEN_GOALS)
        .clamp(1, MAX_CREW_OPEN_GOALS);
    view.board = settings.board.unwrap_or_default();
    view.board_ignored = settings.board_ignored;
    view.default_verifier = settings.default_verifier;
    view.news_minutes = settings
        .news_minutes
        .unwrap_or(DEFAULT_CREW_NEWS_MINUTES)
        .min(MAX_CREW_NEWS_MINUTES);
    view.max_watches = settings
        .max_watches
        .unwrap_or(DEFAULT_CREW_WATCHES)
        .clamp(MIN_CREW_WATCHES, MAX_CREW_WATCHES);
    view.switch_codex_accounts = settings.switch_codex_accounts;
}

pub(super) fn kept_template(member: &CrewMember) -> Option<String> {
    if member.spec_template.is_empty() && member.handbook_sections.is_empty() && !member.is_verifier
    {
        return None;
    }
    Some(json(&Template {
        spec_template: member.spec_template.clone(),
        handbook_sections: member.handbook_sections.clone(),
        is_verifier: member.is_verifier,
    }))
}

pub(super) fn restore_template(member: &mut CrewMember, kept: Option<&str>) {
    let template: Template = kept.and_then(from_json).unwrap_or_default();
    member.spec_template = template.spec_template;
    member.handbook_sections = template.handbook_sections;
    member.is_verifier = template.is_verifier;
}

/// What an update changes of the settings, checked.
pub(super) struct Changes {
    hand_in: Option<Option<CrewHandInCommands>>,
    keep_merged_worktrees: Option<bool>,
    spare_worktrees: Option<u32>,
    member_commands: Option<Vec<String>>,
    machine_command: Option<Option<String>>,
    dashboard_command: Option<Option<String>>,
    leads_open_goals: Option<bool>,
    max_open_goals: Option<u32>,
    board: Option<CrewBoardMode>,
    board_ignored: Option<Vec<String>>,
    /// `Some(None)` takes the default verifier away.
    default_verifier: Option<Option<String>>,
    news_minutes: Option<u32>,
    max_watches: Option<u32>,
    switch_codex_accounts: Option<bool>,
}

impl Changes {
    pub(super) fn of(update: &UpdateCrewProject) -> Result<Self, ApiError> {
        let hand_in = match &update.hand_in {
            None => None,
            Some(commands) => {
                let status = match &commands.status {
                    None => None,
                    Some(status) => command("handIn", status)?,
                };
                Some(
                    command("handIn", &commands.command)?
                        .map(|command| CrewHandInCommands { command, status }),
                )
            }
        };
        if let Some(spares) = update.spare_worktrees
            && spares > MAX_CREW_SPARE_WORKTREES
        {
            return Err(invalid(
                "spareWorktrees",
                "range",
                format!("a project keeps at most {MAX_CREW_SPARE_WORKTREES} spare worktrees"),
            )
            .with_param("limit", MAX_CREW_SPARE_WORKTREES));
        }
        if let Some(most) = update.max_open_goals
            && !(1..=MAX_CREW_OPEN_GOALS).contains(&most)
        {
            return Err(invalid(
                "maxOpenGoals",
                "range",
                format!("pilots may keep 1 to {MAX_CREW_OPEN_GOALS} goals open"),
            )
            .with_param("limit", MAX_CREW_OPEN_GOALS));
        }
        if let Some(minutes) = update.news_minutes
            && minutes > MAX_CREW_NEWS_MINUTES
        {
            return Err(invalid(
                "newsMinutes",
                "range",
                format!("news is held back at most {MAX_CREW_NEWS_MINUTES} minutes"),
            )
            .with_param("limit", MAX_CREW_NEWS_MINUTES));
        }
        if let Some(most) = update.max_watches
            && !(MIN_CREW_WATCHES..=MAX_CREW_WATCHES).contains(&most)
        {
            return Err(invalid(
                "maxWatches",
                "range",
                format!("a pilot keeps {MIN_CREW_WATCHES} to {MAX_CREW_WATCHES} watches at once"),
            )
            .with_param("limit", MAX_CREW_WATCHES));
        }
        Ok(Self {
            hand_in,
            keep_merged_worktrees: update.keep_merged_worktrees,
            spare_worktrees: update.spare_worktrees,
            member_commands: update
                .member_commands
                .as_deref()
                .map(member_commands)
                .transpose()?,
            machine_command: update
                .machine_command
                .as_deref()
                .map(|text| command("machineCommand", text))
                .transpose()?,
            dashboard_command: update
                .dashboard_command
                .as_deref()
                .map(|text| command("dashboardCommand", text))
                .transpose()?,
            leads_open_goals: update.leads_open_goals,
            max_open_goals: update.max_open_goals,
            board: update.board,
            board_ignored: update
                .board_ignored
                .as_deref()
                .map(board_ignored)
                .transpose()?,
            default_verifier: update
                .default_verifier
                .as_deref()
                .map(|card| (!card.trim().is_empty()).then(|| card.trim().to_owned())),
            news_minutes: update.news_minutes,
            max_watches: update.max_watches,
            switch_codex_accounts: update.switch_codex_accounts,
        })
    }

    /// Applied to the project as it is; refused as a whole when the default verifier is no card
    /// of it.
    pub(super) fn apply(self, view: &mut CrewProject) -> Result<(), ApiError> {
        if let Some(Some(card)) = &self.default_verifier {
            let Some(member) = view.members.iter().find(|member| member.id == *card) else {
                return Err(invalid(
                    "defaultVerifier",
                    "unknown",
                    "the default verifier is one of the project's member cards, by id",
                ));
            };
            if member.is_lead || !member.is_verifier {
                return Err(invalid(
                    "defaultVerifier",
                    "not_verifier",
                    format!("{} is not marked as a verifier", member.name),
                ));
            }
        }
        if let Some(hand_in) = self.hand_in {
            view.hand_in = hand_in;
        }
        if let Some(keep) = self.keep_merged_worktrees {
            view.keep_merged_worktrees = keep;
        }
        if let Some(spares) = self.spare_worktrees {
            view.spare_worktrees = spares;
        }
        if let Some(commands) = self.member_commands {
            view.member_commands = commands;
        }
        if let Some(command) = self.machine_command {
            view.machine_command = command;
        }
        if let Some(command) = self.dashboard_command {
            view.dashboard_command = command;
        }
        if let Some(open) = self.leads_open_goals {
            view.leads_open_goals = open;
        }
        if let Some(most) = self.max_open_goals {
            view.max_open_goals = most;
        }
        if let Some(mode) = self.board {
            view.board = mode;
        }
        if let Some(ignored) = self.board_ignored {
            view.board_ignored = ignored;
        }
        if let Some(card) = self.default_verifier {
            view.default_verifier = card;
        }
        if let Some(minutes) = self.news_minutes {
            view.news_minutes = minutes;
        }
        if let Some(most) = self.max_watches {
            view.max_watches = most;
        }
        if let Some(switches) = self.switch_codex_accounts {
            view.switch_codex_accounts = switches;
        }
        Ok(())
    }

    /// The dashboard command is set anew, or taken away.
    pub(super) fn sets_dashboard(&self) -> bool {
        self.dashboard_command.is_some()
    }
}

/// A command as the person wrote it; `None` when it is empty.
fn command(field: &str, text: &str) -> Result<Option<String>, ApiError> {
    let text = validate::text(field, text, MAX_CREW_COMMAND_CHARS * 4)?;
    if text.chars().count() > MAX_CREW_COMMAND_CHARS {
        return Err(invalid(
            field,
            "too_long",
            format!("a command is at most {MAX_CREW_COMMAND_CHARS} characters"),
        )
        .with_param("limit", MAX_CREW_COMMAND_CHARS));
    }
    Ok((!text.is_empty()).then_some(text))
}

/// The commands members may run themselves: they are told to members, so no secrets.
fn member_commands(commands: &[String]) -> Result<Vec<String>, ApiError> {
    let kept = list(
        "memberCommands",
        commands,
        MAX_CREW_MEMBER_COMMANDS,
        MAX_CREW_COMMAND_CHARS,
    )?;
    for command in &kept {
        validate::no_secret("memberCommands", command)?;
    }
    Ok(kept)
}

/// Files that never count as a task's change on the board: names, or paths relative to the
/// repository, never outside it.
fn board_ignored(paths: &[String]) -> Result<Vec<String>, ApiError> {
    let kept = list(
        "boardIgnored",
        paths,
        MAX_CREW_BOARD_IGNORED,
        MAX_IGNORED_CHARS,
    )?;
    for path in &kept {
        let is_absolute = path.starts_with(['/', '\\', '~'])
            || path.as_bytes().get(1).is_some_and(|byte| *byte == b':');
        if is_absolute || path.split(['/', '\\']).any(|part| part == "..") {
            return Err(invalid(
                "boardIgnored",
                "relative",
                "a file of the list is relative to the repository, without ..",
            ));
        }
    }
    Ok(kept)
}

pub(super) fn spec_template(parts: &[String]) -> Result<Vec<String>, ApiError> {
    list(
        "specTemplate",
        parts,
        MAX_CREW_TEMPLATE_PARTS,
        MAX_CREW_TEMPLATE_CHARS,
    )
}

pub(super) fn handbook_sections(names: &[String]) -> Result<Vec<String>, ApiError> {
    list(
        "handbookSections",
        names,
        MAX_CREW_HANDBOOK_SECTIONS,
        MAX_SECTION_CHARS,
    )
}

/// At most `most` lines, each of at most `chars`, without repeats.
fn list(field: &str, lines: &[String], most: usize, chars: usize) -> Result<Vec<String>, ApiError> {
    if lines.len() > most {
        return Err(
            invalid(field, "too_many", format!("{field} holds at most {most}"))
                .with_param("limit", most),
        );
    }
    let mut kept: Vec<String> = Vec::with_capacity(lines.len());
    for line in lines {
        let line = validate::line(field, line, chars)?;
        if !kept.contains(&line) {
            kept.push(line);
        }
    }
    Ok(kept)
}
