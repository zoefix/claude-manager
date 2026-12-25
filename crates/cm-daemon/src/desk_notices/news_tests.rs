use super::super::samples::{alert, at, chat, instance, limit_ended};
use super::*;

fn said(code: NoticeCode, params: &[(&str, &str)]) -> Notice {
    let mut notice = Notice::new(code, None);
    notice.params = params
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();
    notice
}

/// What lets `card` go: time, or a look at the conversation it is about.
fn goes(card: &Card) -> (Lasts, Option<u32>, &About) {
    (card.lasts, card.notice.stays_secs, &card.about)
}

#[test]
fn a_used_up_window_and_its_return_are_news_of_the_account() {
    let until = "2026-12-22T14:00:00Z".parse().unwrap();
    let reached = AlertEvent::Reached { until };
    let card = quota(&alert("five_hour", reached), &[], at());
    assert_eq!(goes(&card), (Lasts::Passing, Some(8), &About::default()));
    assert_eq!(card.notice.group, DeskNoticeGroup::Computer);
    assert_eq!(
        card.notice.body,
        DeskNoticeBody::QuotaReached {
            provider: None,
            window: "five_hour".to_owned(),
            until,
        }
    );
    assert_eq!(card.notice.source.account.unwrap().id, instance());
    let card = quota(&alert("five_hour", AlertEvent::Restored), &[], at());
    assert_eq!(goes(&card), (Lasts::Passing, Some(8), &About::default()));
    assert_eq!(
        card.notice.body,
        DeskNoticeBody::QuotaRestored {
            provider: None,
            window: "five_hour".to_owned(),
            waiting: None,
            is_desktop: false,
        }
    );
    assert!(matches!(card.notice.opens, DeskNoticePlace::Account { .. }));
}

/// Nobody else sends them, and whoever is to may be away for longer than eight seconds.
#[test]
fn messages_kept_for_a_limit_are_told_until_their_conversation_was_seen() {
    let kept = [(chat("none"), 0), (chat("one"), 2), (chat("two"), 1)];
    let own = quota(&alert("five_hour", AlertEvent::Restored), &kept, at());
    assert_eq!(
        own.notice.body,
        DeskNoticeBody::QuotaRestored {
            provider: None,
            window: "five_hour".to_owned(),
            waiting: Some(3),
            is_desktop: false,
        }
    );
    let desktops = limit_over(&limit_ended("one"), "Fix login", at());
    for card in [own, desktops] {
        assert_eq!(goes(&card), (Lasts::UntilSeen, None, &About::chat("one")));
        let chat = chat("one");
        assert_eq!(card.notice.opens, DeskNoticePlace::Chat { chat });
    }
    // Used up, there is nothing to send yet.
    let reached = AlertEvent::Reached { until: at() };
    let card = quota(&alert("five_hour", reached), &kept, at());
    assert_eq!(goes(&card), (Lasts::Passing, Some(8), &About::default()));
    assert!(matches!(card.notice.opens, DeskNoticePlace::Account { .. }));
}

#[test]
fn a_limit_of_codexs_says_so_and_leads_to_its_part_of_the_account() {
    let until = at();
    let codex = Some(Provider::Codex);
    for (event, body) in [
        (
            AlertEvent::Reached { until },
            DeskNoticeBody::QuotaReached {
                provider: codex,
                window: "seven_day".to_owned(),
                until,
            },
        ),
        (
            AlertEvent::Restored,
            DeskNoticeBody::QuotaRestored {
                provider: codex,
                window: "seven_day".to_owned(),
                waiting: None,
                is_desktop: false,
            },
        ),
    ] {
        let card = quota(&alert("codex_weekly", event), &[], at());
        assert_eq!(card.notice.body, body);
        let account = DeskNoticePlace::Account {
            instance: instance(),
            provider: Provider::Codex,
        };
        assert_eq!(card.notice.opens, account);
        assert_eq!(naming_claude(card).notice.body, body);
    }
    let capped = alert("codex_workspace", AlertEvent::ReachedUndated);
    assert_eq!(
        quota(&capped, &[], at()).notice.body,
        DeskNoticeBody::QuotaReachedUndated {
            provider: codex,
            window: "workspace".to_owned(),
        }
    );
}

/// Beside Codex's nobody could tell whose they are.
#[test]
fn an_account_with_several_providers_names_claude_too() {
    let card = quota(&alert("five_hour", AlertEvent::Restored), &[], at());
    assert_eq!(
        naming_claude(card).notice.body,
        DeskNoticeBody::QuotaRestored {
            provider: Some(Provider::Claude),
            window: "five_hour".to_owned(),
            waiting: None,
            is_desktop: false,
        }
    );
}

#[test]
fn the_end_of_a_limit_of_the_second_sign_in_is_news_of_the_conversation() {
    let card = limit_over(&limit_ended("one"), "Fix login", at());
    assert_eq!(
        card.notice.body,
        DeskNoticeBody::QuotaRestored {
            provider: None,
            window: "five_hour".to_owned(),
            waiting: Some(2),
            is_desktop: true,
        }
    );
    assert_eq!(card.notice.source.chat.as_deref(), Some("Fix login"));
    assert_eq!(card.notice.source.account.unwrap().id, instance());
}

#[test]
fn too_many_open_files_are_told_with_who_has_them() {
    let params = [
        ("open", "860"),
        ("limit", "1000"),
        ("percent", "86"),
        ("resumeBelow", "75"),
        ("programs", "node\nCode\u{200f} Helper\n"),
    ];
    let card = notice(&said(NoticeCode::OpenFilesLow, &params), at()).unwrap();
    assert_eq!(
        card.notice.body,
        DeskNoticeBody::FilesLow {
            percent: 86,
            open: 860,
            limit: 1000,
            resume_below: Some(75),
            programs: vec!["node".to_owned(), "Code Helper".to_owned()],
        }
    );
    assert_eq!(notice(&said(NoticeCode::OpenFilesLow, &[]), at()), None);
}

#[test]
fn a_member_s_quota_is_named_as_claude_code_names_it() {
    let params = [
        ("name", "Work"),
        ("window", "weekly"),
        ("percent", "95"),
        ("resetsAt", "2026-12-28T13:00:00Z"),
        ("holds", "true"),
        ("title", "Ship 1.0"),
    ];
    let mut told = said(NoticeCode::CrewQuotaNearlyFull, &params);
    told.instance = Some(instance());
    let card = notice(&told, at()).unwrap().notice;
    assert_eq!(
        card.body,
        DeskNoticeBody::QuotaNearlyFull {
            provider: None,
            name: "Work".to_owned(),
            window: "seven_day".to_owned(),
            percent: 95,
            resets_at: Some("2026-12-28T13:00:00Z".parse().unwrap()),
            holds: true,
        }
    );
    assert_eq!(card.opens, DeskNoticePlace::Lineup);
    assert_eq!((card.source.goal, card.source.member), (None, None));

    told.code = NoticeCode::CrewLeadNearlyFull;
    let source = notice(&told, at()).unwrap().notice.source;
    assert_eq!(source.goal.as_deref(), Some("Ship 1.0"));
    assert!(source.member.unwrap().is_lead);
}

#[test]
fn a_quota_nearly_used_up_says_whose_it_is_where_that_was_said() {
    let params = [
        ("name", "Work"),
        ("window", "weekly"),
        ("percent", "95"),
        ("provider", "codex"),
    ];
    let told = notice(&said(NoticeCode::CrewQuotaNearlyFull, &params), at());
    let body = told.unwrap().notice.body;
    let DeskNoticeBody::QuotaNearlyFull { provider, .. } = body else {
        panic!("{body:?}");
    };
    assert_eq!(provider, Some(Provider::Codex));
}

/// Told by the cards of what they remind of, or by the main window as before.
#[test]
fn other_events_are_no_news() {
    for code in [
        NoticeCode::CrewAskDue,
        NoticeCode::CrewTerminalWaits,
        NoticeCode::GitGuardFailed,
    ] {
        assert_eq!(notice(&said(code, &[("question", "q1")]), at()), None);
    }
}

#[test]
fn a_plugin_is_always_named_beside_its_words() {
    let said = PluginNotice {
        plugin: "0192f0c1-2345-7abc-8def-0123456789ab".to_owned(),
        slug: "quota-alert".to_owned(),
        name: "Quota alert".to_owned(),
        title: "Claude Manager".to_owned(),
        body: "Almost out".to_owned(),
        page: Some("main".to_owned()),
        at: at(),
    };
    let card = plugin(&said).notice;
    assert_eq!(card.group, DeskNoticeGroup::Plugin);
    assert_eq!(card.source.plugin.unwrap().name, "Quota alert");
    assert_eq!(
        card.body,
        DeskNoticeBody::Plugin {
            title: "Claude Manager".to_owned(),
            text: "Almost out".to_owned(),
        }
    );
    assert_eq!(
        card.opens,
        DeskNoticePlace::Plugin {
            plugin: said.plugin,
            page: said.page,
        }
    );
}
