//! The app's own notice window on a whole daemon (docs/daemon-chat/remote.md〈桌面的通知小窗〉),
//! no phone paired and, without an account server, nobody to sign in: what a conversation waits
//! for comes up on every connection of the app and goes once it is answered, and the end of a
//! turn is told until someone saw it.

use std::time::Duration;

use cm_client::{Client, ConnectOptions, EventStream};
use cm_proto::chat::{ChatRef, ConversationState, Timestamp};
use cm_proto::{
    ClientHello, ClientKind, DeskNotice, DeskNoticeAnswer, DeskNoticeBody, DeskNoticeEnd,
    DeskNoticeGroup, DeskNoticePlace, DeskNotices, Event, Frame, FrameCodec, Hello,
    PROTOCOL_VERSION, Request, Response, method,
};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::UnixStream;
use tokio_util::codec::Framed;

use crate::engines_served::both;
use crate::served::{Served, eventually};
use crate::support::{SESSION, WAIT, event};

/// One conversation that Claude is replying in, and the app listening.
struct Kit {
    served: Served,
    host: String,
    chat: ChatRef,
    events: EventStream,
}

impl Kit {
    async fn start() -> Self {
        let resume = json!({"resume": {"session": SESSION, "isFork": false}});
        Self::on(Served::start().await, resume).await
    }

    /// On the account's second sign-in, whose limits are its own.
    async fn on_the_second_sign_in() -> Self {
        let served = Served::start().await;
        served.signed_in(both(true)).await;
        let resume = json!({"resume": {"session": SESSION, "isFork": false}, "engine": "desktop"});
        Self::on(served, resume).await
    }

    async fn on(served: Served, start: Value) -> Self {
        let (host, started) = served.start_chat(start).await;
        served.hello(&host, 1, SESSION).await;
        let events = served.app.subscribe(None).await.unwrap();
        let begun = event(json!({"kind": "turn_start", "turn": "t1", "session": SESSION}));
        served.run.say(&host, &[begun]);
        Self {
            served,
            host,
            chat: started.chat,
            events,
        }
    }

    fn asks_to_run(&self, id: &str, command: &str) {
        let asked = json!({"type": "permission", "id": id, "kind": "permission", "tool": "Bash",
            "input": {"command": command}, "canRemember": false});
        self.served.run.say(&self.host, &[asked]);
    }

    /// Two messages wait for the turn, which a used-up limit ends.
    async fn keeps_two_for_a_limit(&self) {
        eventually(|| async {
            let list = self
                .served
                .app
                .call::<method::ChatList>(Default::default())
                .await;
            list.unwrap().live[0].state == ConversationState::Replying
        })
        .await;
        for key in ["k1", "k2"] {
            let send = json!({"kind": "send", "text": "then the tests"});
            self.served
                .command(&self.chat, key, send, None)
                .await
                .unwrap();
        }
        let words = "You've hit your 5-hour limit \u{b7} resets 11am (Asia/Taipei)";
        let ended = json!({"kind": "turn_end", "turn": "t1", "reason": "error", "detail": words});
        self.served.run.say(&self.host, &[used_up(), event(ended)]);
    }

    /// The next list that `wanted` takes, as the event tells it.
    async fn told(&mut self, wanted: impl Fn(&DeskNotices) -> bool) -> DeskNotices {
        tokio::time::timeout(WAIT, async {
            loop {
                let event = self.events.next_event().await.expect("the daemon runs");
                if let Event::DeskNoticesChanged(list) = event
                    && wanted(&list)
                {
                    return *list;
                }
            }
        })
        .await
        .expect("such a list in time")
    }

    async fn other_window(&self) -> Client {
        let socket = self.served.run.daemon.paths.socket();
        let options = ConnectOptions::existing(ClientKind::Gui, socket);
        Client::connect(&options).await.unwrap()
    }
}

/// Claude Code says that the 5-hour window is used up, for 5 more seconds.
fn used_up() -> Value {
    let resets_at = Timestamp::now() + Duration::from_secs(5);
    let limits = json!([{"kind": "five_hour", "percentUsed": 100, "resetsAt": resets_at}]);
    event(json!({"kind": "usage", "rateLimits": limits}))
}

fn is_over(notice: &DeskNotice) -> bool {
    matches!(notice.body, DeskNoticeBody::QuotaRestored { .. })
}

fn over(waiting: Option<u32>, is_desktop: bool) -> DeskNoticeBody {
    DeskNoticeBody::QuotaRestored {
        provider: None,
        window: "five_hour".to_owned(),
        waiting,
        is_desktop,
    }
}

async fn list(client: &Client) -> DeskNotices {
    client.call::<method::DeskNoticeList>(()).await.unwrap()
}

fn only(list: &DeskNotices) -> &DeskNotice {
    assert_eq!(list.notices.len(), 1, "{list:?}");
    &list.notices[0]
}

fn sight(chats: &[&ChatRef]) -> Value {
    json!({"window": "main", "chats": chats})
}

/// A window with `chat` in front, on a connection that ends once this is dropped: what a
/// [`Client`] reads with keeps its own until the daemon closes it.
async fn window_on(served: &Served, chat: &ChatRef) -> Framed<UnixStream, FrameCodec> {
    let socket = served.run.daemon.paths.socket();
    let stream = UnixStream::connect(socket).await.unwrap();
    let mut window = Framed::new(stream, FrameCodec::new());
    let hello = ClientHello::Hello(Hello {
        protocol: PROTOCOL_VERSION,
        client: ClientKind::Gui,
        version: env!("CARGO_PKG_VERSION").to_owned(),
    });
    let looks = Request {
        id: 1,
        method: "deskNotice.setSight".to_owned(),
        params: sight(&[chat]),
    };
    window.send(Frame::control(&hello).unwrap()).await.unwrap();
    window.next().await.unwrap().unwrap();
    window.send(Frame::control(&looks).unwrap()).await.unwrap();
    let answer = window.next().await.unwrap().unwrap();
    let answer = answer.decode_control::<Response>().unwrap().unwrap();
    answer.into_result().unwrap();
    window
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_that_waits_comes_up_and_goes_once_it_is_answered() {
    let mut kit = Kit::start().await;
    kit.asks_to_run("p1", "rm -rf build");
    let told = kit.told(|list| !list.notices.is_empty()).await;
    let notice = only(&told);
    assert_eq!(notice.group, DeskNoticeGroup::NeedsYou);
    assert!(
        matches!(&notice.body, DeskNoticeBody::Approval { tool, text, is_cut: false, .. }
            if tool.as_deref() == Some("Bash") && text.contains("rm -rf build")),
        "{:?}",
        notice.body
    );
    let account = notice.source.account.as_ref().unwrap();
    assert_eq!(account.name, "Work");
    let Some(DeskNoticeAnswer::ChatCard { chat, card }) = &notice.answer else {
        panic!("{:?}", notice.answer);
    };
    assert_eq!(*chat, kit.chat);

    // A window that connects now shows the same.
    let other = kit.other_window().await;
    assert_eq!(list(&other).await, told);

    let deny = json!({"kind": "answer", "card": card,
        "answer": {"kind": "permission", "decision": "deny"}});
    kit.served
        .command(&kit.chat, "k1", deny, None)
        .await
        .unwrap();
    let told = kit.told(|list| list.notices.is_empty()).await;
    assert_eq!(told.left.len(), 1);
    assert_eq!(told.left[0].why, DeskNoticeEnd::Answered);
    assert_eq!(list(&other).await, told);
    kit.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_window_in_front_shows_gets_no_card_until_it_is_gone() {
    let mut kit = Kit::start().await;
    let window = window_on(&kit.served, &kit.chat).await;
    kit.asks_to_run("p1", "make");
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert!(list(&kit.served.app).await.notices.is_empty());
    drop(window);
    let told = kit.told(|list| !list.notices.is_empty()).await;
    assert_eq!(only(&told).group, DeskNoticeGroup::NeedsYou);
    kit.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_limit_that_is_over_says_what_was_kept_for_it_and_leads_there() {
    let mut kit = Kit::start().await;
    // Every second tells the traffic of the account, the one after the reset too.
    kit.keeps_two_for_a_limit().await;
    kit.told(|list| list.notices.iter().any(is_over)).await;
    // The account's readings tell, and nothing else beside them.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let mut notices = list(&kit.served.app).await.notices;
    notices.retain(is_over);
    let [notice] = &notices[..] else {
        panic!("{notices:?}");
    };
    assert_eq!(notice.body, over(Some(2), false));
    assert_eq!(notice.group, DeskNoticeGroup::Computer);
    let chat = kit.chat.clone();
    assert_eq!(notice.opens, DeskNoticePlace::Chat { chat });
    kit.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_limit_of_the_second_sign_in_is_told_by_the_conversation_that_kept_for_it() {
    let mut kit = Kit::on_the_second_sign_in().await;
    kit.keeps_two_for_a_limit().await;
    // The account's own sign-in used up a window of the same name, with nothing kept for it.
    let (own, started) = kit.served.start_chat(json!({"engine": "cli"})).await;
    kit.served.hello(&own, 2, &started.chat.session).await;
    kit.served.run.say(&own, &[used_up()]);
    let told = kit
        .told(|list| list.notices.iter().filter(|notice| is_over(notice)).count() == 2)
        .await;
    let (chats, accounts): (Vec<_>, Vec<_>) = told
        .notices
        .into_iter()
        .filter(is_over)
        .partition(|notice| matches!(notice.opens, DeskNoticePlace::Chat { .. }));
    assert_eq!(chats[0].body, over(Some(2), true));
    assert!(chats[0].source.chat.is_some(), "it says which conversation");
    let chat = kit.chat.clone();
    assert_eq!(chats[0].opens, DeskNoticePlace::Chat { chat });
    assert_eq!(accounts[0].body, over(None, false));
    kit.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_end_is_told_until_it_was_read_on_its_card() {
    let mut kit = Kit::start().await;
    let ended = [
        event(json!({"kind": "text", "turn": "t1", "block": "b1", "text": "Fixed.\nAll done."})),
        event(json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""})),
    ];
    kit.served.run.say(&kit.host, &ended);
    let told = kit.told(|list| !list.notices.is_empty()).await;
    let notice = only(&told);
    assert_eq!(
        notice.body,
        DeskNoticeBody::ChatFinished {
            text: Some("Fixed.\nAll done.".to_owned()),
        }
    );
    assert_eq!(notice.brief.what, "All done.");
    let is_unseen = async |client: &Client| {
        let page = client
            .call::<method::ChatList>(Default::default())
            .await
            .unwrap();
        page.live[0].is_unseen
    };
    assert!(is_unseen(&kit.served.app).await);
    let read = json!({"ids": [notice.id], "isSeen": true});
    kit.served
        .app
        .call::<method::DeskNoticeDismiss>(serde_json::from_value(read).unwrap())
        .await
        .unwrap();
    assert!(
        !is_unseen(&kit.served.app).await,
        "it counts as seen in the app too"
    );
    assert!(list(&kit.served.app).await.notices.is_empty());
    kit.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn while_it_is_quiet_nothing_shows_and_what_waits_comes_after() {
    let mut kit = Kit::start().await;
    let app = std::sync::Arc::clone(&kit.served.app);
    let quiet = async |params: Value| {
        app.call::<method::DeskNoticeSetQuiet>(serde_json::from_value(params).unwrap())
            .await
            .unwrap()
            .notices
            .quiet_until
    };
    assert!(quiet(json!({"until": "hour"})).await.is_some());
    kit.asks_to_run("p1", "make");
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert!(list(&app).await.notices.is_empty());
    assert_eq!(quiet(json!({})).await, None);
    let told = kit.told(|list| !list.notices.is_empty()).await;

    // Its kind switched off, it goes; the rest of the switches stay as they are.
    let off = json!({"notices": {"needsYou": false}});
    let kept = app
        .call::<method::PrefsUpdate>(serde_json::from_value(off).unwrap())
        .await
        .unwrap()
        .notices;
    assert!(kept.is_on && !kept.needs_you);
    let gone = kit.told(|list| list.notices.is_empty()).await;
    assert_eq!(gone.epoch, told.epoch);
    assert!(gone.revision > told.revision);
    assert_eq!(gone.left[0].why, DeskNoticeEnd::PutAway);
    drop(app);
    kit.served.stop().await;
}
