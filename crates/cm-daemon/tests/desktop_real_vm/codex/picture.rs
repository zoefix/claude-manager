//! A picture that goes along with a sentence: Codex sees it, and it is there again once its tab
//! was closed, from Codex's own record.

use std::path::Path;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use super::account::Account;
use super::talk::{Opening, Talk};

const TURN_LIMIT: Duration = Duration::from_secs(2 * 60);
/// A blue PNG of 24 by 16.
const PICTURE: &str = "iVBORw0KGgoAAAANSUhEUgAAABgAAAAQCAIAAACDRijCAAAAGklEQVR42mPQqDhBFcQwatCoQaMGjRpEGQIAPLEcHwNTHmQAAAAASUVORK5CYII=";

pub async fn seen_twice(account: &Account, folder: &Path) -> Result<(), String> {
    let report = &account.report;
    let bytes = STANDARD.decode(PICTURE).unwrap();
    let talk = Talk::open(account, "picture", Opening::new(folder, "")).await?;
    let picture = talk.add_picture(&bytes).await?;
    let said = "look #picture";
    talk.say_with(said, &[picture]).await?;
    talk.until_answered(said, TURN_LIMIT).await?;
    let answer = talk.seen().answer_to(said);
    report.check("Codex sees a picture", answer == "I see 24x16", &answer);
    let sent = talk.picture_of(said).await;
    let session = talk.session();
    talk.close().await?;
    let talk = Talk::open(
        account,
        "picture again",
        Opening::going_on(folder, &session),
    )
    .await?;
    talk.until("it is there", TURN_LIMIT, |seen| seen.times_said(said) == 1)
        .await?;
    let again = talk.picture_of(said).await;
    let tell = |read: &Result<Vec<u8>, String>| match read {
        Ok(read) => format!("{} bytes, the same: {}", read.len(), *read == bytes),
        Err(why) => why.clone(),
    };
    report.check(
        "and the window shows it, once the tab was closed too",
        [&sent, &again]
            .into_iter()
            .flatten()
            .all(|read| *read == bytes)
            && sent.is_ok()
            && again.is_ok(),
        format!("then {}; again {}", tell(&sent), tell(&again)),
    );
    talk.close().await
}
