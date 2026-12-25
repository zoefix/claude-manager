//! Checks of what the person (or a lineup) writes on a project and its member cards.

use cm_proto::{
    ApiError, CrewCapacity, CrewMember, MAX_CREW_CAPACITIES, MAX_CREW_HANDBOOK_BYTES,
    MAX_CREW_MEMBERS, MAX_CREW_NAME_CHARS, MAX_CREW_NOTE_CHARS, MAX_CREW_SEATS, NewCrewMember,
    TeamColor, TeamMemberRef, TeamRoleAvatar, TeamRoleIcon,
};

use super::settings;
use crate::teams::secrets;
use crate::teams::validate;

/// Most tasks one capacity lets run at once.
const MAX_CAPACITY: u32 = 1024;
const MAX_EFFORT_CHARS: usize = 32;

pub(in crate::crew) fn invalid(field: &str, reason: &str, message: impl Into<String>) -> ApiError {
    ApiError::invalid_request(message)
        .with_param("field", field)
        .with_param("reason", reason)
}

/// One line of 1–`most` characters without control characters, trimmed.
pub(in crate::crew) fn line(field: &str, text: &str, most: usize) -> Result<String, ApiError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(invalid(field, "empty", format!("{field} is empty")));
    }
    if text.chars().count() > most {
        return Err(invalid(
            field,
            "too_long",
            format!("{field} is longer than {most} characters"),
        )
        .with_param("limit", most));
    }
    if text.chars().any(char::is_control) {
        return Err(invalid(
            field,
            "control",
            format!("{field} has control characters"),
        ));
    }
    Ok(text.to_owned())
}

/// Text of several lines without other control characters, trimmed.
pub(in crate::crew) fn text(field: &str, text: &str, bytes: usize) -> Result<String, ApiError> {
    let text = text.trim();
    if text.len() > bytes {
        return Err(invalid(
            field,
            "too_long",
            format!("{field} is longer than {} KiB", bytes / 1024),
        )
        .with_param("limit", bytes));
    }
    if text
        .chars()
        .any(|character| character.is_control() && !matches!(character, '\n' | '\t' | '\r'))
    {
        return Err(invalid(
            field,
            "control",
            format!("{field} has control characters"),
        ));
    }
    Ok(text.to_owned())
}

/// Refuses text that looks like it holds a key, token or password.
pub(in crate::crew) fn no_secret(field: &str, text: &str) -> Result<(), ApiError> {
    match secrets::secret_line(text) {
        Some(line) => Err(invalid(
            field,
            "secret",
            format!("line {line} of {field} looks like a key, token or password"),
        )
        .with_param("line", line)),
        None => Ok(()),
    }
}

pub(in crate::crew) fn project_name(text: &str) -> Result<String, ApiError> {
    name("name", text)
}

/// A name of 1–32 characters; whatever is wrong with it, or who has it, is `reason: name`.
fn name(field: &str, text: &str) -> Result<String, ApiError> {
    line(field, text, MAX_CREW_NAME_CHARS).map_err(|error| error.with_param("reason", "name"))
}

pub(in crate::crew) fn handbook(text_: &str) -> Result<String, ApiError> {
    let kept = text("text", text_, MAX_CREW_HANDBOOK_BYTES)?;
    no_secret("text", &kept)?;
    Ok(kept)
}

pub(in crate::crew) fn capacities(
    capacities: Vec<CrewCapacity>,
) -> Result<Vec<CrewCapacity>, ApiError> {
    if capacities.len() > MAX_CREW_CAPACITIES {
        return Err(invalid(
            "capacities",
            "too_many",
            format!("a project has at most {MAX_CREW_CAPACITIES} capacities"),
        )
        .with_param("limit", MAX_CREW_CAPACITIES));
    }
    let mut kept: Vec<CrewCapacity> = Vec::with_capacity(capacities.len());
    for capacity in capacities {
        let name = name("capacities", &capacity.name)?;
        if !(1..=MAX_CAPACITY).contains(&capacity.limit) {
            return Err(invalid(
                "capacities",
                "limit",
                format!("a capacity takes 1 to {MAX_CAPACITY} tasks at once"),
            ));
        }
        if kept.iter().any(|other| is_same_name(&other.name, &name)) {
            return Err(invalid(
                "capacities",
                "name",
                format!("two capacities are called {name}"),
            ));
        }
        kept.push(CrewCapacity {
            name,
            limit: capacity.limit,
        });
    }
    Ok(kept)
}

/// Names that differ only in case are the same.
pub(in crate::crew) fn is_same_name(left: &str, right: &str) -> bool {
    left.trim().to_lowercase() == right.trim().to_lowercase()
}

/// A card as written, with `id` and what it had before; its worker is checked elsewhere.
/// `others` are the project's other cards.
pub(in crate::crew) fn member(
    new: NewCrewMember,
    id: String,
    before: Option<&CrewMember>,
    others: &[&CrewMember],
) -> Result<CrewMember, ApiError> {
    let name = name("name", &new.name)?;
    if others.iter().any(|other| is_same_name(&other.name, &name)) {
        return Err(invalid(
            "name",
            "name",
            format!("another member of the project is called {name}"),
        )
        .with_param("name", name));
    }
    if others.len() >= MAX_CREW_MEMBERS {
        return Err(invalid(
            "member",
            "too_many",
            format!("a project has at most {MAX_CREW_MEMBERS} members"),
        )
        .with_param("limit", MAX_CREW_MEMBERS));
    }
    let avatar = match new.avatar {
        Some(avatar) => validate::avatar(avatar, before.map(|before| &before.avatar))?,
        None => before.map_or_else(
            || fitting_avatar(&name, new.is_lead),
            |before| before.avatar.clone(),
        ),
    };
    let seats = new.seats.unwrap_or(1);
    if !(1..=MAX_CREW_SEATS).contains(&seats) {
        return Err(invalid(
            "seats",
            "range",
            format!("a member runs 1 to {MAX_CREW_SEATS} tasks at once"),
        ));
    }
    if new.is_lead && new.worker.account().is_none() {
        return Err(invalid(
            "isLead",
            "lead_account",
            "only an account can be a pilot",
        ));
    }
    if new.is_lead && new.is_verifier == Some(true) {
        return Err(invalid(
            "isVerifier",
            "lead",
            "a pilot does not verify: mark a card that does tasks",
        ));
    }
    if new.engine.is_some() && !matches!(new.worker, TeamMemberRef::Account(_)) {
        return Err(invalid(
            "engine",
            "engine_account",
            "only an account's Claude has a choice of sign-in",
        ));
    }
    let note = match new.note.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(note) => {
            let note = text("note", note, MAX_CREW_NOTE_CHARS * 4)?;
            if note.chars().count() > MAX_CREW_NOTE_CHARS {
                return Err(invalid(
                    "note",
                    "too_long",
                    format!("the note is longer than {MAX_CREW_NOTE_CHARS} characters"),
                )
                .with_param("limit", MAX_CREW_NOTE_CHARS));
            }
            no_secret("note", &note)?;
            Some(note)
        }
    };
    let spec_template = match new.spec_template {
        Some(parts) => settings::spec_template(&parts)?,
        None => before.map_or_else(Vec::new, |before| before.spec_template.clone()),
    };
    let handbook_sections = match new.handbook_sections {
        Some(names) => settings::handbook_sections(&names)?,
        None => before.map_or_else(Vec::new, |before| before.handbook_sections.clone()),
    };
    Ok(CrewMember {
        id,
        name,
        avatar,
        worker: new.worker,
        worker_name: String::new(),
        is_lead: new.is_lead,
        model: validate::option_name("model", new.model)?,
        effort: short_option("effort", new.effort)?,
        tier: tier(new.tier)?,
        seats,
        note,
        engine: new.engine,
        is_held: before.is_some_and(|before| before.is_held),
        held_by: before
            .filter(|before| before.is_held)
            .and_then(|before| before.held_by.clone()),
        spec_template,
        handbook_sections,
        // A card that becomes a pilot verifies no more.
        is_verifier: !new.is_lead
            && new
                .is_verifier
                .unwrap_or_else(|| before.is_some_and(|before| before.is_verifier)),
    })
}

pub(in crate::crew) fn short_option(
    field: &str,
    value: Option<String>,
) -> Result<Option<String>, ApiError> {
    let value = validate::option_name(field, value)?;
    match value {
        Some(value) if value.len() > MAX_EFFORT_CHARS => Err(invalid(
            field,
            "too_long",
            format!("{field} is longer than {MAX_EFFORT_CHARS} characters"),
        )),
        value => Ok(value),
    }
}

/// A speed's name; whether the model lists it is looked at when a run starts.
pub(in crate::crew) fn tier(value: Option<String>) -> Result<Option<String>, ApiError> {
    match value.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(tier) if crate::team::models::is_tier(tier) => Ok(Some(tier.to_owned())),
        Some(_) => Err(invalid(
            "tier",
            "invalid",
            "tier is one the member's model lists (members shows them), or default",
        )),
    }
}

/// Words in a duty's name, and the icon that fits them.
const ICONS: &[(&[&str], TeamRoleIcon, TeamColor)] = &[
    (
        &["review", "審查", "审查", "レビュー"],
        TeamRoleIcon::Review,
        TeamColor::Orange,
    ),
    (
        &["research", "調研", "调研", "研究", "調査"],
        TeamRoleIcon::Research,
        TeamColor::Teal,
    ),
    (
        &["test", "qa", "測試", "测试", "テスト"],
        TeamRoleIcon::Test,
        TeamColor::Green,
    ),
    (
        &["debug", "bug", "除錯", "調試", "调试", "修"],
        TeamRoleIcon::Debug,
        TeamColor::Red,
    ),
    (
        &["architect", "架構", "架构"],
        TeamRoleIcon::Architecture,
        TeamColor::Indigo,
    ),
    (
        &["doc", "文件", "文档", "ドキュメント"],
        TeamRoleIcon::Docs,
        TeamColor::Violet,
    ),
    (
        &["ops", "運維", "运维", "部署", "deploy", "運用"],
        TeamRoleIcon::Operations,
        TeamColor::Slate,
    ),
    (
        &["secur", "安全", "セキュリティ"],
        TeamRoleIcon::Security,
        TeamColor::Red,
    ),
    (
        &["perform", "效能", "性能"],
        TeamRoleIcon::Performance,
        TeamColor::Amber,
    ),
    (
        &["data", "資料", "数据", "データ"],
        TeamRoleIcon::Data,
        TeamColor::Teal,
    ),
    (
        &["translat", "i18n", "翻譯", "翻译", "翻訳"],
        TeamRoleIcon::Translate,
        TeamColor::Blue,
    ),
    (
        &["market", "行銷", "营销"],
        TeamRoleIcon::Marketing,
        TeamColor::Pink,
    ),
    (
        &["product", "產品", "产品", "プロダクト"],
        TeamRoleIcon::Product,
        TeamColor::Violet,
    ),
    (
        &["accept", "驗收", "验收", "受け入れ"],
        TeamRoleIcon::Acceptance,
        TeamColor::Teal,
    ),
    (
        &["design", "ui", "設計", "设计", "デザイン"],
        TeamRoleIcon::Design,
        TeamColor::Pink,
    ),
    (
        &[
            "front", "back", "code", "dev", "前端", "後端", "后端", "程式", "程序",
        ],
        TeamRoleIcon::Code,
        TeamColor::Blue,
    ),
];

/// An icon that fits the name, else its first letter.
pub(in crate::crew) fn fitting_avatar(name: &str, is_lead: bool) -> TeamRoleAvatar {
    if is_lead {
        return TeamRoleAvatar::Icon {
            icon: TeamRoleIcon::Lead,
            color: TeamColor::Amber,
        };
    }
    let lower = name.to_lowercase();
    // 程式設計 is code, not design.
    let is_code = lower.contains("程式") || lower.contains("程序");
    ICONS
        .iter()
        .filter(|(_, icon, _)| !(is_code && *icon == TeamRoleIcon::Design))
        .find(|(words, _, _)| words.iter().any(|word| lower.contains(word)))
        .map_or_else(
            || TeamRoleAvatar::Text {
                text: name
                    .chars()
                    .next()
                    .map_or_else(|| "?".to_owned(), |first| first.to_uppercase().collect()),
                color: TeamColor::Slate,
            },
            |(_, icon, color)| TeamRoleAvatar::Icon {
                icon: *icon,
                color: *color,
            },
        )
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    pub(in crate::crew) fn card(name: &str) -> NewCrewMember {
        NewCrewMember {
            engine: None,
            name: name.into(),
            worker: TeamMemberRef::Agent("a0001".into()),
            avatar: None,
            is_lead: false,
            model: None,
            effort: None,
            tier: None,
            seats: None,
            note: None,
            spec_template: None,
            handbook_sections: None,
            is_verifier: None,
        }
    }

    fn reason(result: Result<CrewMember, ApiError>) -> String {
        result
            .unwrap_err()
            .param("reason")
            .unwrap_or_default()
            .to_owned()
    }

    #[test]
    fn a_card_is_checked_before_it_is_kept() {
        let front = member(card(" 前端 "), "maaaaa".into(), None, &[]).unwrap();
        assert_eq!((front.name.as_str(), front.seats), ("前端", 1));
        let taken = member(card("Front"), "m1".into(), None, &[]).unwrap();
        assert_eq!(
            reason(member(card("fRONT"), "m2".into(), None, &[&taken])),
            "name"
        );
        assert_eq!(
            reason(member(card(&"x".repeat(33)), "m1".into(), None, &[])),
            "name"
        );
        let with = |edit: fn(&mut NewCrewMember)| {
            let mut new = card("Front");
            edit(&mut new);
            reason(member(new, "m1".into(), None, &[]))
        };
        assert_eq!(with(|new| new.seats = Some(0)), "range");
        assert_eq!(with(|new| new.seats = Some(257)), "range");
        assert_eq!(with(|new| new.is_lead = true), "lead_account");
        assert_eq!(
            with(|new| new.note =
                Some(concat!("token: ghp", "_0123456789abcdefghijABCDEFGHIJ012345").into())),
            "secret"
        );
        assert_eq!(with(|new| new.tier = Some("--yolo".into())), "invalid");
        assert_eq!(with(|new| new.effort = Some("e".repeat(33))), "too_long");
    }

    #[test]
    fn an_icon_fits_the_name() {
        let icon = |name: &str| match fitting_avatar(name, false) {
            TeamRoleAvatar::Icon { icon, .. } => Some(icon),
            _ => None,
        };
        assert_eq!(icon("程式設計"), Some(TeamRoleIcon::Code));
        assert_eq!(icon("程式碼審查"), Some(TeamRoleIcon::Review));
        assert_eq!(icon("UI 設計"), Some(TeamRoleIcon::Design));
        assert_eq!(icon("Testing"), Some(TeamRoleIcon::Test));
        assert_eq!(icon("小明"), None);
    }

    #[test]
    fn capacities_have_their_own_names_and_room() {
        let capacity = |name: &str, limit| CrewCapacity {
            name: name.into(),
            limit,
        };
        assert!(capacities(vec![capacity("建置", 3), capacity("GPU", 1)]).is_ok());
        assert!(capacities(vec![capacity("GPU", 3), capacity("gpu", 1)]).is_err());
        assert!(capacities(vec![capacity("GPU", 0)]).is_err());
        assert!(capacities(vec![capacity("x", 1); 17]).is_err());
    }

    #[test]
    fn the_handbook_holds_no_secret() {
        assert!(handbook("line one\nline two").is_ok());
        assert!(handbook(&"x".repeat(MAX_CREW_HANDBOOK_BYTES + 1)).is_err());
        assert!(handbook("password = hunter2hunter2hunter2").is_err());
    }
}
