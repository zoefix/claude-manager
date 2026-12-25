//! A signed-in daemon with a crew's accounts, Codex and repository, and a phone paired with it.

use std::sync::Arc;
use std::time::Duration;

use cm_client::{Client, ConnectOptions};
use cm_daemon::auth::fake::FakeAccountServer;
use cm_platform::MemoryStore;
use cm_proto::{ClientKind, UpdatePairedPhone, method};
use cm_remote::api::ApiError;
use cm_remote::{PushMessage, PushMessageDetail};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::common::fast_timing;
use crate::common::membership::{self, EMAIL};
use crate::front::Front;
use crate::link::{self, PhoneLink};
use crate::support::{PATIENCE, Whole, scripted};

/// Between two looks at something: a phone may ask 120 things a minute.
const SOON: Duration = Duration::from_millis(400);

pub struct Crewed {
    pub whole: Whole,
    pub phone: PhoneLink,
    front: Front,
    /// The app's own connection.
    pub app: Client,
    _server: FakeAccountServer,
}

impl Crewed {
    /// A phone with the switches a new one has: to see, to send and to answer.
    pub async fn start() -> Self {
        let server = FakeAccountServer::start().await;
        server.create_user(EMAIL);
        let mut front = Front::start(server.url()).await;
        let dir = TempDir::new().unwrap();
        let runners = scripted(&dir);
        let config = server.config_at(&front.url());
        let secrets = Arc::new(MemoryStore::new());
        let daemon = membership::daemon_with_config(dir, secrets, config, fast_timing()).await;
        let client = daemon.client().await;
        membership::sign_in(&client, &server, EMAIL).await;
        let options = ConnectOptions::existing(ClientKind::Gui, daemon.paths.socket());
        let app = Client::connect(&options).await.unwrap();
        let whole = Whole::on(daemon, runners).await;
        let phone = link::pair(&mut front, &app).await;
        Self {
            whole,
            phone,
            front,
            app,
            _server: server,
        }
    }

    /// The same, the phone with every switch, told of everything.
    pub async fn with_full_access() -> Self {
        let mut crewed = Self::start().await;
        crewed.switches(None, None, Some(true)).await;
        let prefs = json!({"language": "zh-Hant-TW", "isDetailed": true,
            "kinds": ["needsYou", "finished", "failed"]});
        crewed.call("push.setPrefs", prefs).await;
        crewed
    }

    /// Changes the phone's switches; it hears of it first.
    pub async fn switches(
        &mut self,
        can_send: Option<bool>,
        can_answer: Option<bool>,
        can_use_full_access: Option<bool>,
    ) {
        let update = UpdatePairedPhone {
            phone: self.phone.id.clone(),
            name: None,
            can_send,
            can_answer,
            can_use_full_access,
            can_start_stop: None,
            can_use_terminal: None,
        };
        self.app
            .call::<method::RemotePhoneSet>(update)
            .await
            .unwrap();
        let heard = self.phone.next_event(0).await;
        assert_eq!(heard["kind"], "capabilitiesChanged", "{heard}");
    }

    /// Calls `method`; a phone that asked too much waits as it is told to.
    pub async fn call(&mut self, method: &str, body: Value) -> Value {
        loop {
            match self.phone.call(method, body.clone()).await {
                Ok(answer) => return answer,
                Err(ApiError::RateLimited { .. }) => self.phone.idle(SOON).await,
                Err(error) => panic!("{method}: {error:?}"),
            }
        }
    }

    pub async fn refused(&mut self, method: &str, body: Value) -> ApiError {
        match self.phone.call(method, body).await {
            Err(error) => error,
            Ok(answer) => panic!("{method} was answered: {answer}"),
        }
    }

    /// All of 協作, its pages joined.
    pub async fn overview(&mut self) -> Value {
        let mut whole = self.call("crew.overview", json!({})).await;
        while let Some(next) = whole["next"].as_str().map(str::to_owned) {
            let page = self.call("crew.overview", json!({"after": next})).await;
            for list in ["projects", "workers", "goals", "tasks", "lineups"] {
                let more = page[list].as_array().cloned().unwrap_or_default();
                if let Some(list) = whole[list].as_array_mut() {
                    list.extend(more);
                }
            }
            whole["next"] = page["next"].clone();
        }
        whole
    }

    /// Asks with `body` until `wanted` takes the answer.
    pub async fn until(
        &mut self,
        method: &str,
        body: Value,
        wanted: impl Fn(&Value) -> bool,
    ) -> Value {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        loop {
            let answer = self.call(method, body.clone()).await;
            if wanted(&answer) {
                return answer;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "{method} never: {answer}"
            );
            self.phone.idle(SOON).await;
        }
    }

    /// The next of 協作's changes on `stream` that `wanted` takes.
    pub async fn change(&mut self, stream: u64, wanted: impl Fn(&Value) -> bool) -> Value {
        self.phone.computer_event(stream, wanted).await
    }

    pub fn pushes(&self) -> Vec<PushMessage> {
        link::pushes(&self.front, &self.phone.push_key)
    }

    /// Every Live Activity submission the server was sent, as it came.
    pub fn lives(&self) -> Vec<Value> {
        self.front.recorded().lives.clone()
    }

    /// Waits until a notification `wanted` takes went out.
    pub async fn pushed(&mut self, wanted: impl Fn(&PushMessage) -> bool) -> PushMessage {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        loop {
            if let Some(found) = self.pushes().into_iter().find(&wanted) {
                return found;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "never pushed: {:#?}",
                self.pushes()
            );
            self.phone.idle(Duration::from_millis(100)).await;
        }
    }

    /// Nothing the phone was sent names a place of this computer, an address, or what opens
    /// something of it; `secrets` beside those known here.
    pub fn assert_kept_to_itself(&self, secrets: &[String]) {
        let mut kept: Vec<String> = secrets.to_vec();
        kept.push(EMAIL.to_owned());
        kept.push(self.whole.repo.to_str().unwrap().to_owned());
        kept.push(self.whole.data().to_str().unwrap().to_owned());
        let data = self.whole.data().canonicalize().unwrap();
        kept.push(data.to_str().unwrap().to_owned());
        let home = self.whole.daemon.home();
        kept.push(home.to_str().unwrap().to_owned());
        kept.push(std::env::home_dir().unwrap().to_str().unwrap().to_owned());
        kept.push(self.whole.codex.program().to_str().unwrap().to_owned());
        kept.extend(
            self.whole
                .worktrees()
                .into_iter()
                .filter(|tree| *tree != self.whole.repo.to_str().unwrap()),
        );
        let heard = self.phone.heard.iter().map(|body| without_locations(body));
        let pushes = self.pushes();
        let pushed = pushes.iter().map(|push| words_of(push).join("\n"));
        for said in heard.chain(pushed) {
            for secret in &kept {
                assert!(
                    !said.contains(secret.as_str()),
                    "{secret:?} went out in {said}"
                );
            }
        }
    }
}

/// Every text of a notification, its ids too; its `Debug` leaves them all out.
pub fn words_of(push: &PushMessage) -> Vec<&str> {
    let mut words = vec![
        push.title.text.as_str(),
        push.fallback.as_str(),
        push.collapse_id.as_str(),
    ];
    match &push.detail {
        None => {}
        Some(PushMessageDetail::Command {
            tool,
            command,
            explanation,
        }) => words.extend([tool, command, explanation].map(|said| said.text.as_str())),
        Some(
            PushMessageDetail::Question { first: said, .. }
            | PushMessageDetail::Error { reason: said }
            | PushMessageDetail::Line { text: said },
        ) => words.push(&said.text),
        Some(newer) => panic!("nobody reads the words of {newer:?}"),
    }
    for line in &push.words {
        words.push(&line.text);
        words.extend(line.params.values().filter_map(Value::as_str));
    }
    if let Some(crew) = &push.crew {
        let ids = [&crew.project, &crew.goal, &crew.task];
        words.extend(ids.into_iter().flatten().map(String::as_str));
        words.extend(crew.member.as_ref().map(|member| member.text.as_str()));
    }
    words.extend(push.card.as_deref());
    words.extend(push.quota.as_ref().map(|quota| quota.window.as_str()));
    words
}

/// A body without where its folders are, which is a path's words to show (`~/Developer`).
fn without_locations(body: &str) -> String {
    fn strip(value: &mut Value) {
        match value {
            Value::Object(fields) => {
                fields.remove("location");
                fields.values_mut().for_each(strip);
            }
            Value::Array(all) => all.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let Ok(mut value) = serde_json::from_str::<Value>(body) else {
        return body.to_owned();
    };
    strip(&mut value);
    value.to_string()
}
