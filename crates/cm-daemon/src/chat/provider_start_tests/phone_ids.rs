//! The id a phone is answered with as it begins a conversation with Codex, copies one with either
//! or takes one up (`phone_ids.rs`), or why Codex would not have it, and what it hears of one it
//! opened by another. One that is still being let go is taken up after that.

use cm_proto::chat::ChatCommand;
use pretty_assertions::assert_eq;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use super::*;
use crate::chat::phone_ids::named_by;
use crate::chat::{BranchWay, Branched, PhoneBranch, Watch};

type Answer = JoinHandle<Result<ChatStarted, ApiError>>;

/// A phone starts one with Codex, and waits for its answer.
fn begin(lab: &Lab, key: &str, images: &[String]) -> Answer {
    let start: StartChat = serde_json::from_value(json!({
        "instance": ACCOUNT,
        "folder": FOLDER,
        "key": key,
        "text": "Hello",
        "images": images,
        "mode": "default",
        "provider": "codex",
    }))
    .unwrap();
    let service = Arc::clone(&lab.chat);
    let viewer = phone(&[Capability::Codex]);
    tokio::spawn(async move { service.start_for_phone(&viewer, start, None).await })
}

/// The `nth` conversation with Codex that was started, once it runs.
async fn started(lab: &Lab, nth: usize) -> ScriptedConversation {
    let runs = async {
        loop {
            let lives = lab.chat.lives();
            let hosts = lives.iter().map(|live| live.host.id.clone());
            let mut running: Vec<_> = hosts
                .filter_map(|host| lab.codex.runners.conversation(&host))
                .collect();
            if lab.codex.handed().len() > nth
                && let Some(newest) = running.pop()
                && running.is_empty()
            {
                return newest;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(PATIENCE, runs).await.unwrap()
}

async fn answer(waiting: Answer) -> Result<ChatStarted, ApiError> {
    tokio::time::timeout(PATIENCE, waiting)
        .await
        .unwrap()
        .unwrap()
}

/// A phone copies all of `ONE`, and waits for its answer.
fn copy(lab: &Lab) -> JoinHandle<Result<Branched, ApiError>> {
    let service = Arc::clone(&lab.chat);
    tokio::spawn(async move {
        let copy = PhoneBranch {
            chat: chat(ONE),
            way: BranchWay::Duplicate,
            from: None,
        };
        let default = Box::new(|_| PermissionModeId::Default);
        service.branch_for_phone(copy, default).await
    })
}

/// What runs the copy, once anything of `side` does.
async fn runs_copy(lab: &Lab, side: &Side) -> ScriptedConversation {
    let runs = async {
        loop {
            let lives = lab.chat.lives();
            if let Some(copy) = lives.iter().find(|live| live.stand_in.is_some()) {
                return side.runners.conversation(&copy.host.id).unwrap();
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(PATIENCE, runs).await.unwrap()
}

/// Its Claude Code is up and says which conversation it has open.
fn hello_in(session: &str) -> [Value; 2] {
    let [ready, mut hello] = ready_and_hello();
    hello["session"] = json!(session);
    [ready, hello]
}

/// The person says `words` in the conversation.
fn say(program: &ScriptedConversation, words: &str) {
    let user = json!({"kind": "user", "text": words, "origin": "terminal", "images": 0});
    program.line(json!({"type": "event", "event": user}));
}

/// What `watch` is given until it is shown `words`: the ids it was told to follow.
async fn until_shown(watch: &mut Watch, words: &str) -> Vec<ChatRef> {
    let shown = async {
        let mut followed = Vec::new();
        loop {
            match watch.next().await.unwrap() {
                ChatPush::Followed { chat } => followed.push(chat),
                ChatPush::Events(batch) if format!("{batch:?}").contains(words) => return followed,
                _ => {}
            }
        }
    };
    tokio::time::timeout(PATIENCE, shown).await.unwrap()
}

async fn until(is_so: impl Fn() -> bool) {
    let so = async {
        while !is_so() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(PATIENCE, so).await.unwrap();
}

/// The ids lists say the conversation had before `session`: a phone that has one is led on by it.
fn listed_before(lab: &Lab, session: &str) -> Vec<String> {
    let listed = lab.chat.live_everywhere();
    let entry = listed.iter().find(|entry| entry.chat == chat(session));
    entry.expect("it is listed").previous.clone()
}

/// Waits until the conversation is found by `session`.
async fn until_found(lab: &Lab, session: &str) {
    until(|| lab.chat.live(&chat(session)).is_ok()).await;
}

async fn until_none_runs(lab: &Lab) {
    until(|| lab.chat.lives().is_empty()).await;
}

fn take_up(chat: ChatRef) -> PhoneTakeUp {
    PhoneTakeUp {
        chat,
        key: "k9".to_owned(),
        text: "Go on".to_owned(),
        images: Vec::new(),
    }
}

fn says(chat: &ChatRef, key: &str) -> ChatCommand {
    let send = json!({"kind": "send", "text": "Go on"});
    serde_json::from_value(json!({"chat": chat, "key": key, "action": send})).unwrap()
}

fn whole(chat: &ChatRef) -> OpenChat {
    OpenChat {
        chat: chat.clone(),
        epoch: None,
        after: None,
    }
}

#[tokio::test]
async fn a_start_is_answered_by_the_id_codex_gave_it() {
    let lab = Lab::new(Account::with(BOTH));
    let first = begin(&lab, "k1", &[]);
    let program = started(&lab, 0).await;
    // Sent again before it was answered.
    let again = begin(&lab, "k1", &[]);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!first.is_finished() && !again.is_finished());
    program.named(ONE);
    for waiting in [first, again] {
        assert_eq!(answer(waiting).await.unwrap().chat, chat(ONE));
    }
    assert!(listed_before(&lab, ONE).is_empty(), "nobody has another");

    // Sent again once nothing runs it any more.
    lab.live(&chat(ONE)).runner.close().await;
    until_none_runs(&lab).await;
    let late = answer(begin(&lab, "k1", &[])).await.unwrap();
    assert_eq!(late.chat, chat(ONE));
    assert_eq!(lab.codex.handed().len(), 1, "it was started once");
}

#[tokio::test]
async fn one_codex_refuses_is_gone_and_can_be_begun_again() {
    let lab = Lab::new(Account::with(BOTH));
    let picture = STANDARD.encode(b"\x89PNG\r\n\x1a\nas it was sent");
    let instance = chat(ONE).instance;
    let kept = lab.chat.images.add(instance, &picture, None, None, None);
    let images = [kept.unwrap().image.id];

    let waiting = begin(&lab, "k1", &images);
    let program = started(&lab, 0).await;
    let why = ApiError::new(ErrorCode::CodexSignedOut, "nobody is signed in to Codex");
    lab.live(&program.chat()).host.refuse_bridge(why.clone());
    program.ended();
    assert_eq!(answer(waiting).await.unwrap_err(), why);
    assert!(lab.hosts().await.is_empty());
    assert_eq!(lab.listed().await, BTreeSet::new());

    // The same start, its picture with it, once somebody signed in.
    let waiting = begin(&lab, "k1", &images);
    started(&lab, 1).await.named(ONE);
    assert_eq!(answer(waiting).await.unwrap().chat, chat(ONE));
}

#[tokio::test]
async fn one_that_ends_without_a_word_says_that_codex_failed() {
    let lab = Lab::new(Account::with(BOTH));
    let waiting = begin(&lab, "k1", &[]);
    started(&lab, 0).await.ended();
    let refused = answer(waiting).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::CodexServerFailed, "{refused:?}");
    assert!(lab.hosts().await.is_empty());
}

/// As where the account's Linux takes long to start.
#[tokio::test(start_paused = true)]
async fn one_not_named_in_time_is_answered_as_it_goes_by_and_goes_on() {
    let lab = Lab::new(Account::with(BOTH));
    let waiting = begin(&lab, "k1", &[]);
    let program = started(&lab, 0).await;
    let stand_in = program.chat();
    let answered = waiting.await.unwrap().unwrap().chat;
    assert_eq!(answered, stand_in);

    let viewer = phone(&[Capability::Codex]);
    let mut watch = lab.chat.open(viewer, whole(&stand_in)).await.unwrap();
    program.named(ONE);
    say(&program, "first words");
    assert_eq!(until_shown(&mut watch, "first words").await, []);
    until_found(&lab, ONE).await;
    let same = lab.live(&stand_in);
    assert!(Arc::ptr_eq(&same, &lab.live(&chat(ONE))));
    assert_eq!(listed_before(&lab, ONE), [stand_in.session]);
    let later = answer(begin(&lab, "k1", &[])).await.unwrap();
    assert_eq!(later.chat, chat(ONE), "it has its name by now");
}

/// Its server may lose it before anything was said in it, and make another.
#[tokio::test]
async fn a_phone_goes_on_with_what_it_opened_whatever_codex_names_it() {
    let lab = Lab::new(Account::with(BOTH));
    let tab = lab.tab(Codex).await;
    let stand_in = lab.start_in(&tab, json!({})).await.unwrap().chat;
    let program = lab.codex.runners.find(&stand_in).unwrap();
    program.named(ONE);
    until_found(&lab, ONE).await;
    let mut watches = Vec::new();
    for viewer in [phone(&[Capability::Codex]), window()] {
        watches.push(lab.chat.open(viewer, whole(&chat(ONE))).await.unwrap());
    }
    let ChatOpened::Snapshot(first) = watches[0].opened.clone() else {
        panic!("not a snapshot: {:?}", watches[0].opened);
    };
    program.named(TWO);
    say(&program, "first words");
    assert_eq!(until_shown(&mut watches[0], "first words").await, []);
    until_found(&lab, TWO).await;

    // Opened again from where it was, by whichever id: nothing is missed, then or later.
    for (viewer, known) in [
        (phone(&[Capability::Codex]), chat(ONE)),
        (phone(&[Capability::Codex]), stand_in),
        (window(), chat(ONE)),
    ] {
        let from_there = OpenChat {
            chat: known.clone(),
            epoch: Some(first.epoch.clone()),
            after: Some(first.next - 1),
        };
        let mut watch = lab.chat.open(viewer, from_there).await.unwrap();
        assert!(
            format!("{:?}", watch.opened).contains("first words"),
            "{known:?}: {:?}",
            watch.opened
        );
        let words = format!("said to {}", known.session);
        say(&program, &words);
        assert_eq!(until_shown(&mut watch, &words).await, [], "{known:?}");
    }
}

#[tokio::test]
async fn words_sent_by_any_id_codex_gave_it_go_into_it() {
    let lab = Lab::new(Account::with(BOTH));
    let tab = lab.tab(Codex).await;
    let stand_in = lab.start_in(&tab, json!({})).await.unwrap().chat;
    let program = lab.codex.runners.find(&stand_in).unwrap();
    for given in [ONE, TWO] {
        program.named(given);
        until_found(&lab, given).await;
    }
    let mut keys = Vec::new();
    for known in [stand_in, chat(ONE), chat(TWO)] {
        for viewer in [phone(&[Capability::Codex]), window()] {
            let key = format!("k{}", keys.len());
            let sent = lab.chat.command(&viewer, says(&known, &key)).await;
            assert!(sent.is_ok(), "{known:?} from {viewer:?}: {sent:?}");
            keys.push(key);
        }
    }
    let waiting = lab.live(&chat(TWO)).runner.waiting().await.unwrap();
    let came: Vec<String> = waiting.into_iter().map(|message| message.key).collect();
    assert_eq!(came, keys);
}

#[tokio::test]
async fn a_copy_is_answered_by_the_id_it_was_given() {
    for provider in Provider::ALL {
        let account = Account::with(BOTH);
        let lab = Lab::new(match provider {
            Claude => account,
            Codex => account.whose_codex_listed(ONE),
        });
        let side = match provider {
            Claude => &lab.claude,
            Codex => &lab.codex,
        };
        let tab = lab.tab(provider).await;
        let asked = json!({"resume": {"session": ONE}});
        lab.start_in(&tab, asked).await.unwrap();
        let copying = copy(&lab);
        let program = runs_copy(&lab, side).await;
        match provider {
            Claude => program.lines(hello_in(TWO)),
            Codex => program.named(TWO),
        }
        let copied = tokio::time::timeout(PATIENCE, copying).await.unwrap();
        let copied = copied.unwrap().unwrap();
        assert_eq!(copied.chat, chat(TWO), "{provider:?}");
        assert!(copied.left.is_none());
        assert!(listed_before(&lab, TWO).is_empty(), "{provider:?}");
        assert_eq!(side.handed().last(), Some(&with(provider, forked(ONE))));
    }
}

/// Its original would be gone for a copy that may never be.
#[tokio::test(start_paused = true)]
async fn a_copy_takes_no_place_before_codex_named_it() {
    for takes_place in [true, false] {
        let lab = Lab::new(Account::with(BOTH));
        let tab = lab.tab(Codex).await;
        let stand_in = lab.start_in(&tab, json!({})).await.unwrap().chat;
        let live = lab.live(&stand_in);
        let id = lab.chat.id_of_copy(&live, named_by(), takes_place).await;
        if takes_place {
            assert_eq!(id.unwrap_err().code, ErrorCode::CodexServerFailed);
        } else {
            assert_eq!(id.unwrap(), stand_in);
        }
        assert_eq!(lab.hosts().await.is_empty(), takes_place);
    }
}

/// Its Claude Code is slow to come up, or ended as it did: the phone is answered all the same,
/// and nothing is let go of.
#[tokio::test(start_paused = true)]
async fn a_copy_claude_has_yet_to_name_is_answered_as_it_goes_by() {
    let lab = Lab::new(Account::with(BOTH));
    let tab = lab.tab(Claude).await;
    let asked = json!({"resume": {"session": ONE, "isFork": true}});
    let stand_in = lab.start_in(&tab, asked).await.unwrap().chat;
    let live = lab.live(&stand_in);
    assert!(live.is_stand_in(&stand_in));
    for has_ended in [false, true] {
        if has_ended {
            lab.claude.runners.find(&stand_in).unwrap().ended();
        }
        let asked = Instant::now();
        let id = lab.chat.id_of_copy(&live, named_by(), false).await;
        assert_eq!(id.unwrap(), stand_in);
        // It waits no longer than a phone does.
        assert_eq!(asked.elapsed().as_secs(), if has_ended { 0 } else { 20 });
        assert_eq!(lab.hosts().await.len(), 1);
    }
}

/// As where the account's Linux takes long to start. Until the phone reads its list, nobody tells
/// it of the other id.
#[tokio::test(start_paused = true)]
async fn a_phone_goes_on_with_a_copy_claude_named_after_it_was_answered() {
    let lab = Lab::new(Account::with(BOTH));
    let tab = lab.tab(Claude).await;
    let asked = json!({"resume": {"session": ONE}});
    lab.start_in(&tab, asked).await.unwrap();
    let stand_in = copy(&lab).await.unwrap().unwrap().chat;
    let program = runs_copy(&lab, &lab.claude).await;
    assert_eq!(program.chat(), stand_in);
    let opening = lab.chat.open(phone(&[]), whole(&stand_in));
    let mut watch = opening.await.unwrap();

    program.lines(hello_in(TWO));
    say(&program, "first words");
    assert_eq!(until_shown(&mut watch, "first words").await, []);
    let words = says(&stand_in, "k1");
    lab.chat.command(&phone(&[]), words).await.unwrap();
    // A window followed it to its own id, and is told so.
    let words = says(&stand_in, "k2");
    let refused = lab.chat.command(&window(), words).await.unwrap_err();
    assert_eq!(refused.param("reason"), Some("otherChat"));

    let now = || lab.chat.id_now(account(), stand_in.session.clone());
    assert_eq!(now(), TWO);
    let own = lab.live(&lab.chat.resolve(&stand_in));
    assert!(Arc::ptr_eq(&own, &lab.live(&chat(TWO))));
    assert_eq!(listed_before(&lab, TWO), [stand_in.session.as_str()]);
    for live in lab.chat.lives() {
        live.runner.close().await;
    }
    until_none_runs(&lab).await;
    assert_eq!(now(), TWO, "found by that once nothing runs it");
}

/// Claude Code knows a copy by its own id alone, and the phone calls it what it was answered.
#[tokio::test]
async fn a_copy_that_ended_is_taken_up_by_the_id_claude_gave_it() {
    let lab = Lab::new(Account::with(BOTH));
    let tab = lab.tab(Claude).await;
    let asked = json!({"resume": {"session": ONE, "isFork": true}});
    let stand_in = lab.start_in(&tab, asked).await.unwrap().chat;
    let program = lab.claude.runners.find(&stand_in).unwrap();
    program.lines(hello_in(TWO));
    until_found(&lab, TWO).await;
    program.ended();
    let default = Box::new(|_| PermissionModeId::Default);
    let asked = take_up(stand_in.clone());
    let taken = lab
        .chat
        .take_up_for_phone(&phone(&[]), asked, default)
        .await;
    let TakenUp::Started { chat: now, .. } = taken.unwrap() else {
        panic!("nothing ran it");
    };
    assert_eq!(now, chat(TWO));
    let handed = lab.claude.handed();
    assert_eq!(handed.last(), Some(&with(Claude, taken_up(TWO))));
    assert!(Arc::ptr_eq(
        &lab.live(&now),
        &lab.live(&lab.chat.resolve(&stand_in))
    ));
}

/// Codex may have lost it with its Linux: the phone is answered by the id it has now.
#[tokio::test]
async fn one_nothing_was_said_in_is_taken_up_by_the_id_codex_gives_it_now() {
    let lab = Lab::new(Account::with(BOTH));
    let tab = lab.tab(Codex).await;
    let stand_in = lab.start_in(&tab, json!({})).await.unwrap().chat.session;
    tab.rename_chat(chat(ONE));
    let kept = SavedConversation {
        chats: vec![ONE.to_owned()],
        is_blank: true,
        ..saved(Codex, begun(&stand_in))
    };
    persist::save(&tab.folder, &kept).unwrap();
    until_recorded(&tab, ONE).await;

    let lab = lab.restarted();
    let service = Arc::clone(&lab.chat);
    let taking_up = tokio::spawn(async move {
        let viewer = phone(&[Capability::Codex]);
        let default = Box::new(|_| PermissionModeId::Default);
        let asked = take_up(chat(ONE));
        service.take_up_for_phone(&viewer, asked, default).await
    });
    let program = started(&lab, 0).await;
    program.named(TWO);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!taking_up.is_finished(), "Codex has yet to open it");
    program.lines(ready_and_hello());
    let taken = tokio::time::timeout(PATIENCE, taking_up).await.unwrap();
    let TakenUp::Started { chat: now, .. } = taken.unwrap().unwrap() else {
        panic!("nothing ran it");
    };
    assert_eq!(now, chat(TWO));
}

/// As a phone has the stand-in's still that it was answered with.
#[tokio::test]
async fn one_that_ended_is_found_by_the_ids_it_had_before() {
    let lab = Lab::new(Account::with(BOTH).whose_codex_listed(TWO));
    let tab = lab.tab(Codex).await;
    let stand_in = lab.start_in(&tab, json!({})).await.unwrap().chat;
    let program = lab.codex.runners.find(&stand_in).unwrap();
    program.named(ONE);
    until_found(&lab, ONE).await;
    program.named(TWO);
    until_found(&lab, TWO).await;
    let kept = SavedConversation {
        chats: vec![TWO.to_owned()],
        resume: Some(TWO.to_owned()),
        ..saved(Codex, begun(&stand_in.session))
    };
    persist::save(&tab.folder, &kept).unwrap();
    tab.account_ended(NoticeCode::InstanceStopping);
    until_none_runs(&lab).await;

    for former in [&stand_in, &chat(ONE)] {
        assert_eq!(lab.chat.resolve(former), chat(TWO));
        assert_eq!(lab.chat.provider_of_chat(former).await, Codex);
        assert_eq!(lab.chat.resume_block(former).await, None);
    }
    let viewer = phone(&[Capability::Codex]);
    let default = Box::new(|_| PermissionModeId::Default);
    let asked = take_up(stand_in.clone());
    let taking_up = lab.chat.take_up_for_phone(&viewer, asked, default);
    let (taken, ()) = tokio::join!(taking_up, lab.opens(TWO));
    let TakenUp::Started { chat: now, .. } = taken.unwrap() else {
        panic!("nothing ran it");
    };
    assert_eq!(now, chat(TWO));
    assert!(Arc::ptr_eq(
        &lab.live(&now),
        &lab.live(&lab.chat.resolve(&stand_in))
    ));
}

/// Codex stops what it runs first, and what is said in it meanwhile is refused.
#[tokio::test(start_paused = true)]
async fn one_that_is_being_let_go_is_taken_up_once_that_is_over() {
    const STOPS_FOR: Duration = Duration::from_secs(3);
    let lab = Lab::new(Account::with(BOTH).whose_codex_listed(ONE));
    let tab = lab.tab(Codex).await;
    let asked = json!({"resume": {"session": ONE}});
    lab.start_in(&tab, asked).await.unwrap();
    let ending = lab.live(&chat(ONE));
    let program = lab.codex.runners.conversation(&ending.host.id).unwrap();
    program.closes_after(STOPS_FOR);

    let from = Instant::now();
    let going_on = async {
        let viewer = phone(&[Capability::Codex]);
        let default = Box::new(|_| PermissionModeId::Default);
        let asked = take_up(chat(ONE));
        let taken = lab.chat.take_up_for_phone(&viewer, asked, default).await;
        (taken, from.elapsed())
    };
    let opens = async { started(&lab, 1).await.lines(ready_and_hello()) };
    let ends = lab.chat.end_and_remove(&ending);
    let ((), (taken, after), ()) = tokio::join!(ends, going_on, opens);
    let TakenUp::Started {
        chat: now, sent, ..
    } = taken.unwrap()
    else {
        panic!("it was taken for one that runs");
    };
    assert_eq!(now, chat(ONE));
    sent.unwrap();
    assert!(after >= STOPS_FOR, "not beside it: {after:?}");
    assert_ne!(lab.live(&now).host.id, ending.host.id);
}

/// What the phone sent stays the phone's, to be sent again.
#[tokio::test]
async fn one_codex_would_not_open_says_why_and_takes_nothing_in() {
    let lab = Lab::new(Account::with(BOTH).whose_codex_listed(ONE));
    let picture = STANDARD.encode(b"\x89PNG\r\n\x1a\nas it was sent");
    let instance = chat(ONE).instance;
    let kept = lab.chat.images.add(instance, &picture, None, None, None);
    let images = vec![kept.unwrap().image.id];
    let viewer = phone(&[Capability::Codex]);
    let go_on = || {
        let asked = PhoneTakeUp {
            images: images.clone(),
            ..take_up(chat(ONE))
        };
        let default = Box::new(|_| PermissionModeId::Default);
        lab.chat.take_up_for_phone(&viewer, asked, default)
    };

    let why =
        ApiError::new(ErrorCode::ConversationInUse, "it runs").with_param("place", "terminal");
    let refuses = async {
        let program = lab.runs(ONE).await;
        lab.live(&chat(ONE)).host.refuse_bridge(why.clone());
        program.ended();
    };
    let (refused, ()) = tokio::join!(go_on(), refuses);
    let Err(refused) = refused else {
        panic!("a terminal was at work in it");
    };
    assert_eq!(refused, why);
    let left = lab
        .chat
        .open(phone(&[Capability::Codex]), whole(&chat(ONE)));
    let left = left.await.unwrap();
    let ChatOpened::Snapshot(shown) = &left.opened else {
        panic!("not a snapshot: {:?}", left.opened);
    };
    assert_eq!(shown.queue, []);
    drop(left);

    // Once the terminal is done with it.
    let (taken, ()) = tokio::join!(go_on(), lab.opens(ONE));
    let TakenUp::Started {
        chat: now, sent, ..
    } = taken.unwrap()
    else {
        panic!("nothing ran it");
    };
    assert_eq!(now, chat(ONE));
    sent.unwrap();
}

/// As where the account's Linux has to start first.
#[tokio::test(start_paused = true)]
async fn one_codex_is_slow_to_open_takes_the_message_in_meanwhile() {
    let lab = Lab::new(Account::with(BOTH).whose_codex_listed(ONE));
    let viewer = phone(&[Capability::Codex]);
    let default = Box::new(|_| PermissionModeId::Default);
    let asked = take_up(chat(ONE));
    let taken = lab.chat.take_up_for_phone(&viewer, asked, default).await;
    let TakenUp::Started {
        chat: now, sent, ..
    } = taken.unwrap()
    else {
        panic!("nothing ran it");
    };
    assert_eq!(now, chat(ONE));
    sent.unwrap();
    let watch = lab.chat.open(viewer, whole(&now)).await.unwrap();
    let ChatOpened::Snapshot(shown) = &watch.opened else {
        panic!("not a snapshot: {:?}", watch.opened);
    };
    let waiting: Vec<_> = shown.queue.iter().map(|queued| &queued.text).collect();
    assert_eq!(waiting, ["Go on"]);
}

/// What it went on to is another conversation.
#[tokio::test]
async fn a_copys_stand_in_leads_to_the_copy_whatever_a_clear_went_on_to() {
    let lab = Lab::new(Account::with(BOTH));
    let tab = lab.tab(Claude).await;
    let asked = json!({"resume": {"session": ONE, "isFork": true}});
    let stand_in = lab.start_in(&tab, asked).await.unwrap().chat;
    let program = lab.claude.runners.find(&stand_in).unwrap();
    assert_eq!(lab.chat.resolve(&stand_in), stand_in);
    let event = |event: Value| json!({"type": "event", "event": event});
    let begins = |session| event(json!({"kind": "turn_start", "turn": "t1", "session": session}));
    program.lines(ready_and_hello());
    program.line(begins(TWO));
    assert_eq!(
        lab.chat.resolve(&stand_in),
        chat(TWO),
        "before anybody listened"
    );
    let cleared = json!({"kind": "command_output", "name": "clear", "args": "", "text": ""});
    program.lines([event(cleared), begins(THREE)]);
    until_found(&lab, THREE).await;
    assert_eq!(lab.chat.resolve(&stand_in), chat(TWO));
    lab.live(&chat(THREE)).runner.close().await;
    until_none_runs(&lab).await;
    assert_eq!(lab.chat.resolve(&stand_in), chat(TWO));
    assert_eq!(lab.chat.resolve(&chat(THREE)), chat(THREE));
}
