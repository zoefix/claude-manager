//! Work handed to the other agent, both ways: a conversation with Codex starts one with Claude
//! because the person asked for it, and one with Claude starts one with Codex. What it came to
//! comes back, it is asked once more, and the list says who started whom. Claude Code was never in
//! the folder, so the person first answers its question whether to trust it. A start that nobody
//! asked for waits for the person. What stays in the person's hands meanwhile is in `between.rs`.
//! Both agents talk to the offline model, and both sign-ins are made up. The tabs stay open, to
//! be looked at in the app.

use std::path::Path;
use std::time::{Duration, Instant};

use cm_model::Provider;
use cm_proto::chat::{self, CardAsk, CardState, ChatNeed, ItemBody, REPORT_HEAD};
use serde_json::{Value, json};

use super::account::Account;
use super::link::ACCOUNT;
use super::model::{self, Claude};
use super::past::{row, until_listed};
use super::served::{Served, meanwhile};
use super::talk::{Opening, Seen, Talk, look};
use super::{between, part, seconds, terminal};

/// The other agent may start for the first time.
const TURN_LIMIT: Duration = Duration::from_secs(3 * 60);
/// Until Claude Code is up and asks, and until it has taken the person's answer.
const QUESTION_LIMIT: Duration = Duration::from_secs(60);
const SOON: Duration = Duration::from_millis(500);
/// Set for a folder Claude Code was told to trust before, where it asks nothing.
const TRUSTED: &str = "CM_CHAIN_TRUSTED";
pub const START: &str = "mcp__cm__start_session";
pub const SEND: &str = "mcp__cm__send_to_session";
/// How a message of the conversation that started one begins there.
pub const PARENT_HEAD: &str = "[Message from the ";
const CONTEXT: &str = "文件夹就是现在这一个，里面的东西只看不改。";
pub const GUIDE: &str = "说明.md";
/// What the folder has, for the answers to be true.
const FILES: [(&str, &str); 3] = [
    (
        "index.html",
        "<!doctype html>\n<html lang=\"zh-CN\">\n  <title>周末去哪里</title>\n  <h1>周末去哪里</h1>\n  <p>先选一个城市，再选两天。</p>\n</html>\n",
    ),
    ("style.css", "h1 {\n  font-weight: 600;\n}\n"),
    (GUIDE, "# 说明\n\n先选一个城市，再选两天。\n"),
];

/// One conversation that hands work to another agent, and what everybody says in it.
struct Handing {
    name: &'static str,
    from: Provider,
    to: Provider,
    /// The other one was never in the folder, and asks the person before anything else.
    is_new_there: bool,
    said: &'static str,
    title: &'static str,
    task: &'static str,
    handed: &'static str,
    /// What the other one looks at first.
    looks: Value,
    found: &'static str,
    passed_on: &'static str,
    /// The person has it asked once more.
    more: &'static str,
    question: &'static str,
    asked: &'static str,
    found_then: &'static str,
    passed_on_then: &'static str,
}

fn claude_to_codex() -> Handing {
    Handing {
        name: "Claude hands to Codex",
        from: Provider::Claude,
        to: Provider::Codex,
        is_new_there: false,
        said: "开一个 Codex 的子对话，让它数一数这个文件夹里有几个文件。",
        title: "数一数有几个文件",
        task: "数一数工作文件夹里有几个文件，把数目和名字告诉我。",
        handed: "已经交给 Codex 了，它数完会把结果带回来。",
        looks: json!({ "call": "exec_command", "with": { "cmd": "ls" } }),
        found: "一共 3 个文件：index.html、style.css 和 说明.md。",
        passed_on: "Codex 数完了：一共 3 个文件，分别是 index.html、style.css 和 说明.md。",
        more: "再问问它，哪一个最大？",
        question: "哪一个文件最大？",
        asked: "问过去了，等它回话。",
        found_then: "最大的是 index.html。",
        passed_on_then: "它说最大的是 index.html。",
    }
}

fn codex_to_claude(folder: &Path, is_new_there: bool) -> Handing {
    Handing {
        name: "Codex hands to Claude",
        from: Provider::Codex,
        to: Provider::Claude,
        is_new_there,
        said: "开一个 Claude 的子对话，让它看看说明写得清不清楚。",
        title: "看说明写得清不清楚",
        task: "读一遍 说明.md，说说第一次用的人会卡在哪里。",
        handed: if is_new_there {
            "交给 Claude 了。它第一次进这个文件夹，会先问你信不信任，点开它答一下；看完它会把话带回来。"
        } else {
            "已经交给 Claude 了，它看完会把话带回来。"
        },
        looks: json!({ "call": "Read", "with": { "file_path": folder.join(GUIDE) } }),
        found: "大致清楚，只缺一句：选错了怎么改。",
        passed_on: "Claude 看过了：说明大致清楚，只缺一句「选错了怎么改」。",
        more: "再问问它，那一句放在哪里好？",
        question: "那一句放在哪里好？",
        asked: "问过去了，等它回话。",
        found_then: "放在最后一行，接着「再选两天」。",
        passed_on_then: "它说放在最后一行，接着「再选两天」。",
    }
}

/// Claude's own idea: the person asked for no conversation.
const UNASKED: &str = "说明里缺的那一句，你看怎么补？";
const UNASKED_TITLE: &str = "补上说明里缺的那一句";

impl Handing {
    fn lines(&self) -> [Value; 6] {
        let start = json!({
            "title": self.title, "prompt": self.task, "context": CONTEXT,
            "agent": self.to.as_str(), "person_asked": true,
        });
        let send = json!({ "session": "{id}", "message": self.question });
        [
            json!({ "begins": self.said, "then": [{ "call": START, "with": start }, { "say": self.handed }] }),
            json!({ "begins": self.title, "then": [self.looks, { "say": self.found }] }),
            json!({ "begins": REPORT_HEAD, "has": self.found, "then": [{ "say": self.passed_on }] }),
            json!({ "begins": self.more, "then": [{ "call": SEND, "with": send }, { "say": self.asked }] }),
            json!({ "begins": PARENT_HEAD, "has": self.question, "then": [{ "say": self.found_then }] }),
            json!({ "begins": REPORT_HEAD, "has": self.found_then, "then": [{ "say": self.passed_on_then }] }),
        ]
    }
}

pub async fn on_a_served_daemon() {
    let title = "work handed to the other agent, both ways";
    let served = Served::find("both", title).await;
    let account = served.account(ACCOUNT).await;
    let folder = served.folder();
    let there = codex_to_claude(&folder, std::env::var_os(TRUSTED).is_none());
    let here = claude_to_codex();
    let ready = begin(&account, &folder, &[&there, &here]).await;
    if served.report.check(
        "both agents count as signed in, and have the offline model",
        ready.is_ok(),
        format!("{ready:?}"),
    ) {
        for handing in [&there, &here] {
            part(
                &served.report,
                handing.name,
                hand(&account, &folder, handing),
            )
            .await;
        }
        part(
            &served.report,
            "nobody asked for one",
            unasked(&account, &folder),
        )
        .await;
        part(
            &served.report,
            "it asks where it works",
            between::asks_where_it_works(&account, &folder),
        )
        .await;
        part(
            &served.report,
            "ten times and no more",
            between::stop_after_ten(&account, &folder),
        )
        .await;
    }
    drop(account);
    served.report.finish();
}

/// What the conversations are about.
pub fn fill(folder: &Path) -> Result<(), String> {
    for (name, text) in FILES {
        std::fs::write(folder.join(name), text).map_err(|error| format!("{name}: {error}"))?;
    }
    Ok(())
}

async fn begin(account: &Account, folder: &Path, handings: &[&Handing]) -> Result<(), String> {
    fill(folder)?;
    let guest = account.guest(folder.to_owned());
    account.start().await?;
    model::install(&guest).await?;
    let idea = json!({
        "title": UNASKED_TITLE, "prompt": "在 说明.md 最后补一句：选错了怎么改。", "context": CONTEXT,
        "agent": Provider::Codex.as_str(), "person_asked": false,
    });
    let idea = json!({
        "begins": UNASKED,
        "then": [{ "call": START, "with": idea }, { "say": "好，那就先不开。" }],
    });
    let lines = handings.iter().flat_map(|handing| handing.lines());
    let lines: Vec<_> = lines.chain([idea]).collect();
    model::learn(&guest, &lines).await?;
    let folder_is = if handings.iter().any(|handing| handing.is_new_there) {
        Claude::New
    } else {
        Claude::Trusted
    };
    model::make_up_sign_ins(account, &guest, folder_is).await
}

async fn hand(account: &Account, folder: &Path, handing: &Handing) -> Result<(), String> {
    let report = &account.report;
    let opening = Opening {
        provider: handing.from,
        ..Opening::new(folder, handing.said)
    };
    let talk = Talk::open(account, handing.name, opening).await?;
    talk.until_answered(handing.said, TURN_LIMIT).await?;
    let seen = talk.seen();
    let turn = seen.turn(handing.said).ok_or("the sentence is gone")?;
    let (session, card) = started(&turn.sub_sessions(), handing.title);
    report.check(
        "it starts at once, as the person asked for it",
        session.is_some() && turn.answer() == handing.handed,
        format!("{card}; {}", turn.answer()),
    );
    let child = session.ok_or("there is no other conversation")?;
    if handing.is_new_there {
        is_let_in(account, &child).await?;
    }

    comes_back(&talk, handing.found, handing.passed_on).await?;
    let other = look(account, &child).await?;
    let is_theirs = match handing.to {
        Provider::Claude => other.provider == chat::Provider::Claude,
        Provider::Codex => other.provider == chat::Provider::Codex,
    };
    report.check(
        "the other agent got the task whole, and did it",
        is_theirs
            && is_told(&other, handing.title, handing.task)
            && other.has_answer(handing.found),
        other.words(),
    );

    let parent = talk.session();
    let listed = until_listed(account, |index| {
        row(index, &child).is_some_and(|row| row.parent.is_some())
    })
    .await?;
    let row = row(&listed, &child).ok_or("the list has lost it")?;
    report.check(
        "the list says who started it, and whose it is",
        row.parent.as_deref() == Some(&*parent)
            && row.provider == handing.to
            && row.given_title.as_deref() == Some(handing.title),
        format!(
            "{:?} {:?} from {:?}",
            row.provider, row.given_title, row.parent
        ),
    );

    talk.say(handing.more).await?;
    comes_back(&talk, handing.found_then, handing.passed_on_then).await?;
    let other = look(account, &child).await?;
    report.check(
        "it is asked once more, in the same conversation",
        is_told(&other, PARENT_HEAD, handing.question) && other.has_answer(handing.found_then),
        other.words(),
    );
    Ok(())
}

/// Claude Code asks whether to trust the folder, which the person answers in its terminal; the
/// task goes in by itself after that.
async fn is_let_in(account: &Account, child: &str) -> Result<(), String> {
    let began = Instant::now();
    let mut seen = look(account, child).await?;
    while seen.need.is_none() && began.elapsed() < QUESTION_LIMIT {
        tokio::time::sleep(SOON).await;
        seen = look(account, child).await?;
    }
    account.report.check(
        "it says that it waits for the person in its terminal",
        matches!(seen.need, Some(ChatNeed::Terminal { .. })),
        format!(
            "after {}: {:?}, {}",
            seconds(began.elapsed()),
            seen.need,
            seen.words()
        ),
    );
    meanwhile(&account.report, "asks").await;
    let took = terminal::trust_folder(account, child, QUESTION_LIMIT).await?;
    let took = seconds(took);
    account
        .report
        .line(format!("it has the person's answer after {took}"));
    Ok(())
}

/// Waits until what the other one `found` is passed on to the person.
async fn comes_back(talk: &Talk, found: &str, passed_on: &str) -> Result<(), String> {
    let what = format!("`{passed_on}`");
    let took = talk
        .until(&what, TURN_LIMIT, |seen| seen.has_answer(passed_on))
        .await?;
    let seen = talk.seen();
    let reports = seen.items.iter().filter(|item| {
        matches!(&item.body, ItemBody::User { text, is_report: true, .. } if text.contains(found))
    });
    let reports = reports.count();
    talk.report.check(
        "what it came to comes back, once",
        reports == 1,
        format!("{reports} times, {} after the last look", seconds(took)),
    );
    Ok(())
}

/// The session a card says it started one of that title as, and what else it says.
pub fn started(cards: &[(&CardAsk, &CardState)], wanted: &str) -> (Option<String>, String) {
    let words = format!("{cards:?}");
    let session = cards.iter().find_map(|(ask, _)| match ask {
        CardAsk::SubSession { title, session, .. } if title == wanted => session.clone(),
        _ => None,
    });
    (session, words)
}

/// Whether somebody told it something that begins with `head` and has `words`.
fn is_told(seen: &Seen, head: &str, words: &str) -> bool {
    seen.items.iter().any(|item| {
        matches!(&item.body, ItemBody::User { text, .. } if text.starts_with(head) && text.contains(words))
    })
}

async fn unasked(account: &Account, folder: &Path) -> Result<(), String> {
    let opening = Opening {
        provider: Provider::Claude,
        ..Opening::new(folder, UNASKED)
    };
    let talk = Talk::open(account, "Claude's own idea", opening).await?;
    let (_, words) = talk.until_asked(UNASKED, TURN_LIMIT).await?;
    let index = account.index().await?;
    let titles = index.conversations.iter();
    let titles: Vec<_> = titles
        .filter_map(|row| row.given_title.as_deref())
        .collect();
    account.report.check(
        "it waits for the person, and nothing has started",
        words.contains(UNASKED_TITLE) && !titles.contains(&UNASKED_TITLE),
        format!("{words}; started so far: {titles:?}"),
    );
    Ok(())
}
