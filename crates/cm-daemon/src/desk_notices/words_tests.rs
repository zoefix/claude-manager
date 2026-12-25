use cm_proto::{
    DeskNoticeAccount, DeskNoticeMember, DeskNoticePlace, DeskNoticePlugin, DeskNoticeQuestion,
};

use super::super::card::{Card, account};
use super::super::samples::instance;
use super::*;

const LANGUAGES: [Language; 4] = [Language::ZhTw, Language::ZhCn, Language::Ja, Language::En];

fn at() -> Timestamp {
    "2026-12-22T10:00:00Z".parse().unwrap()
}

fn named() -> DeskNoticeAccount {
    DeskNoticeAccount {
        name: "Work".to_owned(),
        ..account(instance())
    }
}

fn notice(group: DeskNoticeGroup, body: DeskNoticeBody) -> DeskNotice {
    let mut notice = Card::standing("a".to_owned(), group, at(), body, DeskNoticePlace::App).notice;
    notice.source.account = Some(named());
    notice.source.goal = Some("Ship 1.0".to_owned());
    notice
}

fn said(body: DeskNoticeBody) -> [String; 4] {
    let notice = notice(DeskNoticeGroup::NeedsYou, body);
    LANGUAGES.map(|language| brief(&notice, language, true).what)
}

fn question(text: &str) -> DeskNoticeBody {
    DeskNoticeBody::Question {
        questions: vec![DeskNoticeQuestion {
            text: text.to_owned(),
            header: None,
            options: Vec::new(),
            is_multi: false,
        }],
        words: Vec::new(),
    }
}

fn approval(tool: Option<&str>) -> DeskNoticeBody {
    DeskNoticeBody::Approval {
        tool: tool.map(str::to_owned),
        text: "rm -rf build".to_owned(),
        is_cut: false,
        why: None,
        advice: None,
    }
}

const PROBLEMS: [Option<CrewProblem>; 7] = [
    Some(CrewProblem::SignedOut),
    Some(CrewProblem::NeedsAuthorization),
    Some(CrewProblem::ProgramMissing),
    Some(CrewProblem::VersionNotAllowed),
    Some(CrewProblem::CannotStart),
    Some(CrewProblem::OrgSettings),
    None,
];

fn down(provider: Option<Provider>, problem: Option<CrewProblem>) -> DeskNoticeBody {
    DeskNoticeBody::MemberDown {
        provider,
        problem,
        text: None,
    }
}

fn waits_for(what: CrewInboxKind) -> DeskNoticeBody {
    DeskNoticeBody::Waits { what, text: None }
}

fn moved_to(place: &str) -> DeskNoticeBody {
    DeskNoticeBody::DiskMoved {
        to: place.to_owned(),
        is_default: false,
        freed: 7,
        is_unchecked: false,
    }
}

fn restored(window: &str, waiting: Option<u32>, is_desktop: bool) -> DeskNoticeBody {
    DeskNoticeBody::QuotaRestored {
        provider: None,
        window: window.to_owned(),
        waiting,
        is_desktop,
    }
}

fn sign_in_to(provider: Provider) -> DeskNoticeBody {
    DeskNoticeBody::SignInNeeded {
        provider,
        chat: None,
    }
}

fn nearly_full(sign_in: &str) -> DeskNoticeBody {
    DeskNoticeBody::QuotaNearlyFull {
        provider: None,
        name: sign_in.to_owned(),
        window: "seven_day".to_owned(),
        percent: 95,
        resets_at: None,
        holds: true,
    }
}

fn reached(window: &str) -> DeskNoticeBody {
    DeskNoticeBody::QuotaReached {
        provider: None,
        window: window.to_owned(),
        until: at(),
    }
}

/// Reached, and nobody says until when.
fn reached_undated(window: &str) -> DeskNoticeBody {
    DeskNoticeBody::QuotaReachedUndated {
        provider: None,
        window: window.to_owned(),
    }
}

/// `body`, which tells of a limit, with whose it is.
fn of(whose: Provider, mut body: DeskNoticeBody) -> DeskNoticeBody {
    let (DeskNoticeBody::QuotaReached { provider, .. }
    | DeskNoticeBody::QuotaReachedUndated { provider, .. }
    | DeskNoticeBody::QuotaRestored { provider, .. }
    | DeskNoticeBody::QuotaNearlyFull { provider, .. }) = &mut body
    else {
        panic!("{body:?}");
    };
    *provider = Some(whose);
    body
}

fn every_body() -> Vec<DeskNoticeBody> {
    let mut all = vec![
        question("Which one?"),
        approval(None),
        approval(Some("Edit")),
        approval(Some("mcp__tracker__create")),
        DeskNoticeBody::Plan {
            text: "1. Look".to_owned(),
            is_cut: false,
            then: cm_chat_proto::PermissionModeId::Default,
        },
        DeskNoticeBody::SubSession {
            title: "Docs".to_owned(),
            text: "Write them".to_owned(),
            is_cut: false,
            is_worktree: true,
            provider: None,
        },
        DeskNoticeBody::Terminal { menu: None },
        DeskNoticeBody::Report {
            text: "Look at it".to_owned(),
        },
        DeskNoticeBody::Merge { into: None },
        DeskNoticeBody::HandIn {
            text: "make hand-in".to_owned(),
            is_cut: false,
        },
        DeskNoticeBody::ChatFinished { text: None },
        DeskNoticeBody::LeadReplied { text: None },
        DeskNoticeBody::GoalFinished {
            tasks: 3,
            text: None,
        },
        DeskNoticeBody::ChatFailed { text: None },
        moved_to("/Volumes/T7"),
        DeskNoticeBody::DiskNotMoved { why: None },
        DeskNoticeBody::DiskNotStarted,
        sign_in_to(Provider::Claude),
        sign_in_to(Provider::Codex),
        DeskNoticeBody::QuotaReached {
            provider: None,
            window: "five_hour".to_owned(),
            until: at(),
        },
        restored("seven_day", None, false),
        restored("five_hour", Some(2), false),
        restored("five_hour", Some(20), true),
        restored("seven_day_sonnet", Some(20), true),
        nearly_full("Work"),
        DeskNoticeBody::FilesLow {
            percent: 86,
            open: 860,
            limit: 1000,
            resume_below: None,
            programs: Vec::new(),
        },
        DeskNoticeBody::Plugin {
            title: "Almost out".to_owned(),
            text: String::new(),
        },
        DeskNoticeBody::Hidden,
    ];
    for provider in Provider::ALL {
        for window in ["five_hour", "seven_day", "other", "workspace"] {
            all.extend(
                [
                    reached(window),
                    reached_undated(window),
                    restored(window, None, false),
                    restored(window, Some(20), false),
                    nearly_full("Work"),
                ]
                .map(|body| of(provider, body)),
            );
        }
    }
    all.push(DeskNoticeBody::Waits {
        what: CrewInboxKind::HandIn,
        text: Some("It is not in main yet.".to_owned()),
    });
    all.extend(
        [
            CrewInboxKind::HandIn,
            CrewInboxKind::Lineup,
            CrewInboxKind::Folder,
            CrewInboxKind::LeadMenu,
            CrewInboxKind::ChatCard,
            CrewInboxKind::NewGoal,
            CrewInboxKind::Thread,
            CrewInboxKind::Rule,
        ]
        .map(waits_for),
    );
    all.extend(PROBLEMS.map(|problem| down(None, problem)));
    for provider in Provider::ALL {
        all.extend(PROBLEMS.map(|problem| down(Some(provider), problem)));
    }
    all
}

#[test]
fn everything_fits_one_line_in_every_language() {
    for body in every_body() {
        for (language, what) in LANGUAGES.into_iter().zip(said(body.clone())) {
            assert!(!what.is_empty(), "{language:?} {body:?}");
            assert!(
                !what.contains('…') && what.chars().count() <= 60,
                "{language:?} {what}"
            );
        }
    }
}

#[test]
fn chinese_words_are_of_their_own_script() {
    for body in every_body() {
        let [traditional, simplified, ..] = said(body);
        for character in "这个对话终给问设录运权载讨论规则闲务启动许组织发".chars()
        {
            assert!(
                !traditional.contains(character) || "闲則".contains(character),
                "{traditional}"
            );
        }
        for character in "這個對話終給問設錄運權載討論規則啟動許組織發".chars()
        {
            assert!(!simplified.contains(character), "{simplified}");
        }
    }
}

#[test]
fn a_sign_in_says_whose_it_is() {
    for provider in Provider::ALL {
        let name = provider.name();
        let words = [
            format!("需要重新登入 {name}"),
            format!("需要重新登录 {name}"),
            format!("{name} への再サインインが必要です"),
            format!("needs to sign in to {name} again"),
        ];
        assert_eq!(said(sign_in_to(provider)), words);
        assert_eq!(
            said(down(Some(provider), Some(CrewProblem::SignedOut))),
            words
        );
    }
}

/// An account can have one of each provider; a program of this computer is who the card is about.
#[test]
fn what_keeps_an_account_s_agent_from_working_names_it_once() {
    for problem in PROBLEMS {
        for provider in Provider::ALL {
            for what in said(down(Some(provider), problem)) {
                assert_eq!(what.matches(provider.name()).count(), 1, "{what}");
                assert!(!what.contains('{'), "{what}");
            }
        }
        for what in said(down(None, problem)) {
            let is_named = Provider::ALL.iter().any(|each| what.contains(each.name()));
            assert!(!is_named, "{what}");
        }
    }
}

#[test]
fn a_question_is_said_with_its_words() {
    let [traditional, _, _, english] = said(question("Which\ndatabase?"));
    assert_eq!(traditional, "有問題問你：Which database?");
    assert_eq!(english, "has a question: Which database?");
    let long = said(question(&"長".repeat(200)));
    assert!(long.iter().all(|what| what.chars().count() <= 60));
}

#[test]
fn a_command_is_only_named_as_one() {
    for tool in [None, Some("Bash"), Some("PowerShell")] {
        let [_, simplified, ..] = said(approval(tool));
        assert_eq!(simplified, "想运行一条命令", "{tool:?}");
    }
    assert_eq!(said(approval(Some("Write")))[1], "想改文件");
    assert_eq!(said(approval(Some("WebFetch")))[3], "wants to use WebFetch");
}

#[test]
fn a_task_its_queue_has_says_what_to_do_about_it() {
    let hand_in = |text: Option<&str>| {
        said(DeskNoticeBody::Waits {
            what: CrewInboxKind::HandIn,
            text: text.map(str::to_owned),
        })
    };
    assert_eq!(hand_in(None)[1], "已交给合并队列，结果要你来标记");
    let merged = hand_in(Some("fatal: not something to commit"));
    assert_eq!(merged[1], "队列已合并，这台电脑还接不上");
}

#[test]
fn a_limit_of_the_second_sign_in_says_so() {
    let own = said(restored("five_hour", Some(1), false));
    assert_eq!(
        own[1],
        "5 小时额度恢复了，可以继续使用，有 1 条消息还没有发送"
    );
    assert_eq!(own[3], "5-hour limit is back. 1 message unsent");
    let desktops = said(restored("five_hour", Some(2), true));
    assert_eq!(
        desktops,
        [
            "桌面版的 5 小時額度恢復了，可以繼續使用，有 2 則訊息還沒送出",
            "桌面版的 5 小时额度恢复了，可以继续使用，有 2 条消息还没有发送",
            "デスクトップ版の 5 時間の利用枠が回復しました。2 件のメッセージはまだ送信していません",
            "Desktop’s 5-hour limit is back. 2 messages unsent",
        ]
    );
    let weekly = said(restored("seven_day", None, true));
    assert_eq!(weekly[1], "桌面版的本周额度恢复了，可以继续使用");
    assert_eq!(weekly[3], "Desktop’s weekly limit is back");
}

#[test]
fn a_limit_says_whose_it_is_where_that_is_to_be_said() {
    let codex = |body| said(of(Provider::Codex, body));
    assert_eq!(
        codex(restored("five_hour", Some(2), false)),
        [
            "Codex 的 5 小時額度恢復了，可以繼續使用，有 2 則訊息還沒送出",
            "Codex 的 5 小时额度恢复了，可以继续使用，有 2 条消息还没有发送",
            "Codex の 5 時間の利用枠が回復しました。2 件のメッセージはまだ送信していません",
            "Codex 5-hour limit is back. 2 messages unsent",
        ]
    );
    assert_eq!(
        codex(nearly_full("Work")),
        [
            "Codex 的本週額度已用 95%",
            "Codex 的本周额度已用 95%",
            "Codex の週間の利用枠を 95% 使いました",
            "Codex weekly limit is 95% used",
        ]
    );
    let claudes = said(of(Provider::Claude, restored("seven_day", None, false)));
    assert_eq!(claudes[1], "Claude 的本周额度恢复了，可以继续使用");
    let month = codex(reached_undated("other"));
    assert_eq!(
        (&*month[1], &*month[3]),
        ("Codex 的额度用完了", "Codex usage limit reached")
    );
}

/// None of the account's own windows, and nobody says until when.
#[test]
fn what_the_workspace_allows_is_no_limit_of_the_account_s_own() {
    let codex = |body| said(of(Provider::Codex, body));
    assert_eq!(
        codex(reached_undated("workspace")),
        [
            "Codex：公司或工作區的上限到了",
            "Codex：公司或工作区的上限到了",
            "Codex：上限に達しました（会社またはワークスペース）",
            "Codex limit reached (company/workspace)",
        ]
    );
    assert_eq!(
        codex(restored("workspace", None, false)),
        [
            "Codex：公司或工作區的上限解除了，可以繼續使用",
            "Codex：公司或工作区的上限解除了，可以继续使用",
            "Codex：上限が解除されました（会社またはワークスペース）",
            "Codex limit lifted (company/workspace)",
        ]
    );
}

#[test]
fn an_end_is_said_by_its_last_line() {
    let body = DeskNoticeBody::ChatFinished {
        text: Some("Done.\nAll tests pass.".to_owned()),
    };
    assert_eq!(said(body)[1], "All tests pass.");
    let goal = DeskNoticeBody::GoalFinished {
        tasks: 3,
        text: Some("Done.".to_owned()),
    };
    assert_eq!(said(goal)[1], "目标做完了：Ship 1.0");
}

#[test]
fn a_reminder_says_what_it_reminds_of() {
    let mut notice = notice(DeskNoticeGroup::NeedsYou, question("Which one?"));
    notice.reminder = Some(DeskNoticeReminder::Due {
        stage: CrewDueStage::Overdue,
        due: at(),
    });
    let what = brief(&notice, Language::En, true).what;
    assert_eq!(what, "has a question overdue: Which one?");
    notice.body = DeskNoticeBody::Terminal { menu: None };
    notice.reminder = Some(DeskNoticeReminder::Waited { minutes: 10 });
    let what = brief(&notice, Language::ZhCn, true).what;
    assert_eq!(what, "在终端里等你 10 分钟了");
    // An account's Codex has no terminal.
    notice.body = DeskNoticeBody::Waits {
        what: CrewInboxKind::ChatCard,
        text: None,
    };
    let what = |language| brief(&notice, language, true).what;
    assert_eq!(what(Language::ZhCn), "在对话里等你 10 分钟了");
    assert_eq!(
        what(Language::En),
        "has waited 10 minutes in its conversation"
    );
}

#[test]
fn who_is_the_nearest_name() {
    let mut notice = notice(DeskNoticeGroup::NeedsYou, question("Which one?"));
    let who = |notice: &DeskNotice| brief(notice, Language::En, true).who;
    assert_eq!(who(&notice), "Work");
    notice.source.member = Some(DeskNoticeMember {
        name: "Frontend".to_owned(),
        is_lead: false,
        card: None,
    });
    assert_eq!(who(&notice), "Frontend");
    notice.source.plugin = Some(DeskNoticePlugin {
        id: "p".to_owned(),
        slug: "p".to_owned(),
        name: "Quota alert".to_owned(),
    });
    assert_eq!(who(&notice), "Quota alert");
    notice.source = DeskNoticeSource::default();
    assert_eq!(who(&notice), "Claude Manager");
    notice.body = DeskNoticeBody::FilesLow {
        percent: 86,
        open: 1,
        limit: 2,
        resume_below: None,
        programs: Vec::new(),
    };
    assert_eq!(who(&notice), "This computer");
}

/// An account can have two: only the name this kind of card brings says which.
#[test]
fn a_limit_nearly_used_up_is_named_by_its_sign_in() {
    let computers = |body| notice(DeskNoticeGroup::Computer, body);
    let who = |notice: &DeskNotice| brief(notice, Language::En, true).who;
    let mut notice = computers(nearly_full("Work (Claude Desktop)"));
    assert_eq!(who(&notice), "Work (Claude Desktop)");
    let hidden = brief(&notice, Language::En, false);
    assert_eq!(hidden.who, "Work (Claude Desktop)");
    let long = computers(nearly_full(
        "Re\u{202e}search\nand everything else (Claude Desktop)",
    ));
    assert_eq!(who(&long), "Research and everything… (Claude Desktop)");
    assert_eq!(who(&computers(nearly_full(""))), "Work");
    assert_eq!(who(&computers(restored("seven_day", None, false))), "Work");

    let pilot = |name: &str| DeskNoticeMember {
        name: name.to_owned(),
        is_lead: true,
        card: None,
    };
    notice.source.member = Some(pilot("Pilot"));
    assert_eq!(who(&notice), "Pilot");
    notice.source.member = Some(pilot(""));
    assert_eq!(who(&notice), "Work (Claude Desktop)");
}

#[test]
fn hidden_it_says_nothing_anyone_wrote() {
    let secret = "Secret";
    for body in [
        question(secret),
        approval(Some(secret)),
        DeskNoticeBody::Plugin {
            title: secret.to_owned(),
            text: secret.to_owned(),
        },
        DeskNoticeBody::ChatFinished {
            text: Some(secret.to_owned()),
        },
        DeskNoticeBody::ChatFailed {
            text: Some(secret.to_owned()),
        },
        DeskNoticeBody::GoalFinished {
            tasks: 1,
            text: Some(secret.to_owned()),
        },
        moved_to(secret),
    ] {
        let mut notice = notice(DeskNoticeGroup::Finished, body);
        notice.source.goal = Some(secret.to_owned());
        for language in LANGUAGES {
            notice.brief = brief(&notice, language, false);
            assert!(!notice.brief.what.contains(secret));
        }
        hide(&mut notice);
        let sent = serde_json::to_string(&notice).unwrap();
        assert!(!sent.contains(secret), "{sent}");
        assert_eq!(notice.source.account, Some(named()));
    }
}

/// A disk's name shows only on the card, which hides it.
#[test]
fn a_move_says_how_it_ended_even_where_the_content_is_hidden() {
    let notice = notice(DeskNoticeGroup::Finished, moved_to("/Volumes/Secret"));
    assert_eq!(brief(&notice, Language::ZhCn, false).what, "沙箱搬好了");
}
