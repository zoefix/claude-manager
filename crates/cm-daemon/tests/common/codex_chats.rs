//! An account's conversations with Codex as a window of the app has them: opened in a tab, spoken
//! in, copied, closed, and read. Codex answers each message with its own words.

use cm_client::{ChatWatchItem, Client, ConnectOptions, watch_chat};
use cm_daemon::testing::CodexPerson;
use cm_model::{InstanceId, Provider};
use cm_proto::chat::{ChatItem, ChatOpened, ChatRef, ChatSnapshot, ChatStarted, ItemBody};
use cm_proto::{
    ApiError, ChatHostQuery, ChatHostRoleState, ChatHostTarget, ChatRecord, ClientKind,
    ConversationDeleted, ConversationLabel, DeleteConversation, DesktopViewer, NewChatHost,
    PinConversation, RenameConversation, ViewerPlace, WatchChat, method,
};
use serde_json::{Value, json};

use super::codex::{Talks, Work};
use super::{TestDaemon, eventually};

/// A tab with a conversation.
pub struct Tab {
    pub host: String,
    /// A new one goes by another name until Codex has named it.
    pub started: ChatStarted,
}

/// What was said in `items`, by either.
pub fn texts(items: &[ChatItem]) -> Vec<&str> {
    let said = items.iter().filter_map(|item| match &item.body {
        ItemBody::User { text, .. } | ItemBody::Assistant { text, .. } => Some(text.as_str()),
        _ => None,
    });
    said.collect()
}

/// What Codex answers to `words`.
pub fn answer_to(words: &str) -> String {
    format!("You said: {words}")
}

/// Each of `words`, and the answer to it.
pub fn answered(words: &[&str]) -> Vec<String> {
    let both = |words: &&str| [(*words).to_owned(), answer_to(words)];
    words.iter().flat_map(both).collect()
}

pub fn chat(id: InstanceId, session: &str) -> ChatRef {
    ChatRef {
        instance: id.to_string().parse().unwrap(),
        session: session.to_owned(),
    }
}

/// `session` of account `id` as a window of the app opens it, live or not.
pub async fn open(
    daemon: &TestDaemon,
    id: InstanceId,
    session: &str,
) -> Result<ChatSnapshot, ApiError> {
    let options = ConnectOptions::existing(ClientKind::Gui, daemon.paths.socket());
    let asked = WatchChat {
        chat: chat(id, session),
        epoch: None,
        after: None,
        viewer: DesktopViewer {
            window: "main".to_owned(),
            place: ViewerPlace::Tab,
        },
    };
    let mut watch = watch_chat(&options, asked).await?;
    match watch.next_item().await {
        Some(ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot))) => Ok(*snapshot),
        Some(ChatWatchItem::Failed(error)) => Err(error),
        other => panic!("not a snapshot: {other:?}"),
    }
}

/// `chat.start` of account `id` in `folder`, in a new tab of `window` and with `extra` fields; a
/// start that is refused leaves the tab.
pub async fn start_in_tab(
    window: &Client,
    id: InstanceId,
    folder: &str,
    extra: Value,
) -> Result<Tab, ApiError> {
    let new = NewChatHost {
        instance: id.to_string(),
        cwd: folder.to_owned(),
        record: ChatRecord(json!({ "v": 1, "tab": "t1" })),
        provider: Some(Provider::Codex),
    };
    let host = window.call::<method::ChatHostCreate>(new).await?.id;
    let mut start = json!({
        "instance": id, "folder": folder, "key": format!("start-{host}"), "host": host,
        "provider": "codex",
    });
    if let (Some(start), Value::Object(extra)) = (start.as_object_mut(), extra) {
        start.extend(extra);
    }
    let start = serde_json::from_value(start).unwrap();
    let started = window.call::<method::ChatStart>(start).await?;
    Ok(Tab { host, started })
}

pub async fn rename(work: &Work, session: &str, title: &str) -> Vec<ConversationLabel> {
    let renamed = RenameConversation {
        instance: work.id.to_string(),
        session: session.to_owned(),
        title: Some(title.to_owned()),
    };
    let labels = work.window.call::<method::ConversationsRename>(renamed);
    labels.await.unwrap().labels
}

pub async fn pin(work: &Work, session: &str) {
    let pinned = PinConversation {
        instance: work.id.to_string(),
        session: session.to_owned(),
        pinned: true,
    };
    let labels = work.window.call::<method::ConversationsPin>(pinned);
    labels.await.unwrap();
}

pub async fn labels(work: &Work) -> Vec<ConversationLabel> {
    let labels = work.ask::<method::ConversationsLabels>();
    labels.await.unwrap().labels
}

pub async fn delete(
    work: &Work,
    session: &str,
    stop: bool,
) -> Result<ConversationDeleted, ApiError> {
    let deleted = DeleteConversation {
        instance: work.id.to_string(),
        session: session.to_owned(),
        stop,
    };
    work.window
        .call::<method::ConversationsDelete>(deleted)
        .await
}

/// Deleted for good.
pub fn gone() -> ConversationDeleted {
    ConversationDeleted {
        removed: 1,
        is_kept_for_forks: false,
    }
}

/// Others were copied from it, which still need it.
pub fn off_the_list() -> ConversationDeleted {
    ConversationDeleted {
        removed: 0,
        is_kept_for_forks: true,
    }
}

impl Talks {
    /// The account runs, and somebody is signed in to its Codex.
    pub async fn ready() -> Self {
        let given = Self::new().await;
        let person = CodexPerson::SignedIn("ada@example.com".to_owned());
        given.work.guest().set_person(person);
        given.start().await;
        given
    }

    pub fn chat(&self, session: &str) -> ChatRef {
        chat(self.work.id, session)
    }

    pub async fn open(&self, session: &str) -> Result<ChatSnapshot, ApiError> {
        open(&self.work.daemon, self.work.id, session).await
    }

    /// The same as [`start_in_tab`], in the account's folder.
    pub async fn try_start(&self, extra: Value) -> Result<Tab, ApiError> {
        start_in_tab(&self.work.window, self.work.id, &self.project, extra).await
    }

    /// Codex answers the message `words`, on which its turn runs or begins.
    pub async fn answer(&self, words: &str) {
        let turn = self.work.guest().turn(words).await;
        turn.says(&answer_to(words));
        turn.ends();
    }

    /// A new conversation in a tab, whose first message is `words`; its id once it is listed.
    pub async fn begin(&self, words: &str) -> (Tab, String) {
        let tab = self.try_start(json!({ "text": words })).await.unwrap();
        self.answer(words).await;
        let session = self.named(&tab).await;
        eventually(|| async { self.listed().await.contains(&session) }).await;
        (tab, session)
    }

    /// The id that Codex gave the new conversation of `tab`, once it did.
    pub async fn named(&self, tab: &Tab) -> String {
        let stand_in = &tab.started.chat.session;
        let named = || async {
            let opened = self.open(stand_in).await.ok()?;
            Some(opened.chat.session).filter(|session| session != stand_in)
        };
        eventually(|| async { named().await.is_some() }).await;
        named().await.unwrap()
    }

    /// `session` taken up in a new tab, whose message there is `words`.
    pub async fn take_up(&self, session: &str, words: &str) -> Tab {
        let resume = json!({ "resume": { "session": session }, "text": words });
        let tab = self.try_start(resume).await.unwrap();
        assert_eq!(tab.started.chat.session, session);
        tab
    }

    /// The same, and Codex answers.
    pub async fn go_on(&self, session: &str, words: &str) -> Tab {
        let tab = self.take_up(session, words).await;
        self.answer(words).await;
        tab
    }

    /// Why Codex did not open the conversation of `tab`, once it said so.
    pub async fn refusal(&self, tab: &Tab) -> ApiError {
        let refusal = || async {
            let every = ChatHostQuery::default();
            let hosts = self.work.window.call::<method::ChatHostList>(every).await;
            let mut hosts = hosts.unwrap().into_iter();
            let host = hosts.find(|host| host.id == tab.host)?;
            match host.bridge?.state {
                ChatHostRoleState::Failed { error } => Some(error),
                _ => None,
            }
        };
        eventually(|| async { refusal().await.is_some() }).await;
        refusal().await.unwrap()
    }

    /// The person closes the tab.
    pub async fn close(&self, tab: Tab) {
        let host = ChatHostTarget { host: tab.host };
        let ended = self.work.window.call::<method::ChatHostEnd>(host).await;
        ended.unwrap();
    }

    /// The message `words` in the open `session`, under `key`.
    pub async fn say(&self, session: &str, key: &str, words: &str) {
        let command = json!({
            "chat": self.chat(session), "key": key, "action": { "kind": "send", "text": words },
        });
        let command = serde_json::from_value(command).unwrap();
        let sent = self.work.window.call::<method::ChatCommandSend>(command);
        sent.await.unwrap();
    }

    /// Waits until `words`, and the answers to them, are all that was said in `session`.
    pub async fn until_said(&self, session: &str, words: &[&str]) {
        let expected = answered(words);
        eventually(|| async {
            let opened = self.open(session).await;
            opened.is_ok_and(|opened| texts(&opened.items) == expected)
        })
        .await;
    }

    /// Where a copy of the open `session` may end: before the person's message `words`.
    async fn place_of(&self, session: &str, words: &str) -> Option<String> {
        let opened = self.open(session).await.ok()?;
        opened.items.iter().find_map(|item| match &item.body {
            ItemBody::User {
                text, reference, ..
            } if text == words => reference.clone(),
            _ => None,
        })
    }

    /// A copy of the open `session` that ends before the person's message `words`: its id, and
    /// what comes back into the box.
    pub async fn copy_before(&self, session: &str, words: &str) -> (Option<String>, String) {
        eventually(|| async { self.place_of(session, words).await.is_some() }).await;
        let at = self.place_of(session, words).await;
        self.copy(session, json!({ "at": at, "mode": "before" }))
            .await
    }

    /// A copy of all of the open `session`, also of what Codex is still at work on.
    pub async fn copy_all(&self, session: &str) -> String {
        let (copy, words) = self.copy(session, json!({ "mode": "all" })).await;
        assert_eq!(words, "", "nothing comes back into the box");
        copy.unwrap()
    }

    async fn copy(&self, session: &str, mut question: Value) -> (Option<String>, String) {
        (question["type"], question["id"]) = (json!("copy_session"), json!(session));
        let asked = json!({ "chat": self.chat(session), "question": question });
        let asked = serde_json::from_value(asked).unwrap();
        let answer = self.work.window.call::<method::ChatAsk>(asked).await;
        let copied = answer.unwrap().replies.remove(0);
        assert_eq!(copied["type"], "session_copied", "{copied}");
        let id = copied["id"].as_str().map(str::to_owned);
        (id, copied["prompt"].as_str().unwrap().to_owned())
    }
}
