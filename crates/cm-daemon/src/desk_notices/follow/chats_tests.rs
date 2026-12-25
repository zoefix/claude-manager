use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use cm_chat_proto::{AttentionReason, ChatNeed, SubSessionRefusal};
use cm_proto::{DeskNoticeBody, DeskNoticeGroup, DeskNotices};
use tokio::sync::broadcast;

use super::super::testing::{Watched, ids, last_left, only};
use super::*;
use crate::desk_notices::samples::{asks, chat, glance, instance};

const SECOND: Duration = Duration::from_secs(1);
const FIVE: Duration = Duration::from_secs(5);

/// The conversations as the tests have them.
#[derive(Default)]
struct Chats {
    glances: Mutex<HashMap<String, Glance>>,
    title: Mutex<String>,
    reads: AtomicUsize,
    /// How long a read takes.
    slow: Mutex<Duration>,
}

fn entry_of(glance: &Glance) -> ChatListEntry {
    ChatListEntry {
        chat: glance.chat.clone(),
        provider: cm_chat_proto::Provider::Claude,
        title: "Fix login".to_owned(),
        project: "app".to_owned(),
        worktree: None,
        updated_at: Timestamp::UNIX_EPOCH,
        state: glance.status.state,
        need: glance.status.need.clone(),
        is_unseen: glance.status.is_unseen,
        is_linux_only: false,
        parent: None,
        is_headless: false,
        previous: Vec::new(),
    }
}

impl Source for Chats {
    fn live(&self) -> Vec<ChatListEntry> {
        self.glances
            .lock()
            .unwrap()
            .values()
            .map(entry_of)
            .collect()
    }

    async fn glance(&self, chat: &ChatRef) -> Option<Glance> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        let found = self.glances.lock().unwrap().get(&chat.session).cloned();
        let slow = *self.slow.lock().unwrap();
        if !slow.is_zero() {
            tokio::time::sleep(slow).await;
        }
        found
    }

    async fn title(&self, _: &ChatListEntry) -> String {
        self.title.lock().unwrap().clone()
    }
}

/// The follower at work, and what it hears.
struct Kit {
    source: Arc<Chats>,
    watched: Watched,
    chats: broadcast::Sender<ChatChange>,
    cards: broadcast::Sender<ChatRef>,
    renamed: broadcast::Sender<Renamed>,
}

impl Kit {
    /// `before`: the conversations live as the daemon starts.
    fn start(before: Vec<Glance>) -> Self {
        let source = Arc::new(Chats::default());
        *source.title.lock().unwrap() = "Fix login".to_owned();
        for glance in before {
            source.put(glance);
        }
        let watched = Watched::new();
        let (chats, cards) = (broadcast::channel(512).0, broadcast::channel(64).0);
        let renamed = broadcast::channel(8).0;
        let heard = Heard {
            chats: chats.subscribe(),
            cards: cards.subscribe(),
            renamed: renamed.subscribe(),
        };
        tokio::spawn(run(
            Arc::clone(&source),
            Arc::clone(&watched.window),
            heard,
            watched.shutdown.clone(),
        ));
        Self {
            source,
            watched,
            chats,
            cards,
            renamed,
        }
    }

    /// The conversation is `glance` now, as the list tells too.
    fn is(&self, glance: Glance) {
        let entry = entry_of(&glance);
        self.source.put(glance);
        self.chats
            .send(ChatChange::Listed(Box::new(entry)))
            .unwrap();
    }

    async fn after(&self, time: Duration) -> DeskNotices {
        self.watched.after(time).await
    }

    async fn now(&self) -> DeskNotices {
        self.watched.now().await
    }
}

impl Chats {
    fn put(&self, glance: Glance) {
        self.glances
            .lock()
            .unwrap()
            .insert(glance.chat.session.clone(), glance);
    }
}

fn replying(session: &str) -> Glance {
    glance(session, ConversationState::Replying)
}

fn asking(session: &str, cards: &[&str]) -> Glance {
    let mut glance = glance(session, ConversationState::NeedsAnswer);
    glance.status.need = Some(ChatNeed::Questions { count: 1 });
    glance.cards = cards
        .iter()
        .map(|card| asks(card, "Which database?", &["Postgres"]))
        .collect();
    glance
}

/// `card` was answered, and Claude goes on.
fn answered(session: &str, card: &str) -> Glance {
    let mut glance = replying(session);
    glance.answered.insert(card.to_owned(), None);
    glance
}

fn ended(session: &str, is_unseen: bool) -> Glance {
    let mut glance = glance(session, ConversationState::Idle);
    glance.status.is_unseen = is_unseen;
    glance.last_lines = Some("All tests pass.".to_owned());
    glance
}

fn failed_with(session: &str, said: &str) -> Glance {
    let mut glance = glance(session, ConversationState::Failed);
    glance.failure = Some(said.to_owned());
    glance
}

#[tokio::test(start_paused = true)]
async fn a_question_that_still_waits_after_five_seconds_gets_a_card() {
    let mut kit = Kit::start(vec![replying("s")]);
    kit.is(asking("s", &["c1"]));
    assert!(kit.after(FIVE - SECOND).await.notices.is_empty());
    let list = kit.after(SECOND * 2).await;
    let notice = only(&list);
    assert_eq!(notice.id, "card:s:c1");
    assert_eq!(notice.source.chat.as_deref(), Some("Fix login"));
    assert_eq!(kit.watched.told(), [list], "whoever listens has the same");

    // Answered in the app, on a phone or on the card: they are all the same here.
    kit.is(answered("s", "c1"));
    let list = kit.now().await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Answered));
}

#[tokio::test(start_paused = true)]
async fn answered_within_five_seconds_it_never_shows() {
    let mut kit = Kit::start(vec![replying("s")]);
    kit.is(asking("s", &["c1"]));
    kit.after(SECOND * 3).await;
    kit.is(answered("s", "c1"));
    kit.after(FIVE * 4).await;
    assert_eq!(kit.watched.told(), []);
}

/// A yes to a sub-session is answered once that started or was refused: whoever said it hears
/// which.
#[tokio::test(start_paused = true)]
async fn a_sub_session_that_did_not_start_goes_with_the_reason() {
    let kit = Kit::start(vec![asking("s", &["c1", "c2"])]);
    kit.after(FIVE + SECOND).await;
    let mut both = replying("s");
    both.answered = HashMap::from([
        ("c1".to_owned(), Some(SubSessionRefusal::Limit)),
        ("c2".to_owned(), None),
    ]);
    kit.is(both);
    let list = kit.now().await;
    assert!(list.notices.is_empty());
    let left: Vec<_> = list
        .left
        .iter()
        .map(|left| (left.id.as_str(), left.why, left.refusal))
        .collect();
    let why = DeskNoticeEnd::Answered;
    assert_eq!(
        left,
        [
            ("card:s:c1", why, Some(SubSessionRefusal::Limit)),
            ("card:s:c2", why, None),
        ]
    );
}

/// The list tells of one card's answer only when the conversation's state changes with it.
#[tokio::test(start_paused = true)]
async fn one_card_of_two_goes_as_soon_as_it_is_answered() {
    let kit = Kit::start(vec![asking("s", &["c1", "c2"])]);
    assert_eq!(
        ids(&kit.after(FIVE + SECOND).await),
        ["card:s:c1", "card:s:c2"]
    );
    let mut left = asking("s", &["c2"]);
    left.answered.insert("c1".to_owned(), None);
    kit.source.put(left);
    kit.cards.send(chat("s")).unwrap();
    let list = kit.now().await;
    assert_eq!(ids(&list), ["card:s:c2"]);
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Answered));
}

#[tokio::test(start_paused = true)]
async fn what_moved_to_the_terminal_is_told_as_waiting_there() {
    let kit = Kit::start(vec![asking("s", &["c1"])]);
    assert_eq!(ids(&kit.after(FIVE + SECOND).await), ["card:s:c1"]);
    let mut moved = glance("s", ConversationState::Replying);
    moved.status.need = Some(ChatNeed::Terminal {
        reason: AttentionReason::Question,
        is_expired: true,
        prompt: None,
    });
    kit.is(moved);
    let list = kit.now().await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Over));
    let list = kit.after(FIVE).await;
    assert_eq!(only(&list).body, DeskNoticeBody::Terminal { menu: None });
}

#[tokio::test(start_paused = true)]
async fn an_unseen_end_is_told_and_goes_once_it_was_seen() {
    let kit = Kit::start(vec![replying("s")]);
    kit.now().await;
    kit.is(ended("s", true));
    assert!(
        kit.after(SECOND).await.notices.is_empty(),
        "they may see it yet"
    );
    let list = kit.after(SECOND * 2).await;
    let notice = only(&list);
    assert_eq!(notice.group, DeskNoticeGroup::Finished);
    assert_eq!(notice.brief.what, "All tests pass.");
    kit.is(ended("s", false));
    let list = kit.now().await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Seen));
}

/// It ends while it is read as it was before: that read knows nothing of an end.
#[tokio::test(start_paused = true)]
async fn an_end_that_comes_while_it_is_read_is_told_all_the_same() {
    let kit = Kit::start(vec![replying("s")]);
    *kit.source.slow.lock().unwrap() = SECOND;
    kit.now().await;
    kit.is(ended("s", true));
    let list = kit.after(SECOND * 6).await;
    let notice = only(&list);
    assert_eq!(notice.group, DeskNoticeGroup::Finished);
    assert_eq!(notice.brief.what, "All tests pass.");
}

#[tokio::test(start_paused = true)]
async fn an_end_that_is_seen_at_once_is_not_told() {
    let mut kit = Kit::start(vec![replying("s")]);
    kit.now().await;
    kit.is(ended("s", true));
    kit.after(SECOND).await;
    kit.is(ended("s", false));
    kit.after(FIVE).await;
    // Nor one that was there when the daemon started.
    let mut later = Kit::start(vec![ended("t", true)]);
    later.is(ended("t", true));
    later.after(FIVE).await;
    assert_eq!((kit.watched.told(), later.watched.told()), (vec![], vec![]));
}

#[tokio::test(start_paused = true)]
async fn an_end_goes_when_the_conversation_goes_on() {
    let kit = Kit::start(vec![replying("s")]);
    kit.now().await;
    kit.is(ended("s", true));
    assert_eq!(kit.after(SECOND * 3).await.notices.len(), 1);
    kit.is(replying("s"));
    let list = kit.now().await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Over));
}

#[tokio::test(start_paused = true)]
async fn a_failure_stays_until_it_goes_on_even_when_nothing_runs_any_more() {
    let kit = Kit::start(vec![replying("s"), replying("t")]);
    kit.now().await;
    kit.is(failed_with("s", "API Error: 500"));
    let list = kit.after(SECOND * 3).await;
    let notice = only(&list);
    assert_eq!(notice.group, DeskNoticeGroup::Failed);
    assert_eq!(notice.brief.what, "ran into a problem: API Error: 500");
    kit.source.glances.lock().unwrap().remove("s");
    kit.chats.send(ChatChange::Gone(chat("s"))).unwrap();
    assert_eq!(
        kit.after(FIVE).await.notices.len(),
        1,
        "that is why it failed"
    );
    kit.is(replying("s"));
    assert!(kit.now().await.notices.is_empty());

    kit.is(failed_with("t", "API Error: 500"));
    assert_eq!(kit.after(SECOND * 3).await.notices.len(), 1);
    kit.is(replying("t"));
    let list = kit.now().await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Over));
}

/// Something else changes while it is read, and it is gone before the next read.
#[tokio::test(start_paused = true)]
async fn a_failure_is_told_from_the_first_read_that_knows_of_it() {
    let kit = Kit::start(vec![replying("s")]);
    kit.now().await;
    *kit.source.slow.lock().unwrap() = SECOND;
    kit.is(failed_with("s", "API Error: 500"));
    kit.now().await;
    kit.cards.send(chat("s")).unwrap();
    kit.after(SECOND).await;
    kit.chats.send(ChatChange::Gone(chat("s"))).unwrap();
    let list = kit.after(SECOND * 3).await;
    assert_eq!(only(&list).group, DeskNoticeGroup::Failed);
}

#[tokio::test(start_paused = true)]
async fn many_that_lost_their_sign_in_are_one_card() {
    let kit = Kit::start(vec![replying("s"), replying("t")]);
    kit.now().await;
    for session in ["s", "t"] {
        kit.is(failed_with(session, "Please run /login"));
    }
    let list = kit.after(SECOND * 3).await;
    let notice = only(&list);
    assert_eq!(notice.id, format!("sign_in:{}", instance()));
    kit.is(replying("s"));
    assert_eq!(kit.now().await.notices.len(), 1, "the other still stands");
    kit.is(replying("t"));
    assert!(kit.now().await.notices.is_empty());
}

/// The list says whom a conversation is with.
#[tokio::test(start_paused = true)]
async fn one_with_codex_that_lost_its_sign_in_asks_for_codex_s() {
    let kit = Kit::start(vec![replying("s"), replying("t")]);
    kit.now().await;
    for (session, said) in [("s", "Please sign in again."), ("t", "Please run /login")] {
        let glance = failed_with(session, said);
        let entry = ChatListEntry {
            provider: cm_chat_proto::Provider::Codex,
            ..entry_of(&glance)
        };
        kit.source.put(glance);
        kit.chats.send(ChatChange::Listed(Box::new(entry))).unwrap();
    }
    let list = kit.after(SECOND * 3).await;
    let mut shown: Vec<_> = list.notices.iter().map(|notice| &notice.body).collect();
    shown.sort_by_key(|body| matches!(body, DeskNoticeBody::ChatFailed { .. }));
    assert_eq!(
        shown,
        [
            &DeskNoticeBody::SignInNeeded {
                provider: cm_model::Provider::Codex,
                chat: Some(chat("s")),
            },
            &DeskNoticeBody::ChatFailed {
                text: Some("Please run /login".to_owned()),
            },
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_conversation_that_ends_takes_its_questions_along() {
    let kit = Kit::start(vec![asking("s", &["c1"])]);
    assert_eq!(kit.after(FIVE + SECOND).await.notices.len(), 1);
    kit.source.glances.lock().unwrap().remove("s");
    kit.chats.send(ChatChange::Gone(chat("s"))).unwrap();
    let list = kit.now().await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Over));
}

/// A read that comes back after the conversation ended says nothing any more.
#[tokio::test(start_paused = true)]
async fn a_late_read_brings_nothing_back() {
    let mut kit = Kit::start(vec![replying("s")]);
    kit.now().await;
    *kit.source.slow.lock().unwrap() = SECOND * 3;
    kit.is(asking("s", &["c1"]));
    kit.after(SECOND).await;
    kit.source.glances.lock().unwrap().remove("s");
    kit.chats.send(ChatChange::Gone(chat("s"))).unwrap();
    kit.after(FIVE * 4).await;
    assert_eq!(kit.watched.told(), []);
}

#[tokio::test(start_paused = true)]
async fn many_changes_while_it_is_read_cause_one_more_read() {
    let kit = Kit::start(Vec::new());
    kit.now().await;
    *kit.source.slow.lock().unwrap() = SECOND;
    kit.is(asking("s", &["c1"]));
    for _ in 0..20 {
        kit.cards.send(chat("s")).unwrap();
    }
    kit.is(asking("s", &["c1", "c2"]));
    let list = kit.after(FIVE * 2).await;
    assert_eq!(ids(&list), ["card:s:c1", "card:s:c2"]);
    assert_eq!(kit.source.reads.load(Ordering::SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn many_at_once_all_get_their_card() {
    let mut kit = Kit::start(Vec::new());
    kit.now().await;
    for number in 0..100 {
        kit.is(asking(&format!("s{number:03}"), &["c1"]));
    }
    let list = kit.after(FIVE + SECOND).await;
    assert_eq!((list.notices.len(), list.more), (60, 40));
    assert_eq!(kit.source.reads.load(Ordering::SeqCst), 100);
    let told = kit.watched.told();
    assert!(told.len() <= 2, "not a list for each: {}", told.len());
}

/// More came than there is room for: everything is looked at again.
#[tokio::test(start_paused = true)]
async fn what_was_missed_is_looked_at_again() {
    let kit = Kit::start(vec![asking("s", &["c1"])]);
    assert_eq!(kit.after(FIVE + SECOND).await.notices.len(), 1);
    kit.source.put(answered("s", "c1"));
    kit.source.put(asking("t", &["c9"]));
    for _ in 0..600 {
        let other = entry_of(&replying("u"));
        kit.chats.send(ChatChange::Listed(Box::new(other))).unwrap();
    }
    let list = kit.now().await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Answered));
    assert_eq!(ids(&kit.after(FIVE + SECOND).await), ["card:t:c9"]);
}

#[tokio::test(start_paused = true)]
async fn a_card_follows_its_conversation_s_title() {
    let kit = Kit::start(vec![asking("s", &["c1"])]);
    kit.after(FIVE + SECOND).await;
    *kit.source.title.lock().unwrap() = "Sign-in page".to_owned();
    let renamed = Renamed {
        account: chat("s").instance,
        sessions: Arc::new(HashSet::from(["s".to_owned(), "other".to_owned()])),
    };
    assert!(kit.renamed.send(renamed).is_ok());
    let list = kit.now().await;
    assert_eq!(only(&list).source.chat.as_deref(), Some("Sign-in page"));
}
