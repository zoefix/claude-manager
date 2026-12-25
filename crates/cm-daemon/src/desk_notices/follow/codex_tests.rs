use std::time::Duration;

use cm_proto::{
    CodexSetup, DeskNoticeBody, DeskNoticePlace, DeskNoticeSource, DeskNotices, Event,
    InstanceStatus, InstanceView, Removed, StatusChanged,
};

use super::super::accounts;
use super::super::testing::{Watched, ids, last_left, only};
use super::*;
use crate::desk_notices::chats::failed;
use crate::desk_notices::samples::{self, at, chat, instance};

const SIX: Duration = Duration::from_secs(6);
const CLAUDE_IS_IN: bool = false;
const CLAUDE_ENDED: bool = true;

fn signed_in() -> CodexSignIn {
    CodexSignIn::SignedIn {
        email: Some("zoe@example.com".to_owned()),
        plan: Some("plus".to_owned()),
        is_key: false,
    }
}

fn ended() -> CodexSignIn {
    CodexSignIn::Ended {
        email: Some("zoe@example.com".to_owned()),
    }
}

/// An account as its status tells it: whether Claude's sign-in ended, and its Codex if any.
fn view(claude_ended: bool, codex: Option<CodexSignIn>) -> InstanceView {
    let status = InstanceStatus {
        signed_in_as: Some("someone@example.com".to_owned()),
        sign_in_ended: claude_ended,
        codex: codex.map(|sign_in| CodexStatus {
            setup: CodexSetup::Ready,
            version: Some("0.180.0".to_owned()),
            sign_in,
            signing_in: None,
        }),
        ..InstanceStatus::stopped(at())
    };
    samples::view("Work", status)
}

struct Kit {
    follower: accounts::Follower,
    watched: Watched,
}

impl Kit {
    /// `sign_in`: how Codex stands as the daemon starts.
    fn start(sign_in: CodexSignIn) -> Self {
        let watched = Watched::new();
        let mut follower = accounts::Follower::new(Arc::clone(&watched.window));
        follower.all(&[view(CLAUDE_IS_IN, Some(sign_in))]);
        Self { follower, watched }
    }

    async fn told(&mut self, claude_ended: bool, codex: Option<CodexSignIn>) -> DeskNotices {
        let status = view(claude_ended, codex).status;
        let changed = StatusChanged {
            instance: instance(),
            status,
        };
        self.follower
            .hear(&Event::InstanceStatus(Box::new(changed)));
        self.shown().await
    }

    async fn shown(&self) -> DeskNotices {
        self.watched.after(SIX).await
    }
}

fn claude_s() -> String {
    format!("sign_in:{}", instance())
}

fn codex_s() -> String {
    format!("sign_in:codex:{}", instance())
}

#[tokio::test(start_paused = true)]
async fn a_sign_in_that_ended_is_told_until_somebody_signs_in() {
    let mut kit = Kit::start(signed_in());
    assert!(kit.shown().await.notices.is_empty());
    let list = kit.told(CLAUDE_IS_IN, Some(ended())).await;
    let notice = only(&list).clone();
    assert_eq!(notice.id, codex_s());
    assert_eq!(
        notice.body,
        DeskNoticeBody::SignInNeeded {
            provider: Provider::Codex,
            chat: None,
        }
    );
    assert_eq!(
        notice.opens,
        DeskNoticePlace::Account {
            instance: instance(),
            provider: Provider::Codex,
        }
    );
    assert_eq!(
        (notice.brief.who.as_str(), notice.brief.what.as_str()),
        ("Work", "needs to sign in to Codex again")
    );
    let said = serde_json::to_string(&notice).unwrap();
    assert!(!said.contains("example.com"), "nor whose it is: {said}");

    let again = kit.told(CLAUDE_IS_IN, Some(ended())).await;
    assert_eq!(only(&again), &notice, "it is no newer");
    let list = kit.told(CLAUDE_IS_IN, Some(signed_in())).await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Over));
}

#[tokio::test(start_paused = true)]
async fn one_that_nobody_signed_in_to_asks_for_nothing() {
    let mut kit = Kit::start(CodexSignIn::Unread);
    for sign_in in [
        CodexSignIn::SignedOut,
        CodexSignIn::Unknown,
        CodexSignIn::LeftBehind,
        CodexSignIn::SignedOut,
        signed_in(),
        // They signed out themselves.
        CodexSignIn::SignedOut,
    ] {
        let list = kit.told(CLAUDE_IS_IN, Some(sign_in.clone())).await;
        assert!(list.notices.is_empty(), "{sign_in:?}");
    }
    let mut kit = Kit::start(ended());
    assert_eq!(ids(&kit.shown().await), [codex_s()]);
    let list = kit.told(CLAUDE_IS_IN, Some(CodexSignIn::SignedOut)).await;
    assert!(list.notices.is_empty(), "they gave it up");
}

#[tokio::test(start_paused = true)]
async fn neither_provider_s_sign_in_ends_the_card_of_the_other() {
    let mut kit = Kit::start(ended());
    let list = kit.told(CLAUDE_ENDED, Some(ended())).await;
    let mut both = ids(&list);
    both.sort_unstable();
    assert_eq!(both, [claude_s(), codex_s()]);

    let list = kit.told(CLAUDE_IS_IN, Some(ended())).await;
    assert_eq!(ids(&list), [codex_s()], "Claude signed in");
    kit.told(CLAUDE_ENDED, Some(ended())).await;
    let list = kit.told(CLAUDE_ENDED, Some(signed_in())).await;
    assert_eq!(ids(&list), [claude_s()], "Codex signed in");
    let list = kit.told(CLAUDE_ENDED, None).await;
    assert_eq!(ids(&list), [claude_s()], "Codex was removed");
}

/// Its conversations found out first; signing in ends what they said of it too.
#[tokio::test(start_paused = true)]
async fn signing_in_ends_what_a_conversation_said_of_it() {
    let mut kit = Kit::start(CodexSignIn::Unread);
    let card = failed(
        &chat("s"),
        Provider::Codex,
        Some("Please log out and sign in again."),
        &DeskNoticeSource::default(),
        at(),
    );
    let owner = Owner::ChatEnd("s".to_owned());
    kit.watched
        .window
        .set(&owner, vec![card], |_| DeskNoticeEnd::Over);
    let list = kit.told(CLAUDE_ENDED, Some(CodexSignIn::Unread)).await;
    assert_eq!(list.notices.len(), 2);
    let list = kit.told(CLAUDE_IS_IN, Some(ended())).await;
    assert_eq!(ids(&list), [codex_s()], "one card, whoever tells of it");
    let list = kit.told(CLAUDE_IS_IN, Some(signed_in())).await;
    assert!(list.notices.is_empty());
}

#[tokio::test(start_paused = true)]
async fn what_is_not_said_leaves_the_card_as_it_is() {
    let mut kit = Kit::start(ended());
    kit.shown().await;
    for unsaid in [CodexSignIn::Unread, CodexSignIn::Unknown, ended()] {
        let list = kit.told(CLAUDE_IS_IN, Some(unsaid)).await;
        assert_eq!(ids(&list), [codex_s()]);
    }
}

#[tokio::test(start_paused = true)]
async fn an_account_without_codex_has_no_card_of_it() {
    let mut kit = Kit::start(ended());
    assert_eq!(kit.shown().await.notices.len(), 1);
    assert!(kit.told(CLAUDE_IS_IN, None).await.notices.is_empty());
    let list = kit.told(CLAUDE_IS_IN, Some(ended())).await;
    assert_eq!(ids(&list), [codex_s()], "it was added again");
    kit.follower
        .hear(&Event::InstanceRemoved(Removed { id: instance() }));
    assert!(kit.shown().await.notices.is_empty(), "the account is gone");

    // Gone while nobody told of it.
    let mut kit = Kit::start(ended());
    assert_eq!(kit.shown().await.notices.len(), 1);
    kit.follower.all(&[]);
    assert!(kit.shown().await.notices.is_empty());
}
