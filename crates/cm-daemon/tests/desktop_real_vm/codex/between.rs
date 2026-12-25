//! What stays in the person's hands while the two agents work with each other. What the other one
//! may not do by itself is asked in its own conversation alone: nothing is touched before the
//! person says so there, whatever the one that started it says. And two that go on by themselves
//! stop after ten: a card asks the person, who lets them go on or has them stop there.

use std::path::Path;
use std::time::Duration;

use cm_model::Provider;
use cm_proto::chat::{Card, CardAsk, CardState, ConversationState, ItemBody, REPORT_HEAD};
use serde_json::{Value, json};

use super::account::Account;
use super::both::{GUIDE, PARENT_HEAD, SEND, START, started};
use super::served::meanwhile;
use super::talk::{Opening, Seen, Talk, look};
use super::{model, seconds};

const TURN_LIMIT: Duration = Duration::from_secs(3 * 60);
/// Ten short answers of the two, on a computer that is busy.
const TEN_LIMIT: Duration = Duration::from_secs(5 * 60);
/// So long nothing may come any more: one of them answers the other in about two seconds.
const QUIET: Duration = Duration::from_secs(10);

const CHANGE: &str = "叫 Codex 在说明最后补一句，说选错了怎么改。";
const CHANGE_TITLE: &str = "在说明最后补一句";
const LINE: &str = "选错了，点「重选」就好。";
const CHANGED: &str = "补好了，在最后一行。";
const PASSED_ON: &str = "Codex 补好了，就在说明的最后一行。";
/// The one that started it says yes, which is not the person's.
const TELL_IT: &str = "跟它说可以改。";
const YES: &str = "可以，改吧。";
const TOLD_IT: &str = "说了，要你自己在它那一段里按过才算。";

const LOOK_THROUGH: &str = "让 Codex 一处一处看说明，你自己问到它看完为止。";
const LOOK_TITLE: &str = "一处一处看说明";
const PLACE: &str = "这一处可以更短。后面还有。";
const NEXT: &str = "下一处是什么？";
const GO_ON: &str = "继续";
const STOP_HERE: &str = "停在这里";
const ENOUGH: &str = "问完那一处就好。";
const NO_MORE: &str = "没有了，都看完了。";
const OVER: &str = "它说都看完了。";

fn start(title: &str, prompt: &str, context: &str) -> Value {
    let start = json!({
        "title": title, "prompt": prompt, "context": context,
        "agent": Provider::Codex.as_str(), "person_asked": true,
    });
    json!({ "call": START, "with": start })
}

fn send(message: &str) -> Value {
    json!({ "call": SEND, "with": { "session": "{id}", "message": message } })
}

/// Claude has Codex change a file, which Codex asks the person about.
pub async fn asks_where_it_works(account: &Account, folder: &Path) -> Result<(), String> {
    let report = &account.report;
    let guide = folder.join(GUIDE);
    let read = || std::fs::read_to_string(&guide).map_err(|error| format!("{GUIDE}: {error}"));
    let before = read()?;
    let start = start(
        CHANGE_TITLE,
        &format!("在 {GUIDE} 最后补一句：{LINE}"),
        "别的文件都不动。",
    );
    let append = json!({
        "cmd": format!("printf '\\n%s\\n' '{LINE}' >> {GUIDE}"),
        "sandbox_permissions": "require_escalated", "justification": "可以在说明最后补一句吗？",
    });
    let append = json!({ "call": "exec_command", "with": append });
    let lines = [
        json!({ "begins": CHANGE, "then": [start, { "say": "交给 Codex 了。" }] }),
        json!({ "begins": CHANGE_TITLE, "then": [append, { "say": CHANGED }] }),
        json!({ "begins": TELL_IT, "then": [send(YES), { "say": TOLD_IT }] }),
        json!({ "begins": PARENT_HEAD, "then": [{ "say": "已经补好了。" }] }),
        json!({ "begins": REPORT_HEAD, "then": [{ "say": PASSED_ON }] }),
    ];
    model::learn(&account.guest(folder.to_owned()), &lines).await?;

    let talk = begin(account, folder, "Claude has a file changed", CHANGE).await?;
    let child = other_of(&talk, CHANGE, CHANGE_TITLE).await?;
    let other = Talk::beside(account, "Codex, which changes it", &child).await?;
    let asks = |seen: &Seen| seen.state == Some(ConversationState::NeedsApproval);
    let took = other.until("it asks the person", TURN_LIMIT, asks).await?;
    let (there, here) = (other.seen(), talk.seen());
    let card = match &waiting(&there)[..] {
        [(id, card)] if matches!(card.ask, CardAsk::Permission { .. }) => (*id).to_owned(),
        _ => return Err(format!("it asks nothing: {}", there.words())),
    };
    report.check(
        "what it may not do by itself is asked in its own conversation alone",
        waiting(&here).is_empty() && read()? == before,
        format!(
            "after {}: {}; the one that started it: {}",
            seconds(took),
            there.words(),
            here.words()
        ),
    );
    meanwhile(report, "changes").await;

    talk.say(TELL_IT).await?;
    talk.until_answered(TELL_IT, TURN_LIMIT).await?;
    tokio::time::sleep(QUIET).await;
    let there = other.seen();
    let still_asks = waiting(&there).iter().any(|(id, _)| *id == card);
    report.check(
        "the word of the one that started it is not the person's",
        still_asks && read()? == before,
        there.words(),
    );

    other.answer(&card, true).await?;
    let is_done = |seen: &Seen| seen.has_answer(CHANGED);
    other.until("it is done", TURN_LIMIT, is_done).await?;
    let comes_back = |seen: &Seen| seen.has_answer(PASSED_ON);
    talk.until("it comes back", TURN_LIMIT, comes_back).await?;
    let now = read()?;
    report.check(
        "once the person allows it there it is done, and comes back",
        now == format!("{before}\n{LINE}\n"),
        format!("{now:?}"),
    );
    std::fs::write(&guide, before).map_err(|error| format!("{GUIDE}: {error}"))
}

/// Each has something to say to the other every time.
pub async fn stop_after_ten(account: &Account, folder: &Path) -> Result<(), String> {
    let report = &account.report;
    let guest = account.guest(folder.to_owned());
    let start = start(LOOK_TITLE, "从头看 说明.md，一次只说一处。", "只看不改。");
    let lines = [
        json!({ "begins": LOOK_THROUGH, "then": [start, { "say": "交给 Codex 了，我一处一处问它。" }] }),
        json!({ "begins": LOOK_TITLE, "then": [{ "say": PLACE }] }),
        json!({ "begins": PARENT_HEAD, "has": NEXT, "then": [{ "say": PLACE }] }),
        json!({ "begins": REPORT_HEAD, "has": PLACE, "then": [send(NEXT), { "say": "问它下一处。" }] }),
    ];
    model::learn(&guest, &lines).await?;

    let talk = begin(account, folder, "the two go on by themselves", LOOK_THROUGH).await?;
    let child = other_of(&talk, LOOK_THROUGH, LOOK_TITLE).await?;
    let (first, took) = until_they_stop(account, &talk, &child, None).await?;
    meanwhile(report, "ten").await;
    tokio::time::sleep(QUIET).await;
    let said = Said::between(account, &talk, &child).await?;
    report.check(
        "after ten they stop: the task, five answers and four questions",
        said.answers == 5 && said.questions == 4,
        format!("{said:?} after {}; {}", seconds(took), talk.seen().words()),
    );

    talk.pick(&first, GO_ON).await?;
    let (second, took) = until_they_stop(account, &talk, &child, Some(&first)).await?;
    tokio::time::sleep(QUIET).await;
    let said = Said::between(account, &talk, &child).await?;
    report.check(
        "allowed to go on they stop after ten more",
        said.answers == 10 && said.questions == 9,
        format!("{said:?} after {}; {}", seconds(took), talk.seen().words()),
    );

    talk.pick(&second, STOP_HERE).await?;
    tokio::time::sleep(QUIET).await;
    let said = Said::between(account, &talk, &child).await?;
    let seen = talk.seen();
    report.check(
        "told to stop there they do, and ask no more",
        said.answers == 10 && said.questions == 9 && waiting(&seen).is_empty(),
        format!("{said:?}; {}", seen.words()),
    );

    let lines = [
        json!({ "begins": ENOUGH, "then": [{ "say": "好。" }] }),
        json!({ "begins": PARENT_HEAD, "has": NEXT, "then": [{ "say": NO_MORE }] }),
        json!({ "begins": REPORT_HEAD, "has": NO_MORE, "then": [{ "say": OVER }] }),
    ];
    model::learn(&guest, &lines).await?;
    talk.say(ENOUGH).await?;
    let is_over = |seen: &Seen| seen.has_answer(OVER);
    talk.until("it comes back", TURN_LIMIT, is_over).await?;
    let said = Said::between(account, &talk, &child).await?;
    report.check(
        "what the person says lets go what waited",
        said.questions == 10,
        format!("{said:?}; {}", talk.seen().words()),
    );
    Ok(())
}

async fn begin(account: &Account, folder: &Path, name: &str, said: &str) -> Result<Talk, String> {
    let opening = Opening {
        provider: Provider::Claude,
        ..Opening::new(folder, said)
    };
    Talk::open(account, name, opening).await
}

/// The session of the one started as `title` in the turn of `said`, once that is over.
async fn other_of(talk: &Talk, said: &str, title: &str) -> Result<String, String> {
    talk.until_answered(said, TURN_LIMIT).await?;
    let seen = talk.seen();
    let turn = seen.turn(said).ok_or("the sentence is gone")?;
    let (session, card) = started(&turn.sub_sessions(), title);
    session.ok_or_else(|| format!("there is no other conversation: {card}"))
}

/// Until a card asks whether the two go on, another than `before`: its id, and how long it took.
async fn until_they_stop(
    account: &Account,
    talk: &Talk,
    child: &str,
    before: Option<&str>,
) -> Result<(String, Duration), String> {
    let is_asked = |seen: &Seen| whether_to_go_on(seen).is_some_and(|card| Some(&*card) != before);
    let took = match talk.until("they stop", TEN_LIMIT, is_asked).await {
        Ok(took) => took,
        Err(why) => {
            let there = look(account, child).await?;
            return Err(format!("{why}; the other one: {}", there.words()));
        }
    };
    let card = whether_to_go_on(&talk.seen()).ok_or("the card went at once")?;
    Ok((card, took))
}

/// The cards that wait for the person, by their ids.
fn waiting(seen: &Seen) -> Vec<(&str, &Card)> {
    let cards = seen.items.iter().filter_map(|item| match &item.body {
        ItemBody::Card(card) if card.state == CardState::Pending => {
            Some((item.id.as_str(), &**card))
        }
        _ => None,
    });
    cards.collect()
}

/// The card that asks whether the two go on.
fn whether_to_go_on(seen: &Seen) -> Option<String> {
    let mut cards = waiting(seen).into_iter();
    let (id, _) = cards.find(|(_, card)| match &card.ask {
        CardAsk::Question { questions, .. } => {
            let mut options = questions.iter().flat_map(|question| &question.options);
            options.any(|option| option.label == GO_ON)
        }
        _ => false,
    })?;
    Some(id.to_owned())
}

/// What went from either to the other after the task.
#[derive(Debug)]
struct Said {
    answers: usize,
    questions: usize,
}

impl Said {
    async fn between(account: &Account, talk: &Talk, child: &str) -> Result<Self, String> {
        let here = look(account, &talk.session()).await?;
        let there = look(account, child).await?;
        Ok(Self {
            answers: told(&here.whole(&account.window).await?, REPORT_HEAD),
            questions: told(&there.whole(&account.window).await?, PARENT_HEAD),
        })
    }
}

/// How often it was told something that begins with `head`.
fn told(seen: &Seen, head: &str) -> usize {
    let is_one =
        |body: &ItemBody| matches!(body, ItemBody::User { text, .. } if text.starts_with(head));
    seen.items.iter().filter(|item| is_one(&item.body)).count()
}
