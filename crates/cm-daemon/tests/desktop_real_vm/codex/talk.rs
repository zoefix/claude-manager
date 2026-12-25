//! One conversation, as a tab of the app has it: its host, what its window shows, and what the
//! person says, answers and stops there.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_client::{ChatWatch, ChatWatchItem, Client, ConnectOptions, watch_chat};
use cm_model::Provider;
use cm_proto::chat::{
    self, AddChatImage, Card, CardAsk, CardState, ChatCommandResult, ChatEventBody, ChatImage,
    ChatImageQuery, ChatItem, ChatItemsQuery, ChatNeed, ChatOpened, ChatRef, ConversationState,
    ItemBody, KeptCopy, PermissionModeId, ToolCall, TurnEndReason,
};
use cm_proto::{
    AskChat, ChatHost, ChatHostQuery, ChatHostTarget, ChatQuestion, ChatRecord, CopySessionMode,
    DesktopViewer, NewChatHost, ViewerPlace, WatchChat, method,
};
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio_util::task::AbortOnDropHandle;

use super::account::Account;
use crate::report::Report;

/// A window that loses its conversation looks again, as the app's does.
const LOOKS: usize = 40;
const PAUSE: Duration = Duration::from_millis(500);

/// How a tab begins.
pub struct Opening<'a> {
    pub provider: Provider,
    pub folder: &'a Path,
    pub text: &'a str,
    pub mode: &'a str,
    /// The account's own without it.
    pub model: Option<&'a str>,
    /// The session of a conversation to go on with.
    pub resume: Option<&'a str>,
}

impl<'a> Opening<'a> {
    /// A new conversation with Codex that asks before it does anything.
    pub fn new(folder: &'a Path, text: &'a str) -> Self {
        Self {
            provider: Provider::Codex,
            folder,
            text,
            mode: "default",
            model: None,
            resume: None,
        }
    }

    pub fn going_on(folder: &'a Path, session: &'a str) -> Self {
        Self {
            resume: Some(session),
            ..Self::new(folder, "")
        }
    }
}

/// What the window knows of the conversation.
#[derive(Debug, Clone, Default)]
pub struct Seen {
    pub chat: Option<ChatRef>,
    pub provider: chat::Provider,
    pub state: Option<ConversationState>,
    /// What it waits on the person for.
    pub need: Option<ChatNeed>,
    pub mode: Option<PermissionModeId>,
    /// In their order.
    pub items: Vec<ChatItem>,
    /// When each piece of an answer came, by the answer's item.
    pub pieces: BTreeMap<String, Vec<Instant>>,
    /// Older items than these are there, and are asked for by this.
    pub earlier: Option<String>,
    /// They come from what this computer kept of it.
    pub kept: Option<KeptCopy>,
    /// How often the window lost it, and why the last time.
    pub losses: Vec<String>,
    pub end: Option<String>,
}

pub struct Talk {
    pub host: String,
    pub name: String,
    pub report: Arc<Report>,
    window: Arc<Client>,
    viewer: String,
    seen: watch::Receiver<Seen>,
    _watcher: AbortOnDropHandle<()>,
}

impl Talk {
    /// `Err` holds what the app would tell the person.
    pub async fn open(account: &Account, name: &str, opening: Opening<'_>) -> Result<Self, String> {
        let cwd = opening.folder.to_str().unwrap().to_owned();
        let new = NewChatHost {
            instance: account.id.to_string(),
            cwd: cwd.clone(),
            record: ChatRecord(json!({ "v": 1, "tab": name })),
            provider: Some(opening.provider),
        };
        let host = account.window.call::<method::ChatHostCreate>(new).await;
        let host = host.map_err(|error| format!("chatHost.create: {} {error}", error.code))?;
        let mut start = json!({
            "instance": account.id, "key": key(), "text": opening.text, "folder": cwd,
            "host": host.id, "provider": opening.provider, "mode": opening.mode,
            "size": { "cols": 120, "rows": 40 },
        });
        if let Some(session) = opening.resume {
            start["resume"] = json!({ "session": session, "isFork": false });
        }
        if let Some(model) = opening.model {
            start["model"] = json!(model);
        }
        let start = serde_json::from_value(start).unwrap();
        let started = account.window.call::<method::ChatStart>(start).await;
        let started = started.map_err(|error| format!("chat.start: {} {error}", error.code))?;
        Self::on(account, name, host.id, started.chat).await
    }

    /// Another window on the conversation `session`, which runs in a tab already.
    pub async fn beside(account: &Account, name: &str, session: &str) -> Result<Self, String> {
        let query = ChatHostQuery::default();
        let hosts = account.window.call::<method::ChatHostList>(query).await;
        let hosts = hosts.map_err(|error| format!("chatHost.list: {} {error}", error.code))?;
        let mut hosts = hosts
            .into_iter()
            .filter_map(|host| Some((host.id, host.chat?)));
        let (host, chat) = hosts
            .find(|(_, chat)| chat.session == session)
            .ok_or("it has no tab")?;
        Self::on(account, name, host, chat).await
    }

    async fn on(
        account: &Account,
        name: &str,
        host: String,
        chat: ChatRef,
    ) -> Result<Self, String> {
        let watched = watch_chat(&account.options, watching(&chat)).await;
        let watched = watched.map_err(|error| format!("chat.watch: {} {error}", error.code))?;
        let viewer = watched.viewer().to_owned();
        let (sender, seen) = watch::channel(Seen {
            chat: Some(chat),
            ..Seen::default()
        });
        let watcher = Watcher {
            options: account.options.clone(),
            report: Arc::clone(&account.report),
            name: name.to_owned(),
            seen: sender,
            told: BTreeMap::new(),
        };
        Ok(Self {
            host,
            name: name.to_owned(),
            report: Arc::clone(&account.report),
            window: Arc::clone(&account.window),
            viewer,
            seen,
            _watcher: AbortOnDropHandle::new(tokio::spawn(watcher.follow(watched))),
        })
    }

    pub fn seen(&self) -> Seen {
        self.seen.borrow().clone()
    }

    /// The conversation's id, by which it is gone on with later.
    pub fn session(&self) -> String {
        let chat = self.seen.borrow().chat.clone();
        chat.map_or_else(String::new, |chat| chat.session)
    }

    pub async fn say(&self, text: &str) -> Result<ChatCommandResult, String> {
        self.say_with(text, &[]).await
    }

    /// `pictures`: their ids, from [`Self::add_picture`].
    pub async fn say_with(
        &self,
        text: &str,
        pictures: &[String],
    ) -> Result<ChatCommandResult, String> {
        self.command(json!({ "kind": "send", "text": text, "images": pictures, "when": "queue" }))
            .await
    }

    pub async fn add_picture(&self, bytes: &[u8]) -> Result<String, String> {
        let chat = self.seen().chat.ok_or("no conversation")?;
        let picture = AddChatImage {
            instance: chat.instance,
            data: STANDARD.encode(bytes),
            upload: None,
            offset: None,
            total: None,
        };
        let added = self.window.call::<method::ChatAddImage>(picture).await;
        added
            .map(|added| added.id)
            .map_err(|error| format!("chat.addImage: {} {error}", error.code))
    }

    /// The first picture of the sentence `said`, as the window reads it to show it.
    pub async fn picture_of(&self, said: &str) -> Result<Vec<u8>, String> {
        let seen = self.seen();
        let picture = seen
            .pictures(said)
            .first()
            .map(|picture| picture.id.clone());
        let image = picture.ok_or_else(|| format!("`{said}` shows no picture"))?;
        let chat = seen.chat.ok_or("no conversation")?;
        let mut bytes = Vec::new();
        let mut next = Some(0);
        while let Some(offset) = next {
            let query = ChatImageQuery {
                chat: chat.clone(),
                image: image.clone(),
                offset,
            };
            let chunk = self.window.call::<method::ChatImageGet>(query).await;
            let chunk = chunk.map_err(|error| format!("chat.image: {} {error}", error.code))?;
            let piece = STANDARD.decode(chunk.data);
            bytes.extend(piece.map_err(|error| error.to_string())?);
            next = chunk.next;
        }
        Ok(bytes)
    }

    /// Has the conversation copied, up to the sentence `before` or whole, as going back and
    /// branching off do: the copy's id, and that sentence.
    pub async fn copy(&self, before: Option<&str>) -> Result<(String, String), String> {
        let seen = self.seen();
        let place = |said| {
            let place = seen.place_of(said).map(str::to_owned);
            place.ok_or_else(|| format!("`{said}` has no place to go back to"))
        };
        let at = before.map(place).transpose()?;
        let chat = seen.chat.clone().ok_or("no conversation")?;
        let question = ChatQuestion::CopySession {
            id: chat.session.clone(),
            mode: match at {
                Some(_) => CopySessionMode::Before,
                None => CopySessionMode::All,
            },
            at,
        };
        let asked = AskChat { chat, question };
        let answer = self.window.call::<method::ChatAsk>(asked).await;
        let answer = answer.map_err(|error| format!("chat.ask: {} {error}", error.code))?;
        let copied = answer.replies.iter().find_map(|reply| {
            let id = reply["id"].as_str()?;
            Some((id.to_owned(), reply["prompt"].as_str()?.to_owned()))
        });
        copied.ok_or_else(|| format!("no copy: {:?}", answer.replies))
    }

    pub async fn stop_turn(&self) -> Result<(), String> {
        self.command(json!({ "kind": "stop" })).await.map(|_| ())
    }

    pub async fn answer(&self, card: &str, allows: bool) -> Result<(), String> {
        let decision = if allows { "allow" } else { "deny" };
        self.answer_with(card, json!({ "kind": "permission", "decision": decision }))
            .await
    }

    /// Picks an option of the only question on the card.
    pub async fn pick(&self, card: &str, label: &str) -> Result<(), String> {
        let answers = json!([{ "labels": [label] }]);
        self.answer_with(card, json!({ "kind": "question", "answers": answers }))
            .await
    }

    /// Answers the only question on the card in the person's own words.
    pub async fn tell(&self, card: &str, words: &str) -> Result<(), String> {
        let answers = json!([{ "labels": [], "other": words }]);
        self.answer_with(card, json!({ "kind": "question", "answers": answers }))
            .await
    }

    /// Has the plan on the card carried out in the mode `then`.
    pub async fn approve(&self, card: &str, then: PermissionModeId) -> Result<(), String> {
        let decision = json!({ "kind": "approve", "then": then });
        self.answer_with(card, json!({ "kind": "plan", "decision": decision }))
            .await
    }

    async fn answer_with(&self, card: &str, answer: Value) -> Result<(), String> {
        let command = json!({ "kind": "answer", "card": card, "answer": answer });
        self.command(command).await.map(|_| ())
    }

    async fn command(&self, action: Value) -> Result<ChatCommandResult, String> {
        let kind = action["kind"].clone();
        let chat = self.seen.borrow().chat.clone();
        let command =
            json!({ "chat": chat, "key": key(), "action": action, "viewer": self.viewer });
        let command = serde_json::from_value(command).unwrap();
        let sent = self.window.call::<method::ChatCommandSend>(command).await;
        sent.map_err(|error| format!("chat.command {kind}: {} {error}", error.code))
    }

    /// Waits until what the window shows is as `is_so` says; how long that took.
    pub async fn until(
        &self,
        what: &str,
        limit: Duration,
        is_so: impl Fn(&Seen) -> bool,
    ) -> Result<Duration, String> {
        let began = Instant::now();
        let mut seen = self.seen.clone();
        let found = tokio::time::timeout(limit, seen.wait_for(is_so))
            .await
            .map(|seen| seen.is_ok());
        match found {
            Ok(true) => Ok(began.elapsed()),
            Ok(false) => Err(format!("{}: {what}: the window lost it", self.name)),
            Err(_) => Err(format!(
                "{}: {what}: not within {} s; {}",
                self.name,
                limit.as_secs(),
                self.seen.borrow().words()
            )),
        }
    }

    /// Waits until the turn of the sentence `said` is over.
    pub async fn until_answered(&self, said: &str, limit: Duration) -> Result<Duration, String> {
        let what = format!("the turn of `{said}` is over");
        let is_over = |seen: &Seen| seen.turn(said).is_some_and(|turn| turn.end.is_some());
        self.until(&what, limit, is_over).await
    }

    /// Waits until the person is asked something in the turn of `said`: the card's id, and what it
    /// is about.
    pub async fn until_asked(
        &self,
        said: &str,
        limit: Duration,
    ) -> Result<(String, String), String> {
        let what = format!("`{said}` asks");
        let is_asked = |seen: &Seen| seen.turn(said).is_some_and(|turn| turn.asks().is_some());
        self.until(&what, limit, is_asked).await?;
        let seen = self.seen();
        let turn = seen.turn(said);
        let card = turn.as_ref().and_then(Turn::asks);
        card.map(|(id, card)| (id.to_owned(), card_words(card)))
            .ok_or_else(|| format!("{what}: the card went at once"))
    }

    pub async fn host_now(&self) -> Result<Option<ChatHost>, String> {
        let query = ChatHostQuery::default();
        let hosts = self.window.call::<method::ChatHostList>(query).await;
        let hosts = hosts.map_err(|error| format!("chatHost.list: {} {error}", error.code))?;
        Ok(hosts.into_iter().find(|host| host.id == self.host))
    }

    /// Closes the tab.
    pub async fn close(self) -> Result<(), String> {
        let target = ChatHostTarget { host: self.host };
        let ended = self.window.call::<method::ChatHostEnd>(target).await;
        ended.map_err(|error| format!("chatHost.end: {} {error}", error.code))
    }
}

/// The conversation as a window shows it that no tab has open.
pub async fn look(account: &Account, session: &str) -> Result<Seen, String> {
    let chat = ChatRef {
        instance: account.id.to_string().parse().unwrap(),
        session: session.to_owned(),
    };
    let watch = watch_chat(&account.options, watching(&chat)).await;
    let mut watch = watch.map_err(|error| format!("chat.watch: {} {error}", error.code))?;
    let mut seen = Seen::default();
    while seen.state.is_none() {
        match watch.next_item().await {
            Some(ChatWatchItem::Failed(error)) => {
                return Err(format!("chat.watch: {} {error}", error.code));
            }
            Some(item) => seen.take(item),
            None => return Err("chat.watch: it ended without a word".to_owned()),
        }
    }
    Ok(seen)
}

/// What one sentence came to.
pub struct Turn<'a> {
    pub items: Vec<&'a ChatItem>,
    pub end: Option<TurnEndReason>,
}

impl<'a> Turn<'a> {
    pub fn answer(&self) -> String {
        let said = self.items.iter().filter_map(|item| match &item.body {
            ItemBody::Assistant { text, .. } => Some(text.as_str()),
            _ => None,
        });
        said.collect::<Vec<_>>().join("\n")
    }

    pub fn tools(&self) -> Vec<&'a ToolCall> {
        let tools = self.items.iter().filter_map(|item| match &item.body {
            ItemBody::Tool(call) => Some(&**call),
            _ => None,
        });
        tools.collect()
    }

    /// The question that waits for an answer, with its id.
    pub fn asks(&self) -> Option<(&'a str, &'a Card)> {
        self.items.iter().find_map(|item| match &item.body {
            ItemBody::Card(card) if card.state == CardState::Pending => {
                Some((item.id.as_str(), &**card))
            }
            _ => None,
        })
    }

    /// The conversations the agent wants to start in it, or started.
    pub fn sub_sessions(&self) -> Vec<(&'a CardAsk, &'a CardState)> {
        let cards = self.items.iter().filter_map(|item| match &item.body {
            ItemBody::Card(card) => Some((&card.ask, &card.state)),
            _ => None,
        });
        cards
            .filter(|(ask, _)| matches!(ask, CardAsk::SubSession { .. }))
            .collect()
    }

    /// When each piece of its answers came.
    pub fn pieces(&self, seen: &Seen) -> Vec<Instant> {
        let pieces = self
            .items
            .iter()
            .filter_map(|item| seen.pieces.get(&item.id));
        pieces.flatten().copied().collect()
    }

    pub fn words(&self) -> String {
        let items: Vec<_> = self.items.iter().map(|item| item_words(item)).collect();
        items.join("; ")
    }
}

impl Seen {
    /// With all that was said before, as a person has it who scrolls up to the beginning.
    pub async fn whole(mut self, window: &Client) -> Result<Self, String> {
        while let (Some(chat), Some(cursor)) = (self.chat.clone(), self.earlier.take()) {
            let query = ChatItemsQuery {
                chat,
                cursor,
                limit: None,
            };
            let page = window.call::<method::ChatItems>(query).await;
            let page = page.map_err(|error| format!("chat.items: {} {error}", error.code))?;
            self.items.splice(..0, page.items);
            self.earlier = page.earlier;
        }
        Ok(self)
    }

    /// How often the person said exactly this, as the window shows it.
    pub fn times_said(&self, said: &str) -> usize {
        self.items.iter().filter(|item| is_said(item, said)).count()
    }

    /// Whether the agent answered exactly this, to whatever.
    pub fn has_answer(&self, words: &str) -> bool {
        let mut items = self.items.iter();
        items.any(|item| matches!(&item.body, ItemBody::Assistant { text, .. } if text == words))
    }

    /// What going back to the sentence `said` names it by.
    fn place_of(&self, said: &str) -> Option<&str> {
        let item = self.items.iter().find(|item| is_said(item, said))?;
        match &item.body {
            ItemBody::User { reference, .. } => reference.as_deref(),
            _ => None,
        }
    }

    fn pictures(&self, said: &str) -> &[ChatImage] {
        let item = self.items.iter().find(|item| is_said(item, said));
        match item.map(|item| &item.body) {
            Some(ItemBody::User { images, .. }) => images,
            _ => &[],
        }
    }

    pub fn card(&self, id: &str) -> Option<&Card> {
        let item = self.items.iter().find(|item| item.id == id)?;
        match &item.body {
            ItemBody::Card(card) => Some(card),
            _ => None,
        }
    }

    /// What was answered to `said`; nothing while there is no such sentence.
    pub fn answer_to(&self, said: &str) -> String {
        self.turn(said)
            .map(|turn| turn.answer())
            .unwrap_or_default()
    }

    /// What came of the sentence `said`; `None` while the window does not show it.
    pub fn turn(&self, said: &str) -> Option<Turn<'_>> {
        let at = self.items.iter().position(|item| is_said(item, said))?;
        let mut turn = Turn {
            items: Vec::new(),
            end: None,
        };
        for item in &self.items[at + 1..] {
            match &item.body {
                ItemBody::User { .. } => break,
                ItemBody::TurnEnd { reason, .. } => {
                    turn.items.push(item);
                    turn.end = Some(*reason);
                    break;
                }
                _ => turn.items.push(item),
            }
        }
        Some(turn)
    }

    pub fn words(&self) -> String {
        let items: Vec<_> = self.items.iter().map(item_words).collect();
        let last = &items[items.len().saturating_sub(6)..];
        format!(
            "{:?}, {} items{}, the last: {}; lost {:?}, ended {:?}",
            self.state,
            items.len(),
            if self.earlier.is_some() {
                " and older ones"
            } else {
                ""
            },
            last.join("; "),
            self.losses,
            self.end
        )
    }

    fn take(&mut self, item: ChatWatchItem) {
        match item {
            ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) => {
                self.chat = Some(snapshot.chat);
                self.provider = snapshot.provider;
                self.state = Some(snapshot.status.state);
                self.need = snapshot.status.need;
                self.mode = snapshot.controls.mode;
                self.earlier = snapshot.earlier;
                self.kept = snapshot.kept;
                self.items = snapshot.items;
            }
            ChatWatchItem::Opened(ChatOpened::Events { events, .. }) => {
                for event in events {
                    self.hear(event.body);
                }
            }
            ChatWatchItem::Events(batch) => {
                for event in batch.events {
                    self.hear(event.body);
                }
            }
            ChatWatchItem::Followed { chat, .. } => self.chat = Some(chat),
            ChatWatchItem::Failed(error) => self.losses.push(format!("{} {error}", error.code)),
            _ => {}
        }
    }

    fn hear(&mut self, event: ChatEventBody) {
        match event {
            ChatEventBody::ItemAdded { item } | ChatEventBody::ItemChanged { item } => {
                match self.items.iter_mut().find(|known| known.id == item.id) {
                    Some(known) => *known = item,
                    None => self.items.push(item),
                }
                self.items.sort_by_key(|item| item.order);
            }
            ChatEventBody::TextAppended { id, text: piece } => {
                let known = self.items.iter_mut().find(|known| known.id == id);
                if let Some(ItemBody::Assistant { text, .. } | ItemBody::Thinking { text, .. }) =
                    known.map(|item| &mut item.body)
                {
                    text.push_str(&piece);
                }
                self.pieces.entry(id).or_default().push(Instant::now());
            }
            ChatEventBody::StatusChanged { status } => {
                self.state = Some(status.state);
                self.need = status.need;
            }
            ChatEventBody::ControlsChanged { controls } => self.mode = controls.mode,
            ChatEventBody::Ended { reason } => self.end = Some(format!("{reason:?}")),
            _ => {}
        }
    }
}

struct Watcher {
    options: ConnectOptions,
    report: Arc<Report>,
    name: String,
    seen: watch::Sender<Seen>,
    /// What was last said of each item, and of the state.
    told: BTreeMap<String, String>,
}

impl Watcher {
    async fn follow(mut self, first: ChatWatch) {
        let mut watched = Some(first);
        for _ in 0..LOOKS {
            if let Some(mut watch) = watched.take() {
                while let Some(item) = watch.next_item().await {
                    self.seen.send_modify(|seen| seen.take(item));
                    self.tell();
                }
            }
            tokio::time::sleep(PAUSE).await;
            let chat = self.seen.borrow().chat.clone();
            let Some(chat) = chat else { return };
            match watch_chat(&self.options, watching(&chat)).await {
                Ok(again) => watched = Some(again),
                Err(error) => self.seen.send_modify(|seen| {
                    seen.losses.push(format!("{} {error}", error.code));
                }),
            }
        }
    }

    /// A line for everything that reads otherwise than before; the pieces of an answer are only
    /// counted.
    fn tell(&mut self) {
        let mut news = Vec::new();
        {
            let seen = self.seen.borrow();
            let state = seen
                .state
                .map_or_else(String::new, |state| format!("{state:?}"));
            let chat = seen.chat.as_ref().map_or("", |chat| chat.session.as_str());
            let head = [("state", state), ("id", chat.to_owned())];
            let loss = seen.losses.last().map(|loss| ("lost", loss.clone()));
            let head = head.into_iter().chain(loss);
            news.extend(head.map(|(name, words)| (name.to_owned(), words)));
            let whole = seen.items.iter().filter(|item| !is_streaming(item));
            news.extend(whole.map(|item| (item.id.clone(), item_words(item))));
        }
        for (name, words) in news {
            if self.told.get(&name) != Some(&words) {
                self.report.line(format!("{}: {words}", self.name));
                self.told.insert(name, words);
            }
        }
    }
}

fn watching(chat: &ChatRef) -> WatchChat {
    WatchChat {
        chat: chat.clone(),
        epoch: None,
        after: None,
        viewer: DesktopViewer {
            window: "main".into(),
            place: ViewerPlace::Tab,
        },
    }
}

fn is_said(item: &ChatItem, said: &str) -> bool {
    matches!(&item.body, ItemBody::User { text, .. } if text == said)
}

fn is_streaming(item: &ChatItem) -> bool {
    let (ItemBody::Assistant { is_streaming, .. } | ItemBody::Thinking { is_streaming, .. }) =
        &item.body
    else {
        return false;
    };
    *is_streaming
}

fn card_words(card: &Card) -> String {
    let ask = match &card.ask {
        CardAsk::Permission {
            tool,
            subject,
            description,
            ..
        } => format!(
            "{tool}: {subject} ({})",
            description.as_deref().unwrap_or("")
        ),
        ask => format!("{ask:?}"),
    };
    let state = match &card.state {
        CardState::Answered { answer, .. } => format!("answered {answer:?}"),
        state => format!("{state:?}"),
    };
    format!("asks {ask}: {state}")
}

fn item_words(item: &ChatItem) -> String {
    let words = match &item.body {
        ItemBody::User { text, .. } => format!("the person: {text}"),
        ItemBody::Assistant { text, .. } => format!("the answer: {text}"),
        ItemBody::Tool(call) => {
            let target = call.target.as_deref().unwrap_or("");
            let change = call
                .file_change
                .as_ref()
                .map_or_else(String::new, |change| {
                    format!(" +{} -{} {}", change.added, change.removed, change.path)
                });
            format!("{} {target}: {:?}{change}", call.name, call.state)
        }
        ItemBody::Card(card) => card_words(card),
        ItemBody::Notice { code, params } => format!("notice {code} {params:?}"),
        ItemBody::TurnEnd {
            reason,
            files,
            duration_ms,
            ..
        } => format!(
            "turn over: {reason:?}, {} files, {} ms",
            files.len(),
            duration_ms.unwrap_or(0)
        ),
        body => format!("{body:?}"),
    };
    let short: String = words.chars().take(240).collect();
    short.replace('\n', "⏎")
}

/// Names one request; no two are the same.
fn key() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    format!("walk-{}", now.unwrap().as_nanos())
}
