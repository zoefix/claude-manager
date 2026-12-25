use cm_model::Color;
use cm_proto::{
    CrewDueStage, DeskNoticeAnswer, DeskNoticeBody, DeskNoticeOption, DeskNoticeQuestion,
    DeskNoticeReminder, DeskNoticeSource,
};
use jiff::SignedDuration;

use super::super::card::account;
use super::super::news;
use super::super::samples::{alert, chat, instance, limit_ended};
use super::super::sight::About;
use super::*;
use crate::remote::accounts::AlertEvent;

const ONE: ConnectionId = ConnectionId::for_tests(1);

/// A clock moved by hand.
#[derive(Clone, Copy)]
struct Clock {
    start: Moment,
    past: Duration,
}

impl Clock {
    fn new() -> Self {
        Self {
            start: Moment {
                now: Instant::now(),
                wall: "2026-12-22T10:00:00Z".parse().unwrap(),
            },
            past: Duration::ZERO,
        }
    }

    fn pass(&mut self, seconds: u64) -> Moment {
        self.past += Duration::from_secs(seconds);
        self.at()
    }

    fn at(&self) -> Moment {
        Moment {
            now: self.start.now + self.past,
            wall: self.start.wall + SignedDuration::try_from(self.past).unwrap(),
        }
    }
}

fn stack() -> Stack {
    Stack::new(NoticePreferences::default(), Language::En)
}

fn at_minute(minute: i64) -> Timestamp {
    "2026-12-22T09:00:00Z".parse::<Timestamp>().unwrap() + SignedDuration::from_mins(minute)
}

/// A conversation asks something.
fn asks(id: &str, session: &str, minute: i64) -> Card {
    let source = DeskNoticeSource {
        account: Some(account(instance())),
        chat: Some("Fix login".to_owned()),
        ..DeskNoticeSource::default()
    };
    Card::standing(
        id.to_owned(),
        DeskNoticeGroup::NeedsYou,
        at_minute(minute),
        DeskNoticeBody::Question {
            questions: vec![DeskNoticeQuestion {
                text: "Which database?".to_owned(),
                header: None,
                options: vec![DeskNoticeOption {
                    label: "Postgres".to_owned(),
                    description: None,
                    is_recommended: true,
                }],
                is_multi: false,
            }],
            words: Vec::new(),
        },
        DeskNoticePlace::Chat {
            chat: chat(session),
        },
    )
    .of(source, About::chat(session))
    .answered_by(DeskNoticeAnswer::ChatCard {
        chat: chat(session),
        card: id.to_owned(),
    })
}

fn finished(session: &str, minute: i64) -> Card {
    Card::passing(
        format!("finished:{session}"),
        DeskNoticeGroup::Finished,
        at_minute(minute),
        DeskNoticeBody::ChatFinished {
            text: Some("All tests pass.".to_owned()),
        },
        DeskNoticePlace::Chat {
            chat: chat(session),
        },
    )
    .of(DeskNoticeSource::default(), About::chat(session))
}

fn files_low() -> Card {
    Card::passing(
        "files".to_owned(),
        DeskNoticeGroup::Computer,
        at_minute(0),
        DeskNoticeBody::FilesLow {
            percent: 86,
            open: 860,
            limit: 1000,
            resume_below: Some(75),
            programs: Vec::new(),
        },
        DeskNoticePlace::App,
    )
}

/// The account's `window` is back, for which each of `sessions` kept a message.
fn restored(window: &str, sessions: &[&str], minute: i64) -> Card {
    let kept: Vec<_> = sessions.iter().map(|session| (chat(session), 1)).collect();
    let alert = alert(window, AlertEvent::Restored);
    news::quota(&alert, &kept, at_minute(minute))
}

fn used_up(window: &str, minute: i64) -> Card {
    let until = at_minute(minute + 300);
    let alert = alert(window, AlertEvent::Reached { until });
    news::quota(&alert, &[], at_minute(minute))
}

/// The second sign-in's five hours are back, for which `session` kept messages.
fn restored_there(session: &str, minute: i64) -> Card {
    news::limit_over(&limit_ended(session), "Fix login", at_minute(minute))
}

fn owner(session: &str) -> Owner {
    Owner::Chat(session.to_owned())
}

fn ids(list: &DeskNotices) -> Vec<&str> {
    list.notices
        .iter()
        .map(|notice| notice.id.as_str())
        .collect()
}

fn left(list: &DeskNotices) -> Vec<(&str, DeskNoticeEnd)> {
    list.left
        .iter()
        .map(|left| (left.id.as_str(), left.why))
        .collect()
}

fn over(_: &str) -> DeskNoticeEnd {
    DeskNoticeEnd::Over
}

/// `session` asks with a card `a`, shown by now.
fn asked(clock: &mut Clock) -> Stack {
    let mut stack = stack();
    stack.set(&owner("s"), vec![asks("a", "s", 0)], over, clock.at().now);
    let list = stack.update(clock.pass(5)).unwrap();
    assert_eq!(ids(&list), ["a"]);
    stack
}

fn sight(session: Option<&str>) -> SetDeskSight {
    SetDeskSight {
        window: "main".to_owned(),
        is_front: false,
        chats: session.map(chat).into_iter().collect(),
        project: None,
        goal: None,
    }
}

#[test]
fn what_needs_the_person_shows_after_five_seconds() {
    let mut clock = Clock::new();
    let mut stack = stack();
    stack.set(&owner("s"), vec![asks("a", "s", 0)], over, clock.at().now);
    assert_eq!(stack.update(clock.at()), None);
    assert_eq!(
        stack.next_deadline(clock.at()),
        Some(clock.at().now + NEEDS_YOU_AFTER)
    );
    assert_eq!(stack.update(clock.pass(4)), None);
    let list = stack.update(clock.pass(1)).unwrap();
    assert_eq!(ids(&list), ["a"]);
    assert_eq!(list.revision, 1);
    assert!(list.left.is_empty());
    assert_eq!(stack.next_deadline(clock.at()), None);
    // Said again as it is, it is no other list and starts no other wait.
    stack.set(&owner("s"), vec![asks("a", "s", 0)], over, clock.at().now);
    assert_eq!(stack.update(clock.at()), None);
}

#[test]
fn handled_within_five_seconds_it_never_shows() {
    let mut clock = Clock::new();
    let mut stack = stack();
    stack.set(&owner("s"), vec![asks("a", "s", 0)], over, clock.at().now);
    stack.update(clock.pass(3));
    stack.set(&owner("s"), Vec::new(), over, clock.at().now);
    assert_eq!(stack.update(clock.at()), None);
    assert_eq!(stack.update(clock.pass(10)), None);
    let list = stack.list(clock.at().now);
    assert!(list.notices.is_empty() && list.left.is_empty());
}

#[test]
fn answered_anywhere_it_goes_and_says_why_for_a_minute() {
    let mut clock = Clock::new();
    let mut stack = asked(&mut clock);
    let answered = |_: &str| DeskNoticeEnd::Answered;
    stack.set(&owner("s"), Vec::new(), answered, clock.at().now);
    let list = stack.update(clock.at()).unwrap();
    assert!(list.notices.is_empty());
    assert_eq!(left(&list), [("a", DeskNoticeEnd::Answered)]);
    let later = clock.pass(59).now;
    assert_eq!(stack.list(later).left.len(), 1);
    let later = clock.pass(2).now;
    assert!(stack.list(later).left.is_empty());
}

#[test]
fn one_of_two_questions_answered_leaves_the_other() {
    let mut clock = Clock::new();
    let mut stack = stack();
    let both = vec![asks("a", "s", 0), asks("b", "s", 1)];
    stack.set(&owner("s"), both, over, clock.at().now);
    assert_eq!(ids(&stack.update(clock.pass(5)).unwrap()), ["a", "b"]);
    stack.set(
        &owner("s"),
        vec![asks("b", "s", 1)],
        |id| {
            assert_eq!(id, "a");
            DeskNoticeEnd::Answered
        },
        clock.at().now,
    );
    let list = stack.update(clock.at()).unwrap();
    assert_eq!(ids(&list), ["b"]);
    assert_eq!(left(&list), [("a", DeskNoticeEnd::Answered)]);
}

#[test]
fn nothing_shows_while_it_is_quiet_and_what_still_waits_comes_after() {
    let mut clock = Clock::new();
    let mut stack = asked(&mut clock);
    let quiet_until = Some(clock.at().wall + SignedDuration::from_mins(60));
    let quiet = NoticePreferences {
        quiet_until,
        ..NoticePreferences::default()
    };
    stack.follow(quiet, Language::En);
    let list = stack.update(clock.at()).unwrap();
    assert!(list.notices.is_empty());
    assert!(!list.is_signed_out, "words half written stay");
    assert_eq!(left(&list), [("a", DeskNoticeEnd::PutAway)]);

    // What ends meanwhile, and what is only told once, never comes.
    stack.set(&owner("t"), vec![asks("b", "t", 1)], over, clock.at().now);
    stack.set(
        &Owner::ChatEnd("u".to_owned()),
        vec![finished("u", 1)],
        over,
        clock.at().now,
    );
    assert_eq!(stack.update(clock.pass(10)), None);
    assert_eq!(
        stack.next_deadline(clock.at()),
        Some(clock.at().now + QUIET_LOOK),
        "a computer that slept counts no time"
    );
    stack.set(&owner("t"), Vec::new(), over, clock.at().now);
    assert_eq!(stack.update(clock.pass(3000)), None);
    assert_eq!(stack.quiet_past(clock.at().wall), None);
    let list = stack.update(clock.pass(600)).unwrap();
    assert_eq!(ids(&list), ["a"]);
    assert!(
        list.left.iter().all(|left| left.id != "a"),
        "it is back: it did not leave"
    );
    assert_eq!(stack.quiet_past(clock.at().wall), quiet_until);
}

#[test]
fn nothing_shows_while_nobody_is_signed_in_and_what_still_waits_comes_after() {
    let mut clock = Clock::new();
    let mut stack = asked(&mut clock);
    stack.set_signed_out(true);
    let list = stack.update(clock.at()).unwrap();
    assert!(list.notices.is_empty() && list.is_signed_out);
    assert_eq!(left(&list), [("a", DeskNoticeEnd::PutAway)]);

    stack.set(&owner("t"), vec![asks("b", "t", 1)], over, clock.at().now);
    stack.tell(files_low(), clock.at().now);
    assert_eq!(stack.update(clock.pass(10)), None);
    assert!(!stack.has(&Owner::News), "what is told once is not kept");
    assert_eq!(stack.next_deadline(clock.at()), None, "no time ends it");

    stack.set_signed_out(false);
    let list = stack.update(clock.at()).unwrap();
    assert_eq!(ids(&list), ["a", "b"]);
    assert!(list.left.is_empty(), "they are back: they did not leave");
}

/// The app's own window, on the same connection before and after, tells of nothing meanwhile.
#[test]
fn what_went_wrong_while_nobody_was_signed_in_shows_afterwards() {
    for is_signed_out in [false, true] {
        let mut clock = Clock::new();
        let mut stack = stack();
        stack.set_signed_out(is_signed_out);
        let mut card = asks("a", "s", 0);
        card.lasts = Lasts::UntilSeen;
        card.about = About {
            told_to: Some(ONE),
            ..About::default()
        };
        stack.set(&owner("s"), vec![card], over, clock.at().now);
        stack.set_signed_out(false);
        let front = SetDeskSight {
            is_front: true,
            ..sight(None)
        };
        stack.see(ONE, front);
        let list = stack.update(clock.pass(10));
        let shown = list.map_or(0, |list| list.notices.len());
        assert_eq!(shown, usize::from(is_signed_out));
    }
}

/// A card with words half written in it may be on the screen though the list is empty.
#[test]
fn signing_out_and_in_is_told_when_nothing_shows_too() {
    let clock = Clock::new();
    let mut stack = stack();
    assert_eq!(stack.update(clock.at()), None);
    for (is_signed_out, revision) in [(true, 1), (false, 2)] {
        stack.set_signed_out(is_signed_out);
        let list = stack.update(clock.at()).unwrap();
        assert!(list.notices.is_empty());
        assert_eq!(
            (list.is_signed_out, list.revision),
            (is_signed_out, revision)
        );
        stack.set_signed_out(is_signed_out);
        assert_eq!(stack.update(clock.at()), None, "it is told once");
    }
}

#[test]
fn a_kind_switched_off_shows_nothing_of_it() {
    let mut clock = Clock::new();
    let mut stack = asked(&mut clock);
    stack.tell(files_low(), clock.at().now);
    assert_eq!(ids(&stack.update(clock.at()).unwrap()), ["a", "files:1"]);

    let mut switched = NoticePreferences {
        needs_you: false,
        ..NoticePreferences::default()
    };
    stack.follow(switched.clone(), Language::En);
    let list = stack.update(clock.at()).unwrap();
    assert_eq!(ids(&list), ["files:1"]);
    assert_eq!(left(&list), [("a", DeskNoticeEnd::PutAway)]);

    switched.computer = false;
    stack.follow(switched, Language::En);
    assert!(stack.update(clock.at()).unwrap().notices.is_empty());

    // On again: what still waits is there, news is not.
    stack.follow(NoticePreferences::default(), Language::En);
    assert_eq!(ids(&stack.update(clock.at()).unwrap()), ["a"]);

    let off = NoticePreferences {
        is_on: false,
        ..NoticePreferences::default()
    };
    stack.follow(off, Language::En);
    assert!(stack.update(clock.at()).unwrap().notices.is_empty());
}

#[test]
fn every_kind_has_its_switch() {
    let all_but = |group| {
        let on = NoticePreferences::default();
        match group {
            DeskNoticeGroup::NeedsYou => NoticePreferences {
                needs_you: false,
                ..on
            },
            DeskNoticeGroup::Finished => NoticePreferences {
                finished: false,
                ..on
            },
            DeskNoticeGroup::Failed => NoticePreferences {
                failed: false,
                ..on
            },
            DeskNoticeGroup::Computer => NoticePreferences {
                computer: false,
                ..on
            },
            DeskNoticeGroup::Plugin => NoticePreferences {
                plugins: false,
                ..on
            },
        }
    };
    let groups = [
        DeskNoticeGroup::NeedsYou,
        DeskNoticeGroup::Finished,
        DeskNoticeGroup::Failed,
        DeskNoticeGroup::Computer,
        DeskNoticeGroup::Plugin,
    ];
    for off in groups {
        let mut clock = Clock::new();
        let mut stack = Stack::new(all_but(off), Language::En);
        for (index, group) in groups.into_iter().enumerate() {
            let mut card = asks(&format!("{group:?}"), &format!("s{index}"), 0);
            card.notice.group = group;
            stack.set(
                &owner(&format!("s{index}")),
                vec![card],
                over,
                clock.at().now,
            );
        }
        let list = stack.update(clock.pass(5)).unwrap();
        assert_eq!(list.notices.len(), groups.len() - 1, "{off:?}");
        assert!(list.notices.iter().all(|notice| notice.group != off));
    }
}

#[test]
fn nothing_in_sight_gets_a_card() {
    let mut clock = Clock::new();
    let mut stack = stack();
    stack.see(ONE, sight(Some("s")));
    stack.set(&owner("s"), vec![asks("a", "s", 0)], over, clock.at().now);
    assert_eq!(stack.update(clock.pass(20)), None);
    // It gets one once they looked away and it waited some more.
    stack.see(ONE, sight(Some("t")));
    assert_eq!(stack.update(clock.at()), None);
    assert_eq!(stack.update(clock.pass(4)), None);
    assert_eq!(ids(&stack.update(clock.pass(1)).unwrap()), ["a"]);

    stack.see(ONE, sight(Some("s")));
    let list = stack.update(clock.at()).unwrap();
    assert_eq!(left(&list), [("a", DeskNoticeEnd::Seen)]);
    assert!(stack.forget_sight(ONE));
    assert_eq!(stack.update(clock.at()), None);
    assert_eq!(ids(&stack.update(clock.pass(5)).unwrap()), ["a"]);
}

#[test]
fn an_end_that_was_seen_does_not_come_back() {
    let mut clock = Clock::new();
    let mut stack = stack();
    let end = Owner::ChatEnd("s".to_owned());
    stack.set(&end, vec![finished("s", 0)], over, clock.at().now);
    assert_eq!(ids(&stack.update(clock.at()).unwrap()), ["finished:s"]);
    stack.see(ONE, sight(Some("s")));
    let list = stack.update(clock.at()).unwrap();
    assert_eq!(left(&list), [("finished:s", DeskNoticeEnd::Seen)]);
    stack.see(ONE, sight(None));
    assert_eq!(stack.update(clock.pass(60)), None);
    assert!(!stack.has(&end));
}

#[test]
fn later_puts_it_away_until_it_ends_or_is_reminded_of() {
    let mut clock = Clock::new();
    let mut stack = asked(&mut clock);
    assert!(stack.dismiss(&["a".to_owned()], clock.at().wall).is_empty());
    let list = stack.update(clock.at()).unwrap();
    assert_eq!(left(&list), [("a", DeskNoticeEnd::PutAway)]);
    stack.set(&owner("s"), vec![asks("a", "s", 0)], over, clock.at().now);
    assert_eq!(stack.update(clock.pass(100)), None);

    let mut reminded = asks("a", "s", 0);
    reminded.notice.reminder = Some(DeskNoticeReminder::Due {
        stage: CrewDueStage::Soon,
        due: at_minute(90),
    });
    stack.set(&owner("s"), vec![reminded.clone()], over, clock.at().now);
    assert_eq!(ids(&stack.update(clock.at()).unwrap()), ["a"]);
    stack.dismiss(&["a".to_owned()], clock.at().wall);
    assert!(stack.update(clock.at()).unwrap().notices.is_empty());
    reminded.notice.reminder = Some(DeskNoticeReminder::Due {
        stage: CrewDueStage::Overdue,
        due: at_minute(90),
    });
    stack.set(&owner("s"), vec![reminded], over, clock.at().now);
    assert_eq!(ids(&stack.update(clock.at()).unwrap()), ["a"]);

    // Over and asked again: it is another matter, though it has the same id.
    stack.dismiss(&["a".to_owned()], clock.at().wall);
    stack.set(&owner("s"), Vec::new(), over, clock.at().now);
    stack.set(&owner("s"), vec![asks("a", "s", 0)], over, clock.at().now);
    assert!(stack.update(clock.at()).unwrap().notices.is_empty());
    assert_eq!(ids(&stack.update(clock.pass(5)).unwrap()), ["a"]);
}

#[test]
fn what_was_put_away_stays_so_for_the_next_daemon() {
    let mut clock = Clock::new();
    let mut before = asked(&mut clock);
    before.dismiss(&["a".to_owned()], clock.at().wall);
    let kept = before.put_away.take_changed().unwrap();

    let mut stack = stack();
    stack.put_away.restore(&kept);
    let both = vec![asks("a", "s", 0), asks("b", "s", 1)];
    stack.set(&owner("s"), both, over, clock.at().now);
    assert_eq!(ids(&stack.update(clock.pass(5)).unwrap()), ["b"]);
}

/// The daemon was away as it ended: only that nobody says it stands tells.
#[test]
fn what_was_put_away_and_is_over_is_news_when_it_comes_again() {
    let clock = Clock::new();
    let mut stack = stack();
    let ids = ["a", "b", "c"];
    for id in ids {
        stack.put_away.add(id, None, clock.at().wall);
    }
    stack.set(&owner("s"), vec![asks("a", "s", 0)], over, clock.at().now);
    stack.forget_over(|id| id != "c");
    let held = ids.map(|id| stack.put_away.holds(id, None));
    assert_eq!(
        held,
        [true, false, true],
        "one stands, one is over, one may"
    );
}

#[test]
fn only_ends_lead_somewhere_to_be_seen() {
    let mut clock = Clock::new();
    let mut stack = asked(&mut clock);
    let end = Owner::ChatEnd("t".to_owned());
    stack.set(&end, vec![finished("t", 1)], over, clock.at().now);
    stack.tell(files_low(), clock.at().now);
    stack.tell(restored("five_hour", &["u"], 2), clock.at().now);
    stack.update(clock.at());
    let all = ["a", "finished:t", "files:1", "quota:2", "unknown"].map(str::to_owned);
    let seen = stack.dismiss(&all, clock.at().wall);
    assert_eq!(seen, [DeskNoticePlace::Chat { chat: chat("t") }]);
    let list = stack.update(clock.at()).unwrap();
    assert!(list.notices.is_empty());
    assert!(
        list.left
            .iter()
            .all(|left| left.why == DeskNoticeEnd::PutAway)
    );
    assert!(stack.has(&owner("s")) && !stack.has(&end));
    assert!(!stack.has(&Owner::News));
}

#[test]
fn news_nobody_took_goes_after_a_while() {
    let mut clock = Clock::new();
    let mut stack = stack();
    stack.tell(files_low(), clock.at().now);
    stack.tell(files_low(), clock.at().now);
    let list = stack.update(clock.at()).unwrap();
    assert_eq!(ids(&list), ["files:1", "files:2"], "each is told");
    assert_eq!(list.notices[0].stays_secs, Some(8));
    assert_eq!(
        stack.next_deadline(clock.at()),
        Some(clock.at().now + PASSING_KEPT)
    );
    assert_eq!(stack.update(clock.pass(599)), None);
    let list = stack.update(clock.pass(1)).unwrap();
    assert!(list.notices.is_empty());
    assert_eq!(list.left[0].why, DeskNoticeEnd::Over);
    assert_eq!(stack.next_deadline(clock.at()), None);
}

#[test]
fn messages_kept_for_a_limit_stay_told_until_their_conversation_was_seen() {
    for card in [
        restored("five_hour", &["s", "t"], 0),
        restored_there("s", 0),
    ] {
        let mut clock = Clock::new();
        let mut stack = stack();
        stack.tell(card, clock.at().now);
        assert_eq!(ids(&stack.update(clock.at()).unwrap()), ["quota:1"]);
        assert_eq!(stack.next_deadline(clock.at()), None, "no time ends it");
        assert_eq!(stack.update(clock.pass(12 * 3600)), None);
        stack.see(ONE, sight(Some("t")));
        assert_eq!(stack.update(clock.at()), None, "it leads elsewhere");

        stack.see(ONE, sight(Some("s")));
        let list = stack.update(clock.at()).unwrap();
        assert_eq!(left(&list), [("quota:1", DeskNoticeEnd::Seen)]);
        stack.see(ONE, sight(None));
        assert_eq!(stack.update(clock.pass(60)), None, "it was seen");
    }
}

#[test]
fn messages_kept_for_a_limit_are_told_after_quiet_and_after_nobody_was_signed_in() {
    let mut clock = Clock::new();
    let mut stack = stack();
    let quiet = NoticePreferences {
        quiet_until: Some(clock.at().wall + SignedDuration::from_mins(60)),
        ..NoticePreferences::default()
    };
    stack.follow(quiet, Language::En);
    stack.tell(restored("five_hour", &["s"], 0), clock.at().now);
    assert_eq!(stack.update(clock.at()), None);
    let list = stack.update(clock.pass(3600)).unwrap();
    assert_eq!(ids(&list), ["quota:1"]);

    stack.set_signed_out(true);
    assert!(stack.update(clock.at()).unwrap().notices.is_empty());
    stack.set_signed_out(false);
    let list = stack.update(clock.pass(3600)).unwrap();
    assert_eq!(ids(&list), ["quota:1"]);
}

/// The list once `older` was told and `newer` after it.
fn told_after(older: Card, newer: Card) -> DeskNotices {
    let clock = Clock::new();
    let mut stack = stack();
    stack.tell(older, clock.at().now);
    stack.update(clock.at());
    stack.tell(newer, clock.at().now);
    stack.update(clock.at()).unwrap()
}

#[test]
fn of_a_limit_and_of_what_a_conversation_kept_only_the_newest_word_stands() {
    for newer in [
        restored("five_hour", &["s"], 1),
        restored("five_hour", &["t", "s"], 1),
        restored("five_hour", &[], 1),
        used_up("five_hour", 1),
        // Of another limit, but it leads to the same conversation.
        restored("seven_day", &["s"], 1),
        restored_there("s", 1),
    ] {
        let said = newer.notice.body.clone();
        let list = told_after(restored("five_hour", &["s"], 0), newer);
        assert_eq!(ids(&list), ["quota:2"], "{said:?}");
        assert_eq!(list.notices[0].body, said);
        assert_eq!(left(&list), [("quota:1", DeskNoticeEnd::Over)]);
    }
    let list = told_after(used_up("five_hour", 0), restored("five_hour", &[], 1));
    assert_eq!(ids(&list), ["quota:2"]);
}

/// They go by the same names.
#[test]
fn a_limit_of_one_provider_s_leaves_the_other_s_told() {
    for (older, newer) in [
        (used_up("five_hour", 0), used_up("codex_five_hour", 1)),
        (used_up("codex_five_hour", 0), restored("five_hour", &[], 1)),
        (used_up("seven_day", 0), restored("codex_weekly", &[], 1)),
    ] {
        let said = newer.notice.body.clone();
        let list = told_after(older, newer);
        assert_eq!(ids(&list), ["quota:1", "quota:2"], "{said:?}");
    }
    let back = restored("codex_five_hour", &[], 1);
    let list = told_after(used_up("codex_five_hour", 0), back);
    assert_eq!(ids(&list), ["quota:2"]);
}

#[test]
fn what_other_limits_kept_stays_told() {
    let mut elsewhere = alert("five_hour", AlertEvent::Restored);
    elsewhere.account = InstanceId::generate();
    let own = || restored("five_hour", &["s"], 0);
    for (older, newer) in [
        (own(), news::quota(&elsewhere, &[], at_minute(1))),
        (own(), restored_there("t", 1)),
        (restored_there("s", 0), restored_there("t", 1)),
        (restored_there("s", 0), used_up("five_hour", 1)),
        (own(), restored("seven_day", &["t"], 1)),
        (own(), restored("seven_day", &[], 1)),
        (own(), used_up("seven_day", 1)),
    ] {
        let said = newer.notice.body.clone();
        let list = told_after(older, newer);
        assert_eq!(ids(&list), ["quota:1", "quota:2"], "{said:?}");
    }
}

#[test]
fn what_plugins_said_goes_with_the_member_who_signs_out() {
    let clock = Clock::new();
    let mut stack = stack();
    stack.tell(files_low(), clock.at().now);
    let said = Card::passing(
        "plugin:quota-alerts".to_owned(),
        DeskNoticeGroup::Plugin,
        at_minute(1),
        DeskNoticeBody::Plugin {
            title: "Half used".to_owned(),
            text: String::new(),
        },
        DeskNoticePlace::Plugin {
            plugin: "quota-alerts".to_owned(),
            page: None,
        },
    );
    stack.tell(said, clock.at().now);
    let list = stack.update(clock.at()).unwrap();
    assert_eq!(ids(&list), ["files:1", "plugin:quota-alerts:2"]);
    assert!(stack.has(&Owner::Plugins));
    stack.set(&Owner::Plugins, Vec::new(), over, clock.at().now);
    let list = stack.update(clock.at()).unwrap();
    assert_eq!(ids(&list), ["files:1"]);
    assert_eq!(
        left(&list),
        [("plugin:quota-alerts:2", DeskNoticeEnd::Over)]
    );
}

#[test]
fn many_at_once_come_in_order_and_the_rest_are_counted() {
    let mut clock = Clock::new();
    let mut stack = stack();
    let end = Owner::ChatEnd("e".to_owned());
    stack.set(&end, vec![finished("e", 0)], over, clock.at().now);
    for number in 0..100 {
        let session = format!("s{number:03}");
        let card = asks(&format!("c{number:03}"), &session, 100 - number);
        stack.set(&owner(&session), vec![card], over, clock.at().now);
    }
    let list = stack.update(clock.pass(5)).unwrap();
    assert_eq!(list.notices.len(), MAX_DESK_NOTICES);
    assert_eq!(list.more, 41);
    assert_eq!(list.notices[0].id, "c099", "the one that waited longest");
    assert!(
        ids(&list).iter().all(|id| *id != "finished:e"),
        "needs first"
    );

    // One goes: the next of those left out takes its place.
    stack.set(&owner("s099"), Vec::new(), over, clock.at().now);
    let list = stack.update(clock.at()).unwrap();
    assert_eq!((list.notices.len(), list.more), (MAX_DESK_NOTICES, 40));
    assert_eq!(list.notices[0].id, "c098");
    for number in 0..99 {
        let owner = owner(&format!("s{number:03}"));
        stack.set(&owner, Vec::new(), over, clock.at().now);
    }
    let list = stack.update(clock.at()).unwrap();
    assert_eq!(ids(&list), ["finished:e"]);
    assert_eq!((list.more, list.left.len()), (0, MAX_DESK_NOTICES_LEFT));
}

#[test]
fn whoever_asks_again_gets_the_same_list() {
    let mut clock = Clock::new();
    let mut stack = asked(&mut clock);
    let told = stack.list(clock.at().now);
    assert_eq!(stack.list(clock.at().now), told);
    assert_eq!(told.revision, 1);
    stack.set(&owner("t"), vec![asks("b", "t", 1)], over, clock.at().now);
    let next = stack.update(clock.pass(5)).unwrap();
    assert_eq!(
        (next.epoch.as_str(), next.revision),
        (told.epoch.as_str(), 2)
    );
    assert_eq!(stack.list(clock.at().now), next);
    let other = Stack::new(NoticePreferences::default(), Language::En);
    assert_ne!(other.epoch, told.epoch);
}

#[test]
fn one_trouble_two_say_is_one_card() {
    let mut clock = Clock::new();
    let mut stack = stack();
    let (inbox, worker) = (
        Owner::Inbox("p".to_owned()),
        Owner::Worker("account".to_owned()),
    );
    let mut first = asks("sign_in", "s", 0);
    first.notice.group = DeskNoticeGroup::Failed;
    let mut second = first.clone();
    second.notice.at = at_minute(5);
    stack.set(&inbox, vec![first], over, clock.at().now);
    stack.set(&worker, vec![second.clone()], over, clock.at().now);
    let list = stack.update(clock.pass(5)).unwrap();
    assert_eq!(ids(&list), ["sign_in"]);
    assert_eq!(
        list.notices[0].at,
        at_minute(0),
        "the first says what is on it"
    );
    stack.set(&inbox, Vec::new(), over, clock.at().now);
    assert_eq!(stack.update(clock.at()), None, "the other still says so");
    stack.set(&worker, vec![second.clone()], over, clock.at().now);
    assert_eq!(stack.update(clock.at()), None, "said again it is no newer");
    second.notice.source.chat = Some("Another".to_owned());
    stack.set(&worker, vec![second], over, clock.at().now);
    let list = stack.update(clock.at()).unwrap();
    assert_eq!(list.notices[0].source.chat.as_deref(), Some("Another"));
    assert_eq!(list.notices[0].at, at_minute(0));
    stack.over("sign_in");
    assert!(stack.update(clock.at()).unwrap().notices.is_empty());
    assert!(!stack.has(&worker));
}

#[test]
fn a_card_names_the_account_as_it_is_called_now() {
    let mut clock = Clock::new();
    let mut stack = asked(&mut clock);
    let mut named = account(instance());
    named.name = "Work".to_owned();
    named.color = Color::Blue;
    stack.call_accounts(HashMap::from([(instance(), named.clone())]));
    let list = stack.update(clock.at()).unwrap();
    assert_eq!(list.notices[0].source.account.as_ref(), Some(&named));
    assert_eq!(list.notices[0].brief.who, "Work");
    assert_eq!(
        list.notices[0].brief.what,
        "has a question: Which database?"
    );
}

#[test]
fn without_its_content_a_card_says_only_who() {
    let mut clock = Clock::new();
    let mut stack = asked(&mut clock);
    let plain = NoticePreferences {
        shows_content: false,
        ..NoticePreferences::default()
    };
    stack.follow(plain, Language::ZhCn);
    let list = stack.update(clock.at()).unwrap();
    let notice = &list.notices[0];
    assert_eq!(notice.body, DeskNoticeBody::Hidden);
    assert_eq!((notice.answer.as_ref(), notice.can_allow), (None, false));
    assert_eq!(notice.source.chat, None);
    assert!(notice.source.account.is_some());
    assert_eq!(notice.brief.what, "需要你");
    let sent = serde_json::to_string(&list).unwrap();
    assert!(
        !sent.contains("database") && !sent.contains("Postgres"),
        "{sent}"
    );
}
