//! A card on one line, in the app's language: who, and what about them.

use cm_model::{Language, Provider};
use cm_proto::{
    CrewDueStage, CrewInboxKind, CrewProblem, DeskNotice, DeskNoticeBody, DeskNoticeBrief,
    DeskNoticeGroup, DeskNoticeOpenFor, DeskNoticeReminder, DeskNoticeSource,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::text;
use crate::remote::accounts::AlertEvent;
use crate::remote::push::allow::writes_files;
use crate::remote::push::{quota_words, words::Language as PushLanguage};

const APP: &str = "Claude Manager";
/// Claude Code's tools that run a command.
const RUNS_COMMANDS: &[&str] = &["Bash", "PowerShell"];

pub(super) fn runs_commands(tool: &str) -> bool {
    RUNS_COMMANDS.contains(&tool)
}

/// In Traditional and Simplified Chinese, Japanese and English.
type Words = [&'static str; 4];

const NEEDS_YOU: Words = ["需要你", "需要你", "あなたを待っています", "needs you"];
const FAILED: Words = [
    "出錯了",
    "出错了",
    "エラーが発生しました",
    "ran into a problem",
];
const SIGN_IN: Words = [
    "需要重新登入",
    "需要重新登录",
    "再サインインが必要です",
    "needs to sign in again",
];
const SIGN_IN_TO: Words = [
    "需要重新登入 {name}",
    "需要重新登录 {name}",
    "{name} への再サインインが必要です",
    "needs to sign in to {name} again",
];

fn pick(language: Language, words: Words) -> &'static str {
    match language {
        Language::ZhTw => words[0],
        Language::ZhCn => words[1],
        Language::Ja => words[2],
        Language::En => words[3],
    }
}

/// `words` of an account's agent, by its name: the account can have one of each provider.
fn naming(provider: Provider, words: Words, language: Language) -> String {
    pick(language, words).replace("{name}", provider.name())
}

/// The phones' words for the same, where a notification of theirs says it too.
fn of_push(language: Language) -> PushLanguage {
    match language {
        Language::ZhTw => PushLanguage::TraditionalChinese,
        Language::ZhCn => PushLanguage::SimplifiedChinese,
        Language::Ja => PushLanguage::Japanese,
        Language::En => PushLanguage::English,
    }
}

/// Leaves nothing of `notice` that Claude, a member, a plugin or the person wrote, but who it is
/// about.
pub(super) fn hide(notice: &mut DeskNotice) {
    let source = std::mem::take(&mut notice.source);
    notice.source = DeskNoticeSource {
        account: source.account,
        member: source.member,
        plugin: source.plugin,
        ..DeskNoticeSource::default()
    };
    notice.body = DeskNoticeBody::Hidden;
    notice.answer = None;
    notice.can_allow = false;
    notice.open_for = Some(DeskNoticeOpenFor::ContentHidden);
}

/// `notice` on one line, with its words only where `shows_content`.
pub(super) fn brief(
    notice: &DeskNotice,
    language: Language,
    shows_content: bool,
) -> DeskNoticeBrief {
    let what = if shows_content || says_nothing_private(&notice.body) {
        what(notice, language)
    } else {
        pick(language, of_group(notice.group)).to_owned()
    };
    let who = who(notice, language);
    DeskNoticeBrief {
        who: match sign_in_of(&notice.body) {
            Some(sign_in) if *sign_in == who => text::whose_limit(&who),
            _ => text::who(&who),
        },
        what: text::what(&what),
    }
}

fn who(notice: &DeskNotice, language: Language) -> String {
    let source = &notice.source;
    let names = [
        source.plugin.as_ref().map(|plugin| &plugin.name),
        source.member.as_ref().map(|member| &member.name),
        sign_in_of(&notice.body),
        source.account.as_ref().map(|account| &account.name),
    ];
    if let Some(name) = names.into_iter().flatten().find(|name| !name.is_empty()) {
        return name.clone();
    }
    match &notice.body {
        DeskNoticeBody::FilesLow { .. } => pick(
            language,
            ["這台電腦", "这台电脑", "このコンピュータ", "This computer"],
        )
        .to_owned(),
        _ => APP.to_owned(),
    }
}

/// Whose usage limit it tells of, for an account can have two sign-ins.
fn sign_in_of(body: &DeskNoticeBody) -> Option<&String> {
    match body {
        DeskNoticeBody::QuotaNearlyFull { name, .. } => Some(name),
        _ => None,
    }
}

/// Usage limits, sign-ins and where a disk went: only the app's own words.
fn says_nothing_private(body: &DeskNoticeBody) -> bool {
    matches!(
        body,
        DeskNoticeBody::SignInNeeded { .. }
            | DeskNoticeBody::QuotaReached { .. }
            | DeskNoticeBody::QuotaReachedUndated { .. }
            | DeskNoticeBody::QuotaRestored { .. }
            | DeskNoticeBody::QuotaNearlyFull { .. }
            | DeskNoticeBody::FilesLow { .. }
            | DeskNoticeBody::DiskMoved { .. }
            | DeskNoticeBody::DiskNotMoved { .. }
            | DeskNoticeBody::DiskNotStarted
    )
}

fn of_group(group: DeskNoticeGroup) -> Words {
    match group {
        DeskNoticeGroup::NeedsYou => NEEDS_YOU,
        DeskNoticeGroup::Finished => ["做完了", "做完了", "完了しました", "is done"],
        DeskNoticeGroup::Failed => FAILED,
        DeskNoticeGroup::Computer => [
            "有一則提醒",
            "有一条提醒",
            "お知らせがあります",
            "has a notice",
        ],
        DeskNoticeGroup::Plugin => [
            "有一則通知",
            "有一条通知",
            "通知があります",
            "sent a notification",
        ],
    }
}

fn what(notice: &DeskNotice, language: Language) -> String {
    let say = |words| pick(language, words);
    let with = |words, text: Option<&str>| joined(say(words), text, language);
    if let Some(reminder) = notice.reminder {
        return reminded(reminder, &notice.body, language);
    }
    match &notice.body {
        DeskNoticeBody::Question { .. } => with(
            [
                "有問題問你",
                "有问题问你",
                "質問があります",
                "has a question",
            ],
            first_question(&notice.body),
        ),
        DeskNoticeBody::Approval { tool, .. } => wants(tool.as_deref(), language),
        DeskNoticeBody::Plan { .. } => say([
            "計畫寫好了，等你審閱",
            "计划写好了，等你审阅",
            "プランの確認を待っています",
            "has a plan for you to review",
        ])
        .to_owned(),
        DeskNoticeBody::SubSession { title, .. } => with(
            [
                "想另開一段對話",
                "想另开一段对话",
                "別の会話を始める許可を待っています",
                "wants to start another conversation",
            ],
            Some(title),
        ),
        DeskNoticeBody::Terminal { .. } => say([
            "在終端機裡等你",
            "在终端里等你",
            "ターミナルで待っています",
            "waits for you in the terminal",
        ])
        .to_owned(),
        DeskNoticeBody::Report { text } => with(
            [
                "回報裡有給你的話",
                "回报里有给你的话",
                "レポートにあなた宛ての内容があります",
                "has something for you in a report",
            ],
            Some(text),
        ),
        DeskNoticeBody::Merge { .. } => say([
            "做好了，等你同意合併",
            "做好了，等你同意合并",
            "完成しました。取り込みの承認を待っています",
            "is ready to land, once you agree",
        ])
        .to_owned(),
        DeskNoticeBody::HandIn { .. } => say([
            "想交件，等你同意",
            "想交件，等你同意",
            "提出の承認を待っています",
            "wants to hand in, once you agree",
        ])
        .to_owned(),
        DeskNoticeBody::Waits {
            what: CrewInboxKind::HandIn,
            text,
        } => say(in_queue(text.is_some())).to_owned(),
        DeskNoticeBody::Waits { what, text } => {
            let is_shown = matches!(what, CrewInboxKind::Thread | CrewInboxKind::Rule);
            with(waits(*what), text.as_deref().filter(|_| is_shown))
        }
        DeskNoticeBody::ChatFinished { text } | DeskNoticeBody::LeadReplied { text } => {
            match text.as_deref().and_then(|text| text.lines().last()) {
                Some(line) => line.to_owned(),
                None => say([
                    "回覆完了",
                    "回复完了",
                    "返信が終わりました",
                    "finished its reply",
                ])
                .to_owned(),
            }
        }
        DeskNoticeBody::GoalFinished { .. } => with(
            [
                "目標做完了",
                "目标做完了",
                "ゴールが完了しました",
                "finished the goal",
            ],
            notice.source.goal.as_deref(),
        ),
        DeskNoticeBody::DiskMoved { .. } => say([
            "沙箱搬好了",
            "沙箱搬好了",
            "サンドボックスの移動が終わりました",
            "finished moving its sandbox",
        ])
        .to_owned(),
        DeskNoticeBody::DiskNotMoved { .. } => say([
            "沙箱沒有搬過去",
            "沙箱没有搬过去",
            "サンドボックスを移動できませんでした",
            "couldn’t move its sandbox",
        ])
        .to_owned(),
        DeskNoticeBody::DiskNotStarted => say([
            "在新位置沒能啟動",
            "在新位置没能启动",
            "新しい場所で起動できませんでした",
            "couldn’t start at the new location",
        ])
        .to_owned(),
        DeskNoticeBody::ChatFailed { text } => with(FAILED, text.as_deref()),
        DeskNoticeBody::SignInNeeded { provider, .. } => naming(*provider, SIGN_IN_TO, language),
        DeskNoticeBody::MemberDown {
            provider: Some(provider),
            problem,
            ..
        } => naming(*provider, trouble_of(*problem), language),
        DeskNoticeBody::MemberDown {
            provider: None,
            problem,
            ..
        } => say(trouble(*problem)).to_owned(),
        DeskNoticeBody::QuotaReached {
            provider,
            window,
            until,
        } => {
            let reached = AlertEvent::Reached { until: *until };
            limit(window_of(*provider, window), reached, language)
        }
        DeskNoticeBody::QuotaReachedUndated { provider, window } => limit(
            window_of(*provider, window),
            AlertEvent::ReachedUndated,
            language,
        ),
        DeskNoticeBody::QuotaRestored {
            provider,
            window,
            waiting,
            is_desktop,
        } => {
            let window = window_of(*provider, window);
            let mut restored = limit(window, AlertEvent::Restored, language);
            if *is_desktop {
                restored = of_desktop(&restored, language);
            }
            match (waiting, language) {
                (None, _) => restored,
                (Some(count), Language::ZhTw) => format!("{restored}，有 {count} 則訊息還沒送出"),
                (Some(count), Language::ZhCn) => format!("{restored}，有 {count} 条消息还没有发送"),
                (Some(count), Language::Ja) => {
                    format!("{restored}。{count} 件のメッセージはまだ送信していません")
                }
                (Some(1), Language::En) => format!("{restored}. 1 message unsent"),
                (Some(count), Language::En) => format!("{restored}. {count} messages unsent"),
            }
        }
        DeskNoticeBody::QuotaNearlyFull {
            provider,
            window,
            percent,
            ..
        } => {
            let window = window_of(*provider, window);
            let named = quota_words::window_name(window, of_push(language));
            match language {
                Language::ZhTw | Language::ZhCn => format!("{named}已用 {percent}%"),
                Language::Ja => format!("{named}を {percent}% 使いました"),
                Language::En => format!("{named} is {percent}% used"),
            }
        }
        DeskNoticeBody::FilesLow { .. } => say([
            "能開的檔案快用完了",
            "能打开的文件快用完了",
            "開けるファイル数が残りわずかです",
            "is almost out of open files",
        ])
        .to_owned(),
        DeskNoticeBody::Plugin { title, .. } => title.clone(),
        DeskNoticeBody::Hidden => say(of_group(notice.group)).to_owned(),
    }
}

fn window_of(provider: Option<Provider>, name: &str) -> quota_words::Window<'_> {
    quota_words::Window { provider, name }
}

/// What became of the limit on `window`, as the phones' notifications say it.
fn limit(window: quota_words::Window<'_>, event: AlertEvent, language: Language) -> String {
    let zone = TimeZone::system();
    quota_words::line(window, event, of_push(language), Timestamp::now(), &zone)
}

/// What is said of a limit, as one of the account's second sign-in.
fn of_desktop(limit: &str, language: Language) -> String {
    let whose = pick(
        language,
        ["桌面版的", "桌面版的", "デスクトップ版の", "Desktop’s"],
    );
    let mut rest = limit.chars();
    match (rest.next(), language) {
        (Some(first), Language::En) => {
            format!("{whose} {}{}", first.to_ascii_lowercase(), rest.as_str())
        }
        (Some(first), _) if first.is_ascii() => format!("{whose} {limit}"),
        _ => format!("{whose}{limit}"),
    }
}

fn first_question(body: &DeskNoticeBody) -> Option<&str> {
    match body {
        DeskNoticeBody::Question { questions, .. } => {
            questions.first().map(|question| question.text.as_str())
        }
        _ => None,
    }
}

/// `head`, and `text` after it when there is any.
fn joined(head: &str, text: Option<&str>, language: Language) -> String {
    match (text.filter(|text| !text.is_empty()), language) {
        (None, _) => head.to_owned(),
        (Some(text), Language::En) => format!("{head}: {text}"),
        (Some(text), _) => format!("{head}：{text}"),
    }
}

fn wants(tool: Option<&str>, language: Language) -> String {
    let tool = match tool {
        Some(tool) if writes_files(tool) => {
            return pick(
                language,
                [
                    "想改檔案",
                    "想改文件",
                    "ファイルの変更許可を待っています",
                    "wants to change files",
                ],
            )
            .to_owned();
        }
        Some(tool) if !runs_commands(tool) => tool,
        _ => {
            return pick(
                language,
                [
                    "想執行一條指令",
                    "想运行一条命令",
                    "コマンドの実行許可を待っています",
                    "wants to run a command",
                ],
            )
            .to_owned();
        }
    };
    match language {
        Language::ZhTw | Language::ZhCn => format!("想用 {tool}"),
        Language::Ja => format!("{tool} の使用許可を待っています"),
        Language::En => format!("wants to use {tool}"),
    }
}

fn reminded(reminder: DeskNoticeReminder, body: &DeskNoticeBody, language: Language) -> String {
    match reminder {
        DeskNoticeReminder::Due { stage, .. } => {
            let words = match stage {
                CrewDueStage::Soon => [
                    "問你的事快到期限了",
                    "问你的事快到期限了",
                    "質問の期限が近づいています",
                    "has a question due soon",
                ],
                CrewDueStage::Overdue => [
                    "問你的事已過期限",
                    "问你的事已过期限",
                    "質問の期限が過ぎています",
                    "has a question overdue",
                ],
            };
            joined(pick(language, words), first_question(body), language)
        }
        DeskNoticeReminder::Waited { minutes } => {
            let place = match body {
                DeskNoticeBody::Terminal { .. } => ["終端機", "终端", "ターミナル", "the terminal"],
                _ => ["對話", "对话", "会話", "its conversation"],
            };
            let place = pick(language, place);
            match language {
                Language::ZhTw => format!("在{place}裡等你 {minutes} 分鐘了"),
                Language::ZhCn => format!("在{place}里等你 {minutes} 分钟了"),
                Language::Ja => format!("{place}で {minutes} 分待っています"),
                Language::En => format!("has waited {minutes} minutes in {place}"),
            }
        }
    }
}

/// Of a task the project's merge queue has, once a person has to look. `is_merged`: the queue
/// merged it, and it cannot be taken in here.
fn in_queue(is_merged: bool) -> Words {
    if is_merged {
        [
            "佇列已合併，這台電腦還接不上",
            "队列已合并，这台电脑还接不上",
            "キューではマージ済み、ここには取り込めません",
            "was merged in the queue, but not taken in here yet",
        ]
    } else {
        [
            "已交給合併佇列，結果要你來標記",
            "已交给合并队列，结果要你来标记",
            "マージキューに提出済み、結果の記録待ちです",
            "is in the merge queue: mark how it goes",
        ]
    }
}

fn waits(what: CrewInboxKind) -> Words {
    match what {
        CrewInboxKind::Lineup => [
            "有一份陣容等你確認",
            "有一份阵容等你确认",
            "編成の確認を待っています",
            "has a lineup for you to confirm",
        ],
        CrewInboxKind::Folder => [
            "等你同意使用資料夾",
            "等你同意使用文件夹",
            "フォルダの許可を待っています",
            "needs your OK to use a folder",
        ],
        CrewInboxKind::LeadMenu => [
            "停在一個要你選的畫面",
            "停在一个要你选择的界面",
            "選択画面で止まっています",
            "is stuck on a menu",
        ],
        CrewInboxKind::ChatCard => [
            "在對話裡等你回答",
            "在对话里等你回答",
            "会話であなたの回答を待っています",
            "waits for your answer in its conversation",
        ],
        CrewInboxKind::NewGoal => [
            "開了新目標",
            "开了新目标",
            "新しいゴールを作りました",
            "opened a new goal",
        ],
        CrewInboxKind::Thread => [
            "有一串討論交給你決定",
            "有一串讨论交给你决定",
            "スレッドの判断を任せています",
            "handed you a thread to decide",
        ],
        CrewInboxKind::Rule => [
            "想加一條規則，等你同意",
            "想加一条规则，等你同意",
            "ルール追加の承認を待っています",
            "proposes a rule",
        ],
        _ => NEEDS_YOU,
    }
}

/// What keeps an account's agent, `{name}`, from working.
fn trouble_of(problem: Option<CrewProblem>) -> Words {
    match problem {
        Some(CrewProblem::SignedOut) => SIGN_IN_TO,
        Some(CrewProblem::NeedsAuthorization) => [
            "{name} 需要你授權一次",
            "{name} 需要你授权一次",
            "{name} は一度の承認が必要です",
            "needs you to authorize {name} once",
        ],
        Some(CrewProblem::ProgramMissing) => [
            "找不到 {name} 的程式",
            "找不到 {name} 的程序",
            "{name} のプログラムが見つかりません",
            "can’t find the {name} program",
        ],
        Some(CrewProblem::VersionNotAllowed) => [
            "組織不允許這個版本的 {name}",
            "组织不允许这个版本的 {name}",
            "組織がこのバージョンの {name} を許可していません",
            "runs a version of {name} its organization doesn’t allow",
        ],
        Some(CrewProblem::CannotStart) => [
            "{name} 啟動不了",
            "{name} 启动不了",
            "{name} を起動できません",
            "can’t start {name}",
        ],
        Some(CrewProblem::OrgSettings) => [
            "{name} 載入不了組織要求的設定",
            "{name} 加载不了组织要求的设置",
            "{name} が組織で必須の設定を読み込めません",
            "can’t load its organization’s settings for {name}",
        ],
        None => [
            "{name} 現在不能工作",
            "{name} 现在不能工作",
            "{name} は今は作業できません",
            "can’t use {name} now",
        ],
    }
}

/// The same of a program of this computer, which the card is about by its own name.
fn trouble(problem: Option<CrewProblem>) -> Words {
    match problem {
        Some(CrewProblem::SignedOut) => SIGN_IN,
        Some(CrewProblem::NeedsAuthorization) => [
            "需要你授權一次",
            "需要你授权一次",
            "一度の承認が必要です",
            "needs to be authorized once",
        ],
        Some(CrewProblem::ProgramMissing) => [
            "找不到它的程式",
            "找不到它的程序",
            "プログラムが見つかりません",
            "can’t find its program",
        ],
        Some(CrewProblem::VersionNotAllowed) => [
            "組織不允許這個版本",
            "组织不允许这个版本",
            "組織がこのバージョンを許可していません",
            "runs a version its organization doesn’t allow",
        ],
        Some(CrewProblem::CannotStart) => ["啟動不了", "启动不了", "起動できません", "can’t start"],
        Some(CrewProblem::OrgSettings) => [
            "載入不了組織要求的設定",
            "加载不了组织要求的设置",
            "組織で必須の設定を読み込めません",
            "can’t load its organization’s settings",
        ],
        None => [
            "現在不能工作",
            "现在不能工作",
            "今は作業できません",
            "can’t work now",
        ],
    }
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
