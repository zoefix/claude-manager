//! An account's Codex through a real session (remote.md, Codex): what a phone given `codex` is
//! told, starts, says and answers, and that one without it goes on as before there was any.

use std::time::Duration;

use cm_chat_proto::desktop::DesktopAction;
use cm_chat_proto::{
    Capability, Card, CardAsk, CardState, CardWords, ChatListEntry, ConversationState, InstanceId,
    ModelTier, PermissionModeId, Provider as Named, Question, QuestionOption,
};
use cm_model::Provider;
use cm_remote::api::{Account, ApiError, BusyReason, CodexStanding, Missing};
use cm_remote::{PushKeyRing, PushMessage, PushMessageDetail};
use serde_json::{Value, json};

use super::api::{Api, chat_json, command, connected, permission};
use crate::remote::api::{ChatChange, WaitingCard};
use crate::remote::testing::chats::{account, chat, entry, live};
use crate::remote::testing::desktop::desktop;
use crate::remote::testing::machine::work;

fn lab() -> InstanceId {
    InstanceId::from(uuid::Uuid::from_bytes([0xb2; 16]))
}

/// A phone that asked for `features`, and what `computer.get` told it, of a computer whose `Work`
/// has both and whose `Lab` has Codex alone.
async fn phone(features: &[&str]) -> (Api, Value) {
    let mut api = connected().await;
    let both = Account {
        codex: Some(CodexStanding::Ready),
        ..work()
    };
    let alone = Account {
        id: lab(),
        name: "Lab".to_owned(),
        has_claude: false,
        ..both.clone()
    };
    api.machine.have(vec![both, alone]);
    let asked = [Capability::V1, Capability::PHONE].concat();
    let hello = json!({"chat": {"protocol": 1, "capabilities": asked}, "features": features});
    let info = api.call("computer.get", hello).await.unwrap();
    (api, info)
}

fn of_codexs(account: InstanceId, state: ConversationState) -> ChatListEntry {
    let mut listed = entry(state, false);
    listed.chat.instance = account;
    listed.provider = Named::Codex;
    listed
}

fn start(account: InstanceId, key: &str, more: Value) -> Value {
    let mut start = json!({"account": account, "folder": "f-app", "key": key, "text": "hi"});
    let more = more.as_object().unwrap().clone();
    start.as_object_mut().unwrap().extend(more);
    start
}

/// What the apps from before Codex say is done at the computer.
fn at_the_computer() -> Result<Value, ApiError> {
    Err(ApiError::Busy {
        reason: BusyReason::InTerminal,
    })
}

fn unsupported(what: &str) -> Result<Value, ApiError> {
    Err(ApiError::Unsupported {
        what: what.to_owned(),
    })
}

#[tokio::test(start_paused = true)]
async fn an_older_phone_goes_on_as_before_there_was_codex() {
    let (mut api, info) = phone(&["crew2"]).await;
    assert_eq!(info["features"], json!(["crew2"]));
    assert_eq!(info["accounts"], json!([work()]));

    api.chats.list_these(vec![
        of_codexs(account(), ConversationState::Idle),
        of_codexs(lab(), ConversationState::Idle),
    ]);
    let page = api.call("chat.list", json!({})).await.unwrap();
    let listed = page["live"].as_array().unwrap();
    assert_eq!(listed.len(), 1, "{page}");
    assert_eq!(listed[0]["chat"]["instance"], json!(account()));

    let nobodys = Err(ApiError::NotFound {
        what: Missing::Account,
    });
    for (method, body) in [
        ("account.options", json!({"account": lab()})),
        ("account.avatar", json!({"account": lab()})),
        ("folder.list", json!({"account": lab()})),
        ("list.get", json!({"account": lab()})),
        ("chat.start", start(lab(), "s1", json!({}))),
    ] {
        assert_eq!(api.call(method, body).await, nobodys, "{method}");
    }
    let named = start(account(), "s2", json!({"provider": "codex"}));
    assert_eq!(api.call("chat.start", named).await, unsupported("codex"));
    assert!(api.chats.starts().is_empty());
    api.call("chat.start", start(account(), "s3", json!({})))
        .await
        .unwrap();
    assert_eq!(api.chats.starts()[0].provider, None, "with Claude");
}

#[tokio::test(start_paused = true)]
async fn a_phone_given_codex_starts_a_conversation_with_whom_it_names() {
    let (mut api, info) = phone(&["codex", "crew2"]).await;
    assert_eq!(info["features"], json!(["crew2", "codex"]));
    let told = |at: usize| {
        let account = &info["accounts"][at];
        (&account["name"], &account["codex"], &account["hasClaude"])
    };
    let ready = json!("ready");
    assert_eq!(told(0), (&json!("Work"), &ready, &Value::Null));
    assert_eq!(told(1), (&json!("Lab"), &ready, &json!(false)));

    let options = |provider: &str| json!({"account": account(), "provider": provider});
    let codexs = api.call("account.options", options("codex")).await.unwrap();
    let claudes = api
        .call("account.options", options("claude"))
        .await
        .unwrap();
    let ids = |offered: &Value| -> Vec<String> {
        let offered = offered.as_array().unwrap().iter();
        offered
            .map(|one| one["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(ids(&codexs["models"]), ["gpt-5.5", "gpt-5.5-mini"]);
    assert_eq!(
        ids(&codexs["modes"]),
        ["default", "acceptEdits", "plan", "bypass"]
    );
    assert_eq!(ids(&claudes["models"]), ["sonnet", "opus"]);
    assert!(ids(&claudes["modes"]).contains(&"auto".to_owned()));

    for (n, (whose, more, with)) in [
        (account(), json!({}), None),
        (
            account(),
            json!({"provider": "claude"}),
            Some(Named::Claude),
        ),
        (
            account(),
            json!({"provider": "codex", "model": "gpt-5.5"}),
            Some(Named::Codex),
        ),
        // Said for it, so that the computer starts nothing else than what was checked.
        (lab(), json!({}), Some(Named::Codex)),
    ]
    .into_iter()
    .enumerate()
    {
        let asked = start(whose, &format!("s{n}"), more);
        api.call("chat.start", asked).await.unwrap();
        let started = api.chats.starts().pop().unwrap();
        assert_eq!((started.instance, started.provider), (whose, with));
    }
    // So that nothing but what is asked for refuses it.
    api.switches(true, true).await;
    for (more, refused) in [
        (json!({"provider": "codex", "model": "opus"}), "model"),
        (json!({"provider": "claude", "model": "gpt-5.5"}), "model"),
        (json!({"provider": "gemini"}), "provider"),
        (
            json!({"provider": "claude", "text": "/config"}),
            "terminalMenu",
        ),
    ] {
        let asked = start(account(), "refused", more);
        assert_eq!(api.call("chat.start", asked).await, unsupported(refused));
    }
    assert_eq!(api.chats.starts().len(), 4);
}

#[tokio::test(start_paused = true)]
async fn the_speeds_of_a_model_are_told_and_picked_where_the_phone_knows_codex() {
    let mut shown = desktop();
    shown.modes.tiers = vec![ModelTier {
        id: "priority".to_owned(),
        label: "Fast".to_owned(),
        description: None,
    }];
    shown.modes.tier = Some("priority".to_owned());
    let pick =
        |key: &str, action: Value| json!({"chat": chat_json(), "key": key, "action": action});
    for (feature, knows) in [("crew2", false), ("codex", true)] {
        let (mut api, _) = phone(&[feature]).await;
        api.switches(true, true).await;
        api.chats.show_desktop(Some(shown.clone()));
        let panel = api
            .call("chat.panel", json!({"chat": chat_json()}))
            .await
            .unwrap();
        let modes = panel["modes"].as_object().unwrap();
        assert_eq!(modes.contains_key("tiers"), knows, "{modes:?}");
        assert_eq!(modes.contains_key("tier"), knows, "{modes:?}");

        let fast = pick("k1", json!({"kind": "tier", "tier": "priority"}));
        let standard = pick("k2", json!({"kind": "tier"}));
        if knows {
            api.call("chat.setting", fast).await.unwrap();
            api.call("chat.setting", standard).await.unwrap();
            let asked = |key: &str, tier: &str| {
                let tier = tier.to_owned();
                (key.to_owned(), DesktopAction::SetTier { tier })
            };
            assert_eq!(
                api.chats.doing.controls(),
                [asked("k1", "priority"), asked("k2", "default")]
            );
        } else {
            for wish in [fast, standard] {
                let refused = api.call("chat.setting", wish).await;
                assert_eq!(refused, unsupported("codex"));
            }
            assert_eq!(api.chats.doing.controls(), []);
        }
    }
}

const TOKENS: [&str; 2] = ["The old one", "A new one"];

fn asks_for_a_token(is_secret: bool, options: &[&str]) -> WaitingCard {
    WaitingCard {
        id: "request-1".to_owned(),
        card: Card {
            ask: CardAsk::Question {
                questions: vec![Question {
                    text: "Which token?".to_owned(),
                    header: None,
                    options: options
                        .iter()
                        .map(|label| QuestionOption {
                            label: (*label).to_owned(),
                            description: None,
                        })
                        .collect(),
                    is_multi: false,
                    is_secret,
                }],
                is_in_passing: false,
            },
            state: CardState::Pending,
            words: Vec::new(),
        },
        since: None,
    }
}

#[tokio::test(start_paused = true)]
async fn what_is_said_and_answered_is_checked_by_whom_the_conversation_is_with() {
    for (feature, may_answer) in [("crew2", false), ("codex", true)] {
        let (mut api, _) = phone(&[feature]).await;
        api.switches(true, true).await;
        let mut state = live(PermissionModeId::Default);
        state.provider = Provider::Codex;
        api.chats.set(chat(), state.clone());
        // What opens a screen of Claude Code's is only words there; an older phone sends none.
        let said = command("k1", json!({"kind": "send", "text": "/config"}));
        let said = api.call("chat.command", said).await;
        if may_answer {
            assert!(said.is_ok(), "{said:?}");
        } else {
            assert_eq!(said, at_the_computer());
        }
        // A secret, and what only the person's own words answer.
        let (secret, plain) = (
            asks_for_a_token(true, &TOKENS),
            asks_for_a_token(false, &[]),
        );
        for (key, asked) in [("k2", secret), ("k3", plain)] {
            state.cards = vec![asked];
            api.chats.set(chat(), state.clone());
            let answer = json!({"kind": "answer", "card": "request-1", "answer": {
                "kind": "question", "answers": [{"labels": [], "other": "open sesame"}],
            }});
            let answered = api.call("chat.command", command(key, answer)).await;
            if may_answer {
                assert!(answered.is_ok(), "{key}: {answered:?}");
            } else {
                assert_eq!(answered, unsupported("card"), "{key}");
            }
        }
    }
}

/// What an app from before Codex told the person, before the first message, is that Claude gets
/// their words and pictures: from there none go to Codex, whichever way they are sent, and it
/// says that this is done at the computer.
#[tokio::test(start_paused = true)]
async fn an_older_phone_sends_no_words_or_pictures_to_codex() {
    let send = |more: Value| {
        let mut send = json!({"kind": "send", "text": "go on"});
        let more = more.as_object().unwrap().clone();
        send.as_object_mut().unwrap().extend(more);
        send
    };
    let sent = [
        send(json!({})),
        send(json!({"when": "now"})),
        send(json!({"when": "nextStep"})),
        send(json!({"text": "", "images": ["img-1"]})),
    ];
    let resume = json!({"chat": chat_json(), "key": "r1", "text": "go on"});
    // The scripted service takes none up: it says so of one that got as far.
    let got_there = unsupported("unsupported");
    for (feature, provider, may_send) in [
        ("crew2", Provider::Codex, false),
        ("crew2", Provider::Claude, true),
        ("codex", Provider::Codex, true),
    ] {
        let (mut api, _) = phone(&[feature]).await;
        api.switches(true, true).await;
        let mut state = live(PermissionModeId::Default);
        state.provider = provider;
        api.chats.set(chat(), state);
        for (n, action) in sent.iter().enumerate() {
            let asked = command(&format!("k{n}"), action.clone());
            let told = api.call("chat.command", asked).await;
            if may_send {
                assert!(told.is_ok(), "{feature}, {provider:?}: {told:?}");
            } else {
                assert_eq!(told, at_the_computer(), "{action}");
            }
        }
        let expected = if may_send { sent.len() } else { 0 };
        assert_eq!(api.chats.commands().len(), expected);
        let taken = api.call("chat.resume", resume.clone()).await;
        let expected = if may_send {
            got_there.clone()
        } else {
            at_the_computer()
        };
        assert_eq!(taken, expected, "{feature}, {provider:?}");
    }
}

/// It could say nothing in what it went on to: it is told so before anything is done to the
/// conversation.
#[tokio::test(start_paused = true)]
async fn an_older_phone_goes_on_from_no_copy_of_codexs() {
    let copies = [
        json!({"key": "b1", "kind": "rewind", "from": "u1"}),
        json!({"key": "b2", "kind": "fork", "from": "a1"}),
        json!({"key": "b3", "kind": "duplicate"}),
    ];
    for (feature, provider, may_branch) in [
        ("crew2", Provider::Codex, false),
        ("crew2", Provider::Claude, true),
        ("codex", Provider::Codex, true),
    ] {
        let (mut api, _) = phone(&[feature]).await;
        api.switches(true, true).await;
        let mut state = live(PermissionModeId::Default);
        state.provider = provider;
        api.chats.set(chat(), state);
        for copy in &copies {
            let mut asked = copy.clone();
            asked["chat"] = chat_json();
            let told = api.call("chat.branch", asked).await;
            if may_branch {
                assert!(told.is_ok(), "{feature}, {provider:?}: {told:?}");
            } else {
                assert_eq!(told, at_the_computer(), "{copy}");
            }
        }
        let made = if may_branch { copies.len() } else { 0 };
        assert_eq!(api.chats.doing.branches().len(), made);
    }
}

/// It reads the conversation, answers by what a card offers, says no and stops as before: only
/// what the person writes on a card stays behind.
#[tokio::test(start_paused = true)]
async fn an_older_phone_still_answers_and_stops_codex() {
    let answer =
        |card: &str, answer: Value| json!({"kind": "answer", "card": card, "answer": answer});
    let decides = |more: Value| {
        let mut decides = json!({"kind": "permission"});
        let more = more.as_object().unwrap().clone();
        decides.as_object_mut().unwrap().extend(more);
        answer("request-1", decides)
    };
    let picks = |more: Value| {
        let picks = json!({"kind": "question", "answers": [more]});
        answer("request-2", picks)
    };
    let (mut api, _) = phone(&["crew2"]).await;
    api.switches(true, true).await;
    let mut state = live(PermissionModeId::Default);
    state.provider = Provider::Codex;
    let mut question = asks_for_a_token(false, &TOKENS);
    question.id = "request-2".to_owned();
    state.cards = vec![permission("request-1", "pnpm test"), question];
    api.chats.set(chat(), state);
    let open = api.call("chat.open", json!({"chat": chat_json()})).await;
    assert!(open.is_ok(), "{open:?}");
    let goes = [
        decides(json!({"decision": "allow"})),
        decides(json!({"decision": "deny"})),
        decides(json!({"decision": "deny", "note": " "})),
        picks(json!({"labels": [TOKENS[0]]})),
        json!({"kind": "setModel", "model": "opus"}),
        json!({"kind": "stop"}),
    ];
    for (n, action) in goes.iter().enumerate() {
        let told = api
            .call("chat.command", command(&format!("g{n}"), action.clone()))
            .await;
        assert!(told.is_ok(), "{action}: {told:?}");
    }
    assert_eq!(api.chats.commands().len(), goes.len());
    for (n, action) in [
        decides(json!({"decision": "deny", "note": "use the other branch"})),
        picks(json!({"labels": [], "other": "neither"})),
        picks(json!({"labels": [TOKENS[0]], "other": "but later"})),
    ]
    .into_iter()
    .enumerate()
    {
        let told = api
            .call("chat.command", command(&format!("w{n}"), action.clone()))
            .await;
        assert_eq!(told, unsupported("card"), "{action}");
    }
    assert_eq!(api.chats.commands().len(), goes.len());
}

/// 協作 says to every phone that its members may be Codex: its conversations are written to as
/// before.
#[tokio::test(start_paused = true)]
async fn an_older_phone_writes_to_a_crews_codex_as_before() {
    let (mut api, _) = phone(&["crew2"]).await;
    api.switches(true, true).await;
    let mut state = live(PermissionModeId::Default);
    state.provider = Provider::Codex;
    api.chats.set(chat(), state);
    api.chats.give_to_crew(chat());
    let said = command("k1", json!({"kind": "send", "text": "go on"}));
    api.call("chat.command", said).await.unwrap();
    assert_eq!(api.chats.commands().len(), 1);
}

impl Api {
    /// `whose` conversation with Codex comes to wait on `card`; the notifications the phone got
    /// then.
    async fn notified_of(&mut self, whose: InstanceId, card: WaitingCard) -> Vec<PushMessage> {
        self.notified_of_one_with(Provider::Codex, whose, card)
            .await
    }

    async fn notified_of_one_with(
        &mut self,
        provider: Provider,
        whose: InstanceId,
        card: WaitingCard,
    ) -> Vec<PushMessage> {
        self.call(
            "push.setPrefs",
            json!({"language": "en", "isDetailed": true, "kinds": ["needsYou"]}),
        )
        .await
        .unwrap();
        let state = match &card.card.ask {
            CardAsk::Question { .. } => ConversationState::NeedsAnswer,
            _ => ConversationState::NeedsApproval,
        };
        let listed = |state| ChatListEntry {
            provider: cm_proto::provider::wire(provider),
            ..of_codexs(whose, state)
        };
        let waiting = listed(state);
        let mut stands = live(PermissionModeId::Default);
        stands.provider = provider;
        stands.cards = vec![card];
        self.chats.set(waiting.chat.clone(), stands);
        for entry in [listed(ConversationState::Replying), waiting] {
            self.chats.tell(ChatChange::Listed(Box::new(entry)));
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
        self.idle(Duration::from_secs(6)).await;
        let mut ring = PushKeyRing::new(self.phone.push_key.clone().expect("paired"));
        let pushes = self.harness.server.pushes();
        let opened = pushes.iter().map(|push| ring.open_message(&push.payload));
        opened.map(|message| message.expect("it opens")).collect()
    }
}

/// An older app words what it can by itself, as Claude's; the computer's own sentence says who
/// asks.
#[tokio::test(start_paused = true)]
async fn a_notification_says_who_asks_to_a_phone_that_knows_it() {
    for (feature, provider) in [("crew2", Named::Claude), ("codex", Named::Codex)] {
        let (mut api, _) = phone(&[feature]).await;
        let told = api
            .notified_of(account(), asks_for_a_token(false, &TOKENS))
            .await;
        assert_eq!(told.len(), 1, "{feature}");
        assert_eq!(told[0].provider, provider);
        assert!(told[0].fallback.starts_with("Codex has a question"));
    }
}

/// The computer's own sentences go along by their codes, whoever the conversation is with; to an
/// older app they are only what the card says.
#[tokio::test(start_paused = true)]
async fn a_notification_says_by_codes_what_the_computer_put_on_the_card() {
    let said = "Codex 要连到 example.com（https）。";
    let params = json!({"host": "example.com", "protocol": "https"});
    let words = CardWords {
        code: Some("codex_card_connects".to_owned()),
        params: serde_json::from_value(params).unwrap(),
        text: said.to_owned(),
        place: None,
    };
    let mut asked = permission("request-1", "url: https://example.com");
    if let CardAsk::Permission { description, .. } = &mut asked.card.ask {
        *description = Some(said.to_owned());
    }
    asked.card.words = vec![words.clone()];
    for provider in [Provider::Codex, Provider::Claude] {
        for (feature, told) in [("crew2", vec![]), ("codex", vec![words.clone()])] {
            let (mut api, _) = phone(&[feature]).await;
            let messages = api
                .notified_of_one_with(provider, account(), asked.clone())
                .await;
            let [message] = messages.as_slice() else {
                panic!("{feature}: {messages:?}");
            };
            assert_eq!(message.words, told, "{feature}");
            let Some(PushMessageDetail::Command { explanation, .. }) = &message.detail else {
                panic!("{feature}: {message:?}");
            };
            assert_eq!(explanation.text, said);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn of_an_account_with_codex_alone_only_a_phone_that_knows_it_is_notified() {
    for (feature, times) in [("crew2", 0), ("codex", 1)] {
        let (mut api, _) = phone(&[feature]).await;
        let told = api
            .notified_of(lab(), permission("request-1", "pnpm test"))
            .await;
        assert_eq!(told.len(), times, "{feature}");
        assert!(told.iter().all(|message| message.provider == Named::Codex));
    }
}
