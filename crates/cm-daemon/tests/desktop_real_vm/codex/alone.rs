//! An account a person makes with Codex alone, by the app's steps: set up, talked to, stopped and
//! started again, called by its commands and opened in terminals, and deleted. Nothing of Claude's
//! is installed on the way, looked at or named.

use std::path::Path;
use std::time::Duration;

use cm_model::Provider;
use cm_proto::{CodexSetup, CodexSignIn, InstallShortcuts, Program, SetupState, SetupStep, method};
use serde_json::json;

use super::account::Account;
use super::model::{self, Claude};
use super::served::{Served, meanwhile};
use super::setup::is_set_up;
use super::talk::{Opening, Talk};
use super::without::{MARK, of_claude};
use super::{both, delete_account, part, seconds, terminal};

const ACCOUNT: &str = "Alone";
const SETUP_LIMIT: Duration = Duration::from_secs(45 * 60);
const START_LIMIT: Duration = Duration::from_secs(3 * 60);
const TURN_LIMIT: Duration = Duration::from_secs(2 * 60);
const TERMINAL_LIMIT: Duration = Duration::from_secs(60);
const SAID: &str = "看一眼这个文件夹，说说里面有什么。";
const ANSWER: &str = "一个网页、它的样式和一份说明：先选一个城市，再选两天。";
const AGAIN: &str = "哪一个最大？";
const ANSWER_AGAIN: &str = "最大的是 index.html。";

pub async fn from_new_to_deleted() {
    let served = Served::find("alone", "an account with Codex alone").await;
    let (report, folder) = (&served.report, served.folder());
    let account = served.new_account(ACCOUNT, false).await;
    part(report, "first steps", set_up(&account, &folder)).await;
    part(report, "a conversation", talks(&account, &folder)).await;
    part(report, "its commands", goes_by_its_name(&account)).await;
    part(report, "terminals", in_terminals(&account, &folder)).await;
    meanwhile(report, "alone").await;
    part(report, "deleted", deleted(&served, account)).await;
    report.finish();
}

/// Whether anybody who reads `words` finds Claude there, but for the name of this app.
fn names_claude(words: &str) -> bool {
    let words = words.to_lowercase();
    let words = words
        .replace("claude manager", "")
        .replace("claude-manager", "");
    words.contains("claude") || words.contains("anthropic")
}

async fn set_up(account: &Account, folder: &Path) -> Result<(), String> {
    let report = &account.report;
    let began = report.elapsed();
    account.start().await?;
    account
        .until("it is set up", SETUP_LIMIT, is_set_up)
        .await?;
    account
        .until_codex("Codex is there", SETUP_LIMIT, |codex| {
            codex.setup == CodexSetup::Ready && codex.sign_in == CodexSignIn::SignedOut
        })
        .await?;
    let steps = steps_since(account, began);
    let status = account.status();
    report.check(
        "it is set up without a step of Claude Code's",
        status.setup == Some(SetupState::Done)
            && !steps.contains(&SetupStep::ClaudeCode)
            && status.claude_code.is_none()
            && status.engines.is_none(),
        format!("after {}: {steps:?}", seconds(report.elapsed() - began)),
    );
    let there = of_claude(&account.guest(folder.to_owned())).await?;
    report.check(
        "nothing of Claude's is in its Linux",
        there == MARK,
        there.replace('\n', "; "),
    );
    Ok(())
}

/// What was set up since then, each step once.
fn steps_since(account: &Account, since: Duration) -> Vec<SetupStep> {
    let mut steps = Vec::new();
    for moment in account.history(since) {
        if let Some(SetupState::Running { step, .. }) = moment.status.setup
            && !steps.contains(&step)
        {
            steps.push(step);
        }
    }
    steps
}

/// Its tab stays, to be looked at in the app.
async fn talks(account: &Account, folder: &Path) -> Result<(), String> {
    let report = &account.report;
    let guest = account.guest(folder.to_owned());
    both::fill(folder)?;
    model::install(&guest).await?;
    let looks = json!({ "call": "exec_command", "with": { "cmd": "ls" } });
    let lines = [
        json!({ "begins": SAID, "then": [looks, { "say": ANSWER }] }),
        json!({ "begins": AGAIN, "then": [{ "say": ANSWER_AGAIN }] }),
    ];
    model::learn(&guest, &lines).await?;
    model::make_up_sign_ins(account, &guest, Claude::Missing).await?;
    let talk = Talk::open(account, "with Codex", Opening::new(folder, SAID)).await?;
    talk.until_answered(SAID, TURN_LIMIT).await?;
    answers(&talk, "it answers", SAID, ANSWER);
    let session = talk.session();
    talk.close().await?;

    account.stop().await?;
    let since = report.elapsed();
    account.start().await?;
    let is_back = |codex: &cm_proto::CodexStatus| {
        codex.setup == CodexSetup::Ready && matches!(codex.sign_in, CodexSignIn::SignedIn { .. })
    };
    account
        .until_codex("Codex is there again", START_LIMIT, is_back)
        .await?;
    let steps = steps_since(account, since);
    let installs = account.history(since).into_iter().any(|moment| {
        let codex = moment.status.codex;
        codex.is_some_and(|codex| matches!(codex.setup, CodexSetup::Installing { .. }))
    });
    report.check(
        "started again, it installs nothing",
        !installs && steps.iter().all(|step| *step == SetupStep::System),
        format!("after {}: {steps:?}", seconds(report.elapsed() - since)),
    );
    let going_on = Opening::going_on(folder, &session);
    let talk = Talk::open(account, "after a stop", going_on).await?;
    talk.until("the old words are there", TURN_LIMIT, |seen| {
        seen.times_said(SAID) == 1
    })
    .await?;
    talk.say(AGAIN).await?;
    talk.until_answered(AGAIN, TURN_LIMIT).await?;
    answers(
        &talk,
        "the conversation goes on after a stop",
        AGAIN,
        ANSWER_AGAIN,
    );
    Ok(())
}

fn answers(talk: &Talk, name: &str, said: &str, wanted: &str) {
    let seen = talk.seen();
    let answer = seen.turn(said).map(|turn| turn.answer());
    let words = seen.words();
    talk.report.check(
        name,
        answer.as_deref() == Some(wanted) && !names_claude(&words),
        words,
    );
}

/// The commands of this computer's terminal, in the stand-in of the person's home.
async fn goes_by_its_name(account: &Account) -> Result<(), String> {
    let install = InstallShortcuts::default();
    let installed = account.window.call::<method::ShortcutsInstall>(install);
    let status = installed
        .await
        .map_err(|error| format!("shortcuts.install: {} {error}", error.code))?;
    let own = status.commands.into_iter();
    let names: Vec<_> = own
        .filter(|command| command.instance == Some(account.id))
        .map(|command| command.name)
        .collect();
    let dir = Path::new(&status.dir);
    let links = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut links: Vec<_> = links
        .map(|link| link.file_name().to_string_lossy().into_owned())
        .collect();
    links.sort();
    let is_codexs = matches!(&*names, [name] if name.starts_with(Provider::Codex.as_str()));
    account.report.check(
        "one command opens it, and that is Codex's",
        is_codexs
            && names.iter().all(|name| links.contains(name))
            && !names_claude(&names.join(" ")),
        format!("{names:?} of {links:?}"),
    );
    Ok(())
}

async fn in_terminals(account: &Account, folder: &Path) -> Result<(), String> {
    let report = &account.report;
    let opened = [
        (
            "Codex's own program opens",
            Program::codex(Vec::new()),
            "codex",
        ),
        ("a shell opens", Program::Shell { argv: None }, "$"),
    ];
    for (name, program, until) in opened {
        let shown = terminal::shown(account, program, folder, until, TERMINAL_LIMIT).await?;
        let shown = shown.split_whitespace().collect::<Vec<_>>().join(" ");
        report.check(name, shown.contains(until) && !names_claude(&shown), shown);
    }
    let claude = Program::Claude { args: Vec::new() };
    let refused = terminal::shown(account, claude, folder, "", TERMINAL_LIMIT).await;
    report.check(
        "Claude Code has no terminal there",
        refused
            .as_ref()
            .is_err_and(|why| why.contains("provider_missing")),
        format!("{refused:?}"),
    );
    Ok(())
}

async fn deleted(served: &Served, account: Account) -> Result<(), String> {
    let place = served
        .home
        .root
        .join("instances")
        .join(account.id.to_string());
    let was_there = place.exists();
    drop(account);
    delete_account(&served.client, ACCOUNT, true, &served.report).await;
    let views = served.client.call::<method::InstanceList>(()).await;
    let views = views.map_err(|error| format!("instance.list: {} {error}", error.code))?;
    let is_listed = views
        .iter()
        .any(|view| view.instance.name.as_str() == ACCOUNT);
    served.report.check(
        "it goes by its command, and nothing of it is left on this Mac",
        was_there && !is_listed && !place.exists(),
        format!("in the list: {is_listed}, its folder: {}", place.exists()),
    );
    Ok(())
}
