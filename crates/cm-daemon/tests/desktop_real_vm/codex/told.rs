//! What the person tells the account's Codex once, in its settings, for all of its conversations.

use std::time::Duration;

use super::account::Account;
use super::guest::Guest;
use super::talk::{Opening, Talk};

const TURN_LIMIT: Duration = Duration::from_secs(2 * 60);
const TOLD: &str = "The word of the day is lantern.\n";

pub async fn heeds_its_instructions(account: &Account, guest: &Guest) -> Result<(), String> {
    let report = &account.report;
    let before = account.instructions().await?;
    account.instruct(TOLD, before.revision).await?;
    let after = account.instructions().await?;
    let held = guest
        .sh("cat ~/.codex/AGENTS.md; stat -c '%A %U' ~/.codex/AGENTS.md; id -un")
        .await?;
    let lines: Vec<&str> = held.lines().collect();
    let is_its_own = matches!(lines[..], [_, stat, user] if stat.ends_with(user));
    report.check(
        "its own instructions are in the file Codex reads, and the settings show them again",
        held.starts_with(TOLD) && is_its_own && after.content == TOLD,
        format!("{}; {}", after.path, held.replace('\n', "; ")),
    );
    let said = "heed #heed";
    let talk = Talk::open(account, "told", Opening::new(&guest.folder, said)).await?;
    talk.until_answered(said, TURN_LIMIT).await?;
    let answer = talk.seen().answer_to(said);
    report.check(
        "a new conversation follows them",
        answer == "The word is lantern",
        &answer,
    );
    talk.close().await
}
