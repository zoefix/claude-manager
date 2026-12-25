//! The line a notification of 協作 shows on a phone that cannot word its kind itself, in the
//! phone's language, in the app's own words (`i18n/locales/<language>/crew.json`); and the one
//! line of a command to approve, which every other phone shows.

use cm_model::Provider;
use cm_remote::{PushCrewNeed, PushMessage, PushMessageDetail, PushMessageKind};

use super::crew_alerts::Alert;
use super::words::Language;

/// What the computer words itself, as the message's need does not say it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Own {
    /// A member waits for a command to be approved, which only the computer shows whole.
    Command,
    /// A card waits in the lead's chat.
    Card,
    /// The lead asks.
    Asked,
    /// A report has something for the person.
    Report,
    Lineup,
    /// A question of the lead's nears its due time, unanswered.
    DueSoon,
    /// A question of the lead's is past its due time.
    Overdue,
    /// Another goal's lead opened the goal.
    NewGoal,
    /// A thread of the goal's board is handed to the person.
    Thread,
}

/// The line for `message` in `language`; `computer` is the name to show. `agent` is whose agent
/// cannot work, where the message's title does not say it.
pub(crate) fn fallback(
    message: &PushMessage,
    language: &str,
    computer: &str,
    own: Option<Own>,
    agent: Option<Provider>,
) -> String {
    let language = Language::of(language);
    let crew = message.crew.as_ref();
    let need = crew.and_then(|crew| crew.need);
    let member = crew
        .and_then(|crew| crew.member.as_ref())
        .map(|member| member.text.as_str())
        .unwrap_or_default();
    let detail = match &message.detail {
        Some(PushMessageDetail::Question { first, .. }) => first.text.as_str(),
        Some(PushMessageDetail::Line { text }) => text.text.as_str(),
        _ => "",
    };
    let head = match (own, message.kind) {
        (Some(own), _) => language.own(own, member),
        (_, PushMessageKind::CrewTask) => language.task(need, member, detail),
        (_, PushMessageKind::CrewGoal) => language.goal(need).to_owned(),
        (_, PushMessageKind::CrewWorker) => match agent {
            Some(agent) => language.agent(need).replace("{name}", agent.name()),
            None => language.worker(need).to_owned(),
        },
        // An alert's title says it all.
        (_, PushMessageKind::NeedsYou) => String::new(),
        _ => language.with(language.replied(), detail),
    };
    [head.as_str(), message.title.text.as_str(), computer]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// What a notification says of a command a member asks to run: these words alone, as nothing of
/// the command goes out.
pub(crate) fn command_waits(language: &str) -> &'static str {
    Language::of(language).pick([
        "要執行一條指令，等你核准",
        "要运行一条命令，等你批准",
        "コマンドの実行許可を待っています",
        "Waiting for you to approve a command",
    ])
}

/// The title of an alert, with the account's name when it names one.
pub(crate) fn alert_title(alert: Alert, language: &str, account: &str) -> String {
    let words = Language::of(language).pick(match alert {
        Alert::Crashed => [
            "Claude Manager 異常結束後已重新啟動",
            "Claude Manager 异常退出后已重新启动",
            "Claude Manager が異常終了後に再起動しました",
            "Claude Manager restarted after a crash",
        ],
        Alert::GitGuard(_) => [
            "Git 防護擋下了可疑的變更",
            "Git 防护拦下了可疑的改动",
            "Git の保護機能が不審な変更を隔離しました",
            "The git guard stopped a suspicious change",
        ],
        Alert::FilesLow => [
            "這台電腦能開的檔案快用完了",
            "这台电脑能打开的文件快用完了",
            "このコンピュータで開けるファイル数が残りわずかです",
            "This computer is almost out of open files",
        ],
        Alert::LinuxStopped(_) => [
            "Linux 異常停止了",
            "Linux 异常停止了",
            "Linux が異常停止しました",
            "Linux stopped unexpectedly",
        ],
    });
    [account, words]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

impl Language {
    fn own(self, own: Own, member: &str) -> String {
        let words = match own {
            Own::Command => {
                let space = space_after(member);
                return match self {
                    Self::TraditionalChinese => {
                        format!("{member}{space}要執行指令，請到電腦上核准")
                    }
                    Self::SimplifiedChinese => format!("{member}{space}要运行命令，请到电脑上核准"),
                    Self::Japanese => {
                        format!("{member}のコマンドはコンピュータで実行を許可してください")
                    }
                    Self::English => format!("{member}: approve its command on the computer"),
                };
            }
            Own::Card => [
                "駕駛員的對話在等你",
                "驾驶员的对话在等你",
                "パイロットの会話があなたを待っています",
                "The pilot’s conversation waits for you",
            ],
            Own::Asked => [
                "駕駛員有問題問你",
                "驾驶员有问题问你",
                "パイロットから質問があります",
                "The pilot has a question for you",
            ],
            Own::Report => [
                "回報裡有給你的話",
                "回报里有给你的话",
                "レポートにあなた宛ての内容があります",
                "A report has something for you",
            ],
            Own::Lineup => [
                "有一份陣容等你確認",
                "有一份阵容等你确认",
                "編成があなたの確認を待っています",
                "A lineup waits for you",
            ],
            Own::DueSoon => [
                "駕駛員的問題快到期限了",
                "驾驶员的问题快到期限了",
                "パイロットの質問の期限が近づいています",
                "A question of the pilot’s is due soon",
            ],
            Own::Overdue => [
                "駕駛員的問題已過期限",
                "驾驶员的问题已过期限",
                "パイロットの質問が期限を過ぎています",
                "A question of the pilot’s is overdue",
            ],
            Own::NewGoal => [
                "駕駛員開了新目標",
                "驾驶员开了新目标",
                "パイロットが新しいゴールを作りました",
                "A pilot opened a new goal",
            ],
            Own::Thread => [
                "有一串討論交給你決定",
                "有一串讨论交给你决定",
                "掲示板のスレッドがあなたの判断を待っています",
                "A board thread is handed to you to decide",
            ],
        };
        self.pick(words).to_owned()
    }

    fn with(self, head: &str, detail: &str) -> String {
        if detail.is_empty() {
            return head.to_owned();
        }
        let separator = if self == Self::English { ": " } else { "：" };
        format!("{head}{separator}{detail}")
    }

    fn task(self, need: Option<PushCrewNeed>, member: &str, question: &str) -> String {
        let is_question = need == Some(PushCrewNeed::Question);
        if !is_question || member.is_empty() {
            return match self {
                Self::TraditionalChinese | Self::SimplifiedChinese => "需要你",
                Self::Japanese => "あなたを待っています",
                Self::English => "Needs you",
            }
            .to_owned();
        }
        let head = match self {
            Self::TraditionalChinese | Self::SimplifiedChinese => {
                format!("{member}{}等你回答", space_after(member))
            }
            Self::Japanese => format!("{member}が回答を待っています"),
            Self::English => format!("{member} has a question"),
        };
        self.with(&head, question)
    }

    fn goal(self, need: Option<PushCrewNeed>) -> &'static str {
        use PushCrewNeed::{AskFirst, Authorize, GoalFolder, Landing, Menu};
        let words = match need {
            Some(AskFirst) => [
                "做好了，等你同意合併",
                "做好了，等你同意合并",
                "完成、取り込みの承認待ち",
                "Ready, waiting for your OK to land",
            ],
            Some(Menu) => [
                "終端機停在選單上，等你處理",
                "终端停在菜单上，等你处理",
                "ターミナルがメニューで止まっています",
                "The terminal is stuck on a menu",
            ],
            Some(Authorize) => [
                "駕駛員要授權一次",
                "驾驶员要授权一次",
                "パイロットは一度の承認が必要です",
                "The pilot isn’t authorized yet",
            ],
            Some(GoalFolder) => [
                "等你同意使用資料夾",
                "等你同意使用文件夹",
                "フォルダの許可を待っています",
                "Waiting for your OK to use a folder",
            ],
            Some(Landing) => [
                "合不進去，等你處理",
                "合不进去，等你处理",
                "取り込めません。確認してください",
                "Can’t land: it needs you",
            ],
            _ => [
                "沒有駕駛員能接，等你處理",
                "没有驾驶员能接，等你处理",
                "引き受けられるパイロットがいません",
                "No pilot can take it",
            ],
        };
        self.pick(words)
    }

    /// What keeps an account's agent, `{name}`, from working.
    fn agent(self, need: Option<PushCrewNeed>) -> &'static str {
        use PushCrewNeed::{
            CannotStart, NeedsAuthorization, ProgramMissing, SignedOut, VersionNotAllowed,
        };
        let words = match need {
            Some(SignedOut) => [
                "要重新登入 {name}",
                "要重新登录 {name}",
                "{name} への再サインインが必要です",
                "Needs to sign in to {name} again",
            ],
            Some(NeedsAuthorization) => [
                "{name} 要授權一次",
                "{name} 要授权一次",
                "{name} は一度の承認が必要です",
                "{name} is not authorized yet",
            ],
            Some(ProgramMissing) => [
                "找不到 {name} 的程式",
                "找不到 {name} 的程序",
                "{name} のプログラムが見つかりません",
                "The {name} program is not found",
            ],
            Some(VersionNotAllowed) => [
                "組織不允許這個版本的 {name}",
                "组织不允许这个版本的 {name}",
                "組織がこのバージョンの {name} を許可していません",
                "Its organization doesn’t allow this version of {name}",
            ],
            Some(CannotStart) => [
                "{name} 啟動不了",
                "{name} 启动不了",
                "{name} を起動できません",
                "{name} can’t start",
            ],
            _ => [
                "{name} 現在不能用",
                "{name} 现在不能用",
                "{name} は今は使えません",
                "{name} can’t work now",
            ],
        };
        self.pick(words)
    }

    /// The same where the title says whose it is.
    fn worker(self, need: Option<PushCrewNeed>) -> &'static str {
        use PushCrewNeed::{
            CannotStart, NeedsAuthorization, ProgramMissing, SignedOut, VersionNotAllowed,
        };
        let words = match need {
            Some(SignedOut) => [
                "要重新登入",
                "要重新登录",
                "再サインインが必要です",
                "Needs to sign in again",
            ],
            Some(NeedsAuthorization) => [
                "要授權一次",
                "要授权一次",
                "一度の承認が必要です",
                "Not authorized yet",
            ],
            Some(ProgramMissing) => [
                "找不到程式",
                "找不到程序",
                "プログラムが見つかりません",
                "Its program is not found",
            ],
            Some(VersionNotAllowed) => [
                "組織不允許這個版本",
                "组织不允许这个版本",
                "組織がこのバージョンを許可していません",
                "Its organization doesn’t allow this version",
            ],
            Some(CannotStart) => ["啟動不了", "启动不了", "起動できません", "Can’t start"],
            _ => [
                "現在不能用",
                "现在不能用",
                "今は使えません",
                "Can’t work now",
            ],
        };
        self.pick(words)
    }

    fn replied(self) -> &'static str {
        self.pick([
            "駕駛員回覆了",
            "驾驶员回复了",
            "パイロットが返信しました",
            "The pilot replied",
        ])
    }

    fn pick(self, words: [&'static str; 4]) -> &'static str {
        match self {
            Self::TraditionalChinese => words[0],
            Self::SimplifiedChinese => words[1],
            Self::Japanese => words[2],
            Self::English => words[3],
        }
    }
}

/// Chinese words follow a Latin name after a space.
fn space_after(name: &str) -> &'static str {
    match name.chars().next_back() {
        Some(last) if last.is_ascii_alphanumeric() => " ",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::Provider;
    use cm_remote::api::{NotificationPrefs, PhoneCapabilities};
    use cm_remote::{ComputerId, PushTarget, PushTrigger};
    use pretty_assertions::assert_eq;

    use super::*;

    fn line(trigger: PushTrigger<'_>, language: &str, is_detailed: bool) -> String {
        worded(trigger, language, is_detailed, None)
    }

    fn worded(
        trigger: PushTrigger<'_>,
        language: &str,
        is_detailed: bool,
        own: Option<Own>,
    ) -> String {
        about(trigger, language, is_detailed, own, None)
    }

    fn about(
        trigger: PushTrigger<'_>,
        language: &str,
        is_detailed: bool,
        own: Option<Own>,
        agent: Option<cm_model::Provider>,
    ) -> String {
        let capabilities = PhoneCapabilities::all();
        let target = PushTarget {
            computer: ComputerId::from_bytes([1; 16]),
            account: [0; 16],
            conversation: None,
            provider: Provider::Claude,
            title: "登入表單",
            collapse_tag: "Qm9vazEyMzQ1Njc4OTAx",
            created_at_millis: 1,
            capabilities: &capabilities,
        };
        let mut prefs = NotificationPrefs::new(language);
        prefs.is_detailed = is_detailed;
        PushMessage::build(trigger, &target, &prefs, |message, language| {
            fallback(message, language, "MacBook Pro", own, agent)
        })
        .unwrap()
        .unwrap()
        .fallback
    }

    fn asks(member: &str) -> PushTrigger<'_> {
        PushTrigger::CrewTask {
            project: "g1a2b3",
            goal: "o1a2b3",
            task: "t4k2az",
            member,
            need: PushCrewNeed::Question,
            question: Some("用 A 還是 B？"),
        }
    }

    #[test]
    fn a_question_names_its_member_in_each_language() {
        for (language, said) in [
            (
                "zh-Hant-TW",
                "前端等你回答：用 A 還是 B？ · 登入表單 · MacBook Pro",
            ),
            (
                "zh-Hans",
                "前端等你回答：用 A 還是 B？ · 登入表單 · MacBook Pro",
            ),
            (
                "ja",
                "前端が回答を待っています：用 A 還是 B？ · 登入表單 · MacBook Pro",
            ),
            (
                "en",
                "前端 has a question: 用 A 還是 B？ · 登入表單 · MacBook Pro",
            ),
        ] {
            assert_eq!(line(asks("前端"), language, true), said);
        }
        assert_eq!(
            line(asks("Codex"), "zh-TW", false),
            "Codex 等你回答 · 登入表單 · MacBook Pro",
            "without detail, not what it asks"
        );
    }

    #[test]
    fn a_command_to_approve_is_told_in_each_language() {
        for (language, said, older) in [
            (
                "zh-Hant-TW",
                "要執行一條指令，等你核准",
                "前端要執行指令，請到電腦上核准 · 登入表單 · MacBook Pro",
            ),
            (
                "zh-Hans",
                "要运行一条命令，等你批准",
                "前端要运行命令，请到电脑上核准 · 登入表單 · MacBook Pro",
            ),
            (
                "ja",
                "コマンドの実行許可を待っています",
                "前端のコマンドはコンピュータで実行を許可してください · 登入表單 · MacBook Pro",
            ),
            (
                "en",
                "Waiting for you to approve a command",
                "前端: approve its command on the computer · 登入表單 · MacBook Pro",
            ),
        ] {
            assert_eq!(command_waits(language), said);
            let trigger = PushTrigger::CrewTask {
                project: "g1a2b3",
                goal: "o1a2b3",
                task: "t4k2az",
                member: "前端",
                need: PushCrewNeed::Question,
                question: Some(command_waits(language)),
            };
            assert_eq!(
                worded(trigger, language, true, Some(Own::Command)),
                older,
                "an older phone cannot approve it"
            );
        }
    }

    #[test]
    fn a_reminder_of_a_due_time_says_so_in_each_language() {
        for (language, said) in [
            ("zh-Hant-TW", "駕駛員的問題已過期限"),
            ("zh-Hans", "驾驶员的问题已过期限"),
            ("ja", "パイロットの質問が期限を過ぎています"),
            ("en", "A question of the pilot’s is overdue"),
        ] {
            assert_eq!(Language::of(language).own(Own::Overdue, ""), said);
        }
        assert_eq!(
            Language::of("zh-TW").own(Own::DueSoon, ""),
            "駕駛員的問題快到期限了"
        );
    }

    #[test]
    fn a_goal_a_lead_opened_is_told_in_each_language() {
        let opened = PushTrigger::CrewGoal {
            project: "g1a2b3",
            goal: "o1a2b3",
            need: PushCrewNeed::Question,
        };
        for (language, said) in [
            ("zh-Hant-TW", "駕駛員開了新目標 · 登入表單 · MacBook Pro"),
            ("zh-Hans", "驾驶员开了新目标 · 登入表單 · MacBook Pro"),
            (
                "ja",
                "パイロットが新しいゴールを作りました · 登入表單 · MacBook Pro",
            ),
            ("en", "A pilot opened a new goal · 登入表單 · MacBook Pro"),
        ] {
            assert_eq!(worded(opened, language, false, Some(Own::NewGoal)), said);
        }
    }

    #[test]
    fn an_account_s_trouble_says_which_of_its_two_it_is() {
        let said = |need, language, agent| {
            let trigger = PushTrigger::CrewWorker { need };
            let words = about(trigger, language, true, None, agent);
            words
                .strip_suffix(" · 登入表單 · MacBook Pro")
                .unwrap()
                .to_owned()
        };
        for (language, claude, codex) in [
            ("zh-Hant-TW", "要重新登入 Claude", "要重新登入 Codex"),
            ("zh-Hans", "要重新登录 Claude", "要重新登录 Codex"),
            (
                "ja",
                "Claude への再サインインが必要です",
                "Codex への再サインインが必要です",
            ),
            (
                "en",
                "Needs to sign in to Claude again",
                "Needs to sign in to Codex again",
            ),
        ] {
            let of = |agent| said(PushCrewNeed::SignedOut, language, Some(agent));
            assert_eq!(of(cm_model::Provider::Claude), claude);
            assert_eq!(of(cm_model::Provider::Codex), codex);
        }
        for language in ["zh-Hant-TW", "zh-Hans", "ja", "en"] {
            for need in [
                PushCrewNeed::SignedOut,
                PushCrewNeed::ProgramMissing,
                PushCrewNeed::VersionNotAllowed,
                PushCrewNeed::NeedsAuthorization,
                PushCrewNeed::CannotStart,
                PushCrewNeed::Worker,
            ] {
                for agent in cm_model::Provider::ALL {
                    let words = said(need, language, Some(agent));
                    assert_eq!(words.matches(agent.name()).count(), 1, "{words}");
                    assert!(!words.contains('{'), "{words}");
                }
                let words = said(need, language, None);
                assert!(
                    !words.contains("Claude") && !words.contains("Codex"),
                    "its title says it: {words}"
                );
            }
        }
    }

    #[test]
    fn each_need_has_words_in_each_language() {
        for language in ["zh-Hant-TW", "zh-Hans", "ja", "en"] {
            for need in [
                PushCrewNeed::AskFirst,
                PushCrewNeed::Menu,
                PushCrewNeed::Authorize,
                PushCrewNeed::GoalFolder,
                PushCrewNeed::NoLead,
                PushCrewNeed::Landing,
            ] {
                let trigger = PushTrigger::CrewGoal {
                    project: "g1a2b3",
                    goal: "o1a2b3",
                    need,
                };
                assert!(line(trigger, language, true).ends_with(" · 登入表單 · MacBook Pro"));
            }
            for need in [
                PushCrewNeed::SignedOut,
                PushCrewNeed::ProgramMissing,
                PushCrewNeed::VersionNotAllowed,
                PushCrewNeed::NeedsAuthorization,
                PushCrewNeed::CannotStart,
            ] {
                let words = line(PushTrigger::CrewWorker { need }, language, true);
                assert!(words.ends_with(" · 登入表單 · MacBook Pro"), "{words}");
            }
        }
        let reply = PushTrigger::CrewReply {
            project: "g1a2b3",
            goal: "o1a2b3",
            summary: Some("做完了"),
        };
        assert_eq!(
            line(reply, "zh-TW", true),
            "駕駛員回覆了：做完了 · 登入表單 · MacBook Pro"
        );
        assert_eq!(
            line(reply, "en", false),
            "The pilot replied · 登入表單 · MacBook Pro"
        );
    }
}
