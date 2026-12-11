//! A crew task's conversation long held in Claude Code's terminal by what only the person
//! answers there (`crew_terminal_waits`): one notification per question, the hour's in place of
//! the ten minutes'; clicking opens 「協作」.

use std::collections::BTreeMap;

use cm_model::Language;

use super::SystemNote;
use super::text::NEEDS_YOU_PREFIX;

/// The task's title, the member's name and the menu's title are cut to fit a banner.
const TITLE_CHARS: usize = 40;

pub(super) fn terminal_waits(params: &BTreeMap<String, String>, language: Language) -> SystemNote {
    let said = |key: &str| {
        params
            .get(key)
            .map_or_else(String::new, |text| cut(text, TITLE_CHARS))
    };
    let is_hour = params.get("minutes").is_some_and(|minutes| minutes == "60");
    let title = match (language, is_hour) {
        (Language::ZhTw, false) => "終端機已等你 10 分鐘",
        (Language::ZhTw, true) => "終端機已等你 1 小時",
        (Language::ZhCn, false) => "终端已等你 10 分钟",
        (Language::ZhCn, true) => "终端已等你 1 小时",
        (Language::Ja, false) => "ターミナルが 10 分間あなたを待っています",
        (Language::Ja, true) => "ターミナルが 1 時間あなたを待っています",
        (Language::En, false) => "A terminal has waited 10 minutes for you",
        (Language::En, true) => "A terminal has waited an hour for you",
    };
    let menu = said("menu");
    let what = if menu.is_empty() {
        let kind = params.get("kind").map_or("", String::as_str);
        match (language, kind) {
            (Language::ZhTw, "permission") => "等你授權".to_owned(),
            (Language::ZhTw, "plan") => "等你核准計畫".to_owned(),
            (Language::ZhTw, _) => "等你在終端機回答".to_owned(),
            (Language::ZhCn, "permission") => "等你授权".to_owned(),
            (Language::ZhCn, "plan") => "等你批准计划".to_owned(),
            (Language::ZhCn, _) => "等你在终端里回答".to_owned(),
            (Language::Ja, "permission") => "許可を待っています".to_owned(),
            (Language::Ja, "plan") => "計画の承認を待っています".to_owned(),
            (Language::Ja, _) => "ターミナルでの回答を待っています".to_owned(),
            (Language::En, "permission") => "waits for your permission".to_owned(),
            (Language::En, "plan") => "waits for you to approve its plan".to_owned(),
            (Language::En, _) => "waits for your answer in its terminal".to_owned(),
        }
    } else {
        match language {
            Language::ZhTw => format!("停在選單「{menu}」"),
            Language::ZhCn => format!("停在菜单“{menu}”"),
            Language::Ja => format!("メニュー「{menu}」で止まっています"),
            Language::En => format!("stuck on the menu “{menu}”"),
        }
    };
    let (member, task) = (said("member"), said("title"));
    let body = match language {
        Language::ZhTw => format!("{member}・「{task}」：{what}"),
        Language::ZhCn => format!("{member}・“{task}”：{what}"),
        Language::Ja => format!("{member}・「{task}」：{what}"),
        Language::En => format!("{member} · “{task}”: {what}"),
    };
    SystemNote {
        id: format!("{NEEDS_YOU_PREFIX}terminal-{}", said("question")),
        title: title.to_owned(),
        body,
    }
}

fn cut(text: &str, most: usize) -> String {
    text.chars()
        .filter(|char| !char.is_control())
        .take(most)
        .collect::<String>()
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use cm_proto::{Event, Notice, NoticeCode};

    use super::*;

    fn params(minutes: &str, extra: &[(&str, &str)]) -> BTreeMap<String, String> {
        [
            ("minutes", minutes),
            ("question", "q7f2a9"),
            ("title", "登入頁"),
            ("member", "前端"),
            ("kind", "terminal"),
        ]
        .iter()
        .chain(extra)
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
    }

    /// X8DD9AT2.
    #[test]
    fn a_long_held_terminal_says_who_waits_on_what_and_opens_the_crew() {
        let mut notice = Notice::new(NoticeCode::CrewTerminalWaits, None);
        notice.params = params("10", &[("menu", "Select model")]);
        let note = super::super::note_for(&Event::Notice(notice), Language::ZhTw).unwrap();
        assert_eq!(note.id, "needs-you-terminal-q7f2a9");
        assert_eq!(note.title, "終端機已等你 10 分鐘");
        assert_eq!(note.body, "前端・「登入頁」：停在選單「Select model」");
        let note = terminal_waits(&params("60", &[("kind", "permission")]), Language::En);
        assert_eq!(note.title, "A terminal has waited an hour for you");
        assert_eq!(note.body, "前端 · “登入頁”: waits for your permission");
        assert_eq!(
            terminal_waits(&params("60", &[]), Language::Ja).title,
            "ターミナルが 1 時間あなたを待っています"
        );
        assert_eq!(
            terminal_waits(&params("10", &[]), Language::ZhCn).body,
            "前端・“登入頁”：等你在终端里回答"
        );
    }
}
