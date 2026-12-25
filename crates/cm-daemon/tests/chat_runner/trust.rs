//! A team's 駕駛員 conversation gets going with nobody at its terminal: Claude Code's folder trust
//! prompt is answered "Yes, I trust this folder" by the runner, once it settled, and only for a
//! lead; a lead stuck on a screen it cannot get past says so. A plugin's conversation that meets
//! the prompt ends unanswered, with `folder_not_trusted`; an ordinary chat leaves it to the person,
//! and says so where it is a new one of theirs or a sub-session that a conversation with another
//! agent started. Neither a lead's nor a plugin's types anything before its first message.

use std::time::Duration;

use cm_daemon::testing::{ProbeLaunch, ProbeStart};
use cm_proto::chat::{AttentionReason, ChatNeed, ChatRef, ConversationState};
use cm_proto::{ErrorCode, PluginActor};
use nix::sys::signal::kill;
use nix::unistd::Pid;

use crate::support::{Run, SESSION, commands_until, contains, file_until, hello, send};

const DOWN: &[u8] = b"\x1b[B";

/// 2.1.332's trust prompt at 100 columns, the cursor on `cursor` (0: No, 1: Yes).
fn trust_prompt(cursor: usize) -> String {
    let pointer = |at: usize| if at == cursor { "❯" } else { " " };
    let rows = [
        format!(" {}", "─".repeat(98)),
        " Accessing workspace:".to_owned(),
        String::new(),
        " /Volumes/Data/test".to_owned(),
        String::new(),
        " Quick safety check: Is this a project you created or one you trust? (Like your own code, a"
            .to_owned(),
        " well-known open source project, or work from your team). If not, take a moment to review"
            .to_owned(),
        " what's in this folder first.".to_owned(),
        String::new(),
        " Claude Code'll be able to read, edit, and execute files here.".to_owned(),
        String::new(),
        " Security guide".to_owned(),
        String::new(),
        format!(" {} No, exit", pointer(0)),
        format!(" {} Yes, I trust this folder", pointer(1)),
        String::new(),
        " Enter to confirm · Esc to cancel".to_owned(),
    ];
    format!("\x1b[H\x1b[2J{}", rows.join("\r\n"))
}

/// 2.1.358's, which asks in its title about `this`, 120 columns wide, the cursor on `cursor`.
fn titled_prompt((this, my): (&str, &str), cursor: usize) -> String {
    let pointer = |at: usize| if at == cursor { "❯" } else { " " };
    let rows = [
        String::new(),
        "─".repeat(120),
        format!(" Trust this {this}?"),
        String::new(),
        " /Volumes/Data/test".to_owned(),
        String::new(),
        " Files here can run code without asking. Learn more: https://code.claude.com/docs/en/permissions"
            .to_owned(),
        String::new(),
        format!(" {} No, exit", pointer(0)),
        format!(" {} Yes, I trust this {my}", pointer(1)),
        String::new(),
        " enter to confirm · esc to cancel".to_owned(),
    ];
    format!("\x1b[H\x1b[2J{}", rows.join("\r\n"))
}

const FOLDER: (&str, &str) = ("folder", "folder");
const HOME: (&str, &str) = (
    "repository and your home folder",
    "repository and my home folder",
);

/// What the bridge says once ready, of a Claude Code a plugin's conversation runs on
/// (`plugin_tier::is_new_enough`).
const READY_FOR_PLUGINS: &str = r#"{"type":"ready","pluginDir":"/fake/plugin","rendezvous":"/fake/s.json","cli":"2.1.346","marketplace":null,"claimed":false}"#;

fn tidy() -> PluginActor {
    PluginActor {
        id: "p-tidy".into(),
        slug: "tidy".into(),
        name: "Tidy".into(),
    }
}

fn pid_in(file: &std::path::Path) -> Pid {
    let text = std::fs::read_to_string(file).unwrap();
    Pid::from_raw(text.trim().parse().unwrap())
}

async fn typed(run: &Run) -> Vec<u8> {
    std::fs::read(run.ctl_file("claude-1.input")).unwrap_or_default()
}

/// `claude` started, with the first message waiting for its plugin.
async fn started(
    run: &Run,
    host: &str,
    lead: Option<Duration>,
) -> (cm_daemon::testing::ChatProbe, ChatRef) {
    started_with(run, host, |setup| setup.lead = lead).await
}

async fn started_with(
    run: &Run,
    host: &str,
    change: impl FnOnce(&mut ProbeStart),
) -> (cm_daemon::testing::ChatProbe, ChatRef) {
    let probe = run
        .chat_with(host, ProbeLaunch::New(SESSION.into()), change)
        .await;
    let chat = probe.status().chat;
    probe
        .command(send(&chat, "first", "Fix the login page"), Vec::new())
        .await
        .unwrap();
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    (probe, chat)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_leads_trust_prompt_is_answered_yes_and_its_first_message_goes_in() {
    let run = Run::start().await;
    let host = run.host().await;
    let (probe, _) = started(&run, &host.id, Some(Duration::from_secs(90))).await;
    run.screen(1, "a-trust", &trust_prompt(0));
    // Not at once: the prompt refuses keys for a moment after it opens.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(typed(&run).await.is_empty(), "nothing before it settled");
    file_until(&run.ctl_file("claude-1.input"), |bytes| {
        contains(bytes, DOWN)
    })
    .await;
    assert!(
        !contains(&typed(&run).await, b"\r"),
        "Enter waits for the cursor to show on Yes"
    );
    run.screen(1, "b-on-yes", &trust_prompt(1));
    file_until(&run.ctl_file("claude-1.input"), |bytes| {
        bytes
            .windows(DOWN.len())
            .position(|window| window == DOWN)
            .is_some_and(|at| bytes[at..].contains(&b'\r'))
    })
    .await;
    // Claude Code goes on: its plugin says hello, and the message that waited goes in.
    run.say(&host.id, &[hello(SESSION)]);
    let bridge = run.bridge(&host.id);
    commands_until(&bridge, |command| {
        command["type"] == "fill_prompt"
            && command["text"]
                .as_str()
                .is_some_and(|text| text.contains("Fix the login page"))
    })
    .await;
    assert!(probe.status().is_linked);
    assert!(!probe.status().is_stuck);
    run.stop().await;
}

/// The same of 2.1.358's words. A Yes that would trust the home folder too is left to the
/// person: the lead is stuck on it, with nothing typed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lead_answers_the_newer_prompt_for_its_folder_alone() {
    let run = Run::start().await;
    let host = run.host().await;
    let (probe, _) = started(&run, &host.id, Some(Duration::from_secs(90))).await;
    run.screen(1, "a-home", &titled_prompt(HOME, 0));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while !probe.status().is_stuck {
        assert!(tokio::time::Instant::now() < deadline, "it is the person's");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let nothing = typed(&run).await;
    assert!(
        nothing.is_empty(),
        "{:?}",
        String::from_utf8_lossy(&nothing)
    );
    run.stop().await;

    let run = Run::start().await;
    let host = run.host().await;
    let (probe, _) = started(&run, &host.id, Some(Duration::from_secs(90))).await;
    run.screen(1, "a-trust", &titled_prompt(FOLDER, 0));
    file_until(&run.ctl_file("claude-1.input"), |bytes| {
        contains(bytes, DOWN)
    })
    .await;
    assert!(!contains(&typed(&run).await, b"\r"), "not on Yes yet");
    run.screen(1, "b-on-yes", &titled_prompt(FOLDER, 1));
    file_until(&run.ctl_file("claude-1.input"), |bytes| {
        contains(bytes, b"\r")
    })
    .await;
    assert!(!probe.status().is_stuck);
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ordinary_chats_trust_prompt_is_left_to_the_person() {
    let run = Run::start().await;
    let host = run.host().await;
    let (probe, _) = started(&run, &host.id, None).await;
    run.screen(1, "a-trust", &trust_prompt(0));
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let typed = typed(&run).await;
    assert!(
        !contains(&typed, DOWN) && !contains(&typed, b"\r"),
        "{:?}",
        String::from_utf8_lossy(&typed)
    );
    assert!(!probe.status().is_stuck);
    assert_eq!((probe.status().ended, probe.status().refused), (None, None));
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_agents_sub_session_says_that_the_trust_prompt_waits_for_the_person() {
    says_that_it_waits(|setup| setup.tells_trust = true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_persons_new_conversation_says_that_the_trust_prompt_waits_for_them() {
    says_that_it_waits(|_| {}).await;
}

/// One taken up again ran in its folder before: nothing is made of what its terminal shows.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_taken_up_again_says_nothing_of_the_trust_prompt() {
    let run = Run::start().await;
    let host = run.host().await;
    let probe = run
        .chat(&host.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    run.screen(1, "a-trust", &titled_prompt(FOLDER, 0));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(probe.status().status.need, None);
    run.stop().await;
}

/// Nobody has its terminal open: it says that it waits there, and for what, until the person
/// answered. Its first message goes in once Claude Code went on.
async fn says_that_it_waits(change: impl FnOnce(&mut ProbeStart)) {
    let run = Run::start().await;
    let host = run.host().await;
    let (probe, _) = started_with(&run, &host.id, change).await;
    assert_eq!(probe.status().status.need, None);
    run.screen(1, "a-trust", &trust_prompt(0));
    let asks = || match probe.status().status.need {
        Some(ChatNeed::Terminal { reason, prompt, .. }) => Some((reason, prompt?)),
        _ => None,
    };
    let (reason, prompt) = until("it waits for the person", asks).await;
    assert_eq!(reason, AttentionReason::Dialog);
    assert_eq!(
        prompt.title,
        "Is this a project you created or one you trust?"
    );
    let options: Vec<_> = prompt
        .options
        .iter()
        .map(|option| (option.number, option.text.as_str(), option.is_selected))
        .collect();
    let offered = [
        (1, "No, exit", true),
        (2, "Yes, I trust this folder", false),
    ];
    assert_eq!(options, offered);
    let status = probe.status();
    assert_eq!(status.status.state, ConversationState::NeedsAnswer);
    assert_eq!((status.is_linked, status.ended), (false, None));

    // The person moves to the other option: the same question.
    run.screen(1, "b-on-yes", &trust_prompt(1));
    let is_moved = || asks().filter(|(_, prompt)| prompt.options[1].is_selected);
    until("the cursor on Yes", is_moved).await;
    let typed = typed(&run).await;
    assert!(
        !contains(&typed, DOWN) && !contains(&typed, b"\r"),
        "nobody but the person answers it: {:?}",
        String::from_utf8_lossy(&typed)
    );

    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&run.bridge(&host.id), |command| {
        command["type"] == "fill_prompt"
            && command["text"]
                .as_str()
                .is_some_and(|text| text.contains("Fix the login page"))
    })
    .await;
    let status = probe.status();
    assert!(status.is_linked);
    assert_eq!(status.status.need, None);
    run.stop().await;
}

/// The same of 2.1.358's words, whatever its Yes would trust.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_agents_sub_session_says_what_the_newer_prompt_asks() {
    let run = Run::start().await;
    let host = run.host().await;
    let (probe, _) = started_with(&run, &host.id, |setup| setup.tells_trust = true).await;
    for (screen, asked) in [("a-trust", FOLDER), ("b-home", HOME)] {
        run.screen(1, screen, &titled_prompt(asked, 0));
        let (this, my) = asked;
        let asks = || match probe.status().status.need {
            Some(ChatNeed::Terminal { prompt, .. }) => {
                prompt.filter(|prompt| prompt.title == format!("Trust this {this}?"))
            }
            _ => None,
        };
        let prompt = until("it waits for the person", asks).await;
        let options: Vec<_> = prompt
            .options
            .iter()
            .map(|option| (option.text.clone(), option.is_selected))
            .collect();
        let yes = format!("Yes, I trust this {my}");
        assert_eq!(options, [("No, exit".to_owned(), true), (yes, false)]);
        assert_eq!(probe.status().status.state, ConversationState::NeedsAnswer);
    }
    let typed = typed(&run).await;
    assert!(typed.is_empty(), "{:?}", String::from_utf8_lossy(&typed));
    run.stop().await;
}

async fn until<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(found) = found() {
            return found;
        }
        assert!(tokio::time::Instant::now() < deadline, "{what} in time");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugins_conversation_at_the_trust_prompt_ends_unanswered() {
    ends_unanswered(&trust_prompt(0)).await;
}

/// The same of 2.1.358's words.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugins_conversation_at_the_newer_prompt_ends_unanswered() {
    ends_unanswered(&titled_prompt(FOLDER, 0)).await;
}

async fn ends_unanswered(asked: &str) {
    let run = Run::start().await;
    let host = run.host().await;
    std::fs::write(run.bridge(&host.id).join("ready.json"), READY_FOR_PLUGINS).unwrap();
    let probe = run
        .chat_with(&host.id, ProbeLaunch::New(SESSION.into()), |setup| {
            setup.plugin = Some(tidy());
        })
        .await;
    let chat = probe.status().chat;
    probe
        .command(send(&chat, "first", "Tidy up the notes"), Vec::new())
        .await
        .unwrap();
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    let claude = pid_in(&run.ctl_file("claude-1.pid"));
    run.screen(1, "a-trust", asked);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while probe.status().ended.is_none() || kill(claude, None).is_ok() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "it ends, and its claude with it: {:?}",
            probe.status()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let status = probe.status();
    assert_eq!(status.refused, Some(ErrorCode::FolderNotTrusted));
    assert!(!status.is_linked);
    let typed = typed(&run).await;
    assert!(
        !contains(&typed, DOWN) && !contains(&typed, b"\r"),
        "nobody answered it: {:?}",
        String::from_utf8_lossy(&typed)
    );
    run.stop().await;
}

/// Its first message goes in after `hello`, with nothing typed before it.
async fn types_nothing_first(change: impl FnOnce(&mut ProbeStart)) {
    let run = Run::start().await;
    let host = run.host().await;
    let bridge = run.bridge(&host.id);
    std::fs::write(bridge.join("ready.json"), READY_FOR_PLUGINS).unwrap();
    let _started = started_with(&run, &host.id, change).await;
    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&bridge, |command| command["type"] == "fill_prompt").await;
    let typed = typed(&run).await;
    assert!(
        typed.is_empty() || typed == b"\r",
        "nothing but its Enter: {:?}",
        String::from_utf8_lossy(&typed)
    );
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_leads_conversation_types_nothing_before_its_first_message() {
    types_nothing_first(|setup| setup.lead = Some(Duration::from_secs(90))).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugins_conversation_types_nothing_before_its_first_message() {
    types_nothing_first(|setup| setup.plugin = Some(tidy())).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lead_stuck_on_a_screen_it_cannot_get_past_says_so() {
    let run = Run::start().await;
    let host = run.host().await;
    let (probe, _) = started(&run, &host.id, Some(Duration::from_secs(2))).await;
    run.screen(
        1,
        "a-other",
        "\x1b[H\x1b[2J Something Claude Manager has never seen\r\n ❯ Go on\r\n   Stop",
    );
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !probe.status().is_stuck {
        assert!(
            tokio::time::Instant::now() < deadline,
            "it says it is stuck"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!probe.status().is_linked);
    let typed = typed(&run).await;
    assert!(
        !contains(&typed, DOWN) && !contains(&typed, b"\r"),
        "nothing typed into what it cannot read"
    );
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lead_whose_claude_would_not_start_says_what_its_terminal_showed() {
    let run = Run::start().await;
    let host = run.host().await;
    let (probe, _) = started(&run, &host.id, Some(Duration::from_secs(90))).await;
    let refusal = "is newer than the maximum version (2.1.300) allowed by your organization.";
    run.screen(
        1,
        "a-refusal",
        &format!("\x1b[H\x1b[2JClaude Code 2.1.332 {refusal}\r\n"),
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    std::fs::write(run.ctl_file("claude-1.exit"), "1").unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while probe.status().ended.is_none() {
        assert!(tokio::time::Instant::now() < deadline, "it ends");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let words = probe.status().last_words.unwrap_or_default();
    assert!(
        words.contains("newer than the maximum version"),
        "{words:?}"
    );
    run.stop().await;
}
