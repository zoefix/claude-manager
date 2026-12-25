//! OpenAI's own program in a simulated account: what its service answers over a relay, in the
//! words and shapes of release 0.180.0. Nobody is really signed in, and nothing leaves this
//! process: a test says how a sign-in that waits ends. Who is signed in stays when Linux stops,
//! as `~/.codex` does.

mod talks;

use std::sync::Arc;

use bytes::Bytes;
use cm_model::InstanceId;
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use self::talks::Talks;
use super::threads::Threads;
use super::{FakeRuntime, VERSION, lock};
use crate::mcp::ToGuest;

const NEWS_KEPT: usize = 64;
/// How OpenAI's servers refuse a sign-in, as the program passes it on.
const REFUSED: &str = "failed to fetch codex rate limits: GET https://chatgpt.com/backend-api/wham/usage \
     failed: 401 Unauthorized; content-type=application/json; body={\"detail\":\"no\"}";

/// Who is signed in to a simulated account's Codex.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum CodexPerson {
    #[default]
    Nobody,
    /// Somebody whose ChatGPT account has this email.
    SignedIn(String),
    /// The same, but OpenAI does not take the sign-in any more.
    Ended(String),
    /// An API key.
    Key,
}

/// What does not work for a simulated account's Codex.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CodexTroubles {
    /// OpenAI cannot be reached.
    pub is_offline: bool,
    /// Something else in Linux listens where the sign-in page comes back to.
    pub are_ports_taken: bool,
    /// ChatGPT does not let the person sign in with a code.
    pub refuses_codes: bool,
    /// It cannot be taken out of Linux.
    pub cannot_be_removed: bool,
    /// It does not say which conversations it has.
    pub cannot_list: bool,
    /// Its settings cannot be read, so it opens no conversation.
    pub cannot_open: bool,
}

/// What the program and its service hold for one account.
pub(super) struct Official {
    person: CodexPerson,
    pub(super) threads: Threads,
    pub(super) troubles: CodexTroubles,
    /// How much of the five hours is used, in percent.
    used: u8,
    /// When they are over, where a test says; three hours from now else.
    resets_at: Option<i64>,
    /// The conversations that go on with it.
    talks: Talks,
    /// The service while it listens; cancelled when it ends.
    service: Option<CancellationToken>,
    /// It found out that the sign-in ended, and does not name anybody from then on.
    has_found_out: bool,
    /// The sign-in that waits for somebody.
    login: Option<String>,
    logins: u32,
    relays: usize,
    asked: Vec<(String, Value)>,
    news: broadcast::Sender<Value>,
}

impl Default for Official {
    fn default() -> Self {
        Self {
            person: CodexPerson::Nobody,
            threads: Threads::default(),
            troubles: CodexTroubles::default(),
            used: 12,
            resets_at: None,
            talks: Talks::default(),
            service: None,
            has_found_out: false,
            login: None,
            logins: 0,
            relays: 0,
            asked: Vec::new(),
            news: broadcast::Sender::new(NEWS_KEPT),
        }
    }
}

impl Official {
    pub(super) fn start(&mut self) {
        self.service.get_or_insert_default();
    }

    /// Ends the service, and every relay to it.
    pub(super) fn end(&mut self) {
        if let Some(service) = self.service.take() {
            service.cancel();
        }
        self.has_found_out = false;
        self.login = None;
        self.lose_talks();
    }

    /// Ends it unless somebody uses it; whether it does not run any more.
    pub(super) fn rest(&mut self) -> bool {
        if self.relays == 0 {
            self.end();
        }
        !self.is_up()
    }

    pub(super) fn is_up(&self) -> bool {
        self.service.is_some()
    }

    /// What was asked of it since a test last wanted to know.
    pub(super) fn take_asked(&mut self) -> Vec<(String, Value)> {
        std::mem::take(&mut self.asked)
    }

    /// From now on `person` is signed in, which nothing tells: as after `codex login` in a
    /// terminal.
    pub(super) fn set_person(&mut self, person: CodexPerson) {
        self.person = person;
        self.has_found_out = false;
    }

    pub(super) fn set_used(&mut self, percent: u8) {
        (self.used, self.resets_at) = (percent, None);
    }

    /// The five hours are used up until `resets_at`, in seconds: the turn that runs in `thread`
    /// ends there, and everybody hears why.
    pub(super) fn use_up(&mut self, thread: &str, resets_at: i64) {
        (self.used, self.resets_at) = (100, Some(resets_at));
        let limits = json!({ "rateLimits": self.windows() });
        self.tell("account/rateLimits/updated", limits);
        let words = "You\u{2019}ve hit your usage limit. Visit \
                     https://chatgpt.com/settings/usage to purchase more credits.";
        let error = json!({
            "message": words, "codexErrorInfo": "usageLimitExceeded", "additionalDetails": null,
        });
        self.finish(thread, Some(error));
    }

    /// The person did what the page of the sign-in that waits asks, or it went wrong with these
    /// words. `false` when none waits.
    pub(super) fn finish_login(&mut self, end: Result<String, String>) -> bool {
        let Some(id) = self.login.take() else {
            return false;
        };
        match end {
            Ok(email) => {
                self.set_person(CodexPerson::SignedIn(email));
                self.tell(
                    "account/login/completed",
                    json!({
                        "loginId": id, "success": true, "error": null,
                        "onboardingEntrypoint": null,
                    }),
                );
                self.tell(
                    "account/updated",
                    json!({ "authMode": "chatgpt", "planType": "plus", "reason": null }),
                );
            }
            Err(words) => self.tell_failed(&id, &words),
        }
        true
    }

    /// Everybody connected hears it.
    pub(super) fn tell(&self, method: &str, params: Value) {
        let news = json!({
            "method": method, "params": params,
            "emittedAtMs": jiff::Timestamp::now().as_millisecond(),
        });
        self.tell_talks(&news);
        let _ = self.news.send(news);
    }

    fn tell_failed(&self, id: &str, words: &str) {
        self.tell(
            "account/login/completed",
            json!({
                "loginId": id, "success": false, "error": format!("Login server error: {words}"),
                "onboardingEntrypoint": null,
            }),
        );
    }

    fn answer(&mut self, method: &str, params: &Value) -> Result<Value, Value> {
        self.asked.push((method.to_owned(), params.clone()));
        let is_list = method == "thread/list" && params["ancestorThreadId"].is_null();
        if is_list && self.troubles.cannot_list {
            return Err(refusal(-32603, "failed to list threads"));
        }
        if let Some(answer) = self.threads.answer(method, params) {
            let (answer, news) = answer?;
            if let Some((method, params)) = news {
                self.tell(method, params);
            }
            return Ok(answer);
        }
        match method {
            "account/read" => self.read(params["refreshToken"] == true),
            "getAuthStatus" => Ok(json!({
                "authMethod": match self.person {
                    CodexPerson::Nobody => None,
                    CodexPerson::SignedIn(_) | CodexPerson::Ended(_) => Some("chatgpt"),
                    CodexPerson::Key => Some("apikey"),
                },
                "authToken": null,
                "requiresOpenaiAuth": true,
            })),
            "account/rateLimits/read" => self.limits(),
            "model/list" => Ok(models(params["cursor"].as_str())),
            "account/login/start" => self.start_login(params["type"].as_str()),
            "account/login/cancel" => {
                let is_it = self.login.as_deref() == params["loginId"].as_str();
                let canceled = self.login.take_if(|_| is_it);
                if let Some(id) = &canceled {
                    self.tell_failed(id, "Login was not completed");
                }
                let status = canceled.map_or("notFound", |_| "canceled");
                Ok(json!({ "status": status }))
            }
            "account/logout" => {
                self.set_person(CodexPerson::Nobody);
                self.tell(
                    "account/updated",
                    json!({ "authMode": null, "planType": null, "reason": null }),
                );
                Ok(json!({}))
            }
            _ => Err(refusal(-32601, "unknown method")),
        }
    }

    fn read(&mut self, renews: bool) -> Result<Value, Value> {
        if self.troubles.is_offline {
            return Err(refusal(-32603, "workspace routing discovery failed"));
        }
        self.has_found_out |= renews && matches!(self.person, CodexPerson::Ended(_));
        let account = match &self.person {
            CodexPerson::SignedIn(email) | CodexPerson::Ended(email) if !self.has_found_out => {
                json!({
                    "type": "chatgpt", "email": email, "planType": "plus", "workspaceName": null,
                })
            }
            CodexPerson::Key => json!({ "type": "apiKey" }),
            _ => Value::Null,
        };
        Ok(json!({
            "account": account,
            "userId": account.get("email").map(|_| "user-made-up"),
            "requiresOpenaiAuth": true,
            "workspaceRouting": null,
        }))
    }

    fn limits(&self) -> Result<Value, Value> {
        let needed = "authentication required to read rate limits";
        match self.person {
            CodexPerson::Nobody => Err(refusal(-32600, &format!("codex account {needed}"))),
            CodexPerson::Key => Err(refusal(-32600, &format!("chatgpt {needed}"))),
            _ if self.troubles.is_offline => Err(refusal(
                -32603,
                "failed to fetch codex rate limits: error sending request",
            )),
            CodexPerson::Ended(_) => Err(refusal(-32603, REFUSED)),
            CodexPerson::SignedIn(_) => {
                let limits = self.windows();
                Ok(json!({
                    "ordinaryUsageAllowed": limits["rateLimitReachedType"].is_null(),
                    "rateLimits": limits,
                    "rateLimitsByLimitId": { "codex": limits },
                }))
            }
        }
    }

    fn windows(&self) -> Value {
        let now = jiff::Timestamp::now().as_second();
        let (used, hours) = match self.resets_at {
            // Those hours are over, and others began.
            Some(at) if at <= now => (0, now + 5 * 3600),
            Some(at) => (self.used, at),
            None => (self.used, now + 3 * 3600),
        };
        let reached = (used >= 100).then_some("rate_limit_reached");
        json!({
            "limitId": "codex",
            "limitName": null,
            "primary": {
                "usedPercent": used, "windowDurationMins": 300, "resetsAt": hours,
            },
            "secondary": {
                "usedPercent": 40, "windowDurationMins": 10080, "resetsAt": hours + 4 * 86400,
            },
            "credits": null,
            "planType": "plus",
            "rateLimitReachedType": reached,
        })
    }

    /// Another one that waits is given up for it.
    fn start_login(&mut self, kind: Option<&str>) -> Result<Value, Value> {
        if let Some(id) = self.login.take() {
            self.tell_failed(&id, "Login cancelled");
        }
        let is_page = kind == Some("chatgpt");
        if is_page && self.troubles.are_ports_taken {
            let words = "failed to start login server: Port 127.0.0.1:1457 is already in use";
            return Err(refusal(-32603, words));
        }
        if !is_page && self.troubles.is_offline {
            let words = "failed to request device code: error sending request for url \
                         (https://auth.openai.com/api/accounts/deviceauth/usercode)";
            return Err(refusal(-32603, words));
        }
        if !is_page && self.troubles.refuses_codes {
            let words = "device code login is not enabled for this Codex server. Use the browser \
                         login or verify the server URL.";
            return Err(refusal(-32603, words));
        }
        self.logins += 1;
        let id = format!("login-{}", self.logins);
        self.login = Some(id.clone());
        Ok(if is_page {
            json!({
                "type": "chatgpt",
                "loginId": id,
                "authUrl": format!(
                    "https://auth.openai.com/oauth/authorize?response_type=code\
                     &client_id=app_made_up\
                     &redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback\
                     &state=SECRET-STATE-{}",
                    self.logins
                ),
            })
        } else {
            json!({
                "type": "chatgptDeviceCode",
                "loginId": id,
                "verificationUrl": "https://auth.openai.com/codex/device",
                "userCode": format!("SECR-CODE{}", self.logins),
            })
        })
    }
}

pub(super) fn refusal(code: i64, message: &str) -> Value {
    json!({ "code": code, "message": message })
}

/// On two pages.
fn models(cursor: Option<&str>) -> Value {
    let model = |id: &str, name: &str, is_hidden: bool, is_default: bool| {
        let efforts = ["low", "medium", "high", "persistent"];
        json!({
            "id": id,
            "model": id,
            "displayName": name,
            "description": "",
            "hidden": is_hidden,
            "supportedReasoningEfforts": efforts
                .map(|effort| json!({ "reasoningEffort": effort, "description": "" })),
            "defaultReasoningEffort": "medium",
            "isDefault": is_default,
        })
    };
    match cursor {
        None => json!({
            "data": [
                model("gpt-6.3-astra", "GPT-6.3-Astra", false, true),
                model("gpt-6.1-inner", "GPT-6.1-Inner", true, false),
            ],
            "nextCursor": "2",
        }),
        Some(_) => json!({
            "data": [model("gpt-6.2-sol", "GPT-6.2-Sol", false, false)],
            "nextCursor": null,
        }),
    }
}

/// A relay to an account's service: `apps/desktop/guest/codex/relay.py`, but for the program.
pub(super) struct Relay {
    pub(super) runtime: Arc<FakeRuntime>,
    pub(super) id: InstanceId,
    pub(super) input: mpsc::Receiver<ToGuest>,
    pub(super) output: mpsc::Sender<Bytes>,
}

impl Relay {
    /// Until the service ends or the daemon has no more use for it.
    pub(super) async fn run(mut self) {
        let connected = self.with(|official| {
            let service = official.service.clone()?;
            official.relays += 1;
            Some((service, official.news.subscribe()))
        });
        let Some((service, news)) = connected else {
            self.write(&json!({ "type": "failed", "reason": "no_server" }))
                .await;
            return;
        };
        let _leaves = Leaves {
            runtime: Arc::clone(&self.runtime),
            id: self.id,
        };
        let ended = service.run_until_cancelled(self.carry(news)).await;
        if ended.is_none() {
            self.write(&json!({ "type": "closed" })).await;
        }
    }

    async fn carry(&mut self, mut news: broadcast::Receiver<Value>) {
        let ready = json!({ "type": "ready", "version": VERSION, "home": "/home/user/.codex" });
        self.write(&ready).await;
        loop {
            let message = tokio::select! {
                news = news.recv() => match news {
                    Ok(news) => news,
                    Err(_) => continue,
                },
                input = self.input.recv() => {
                    let Some(ToGuest::Data(line)) = input else {
                        return;
                    };
                    let Ok(request) = serde_json::from_slice::<Value>(&line) else {
                        continue;
                    };
                    if request["type"] == "read_image" {
                        let read = |official: &mut Official| official.threads.read_picture(&request);
                        for line in self.with(read) {
                            self.write(&line).await;
                        }
                        continue;
                    }
                    let method = request["method"].as_str().unwrap_or_default();
                    let answer = self.with(|official| official.answer(method, &request["params"]));
                    match answer {
                        Ok(result) => json!({ "id": request["id"], "result": result }),
                        Err(error) => json!({ "id": request["id"], "error": error }),
                    }
                }
            };
            self.write(&message).await;
        }
    }

    fn with<T>(&self, use_it: impl FnOnce(&mut Official) -> T) -> T {
        let mut codex = lock(&self.runtime.codex);
        use_it(&mut codex.entry(self.id).or_default().official)
    }

    async fn write(&self, message: &Value) {
        let _ = self.output.send(format!("{message}\n").into()).await;
    }
}

struct Leaves {
    runtime: Arc<FakeRuntime>,
    id: InstanceId,
}

impl Drop for Leaves {
    fn drop(&mut self) {
        let mut codex = lock(&self.runtime.codex);
        codex.entry(self.id).or_default().official.relays -= 1;
    }
}
