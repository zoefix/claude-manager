//! One card before it shows: what it says, who says that it stands, and how long.

use std::time::Duration;

use cm_model::{Color, InstanceId, Provider};
use cm_proto::{
    DESK_NOTICE_STAYS_SECS, DeskNotice, DeskNoticeAccount, DeskNoticeAnswer, DeskNoticeBody,
    DeskNoticeBrief, DeskNoticeGroup, DeskNoticeOpenFor, DeskNoticePlace, DeskNoticeSource,
};
use jiff::Timestamp;

use super::sight::About;
use crate::remote::push::policy::NEEDS_YOU_AFTER;

/// Who says that a card stands.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Owner {
    /// What a conversation waits for, by its session.
    Chat(String),
    /// How a conversation's last turn ended.
    ChatEnd(String),
    /// What of a project waits for the person.
    Inbox(String),
    /// How the last turn of a goal's 駕駛員 ended.
    GoalEnd(String),
    /// An account's own sign-in.
    Account(InstanceId),
    /// An account's sign-in to Codex.
    AccountCodex(InstanceId),
    /// How the last move of an account's Linux disk ended.
    DiskMove(InstanceId),
    /// Whether a member of a project can work, by its key.
    Worker(String),
    /// What is told once.
    News,
    /// What plugins said, for the member they ran for.
    Plugins,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lasts {
    /// For as long as its owner says so. In sight it only hides.
    Standing,
    /// Until the person saw it.
    UntilSeen,
    /// It is told once: it goes when it was seen, may not show, or waited long enough.
    Passing,
}

/// What news tells of, where only the newest word on it counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Matter {
    /// A usage limit of an account's own sign-in with that provider, by the plain name of its
    /// window.
    Limit(InstanceId, Provider, String),
    /// The messages a conversation kept for a limit, by its session.
    Kept(String),
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Card {
    /// All it says; its `brief` is worded, and its account named, when it shows.
    pub(super) notice: DeskNotice,
    pub(super) about: About,
    pub(super) lasts: Lasts,
    /// It shows this long after it came, if it still stands then.
    pub(super) after: Duration,
    /// As news it takes the place of what told of any of these. None: it stands beside the rest.
    pub(super) matters: Vec<Matter>,
}

impl Card {
    /// Something that stands until it is handled. What needs the person shows once it did for
    /// five seconds.
    pub(super) fn standing(
        id: String,
        group: DeskNoticeGroup,
        at: Timestamp,
        body: DeskNoticeBody,
        opens: DeskNoticePlace,
    ) -> Self {
        Self {
            notice: DeskNotice {
                id,
                group,
                at,
                source: DeskNoticeSource::default(),
                brief: DeskNoticeBrief {
                    who: String::new(),
                    what: String::new(),
                },
                body,
                answer: None,
                can_allow: false,
                open_for: None,
                reminder: None,
                stays_secs: None,
                opens,
            },
            about: About::default(),
            lasts: Lasts::Standing,
            after: NEEDS_YOU_AFTER,
            matters: Vec::new(),
        }
    }

    /// Something told once, which leaves by itself.
    pub(super) fn passing(
        id: String,
        group: DeskNoticeGroup,
        at: Timestamp,
        body: DeskNoticeBody,
        opens: DeskNoticePlace,
    ) -> Self {
        let mut card = Self::standing(id, group, at, body, opens);
        card.notice.stays_secs = Some(DESK_NOTICE_STAYS_SECS);
        card.lasts = Lasts::Passing;
        card.after = Duration::ZERO;
        card
    }

    pub(super) fn of(mut self, source: DeskNoticeSource, about: About) -> Self {
        self.notice.source = source;
        self.about = about;
        self
    }

    pub(super) fn after(mut self, after: Duration) -> Self {
        self.after = after;
        self
    }

    /// It is answered on the card, without anything there to allow.
    pub(super) fn answered_by(mut self, answer: DeskNoticeAnswer) -> Self {
        self.notice.answer = Some(answer);
        self
    }

    /// 允許 stands on it unless something speaks against it.
    pub(super) fn allowed_unless(mut self, open_for: Option<DeskNoticeOpenFor>) -> Self {
        self.notice.can_allow = open_for.is_none();
        self.notice.open_for = open_for;
        self
    }

    /// It is handled in the app alone.
    pub(super) fn only_in_app(mut self, open_for: DeskNoticeOpenFor) -> Self {
        self.notice.answer = None;
        self.notice.can_allow = false;
        self.notice.open_for = Some(open_for);
        self
    }
}

/// The account `id`, to be named when its card shows.
pub(super) fn account(id: InstanceId) -> DeskNoticeAccount {
    DeskNoticeAccount {
        id,
        name: String::new(),
        color: Color::Graphite,
        avatar: None,
    }
}
