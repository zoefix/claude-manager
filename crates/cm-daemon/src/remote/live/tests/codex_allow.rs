//! 允許 for what Codex asks (`push/allow.rs`), one kind of request at a time: a notification
//! offers it beside the whole of what is asked, the lock screen only for a plain command in the
//! conversation's own folder. An app from before Codex reads what it always would.

use cm_chat_proto::{CardAsk, CardWords};
use cm_remote::push_limits::MAX_EXPLANATION_LEN;
use cm_remote::{PushMessageDetail, PushText};
use pretty_assertions::assert_eq;

use super::*;
use crate::remote::api::WaitingCard;
use crate::remote::testing::chats::FOLDER;

/// What a card says line by line: the code, empty for words of Codex's own, and the text.
type Lines<'a> = &'a [(&'a str, &'a str)];

/// A request as Codex's card has it; `detail` is all it was given.
fn asks(detail: &str, lines: Lines<'_>) -> WaitingCard {
    let mut asked = permission("request-1", detail);
    if let CardAsk::Permission { description, .. } = &mut asked.card.ask {
        let said: Vec<&str> = lines.iter().map(|(_, text)| *text).collect();
        *description = Some(said.join("\n")).filter(|text| !text.is_empty());
    }
    let words = lines.iter().map(|(code, text)| CardWords {
        code: Some((*code).to_owned()).filter(|code| !code.is_empty()),
        text: (*text).to_owned(),
        ..CardWords::default()
    });
    asked.card.words = words.collect();
    asked
}

fn in_its_folder(command: &str) -> String {
    format!("{command}\n\ncwd: {FOLDER}")
}

struct Told {
    notified: PushMessage,
    on_lock_screen: bool,
}

impl Told {
    /// Whether 允許 is on the notification, and on the lock screen.
    fn may_allow(&self) -> (bool, bool) {
        (self.notified.actions.allow, self.on_lock_screen)
    }

    /// The command as the notification has it, and whether there is more to read.
    fn command(&self) -> (&str, bool) {
        let Some(PushMessageDetail::Command { command, .. }) = &self.notified.detail else {
            panic!("not a command: {:?}", self.notified);
        };
        let PushText { text, is_cut } = command;
        (text, *is_cut)
    }
}

/// What a phone whose app does `feature` is told once Codex waits on `card`.
async fn phone_told(feature: &str, card: &WaitingCard) -> Told {
    let mut api = detailed().await;
    api.call(
        "computer.get",
        json!({"chat": {"protocol": 1}, "features": [feature]}),
    )
    .await
    .unwrap();
    let mut state = live(PermissionModeId::Default);
    state.provider = cm_model::Provider::Codex;
    state.status.state = ConversationState::NeedsApproval;
    state.cards = vec![card.clone()];
    api.chats.set(chat(), state);
    let mut listed = entry(ConversationState::NeedsApproval, false);
    listed.provider = Provider::Codex;
    api.chats.tell(ChatChange::Listed(Box::new(listed)));
    api.idle(Duration::from_secs(8)).await;

    let notified = api.approval();
    let need = api.last_summary().y.expect("a need");
    assert!(notified.actions.deny && need.act & LIVE_ACT_DENY != 0);
    let on_lock_screen = need.act & LIVE_ACT_ALLOW != 0;
    let seen = on_lock_screen.then(|| SeenDigest::of(&notified).to_hex());
    assert_eq!(need.ans.expect("how to answer").s, seen);
    Told {
        notified,
        on_lock_screen,
    }
}

#[tokio::test(start_paused = true)]
async fn a_plain_command_in_the_conversations_folder_may_be_allowed_from_both() {
    let begins = "如果选「始终允许」：以后开头是「pnpm test」的命令都不再问。";
    let same = "如果选「始终允许」：以后一模一样的命令都不再问。";
    let cases: [Lines<'_>; 4] = [
        &[],
        &[("codex_card_rule_prefix", begins)],
        &[("codex_card_rule_same", same)],
        &[
            ("codex_card_runs", "子代理「Ada」要跑一条命令。"),
            ("codex_card_rule_prefix", begins),
        ],
    ];
    for lines in cases {
        let card = asks(&in_its_folder("pnpm test"), lines);
        let newer = phone_told("codex", &card).await;
        assert_eq!(newer.may_allow(), (true, true), "{lines:?}");
        assert_eq!(newer.command(), ("pnpm test", false));

        let older = phone_told("crew2", &card).await;
        assert_eq!(older.may_allow(), (false, false), "{lines:?}");
        assert_eq!(older.command(), ("pnpm test", true));
        assert_eq!(older.notified.words, []);
    }
}

#[tokio::test(start_paused = true)]
async fn a_command_in_any_other_folder_is_allowed_in_the_app() {
    for folder in ["/Users/me/app/web", "/Users/me", "/Users/me/app2", "/"] {
        let card = asks(&format!("pnpm test\n\ncwd: {folder}"), &[]);
        for feature in ["crew2", "codex"] {
            let told = phone_told(feature, &card).await;
            assert_eq!(told.may_allow(), (false, false), "{folder}");
            assert_eq!(told.command(), ("pnpm test", true));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_host_to_reach_is_read_before_it_is_allowed() {
    let connects: Lines<'_> = &[("codex_card_connects", "Codex 要连到 example.com（https）。")];
    let host = asks("https://example.com", connects);
    for feature in ["crew2", "codex"] {
        let told = phone_told(feature, &host).await;
        assert_eq!(told.may_allow(), (true, false), "{feature}");
    }
    let both = format!("{}\nurl: example.com", in_its_folder("curl example.com"));
    let told = phone_told("codex", &asks(&both, connects)).await;
    assert_eq!(told.may_allow(), (false, false));
}

#[tokio::test(start_paused = true)]
async fn more_than_a_plain_command_may_do_is_read_before_it_is_allowed() {
    let more = (
        "codex_card_more_permissions",
        "这条命令还要更多权限，列在下面。",
    );
    let listed = format!("make\n\nadditionalPermissions: {{}}\ncwd: {FOLDER}");
    let told = phone_told("codex", &asks(&listed, &[more])).await;
    assert_eq!(told.may_allow(), (false, false));

    let again = "这条命令被 Codex 自己的限制挡住了，没有跑成。这次会不受限制地再跑一次。";
    // Nothing else says so where a command is to run without limits the first time.
    let why = "Codex 说：「May I write outside the folder?」";
    for line in [
        more,
        ("codex_card_outside_sandbox", again),
        ("codex_card_reason", why),
    ] {
        let card = asks(&in_its_folder("make"), &[line]);
        let told = phone_told("codex", &card).await;
        assert_eq!(told.may_allow(), (true, false), "{line:?}");
        assert_eq!(told.notified.words, card.card.words);
    }
}

#[tokio::test(start_paused = true)]
async fn what_is_typed_into_an_open_terminal_is_read_before_it_is_allowed() {
    let types: Lines<'_> = &[("codex_card_types", "Codex 要往开着的终端（bash）里打字。")];
    for (typed, may_allow) in [("y", (true, false)), ("y\n", (false, false))] {
        let command = format!("write_stdin --session-id 7 '{typed}'");
        let told = phone_told("codex", &asks(&in_its_folder(&command), types)).await;
        assert_eq!(told.may_allow(), may_allow, "{typed:?}");
    }
}

/// Whatever a later version of Codex asks is not allowed unread.
#[tokio::test(start_paused = true)]
async fn what_this_version_does_not_know_is_read_before_it_is_allowed() {
    let cases: [Lines<'_>; 3] = [
        &[("codex_card_later", "以后才有的一种请求。")],
        &[("", "kind: runLater")],
        &[
            ("codex_card_runs", "子代理要跑一条命令。"),
            ("", "Its own words."),
        ],
    ];
    for lines in cases {
        let told = phone_told("codex", &asks(&in_its_folder("ls"), lines)).await;
        assert_eq!(told.may_allow(), (true, false), "{lines:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn what_was_cut_is_allowed_in_the_app() {
    // A line that says nothing more of a plain command, but not all of which is there.
    let long = "如".repeat(MAX_EXPLANATION_LEN);
    let card = asks(&in_its_folder("ls"), &[("codex_card_rule_prefix", &long)]);
    let told = phone_told("codex", &card).await;
    assert_eq!(told.may_allow(), (false, false));

    // The sentence fits, its code does not: quotes take twice the room there.
    let quotes = "\"".repeat(480);
    let command = "x".repeat(480);
    let mut card = asks(&in_its_folder(&command), &[("codex_card_reason", &quotes)]);
    let params = json!({ "reason": quotes });
    card.card.words[0].params = serde_json::from_value(params).unwrap();
    let told = phone_told("codex", &card).await;
    assert_eq!(told.may_allow(), (false, false));
    assert_eq!(told.command(), (command.as_str(), false));
    assert_eq!(told.notified.words, []);
}
