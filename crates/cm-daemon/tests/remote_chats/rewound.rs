//! What a phone's going back in a conversation leaves in its account's list, the whole way
//! (`remote.md`, 第二期契約, `chat.branch`): the person's own title and the pin go on with the
//! copy that took its place, and the one from before is marked, once, in the app's language. A
//! rewind that comes to nothing changes neither.

use std::time::Duration;

use cm_model::LanguagePreference;
use cm_proto::{
    ConversationLabel, InstanceTarget, PinConversation, PreferencesPatch, RenameConversation,
    method,
};
use cm_remote::api::ApiError;
use serde_json::json;

use crate::accounts::{account, record, synced};
use crate::common::canonical;
use crate::doing::{COPY, answer_bridge, answer_nth, declare, message_id, recorded};
use crate::real_plugin::allow_full_access;
use crate::resumed::{host_of, phone_starts, resume, turn};
use crate::setup::{Computer, PhoneLink};
use crate::support::{WAIT, commands_until};
use crate::terminal::typed_until;

/// In the account's list with a record of its own, and gone back in there.
const LEFT: &str = "0bad0000-1111-4222-8333-444455557777";
const OTHER: &str = "0bad0000-1111-4222-8333-444455558888";

/// The person's titles and pins in the account's list.
pub async fn labels(computer: &Computer) -> Vec<ConversationLabel> {
    let client = &computer.served.run.client;
    let kept = client
        .call::<method::ConversationsLabels>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap();
    kept.labels
}

/// The title the person gave `session`, and whether it is pinned.
pub async fn label_of(computer: &Computer, session: &str) -> (Option<String>, bool) {
    labels(computer)
        .await
        .into_iter()
        .find(|label| label.session == session)
        .map_or((None, false), |label| (label.title, label.pinned))
}

pub async fn name(computer: &Computer, session: &str, title: &str) {
    let client = &computer.served.run.client;
    client
        .call::<method::ConversationsRename>(RenameConversation {
            instance: "Work".into(),
            session: session.into(),
            title: Some(title.into()),
        })
        .await
        .unwrap();
}

pub async fn pin(computer: &Computer, session: &str) {
    let client = &computer.served.run.client;
    client
        .call::<method::ConversationsPin>(PinConversation {
            instance: "Work".into(),
            session: session.into(),
            pinned: true,
        })
        .await
        .unwrap();
}

pub async fn in_simplified_chinese(computer: &Computer) {
    let client = &computer.served.run.client;
    client
        .call::<method::PrefsUpdate>(PreferencesPatch {
            language: Some(LanguagePreference::ZhCn),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap();
}

/// Waits until the phone's list calls `session` by `title`.
async fn listed_as(phone: &mut PhoneLink, session: &str, title: &str) {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let list = phone.call("chat.list", json!({})).await.unwrap();
        let is_listed = list["live"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["chat"]["session"] == session && entry["title"] == title);
        if is_listed {
            return;
        }
        assert!(tokio::time::Instant::now() < deadline, "{list}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The phone takes [`LEFT`] up with "carry on", called `title` by the person if by any, and goes
/// back to before that: [`COPY`] takes its place. By itself the list calls it by its first
/// message, and what runs it by the first one since.
async fn goes_back_in_one_called(title: Option<&str>) -> Computer {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    allow_full_access(&computer, &phone).await;
    declare(&mut phone).await;
    in_simplified_chinese(&computer).await;
    let run = &computer.served.run;
    let work = account(&run.client, "Work").await;
    synced(&run.client, work).await;
    let library = run.daemon.home().join(".claude").join("projects");
    let folder = canonical(run.project.path()).to_str().unwrap().to_owned();
    record(&library, &folder, LEFT, "cli");
    if let Some(title) = title {
        name(&computer, LEFT, title).await;
    }

    let chat = json!({"instance": work.to_string(), "session": LEFT});
    phone
        .call("chat.resume", resume(&chat, "p-left", "carry on"))
        .await
        .unwrap();
    let host = host_of(&computer, LEFT).await.id;
    computer.served.hello(&host, 1, LEFT).await;
    commands_until(&run.bridge(&host), |command| {
        command["type"] == "fill_prompt"
    })
    .await;
    // Its turn comes of its Enter, a moment after the box is filled.
    typed_until(&computer, 1, b"\r").await;
    turn(&computer, &host, LEFT, "t1", "carry on", "Back at it.");
    recorded(&computer, &host, &chat, "carry on").await;
    let by_itself = format!("about {LEFT}");
    listed_as(&mut phone, LEFT, title.unwrap_or(&by_itself)).await;

    let from = message_id(&mut phone, &chat, "carry on").await;
    let rewind = json!({"chat": chat, "key": "b1", "kind": "rewind", "from": from});
    let copied = json!({"type": "session_copied", "id": COPY, "prompt": "carry on", "images": 0});
    let (branched, _) = tokio::join!(
        phone.call("chat.branch", rewind),
        answer_bridge(&computer, &host, "copy_session", copied)
    );
    assert_eq!(branched.unwrap()["chat"]["session"], COPY);
    computer
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn going_back_takes_the_persons_title_and_the_pin_along_and_marks_the_one_from_before() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    allow_full_access(&computer, &phone).await;
    in_simplified_chinese(&computer).await;
    let (host, chat) = phone_starts(&computer, &mut phone, None).await;
    declare(&mut phone).await;
    recorded(&computer, &host, &chat, "start from the phone").await;
    let from = message_id(&mut phone, &chat, "start from the phone").await;
    let rewind = |key: &str| json!({"chat": chat, "key": key, "kind": "rewind", "from": from});
    let left = chat["session"].as_str().unwrap();
    name(&computer, left, "登录页").await;
    pin(&computer, left).await;
    // What the one from before would be called is taken.
    name(&computer, OTHER, "（回退前）登录页").await;
    let before = labels(&computer).await;

    let failed = json!({"type": "history_failed"});
    let (refused, _) = tokio::join!(
        phone.call("chat.branch", rewind("b1")),
        answer_bridge(&computer, &host, "copy_session", failed)
    );
    assert_eq!(refused, Err(ApiError::Internal));
    assert_eq!(labels(&computer).await, before, "nobody went back");

    // Nothing came before the message: the copy is a new conversation, which Claude Code has no
    // record of yet.
    let copied = json!({"type": "session_copied", "id": null,
        "prompt": "start from the phone", "images": 0});
    let (branched, _) = tokio::join!(
        phone.call("chat.branch", rewind("b2")),
        answer_nth(&computer, &host, "copy_session", 2, copied)
    );
    let branched = branched.unwrap();
    let copy = branched["chat"]["session"].as_str().unwrap();
    assert_ne!(copy, left);
    assert_eq!(
        label_of(&computer, copy).await,
        (Some("登录页".to_owned()), true)
    );
    assert_eq!(
        label_of(&computer, left).await,
        (Some("（回退前 2）登录页".to_owned()), false)
    );
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_title_of_the_persons_the_one_from_before_is_marked_by_the_lists_own() {
    let computer = goes_back_in_one_called(None).await;
    assert_eq!(
        label_of(&computer, LEFT).await,
        (Some(format!("（回退前）about {LEFT}")), false)
    );
    assert_eq!(label_of(&computer, COPY).await, (None, false));
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_an_earlier_rewind_marked_stays_as_it_is_and_its_copy_goes_without_the_mark() {
    let by_the_list = format!("（倒回前）about {LEFT}");
    for (title, copys) in [
        ("(Before rewind 2) 登录页", Some("登录页")),
        // Behind these marks is no title of the person's: the copy goes by its own as well.
        (by_the_list.as_str(), None),
        ("（巻き戻し前）carry on", None),
    ] {
        let computer = goes_back_in_one_called(Some(title)).await;
        assert_eq!(
            label_of(&computer, LEFT).await,
            (Some(title.to_owned()), false)
        );
        assert_eq!(
            label_of(&computer, COPY).await,
            (copys.map(str::to_owned), false),
            "{title}"
        );
        computer.served.stop().await;
    }
}
