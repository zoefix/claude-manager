//! A phone's going back in a conversation with Codex, going on beside it and copying it, the
//! whole way (`remote.md`, 第二期契約, `chat.branch`): Codex makes each copy and names it, and the
//! phone is answered with that very name. What the copy ends before comes back into the box, the
//! person's title and the pin go on with a copy that took its original's place, and the original
//! is read as it was. Codex answers each message with its own words.

use std::time::Duration;

use cm_daemon::testing::{CodexPerson, CodexTroubles, GuestCodex, guest_codex};
use cm_model::{InstanceId, Provider};
use cm_proto::{AddProvider, method};
use cm_remote::api::{ApiError, BusyReason, OpenPlace};
use serde_json::{Value, json};

use crate::accounts::account;
use crate::common::canonical;
use crate::common::codex::{signed_in, start, until};
use crate::common::codex_chats::{answer_to, answered, start_in_tab};
use crate::real_plugin::allow_full_access;
use crate::rewound::{in_simplified_chinese, label_of, labels, name, pin};
use crate::setup::{Computer, PhoneLink};
use crate::support::WAIT;

const PERSON: &str = "ada@example.com";
const FIRST: &str = "Fix the login page";
const SECOND: &str = "And its tests?";
const THIRD: &str = "Thanks";
/// What Codex is told by a yes to its plan.
const YES: &str = "Implement the plan.";

/// A computer whose account `Work` has Codex beside Claude, somebody signed in to it, and a phone
/// that may do all a phone may.
pub struct Talk {
    pub computer: Computer,
    pub phone: PhoneLink,
    pub work: InstanceId,
    keys: u32,
}

/// What was said in what the phone read, by either.
fn texts(opened: &Value) -> Vec<String> {
    let items = opened["items"].as_array().unwrap().iter();
    let said = items.filter(|item| item["body"]["kind"] == "user" || is_answer(item));
    let words = said.map(|item| item["body"]["text"].as_str().unwrap().to_owned());
    words.collect()
}

fn is_answer(item: &Value) -> bool {
    item["body"]["kind"] == "assistant"
}

/// The id of what says `words` there.
fn saying(opened: &Value, words: &str) -> String {
    let mut items = opened["items"].as_array().unwrap().iter();
    let item = items.find(|item| item["body"]["text"] == words);
    let item = item.unwrap_or_else(|| panic!("nothing says {words:?}: {opened}"));
    assert!(item["body"].get("ref").is_none(), "never a message's ref");
    item["id"].as_str().unwrap().to_owned()
}

/// The first card that waits for the person there.
pub fn card_asked(opened: &Value) -> Option<&Value> {
    let mut items = opened["items"].as_array()?.iter();
    items.find(|item| item["body"]["kind"] == "card" && item["body"]["state"]["state"] == "pending")
}

/// The plan that waits for a yes there, with its card's id.
fn plan_asked(opened: &Value) -> Option<(String, String)> {
    let card = card_asked(opened)?;
    let plan = card["body"]["ask"]["plan"].as_str()?;
    Some((card["id"].as_str()?.to_owned(), plan.to_owned()))
}

pub fn session(chat: &Value) -> &str {
    chat["session"].as_str().unwrap()
}

impl Talk {
    pub async fn ready() -> Self {
        let mut computer = Computer::start().await;
        let client = &computer.served.run.client;
        let work = account(client, "Work").await;
        let added = AddProvider {
            instance: work.to_string(),
            provider: Provider::Codex,
        };
        // Only a window of the app gives an account Codex.
        let app = &computer.served.app;
        app.call::<method::InstanceAddProvider>(added)
            .await
            .unwrap();
        let guest = guest_codex(computer.data(), work).unwrap();
        guest.set_person(CodexPerson::SignedIn(PERSON.to_owned()));
        start(client, work).await;
        until(client, work, |codex| codex.sign_in == signed_in(PERSON)).await;
        in_simplified_chinese(&computer).await;

        let mut phone = computer.pair().await;
        allow_full_access(&computer, &phone).await;
        let hello = json!({
            "chat": {"protocol": 1, "capabilities": ["planModes", "fullAccess", "history"]},
            "features": ["codex"],
        });
        let told = phone.call("computer.get", hello).await.unwrap();
        assert_eq!(told["features"], json!(["codex"]));
        Self {
            computer,
            phone,
            work,
            keys: 0,
        }
    }

    pub fn guest(&self) -> GuestCodex {
        guest_codex(self.computer.data(), self.work).unwrap()
    }

    fn key(&mut self) -> String {
        self.keys += 1;
        format!("k-{}", self.keys)
    }

    /// Codex answers the message `words`, on which its turn runs or begins.
    async fn answer(&self, words: &str) {
        let turn = self.guest().turn(words).await;
        turn.says(&answer_to(words));
        turn.ends();
    }

    /// The phone starts one with Codex, with `more` fields: what it was answered.
    pub async fn start(&mut self, words: &str, more: Value) -> Value {
        let account = json!({"account": self.work});
        let folders = self.phone.call("folder.list", account).await.unwrap();
        let mut asked = json!({
            "account": self.work, "folder": folders["folders"][0]["id"], "key": self.key(),
            "text": words, "provider": "codex",
        });
        if let (Some(asked), Value::Object(more)) = (asked.as_object_mut(), more) {
            asked.extend(more);
        }
        self.phone.call("chat.start", asked).await.unwrap()
    }

    /// One of the phone's own in which `FIRST` and `SECOND` were said and answered: it, its host,
    /// and how the phone reads it.
    async fn begun(&mut self) -> (Value, String, Value) {
        let started = self.start(FIRST, json!({})).await;
        let (chat, host) = (&started["chat"], started["host"].as_str().unwrap());
        self.answer(FIRST).await;
        self.until_said(chat, &[FIRST]).await;
        self.go_on(chat, SECOND).await;
        let opened = self.until_said(chat, &[FIRST, SECOND]).await;
        (chat.clone(), host.to_owned(), opened)
    }

    pub async fn act(&mut self, chat: &Value, action: Value) {
        let asked = json!({"chat": chat, "key": self.key(), "action": action});
        self.phone.call("chat.command", asked).await.unwrap();
    }

    async fn say(&mut self, chat: &Value, words: &str) {
        self.act(chat, json!({"kind": "send", "text": words})).await;
    }

    /// The phone says `words`, and Codex answers.
    async fn go_on(&mut self, chat: &Value, words: &str) {
        self.say(chat, words).await;
        self.answer(words).await;
    }

    /// The account as the phone's overview has it.
    pub async fn overview(&mut self) -> Value {
        let overview = self.phone.call("accounts.overview", json!({})).await;
        overview.unwrap()["accounts"][0].take()
    }

    /// The conversation as the phone reads it, once that `is_so`.
    pub async fn reads(&mut self, chat: &Value, is_so: impl Fn(&Value) -> bool) -> Value {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let asked = json!({"chat": chat});
            let opened = self.phone.call("chat.open", asked).await.unwrap()["opened"].take();
            if is_so(&opened) {
                return opened;
            }
            assert!(tokio::time::Instant::now() < deadline, "{opened}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Waits until `words`, and the answers to them, are all that was said in the open `chat`,
    /// and Codex is done.
    async fn until_said(&mut self, chat: &Value, words: &[&str]) -> Value {
        let expected = answered(words);
        let is_so =
            |opened: &Value| opened["status"]["state"] == "idle" && texts(opened) == expected;
        self.reads(chat, is_so).await
    }

    async fn branch(
        &mut self,
        chat: &Value,
        kind: &str,
        from: Option<&str>,
    ) -> Result<Value, ApiError> {
        let mut asked = json!({"chat": chat, "key": self.key(), "kind": kind});
        if let Some(from) = from {
            asked["from"] = json!(from);
        }
        self.phone.call("chat.branch", asked).await
    }

    /// Waits until the phone's list has `chat` among those that nothing runs, as whoever goes on
    /// from it later finds it.
    async fn until_listed(&mut self, chat: &Value) {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let asked = json!({"account": self.work});
            let list = self.phone.call("list.get", asked).await.unwrap();
            let mut rows = list["rows"].as_array().unwrap().iter();
            let is_it = |row: &Value| row["chat"]["session"] == chat["session"];
            if rows.any(|row| is_it(row) && row["state"] == "finished") {
                return;
            }
            assert!(tokio::time::Instant::now() < deadline, "{list}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn hosts(&self) -> Vec<String> {
        let hosts = self.computer.served.run.hosts().await.into_iter();
        hosts.map(|host| host.id).collect()
    }

    /// Whether the person's title and pin of `chat` are these.
    async fn is_labelled(&self, chat: &Value, title: Option<&str>, is_pinned: bool) -> bool {
        let (named, pinned) = label_of(&self.computer, session(chat)).await;
        (named.as_deref(), pinned) == (title, is_pinned)
    }
}

/// An app from before Codex sends it no words, and could say none in what it went on to: it hears
/// that this is done at the computer, and the conversation runs on as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_older_phone_goes_on_from_no_copy_of_codexs() {
    let mut talk = Talk::ready().await;
    let (chat, _, opened) = talk.begun().await;
    let hosts = talk.hosts().await;
    let older = json!({"chat": {"protocol": 1, "capabilities": ["fullAccess", "history"]}});
    talk.phone.call("computer.get", older).await.unwrap();
    let from = saying(&opened, SECOND);
    for (kind, from) in [
        ("rewind", Some(from.as_str())),
        ("fork", Some(from.as_str())),
        ("duplicate", None),
    ] {
        let told = talk.branch(&chat, kind, from).await;
        let reason = BusyReason::InTerminal;
        assert_eq!(told, Err(ApiError::Busy { reason }), "{kind}");
    }
    assert_eq!(talk.hosts().await, hosts);
    let left = talk.until_said(&chat, &[FIRST, SECOND]).await;
    assert_eq!(left["status"].get("cannotSend"), None, "{left}");
    talk.computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn going_back_with_codex_takes_the_title_along_and_leaves_the_original_readable() {
    let mut talk = Talk::ready().await;
    let (chat, host, opened) = talk.begun().await;
    name(&talk.computer, session(&chat), "登录页").await;
    pin(&talk.computer, session(&chat)).await;

    let from = saying(&opened, SECOND);
    let branched = talk.branch(&chat, "rewind", Some(&from)).await.unwrap();
    let copy = &branched["chat"];
    assert_eq!(branched["draft"]["text"], SECOND);
    // As it ran before, which is how Codex begins one that nobody gave a mode.
    assert_eq!(opened["controls"]["mode"], "acceptEdits");
    assert_eq!(branched["mode"], "acceptEdits");
    let made = talk.guest().thread(session(copy)).unwrap();
    assert_eq!(made["forkedFromId"], chat["session"], "Codex's own copy");

    // It goes on from there.
    talk.until_said(copy, &[FIRST]).await;
    talk.go_on(copy, THIRD).await;
    talk.until_said(copy, &[FIRST, THIRD]).await;

    // The original ended, and says what it said.
    assert!(!talk.hosts().await.contains(&host));
    let is_over = |opened: &Value| opened["status"]["isLive"] == false;
    let left = talk.reads(&chat, is_over).await;
    assert_eq!(texts(&left), answered(&[FIRST, SECOND]));
    assert!(talk.is_labelled(copy, Some("登录页"), true).await);
    let marked = Some("（回退前）登录页");
    assert!(talk.is_labelled(&chat, marked, false).await);
    talk.computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn going_back_to_the_first_message_begins_one_that_codex_names() {
    let mut talk = Talk::ready().await;
    let (chat, host, opened) = talk.begun().await;
    name(&talk.computer, session(&chat), "登录页").await;

    // Codex opens nothing now, no copy either: this one stays as it is.
    talk.guest().trouble(CodexTroubles {
        cannot_open: true,
        ..CodexTroubles::default()
    });
    let from = saying(&opened, FIRST);
    let refused = talk.branch(&chat, "rewind", Some(&from)).await;
    assert_eq!(refused, Err(ApiError::Internal));
    assert_eq!(talk.hosts().await, [host.as_str()]);
    assert!(talk.is_labelled(&chat, Some("登录页"), false).await);
    talk.go_on(&chat, THIRD).await;
    talk.until_said(&chat, &[FIRST, SECOND, THIRD]).await;

    talk.guest().trouble(CodexTroubles::default());
    let branched = talk.branch(&chat, "rewind", Some(&from)).await.unwrap();
    let begun = &branched["chat"];
    assert_eq!(branched["draft"]["text"], FIRST);
    // Nothing was said in it yet, and it goes by the name that Codex gave it.
    assert_eq!(talk.guest().opened(session(begun))["how"], "thread/start");
    assert!(!talk.hosts().await.contains(&host));
    talk.go_on(begun, SECOND).await;
    talk.until_said(begun, &[SECOND]).await;
    assert!(talk.is_labelled(begun, Some("登录页"), false).await);
    talk.computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_open_at_the_computer_is_gone_on_beside_and_not_gone_back_in() {
    let mut talk = Talk::ready().await;
    let run = &talk.computer.served.run;
    let folder = canonical(run.project.path());
    let (folder, words) = (folder.to_str().unwrap(), json!({"text": FIRST}));
    let tab = start_in_tab(&talk.computer.served.app, talk.work, folder, words).await;
    let tab = tab.unwrap();
    let thread = talk.guest().turn(FIRST).await.thread().to_owned();
    talk.answer(FIRST).await;
    let chat = json!({"instance": talk.work, "session": thread});
    talk.until_said(&chat, &[FIRST]).await;
    talk.go_on(&chat, SECOND).await;
    let opened = talk.until_said(&chat, &[FIRST, SECOND]).await;
    name(&talk.computer, &thread, "登录页").await;
    let before = labels(&talk.computer).await;

    let from = saying(&opened, SECOND);
    let refused = talk.branch(&chat, "rewind", Some(&from)).await;
    let is_open_here = ApiError::ChatOpen {
        place: OpenPlace::ThisComputer,
        account: None,
    };
    assert_eq!(refused, Err(is_open_here));

    // From an answer: before the message that came after it, or all where none did.
    let (first, last) = (answer_to(FIRST), answer_to(SECOND));
    for (reply, held) in [(first, vec![FIRST]), (last, vec![FIRST, SECOND])] {
        let from = saying(&opened, &reply);
        let branched = talk.branch(&chat, "fork", Some(&from)).await.unwrap();
        assert!(branched.get("draft").is_none(), "{branched}");
        talk.until_said(&branched["chat"], &held).await;
    }
    assert!(talk.hosts().await.contains(&tab.host));
    assert_eq!(labels(&talk.computer).await, before);
    talk.go_on(&chat, THIRD).await;
    talk.until_said(&chat, &[FIRST, SECOND, THIRD]).await;
    talk.computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_from_before_a_yes_asks_about_the_plan_again() {
    const LOOKED: &str = "The button has the wrong colour.";
    const PLAN: &str = "1. Paint the button";
    let mut talk = Talk::ready().await;
    let chat = talk.start(FIRST, json!({"mode": "plan"})).await["chat"].take();
    let turn = talk.guest().turn(FIRST).await;
    turn.says(LOOKED);
    turn.plans(PLAN);
    turn.ends();
    let opened = talk.reads(&chat, |read| plan_asked(read).is_some()).await;
    let (card, plan) = plan_asked(&opened).unwrap();
    assert_eq!(plan, PLAN);
    let yes = json!({
        "kind": "answer", "card": card,
        "answer": {"kind": "plan", "decision": {"kind": "approve", "then": "default"}},
    });
    talk.act(&chat, yes.clone()).await;
    talk.answer(YES).await;
    let is_done = |read: &Value| texts(read).last() == Some(&answer_to(YES));
    let opened = talk.reads(&chat, is_done).await;
    assert_eq!(texts(&opened), [FIRST, LOOKED, &answer_to(YES)]);

    let from = saying(&opened, LOOKED);
    let branched = talk.branch(&chat, "fork", Some(&from)).await.unwrap();
    let copy = &branched["chat"];
    assert_eq!(branched["mode"], "plan");
    let opened = talk.reads(copy, |read| plan_asked(read).is_some()).await;
    assert_eq!(texts(&opened), [FIRST, LOOKED], "not what came of the yes");
    let (card, plan) = plan_asked(&opened).unwrap();
    assert_eq!(plan, PLAN);

    // The yes given now is the copy's alone.
    let yes = json!({
        "kind": "answer", "card": card, "answer": yes["answer"],
    });
    talk.act(copy, yes).await;
    let turn = talk.guest().turn(YES).await;
    assert_eq!(turn.thread(), session(copy));
    turn.ends();
    talk.computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn all_of_one_is_copied_while_codex_works_and_after_it_was_closed() {
    let mut talk = Talk::ready().await;
    let started = talk.start(FIRST, json!({})).await;
    let chat = &started["chat"];
    talk.answer(FIRST).await;
    talk.until_said(chat, &[FIRST]).await;
    talk.say(chat, SECOND).await;
    let turn = talk.guest().turn(SECOND).await;

    // In the middle of its work only all of it can be copied.
    let answer = answer_to(FIRST);
    let so_far = [FIRST, &answer, SECOND];
    let is_so = |read: &Value| texts(read) == so_far;
    let opened = talk.reads(chat, is_so).await;
    let from = saying(&opened, &answer);
    let refused = talk.branch(chat, "fork", Some(&from)).await;
    assert!(matches!(refused, Err(ApiError::Busy { .. })), "{refused:?}");
    let branched = talk.branch(chat, "duplicate", None).await.unwrap();
    let copy = &branched["chat"];
    talk.reads(copy, is_so).await;
    assert!(turn.is_running(), "the original works on");
    turn.says(&answer_to(SECOND));
    turn.ends();
    talk.until_said(chat, &[FIRST, SECOND]).await;

    let ended = json!({"chat": chat, "key": talk.key()});
    talk.phone.call("chat.end", ended).await.unwrap();
    let is_over = |opened: &Value| opened["status"]["isLive"] == false;
    talk.reads(chat, is_over).await;
    talk.until_listed(chat).await;
    let branched = talk.branch(chat, "duplicate", None).await.unwrap();
    let copy = &branched["chat"];
    assert_ne!(copy["session"], chat["session"]);
    talk.until_said(copy, &[FIRST, SECOND]).await;
    talk.go_on(copy, THIRD).await;
    talk.until_said(copy, &[FIRST, SECOND, THIRD]).await;
    talk.computer.served.stop().await;
}
