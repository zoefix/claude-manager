//! Claude taken out of an account that has both agents, given back, and at last taken out with all
//! the person had of it. Codex goes on as if nothing were, and what was said with Claude is there
//! again once that is back.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use cm_model::Provider;
use cm_proto::{ClaudeEngineStanding, InstanceState, SetupState, method};
use serde_json::json;

use super::account::{Account, target};
use super::guest::Guest;
use super::link::ACCOUNT;
use super::model::{self, Claude};
use super::served::{Served, meanwhile};
use super::talk::{Opening, Talk};
use super::{both, part, seconds};

const SETUP_LIMIT: Duration = Duration::from_secs(45 * 60);
const TURN_LIMIT: Duration = Duration::from_secs(3 * 60);
const LOOK_LIMIT: Duration = Duration::from_secs(60);
const SOON: Duration = Duration::from_millis(500);

/// By this the setup of an account without Claude goes.
pub const MARK: &str = "/var/lib/cm/provisioned-without-claude";
const PROGRAMS: [&str; 3] = [
    "~/.local/bin/claude",
    "~/.local/share/claude",
    "/usr/lib/claude-desktop",
];
/// What Claude Code and Claude Desktop have in Linux, and by which mark the setup goes.
const OF_CLAUDE: &str = r#"for place in ~/.claude* ~/.config/Claude* ~/.local/bin/claude \
  ~/.local/share/claude /usr/lib/claude-desktop /var/lib/cm/provisioned*; do
  [ ! -e "$place" ] || printf '%s\n' "$place" | sed "s|^$HOME/|~/|"
done
command -v claude claude-desktop || true"#;

const TO_CODEX: &str = "数一数这个文件夹里有几个文件。";
const FROM_CODEX: &str = "一共 3 个文件：index.html、style.css 和 说明.md。";
const TO_CLAUDE: &str = "看看说明写得清不清楚。";
const FROM_CLAUDE: &str = "大致清楚，只缺一句：选错了怎么改。";
const LONG_ONE: &str = "把整份说明念一遍，慢一点。";
/// What Codex is asked later, and says.
const LATER: [(&str, &str); 3] = [
    ("哪一个最大？", "最大的是 index.html。"),
    ("哪一个最小？", "最小的是 style.css。"),
    ("还有别的吗？", "没有了，就这三个。"),
];
const MORE_TO_CLAUDE: &str = "那一句放在哪里好？";
const MORE_FROM_CLAUDE: &str = "放在最后一行，接着「再选两天」。";

/// What there is of Claude's in an account's Linux, a line each.
pub async fn of_claude(guest: &Guest) -> Result<String, String> {
    guest.sh(OF_CLAUDE).await
}

pub async fn on_a_served_daemon() {
    let title = "Claude taken out, given back, and taken out for good";
    let served = Served::find("without", title).await;
    let account = served.account(ACCOUNT).await;
    part(
        &served.report,
        "Codex without Claude, and with it again",
        async {
            let had = Had::with_each(&account, served.folder()).await?;
            had.stays_while_it_answers().await?;
            had.taken_out().await?;
            meanwhile(&served.report, "without").await;
            had.given_back().await?;
            meanwhile(&served.report, "again").await;
            had.taken_out_for_good().await
        },
    )
    .await;
    drop(account);
    served.report.finish();
}

/// A conversation with each of the two, in tabs that stay.
struct Had<'a> {
    account: &'a Account,
    guest: Guest,
    folder: PathBuf,
    codex: Talk,
    claude: Talk,
}

impl<'a> Had<'a> {
    async fn with_each(account: &'a Account, folder: PathBuf) -> Result<Self, String> {
        account.start().await?;
        let guest = account.guest(folder.clone());
        both::fill(&folder)?;
        model::install(&guest).await?;
        let long: String = (1..=300)
            .map(|number| format!("第 {number} 行，"))
            .collect();
        let said = [
            (TO_CODEX, FROM_CODEX),
            (TO_CLAUDE, FROM_CLAUDE),
            (LONG_ONE, &long),
            (MORE_TO_CLAUDE, MORE_FROM_CLAUDE),
        ];
        let lines = said.into_iter().chain(LATER);
        let lines: Vec<_> = lines
            .map(|(said, answer)| json!({ "begins": said, "then": [{ "say": answer }] }))
            .collect();
        model::learn(&guest, &lines).await?;
        model::make_up_sign_ins(account, &guest, Claude::Trusted).await?;
        let codex = Talk::open(account, "with Codex", Opening::new(&folder, TO_CODEX)).await?;
        codex.until_answered(TO_CODEX, TURN_LIMIT).await?;
        let with_claude = Opening {
            provider: Provider::Claude,
            ..Opening::new(&folder, TO_CLAUDE)
        };
        let claude = Talk::open(account, "with Claude", with_claude).await?;
        claude.until_answered(TO_CLAUDE, TURN_LIMIT).await?;
        account.report.check(
            "both answer",
            codex.seen().has_answer(FROM_CODEX) && claude.seen().has_answer(FROM_CLAUDE),
            format!("{}; {}", codex.seen().words(), claude.seen().words()),
        );
        Ok(Self {
            account,
            guest,
            folder,
            codex,
            claude,
        })
    }

    /// Nothing is taken out from under an answer.
    async fn stays_while_it_answers(&self) -> Result<(), String> {
        self.claude.say(LONG_ONE).await?;
        self.claude
            .until("it answers", TURN_LIMIT, |seen| {
                seen.turn(LONG_ONE)
                    .is_some_and(|turn| !turn.items.is_empty())
            })
            .await?;
        let refused = self.account.remove(Provider::Claude, false).await;
        self.account.report.check(
            "it is not taken out while it answers",
            refused
                .as_ref()
                .is_err_and(|why| why.contains("conversations_running")),
            format!("{refused:?}"),
        );
        self.claude.stop_turn().await?;
        self.claude.until_answered(LONG_ONE, TURN_LIMIT).await?;
        Ok(())
    }

    async fn taken_out(&self) -> Result<(), String> {
        let report = &self.account.report;
        let took = self.account.remove(Provider::Claude, false).await?;
        let there = of_claude(&self.guest).await?;
        let status = self.account.status();
        report.check(
            "Claude is out, and what the person has of it stays",
            status.state == InstanceState::Running
                && status.engines.is_none()
                && there.contains(MARK)
                && there.contains("~/.claude")
                && !PROGRAMS.iter().any(|place| there.contains(place)),
            format!("after {}: {}", seconds(took), there.replace('\n', "; ")),
        );
        report.line(format!("Claude's tab then: {}", self.claude.seen().words()));
        self.codex_goes_on("Codex goes on in the same conversation", LATER[0])
            .await?;
        let listed = self.listed().await?;
        report.check(
            "the list has Codex's conversation, and Claude's no more",
            listed == [self.codex.session()],
            format!("{listed:?}"),
        );
        Ok(())
    }

    async fn given_back(&self) -> Result<(), String> {
        let report = &self.account.report;
        let since = report.elapsed();
        self.account.add(Provider::Claude).await?;
        self.account
            .until("Claude Code is back", SETUP_LIMIT, |status| {
                let claude = status.claude_code.as_ref();
                status.setup == Some(SetupState::Done)
                    && claude.is_some_and(|claude| claude.version.is_some())
            })
            .await?;
        let took = seconds(report.elapsed() - since);
        let standing = self.until_ready().await;
        report.check(
            "Claude is back, and signed in as before",
            standing.is_ok(),
            format!("after {took}: {standing:?}"),
        );
        let listed = self.listed().await?;
        let session = self.claude.session();
        report.check(
            "its conversation is in the list again",
            listed.contains(&session) && listed.contains(&self.codex.session()),
            format!("{listed:?}"),
        );
        let going_on = Opening {
            provider: Provider::Claude,
            ..Opening::going_on(&self.folder, &session)
        };
        let talk = Talk::open(self.account, "with Claude again", going_on).await?;
        talk.until("the old words can be read", TURN_LIMIT, |seen| {
            seen.earlier.is_some() || seen.times_said(TO_CLAUDE) == 1
        })
        .await?;
        let window = &self.account.window;
        let seen = talk.seen().whole(window).await?;
        report.check(
            "the old words are there",
            seen.times_said(TO_CLAUDE) == 1 && seen.has_answer(FROM_CLAUDE),
            seen.words(),
        );
        talk.say(MORE_TO_CLAUDE).await?;
        talk.until_answered(MORE_TO_CLAUDE, TURN_LIMIT).await?;
        let seen = talk.seen().whole(window).await?;
        report.check(
            "it goes on where it was",
            seen.times_said(TO_CLAUDE) == 1 && seen.has_answer(MORE_FROM_CLAUDE),
            seen.words(),
        );
        self.codex_goes_on("Codex heard nothing of it", LATER[1])
            .await
    }

    async fn taken_out_for_good(&self) -> Result<(), String> {
        let took = self.account.remove(Provider::Claude, true).await?;
        let there = of_claude(&self.guest).await?;
        self.account.report.check(
            "taken out for good, nothing of it is left",
            there == MARK,
            format!("after {}: {}", seconds(took), there.replace('\n', "; ")),
        );
        self.codex_goes_on("Codex is there still", LATER[2]).await
    }

    async fn codex_goes_on(&self, name: &str, (said, wanted): (&str, &str)) -> Result<(), String> {
        self.codex.say(said).await?;
        self.codex.until_answered(said, TURN_LIMIT).await?;
        let seen = self.codex.seen();
        let answer = seen.turn(said).map(|turn| turn.answer());
        self.account
            .report
            .check(name, answer.as_deref() == Some(wanted), seen.words());
        Ok(())
    }

    /// The conversations of these two agents that the list beside the tabs has.
    async fn listed(&self) -> Result<Vec<String>, String> {
        let index = self.account.index().await?;
        let ours = [self.codex.session(), self.claude.session()];
        let listed = index.conversations.into_iter().map(|row| row.session);
        Ok(listed.filter(|session| ours.contains(session)).collect())
    }

    async fn until_ready(&self) -> Result<(), String> {
        let began = Instant::now();
        loop {
            let asked = target(self.account.id);
            let engines = self.account.window.call::<method::EngineRefresh>(asked);
            let standing = engines.await.map(|engines| engines.cli.state);
            match standing {
                Ok(ClaudeEngineStanding::Ready) => return Ok(()),
                other if began.elapsed() > LOOK_LIMIT => return Err(format!("{other:?}")),
                _ => tokio::time::sleep(SOON).await,
            }
        }
    }
}
