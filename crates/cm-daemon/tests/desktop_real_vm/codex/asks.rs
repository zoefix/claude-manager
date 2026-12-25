//! What Codex asks the person besides its permissions: a question it stands still for, one whose
//! answer is a secret, whether to carry out a plan, and a question in passing.

use std::path::Path;
use std::time::Duration;

use cm_proto::chat::{
    Card, CardAnswer, CardAsk, CardState, ConversationState, ItemBody, PermissionModeId,
};
use sha2::{Digest, Sha256};

use super::account::Account;
use super::guest::Guest;
use super::talk::{Opening, Seen, Talk};
use super::traces::{self, Trace};

const TURN_LIMIT: Duration = Duration::from_secs(2 * 60);
/// Its model asks in passing; the other one cannot.
const ASKS_IN_PASSING: &str = "gpt-6.2-sol";
/// Like nothing else that is written anywhere.
const SECRET: &str = "walk-7f3c-lantern-2291";
const SECRET_FILE: &str = "secret.txt";

/// Codex keeps the answer in its own record. The words come from a file: `sudo` notes how it is
/// called.
const SEARCH: &str = r"for place in /var/log /tmp /run /etc /usr/local /opt ~/.cache ~/.claude; do
  [ -e $place ] && sudo -n find $place -xdev -type f -size -200M -exec grep -laFf secret.txt {} +
done 2>/dev/null
sudo -n journalctl --no-pager --all 2>/dev/null | grep -cFf secret.txt | sed 's/$/ lines of the journal/'
true";

/// It asks only while it plans.
pub async fn while_planning(account: &Account, guest: &Guest, root: &Path) -> Result<(), String> {
    let report = &account.report;
    let said = "choose Tea Coffee #choose";
    let opening = Opening {
        mode: "plan",
        ..Opening::new(&guest.folder, said)
    };
    let talk = Talk::open(account, "asks", opening).await?;
    let (card, words) = talk.until_asked(said, TURN_LIMIT).await?;
    let state = talk.seen().state;
    talk.pick(&card, "Coffee").await?;
    talk.until_answered(said, TURN_LIMIT).await?;
    let answer = talk.seen().answer_to(said);
    report.check(
        "a question waits for the person, and Codex hears what they picked",
        state == Some(ConversationState::NeedsAnswer) && answer == "You picked Coffee",
        format!("{state:?}: {words}; {answer}"),
    );
    confide(account, guest, &talk, root).await?;
    carry_out(account, &guest.folder, &talk).await?;
    talk.close().await
}

async fn confide(account: &Account, guest: &Guest, talk: &Talk, root: &Path) -> Result<(), String> {
    let report = &account.report;
    let said = "confide #confide";
    talk.say(said).await?;
    let (card, _) = talk.until_asked(said, TURN_LIMIT).await?;
    let is_marked = talk.seen().card(&card).is_some_and(asks_a_secret);
    talk.tell(&card, SECRET).await?;
    talk.until_answered(said, TURN_LIMIT).await?;
    let seen = talk.seen();
    let answer = seen.answer_to(said);
    let digest = Sha256::digest(SECRET);
    let begins: String = digest[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    report.check(
        "Codex hears a secret letter by letter",
        is_marked && answer == format!("Got {} {begins}", SECRET.len()),
        format!("marked as one: {is_marked}; {answer}"),
    );
    let kept = seen.card(&card).map(|card| card.state.clone());
    let is_empty = matches!(
        &kept,
        Some(CardState::Answered { answer: CardAnswer::Question { answers, .. }, .. })
            if answers.iter().all(|answer| answer.labels.is_empty() && answer.other.is_none())
    );
    let is_shown = format!("{:?}", seen.items).contains(SECRET);
    report.check(
        "its card says that it is answered, not with what",
        is_empty && !is_shown,
        format!("empty: {is_empty}, shown: {is_shown}"),
    );
    let trace = Trace::new("the secret", SECRET.to_owned());
    traces::search(report, root, "a secret answer", &[trace]);
    let file = guest.folder.join(SECRET_FILE);
    std::fs::write(&file, SECRET).map_err(|error| error.to_string())?;
    let found = guest.sh(SEARCH).await;
    let _ = std::fs::remove_file(&file);
    let found = found?;
    report.check(
        "nor is it anywhere in Linux but in Codex's own record",
        found == "0 lines of the journal",
        found.replace('\n', "; "),
    );
    Ok(())
}

fn asks_a_secret(card: &Card) -> bool {
    matches!(&card.ask, CardAsk::Question { questions, .. } if questions.iter().all(|one| one.is_secret))
}

async fn carry_out(account: &Account, folder: &Path, talk: &Talk) -> Result<(), String> {
    let report = &account.report;
    let file = folder.join("planned.txt");
    let _ = std::fs::remove_file(&file);
    let said = "plan planned.txt #plan";
    talk.say(said).await?;
    let (card, words) = talk.until_asked(said, TURN_LIMIT).await?;
    let state = talk.seen().state;
    report.check(
        "a plan is shown first, and nothing is done",
        state == Some(ConversationState::NeedsPlanReview) && !file.exists(),
        format!("{state:?}: {words}"),
    );
    talk.approve(&card, PermissionModeId::AcceptEdits).await?;
    let is_over = |seen: &Seen| seen.state == Some(ConversationState::Idle) && has_gone_ahead(seen);
    let took = talk.until("the plan is carried out", TURN_LIMIT, is_over);
    let took = took.await?;
    let seen = talk.seen();
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    report.check(
        "once approved it is carried out in the mode picked, and asks no more",
        text == "as planned\n"
            && seen.mode == Some(PermissionModeId::AcceptEdits)
            && seen.times_said("Implement the plan.") == 0,
        format!(
            "{text:?} after {took:?}, now {:?}; {}",
            seen.mode,
            seen.words()
        ),
    );
    Ok(())
}

/// The person's yes stands there, and a turn after it is over.
fn has_gone_ahead(seen: &Seen) -> bool {
    let yes = seen.items.iter().position(
        |item| matches!(&item.body, ItemBody::Notice { code, .. } if code == "codex_plan_go_ahead"),
    );
    yes.is_some_and(|at| {
        let mut later = seen.items[at..].iter();
        later.any(|item| matches!(item.body, ItemBody::TurnEnd { .. }))
    })
}

/// It goes on without the answer, which reaches it all the same.
pub async fn in_passing(account: &Account, folder: &Path) -> Result<(), String> {
    let report = &account.report;
    let said = "passing Tea Coffee #passing";
    let opening = Opening {
        model: Some(ASKS_IN_PASSING),
        ..Opening::new(folder, said)
    };
    let talk = Talk::open(account, "in passing", opening).await?;
    let (card, words) = talk.until_asked(said, TURN_LIMIT).await?;
    talk.until("ten words more", TURN_LIMIT, |seen| {
        let turn = seen.turn(said);
        turn.is_some_and(|turn| turn.pieces(seen).len() >= 10)
    })
    .await?;
    let seen = talk.seen();
    let is_open = seen.card(&card).is_some_and(|card| {
        card.ask.is_in_passing() && card.state == CardState::Pending && !card.is_waited_for()
    });
    report.check(
        "a question in passing stops nothing",
        is_open && seen.state == Some(ConversationState::Replying),
        format!("{:?}, still open: {is_open}; {words}", seen.state),
    );
    talk.pick(&card, "Tea").await?;
    talk.until_answered("Tea", TURN_LIMIT).await?;
    let seen = talk.seen();
    let answer = seen.answer_to("Tea");
    let is_answered = seen
        .card(&card)
        .is_some_and(|card| matches!(card.state, CardState::Answered { .. }));
    report.check(
        "its answer reaches Codex while it works, and reads as the person's words",
        answer == "You picked Tea" && is_answered && seen.times_said("Tea") == 1,
        format!("answered: {is_answered}; {}", seen.words()),
    );
    talk.close().await
}
