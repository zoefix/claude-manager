//! Goals of the crew in real Linux, with the account's own agents: Codex as the pilot and as the
//! member where the account has it alone, else each of the two once in either place. With each
//! request the offline model is told what a conversation has to work with. The work goes by those
//! tools alone: handed out, asked about, answered, done, reported, merged and landed.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use cm_client::Client;
use cm_model::Provider;
use cm_proto::{
    AddCrewMember, CrewGoal, CrewLandingState, CrewOutcome, CrewProjectTarget, CrewTaskDetail,
    CrewTaskTarget, CrewTasksQuery, NewCrewProject, StartCrewGoal, UpdateCrewProject, method,
};
use serde_json::{Value, json};

use super::account::{Account, target};
use super::link::ACCOUNT;
use super::model::{self, Asked, Claude};
use super::served::{Served, meanwhile};
use super::talk::{Opening, Seen, Talk, look};
use super::{part, seconds};

/// Four turns of two conversations, which start for the first time.
const GOAL_LIMIT: Duration = Duration::from_secs(3 * 60);
const TURN_LIMIT: Duration = Duration::from_secs(2 * 60);
const LOOK_LIMIT: Duration = Duration::from_secs(30);
const SOON: Duration = Duration::from_millis(500);

const PLACE: &str = "小工具";
const GUIDE: &str = "说明.md";
const BRANCH: &str = "main";
const MEMBER: &str = "文案";
const GOAL: &str = "给说明加一句欢迎的话，做完合进去。";
const HANDED: &str = "交给文案了，它写好会回来。";
const TITLE: &str = "加一句欢迎的话";
const SPEC: &str = "在 说明.md 最后加一句欢迎的话。用哪一句先问我，答了再写。";
const QUESTION: &str = "这两句用哪一句？";
const WELCOME: &str = "欢迎，慢慢看。";
const OTHER: &str = "你好，随便逛。";
const ASKED: &str = "问了，等回话。";
const DECIDED: &str = "定了，用第一句。";
const DONE: &str = "欢迎的话加在说明的最后一行了。";
const REPORTED: &str = "写好了，交回去。";
const LANDED: &str = "合进去了：说明的最后一行多了一句「欢迎，慢慢看。」";
/// How what the crew tells a conversation begins there.
const NEWS: &str = "[Crew update]";
const ANSWERED: &str = "Answer from ";

const LEADS: [&str; 4] = [
    "mcp__crew__start",
    "mcp__crew__answer",
    "mcp__crew__merge",
    "mcp__crew__land",
];
const WORKS: [&str; 4] = [
    "mcp__task__ask",
    "mcp__task__report",
    "mcp__task__wait",
    "mcp__task__note",
];
const SUB_SESSIONS: &str = "mcp__cm__start_session";
/// Said in a conversation of the person's own.
const OWN: &str = "说一句欢迎的话。";

/// Whose agent leads, and whose does the work.
#[derive(Debug, Clone, Copy)]
struct Crew {
    lead: Provider,
    member: Provider,
}

pub async fn on_a_served_daemon() {
    let served = Served::find("crew", "goals with the account's own agents").await;
    let (report, folder) = (&served.report, served.folder());
    let account = served.account(ACCOUNT).await;
    let ready = begin(&account, &folder).await;
    if report.check(
        "its agents count as signed in, and have the offline model",
        ready.is_ok(),
        format!("{ready:?}"),
    ) {
        for crew in ready.unwrap_or_default() {
            let name = format!("{} leads, {} works", crew.lead.name(), crew.member.name());
            part(report, &name, crew.reaches_a_goal(&account, &folder)).await;
        }
        part(report, "the person's own", own(&account, &folder)).await;
    }
    drop(account);
    report.finish();
}

async fn begin(account: &Account, folder: &Path) -> Result<Vec<Crew>, String> {
    account.start().await?;
    let guest = account.guest(folder.to_owned());
    model::install(&guest).await?;
    let view = ask::<method::InstanceGet>(&account.window, target(account.id)).await?;
    let (claude, codex) = (Provider::Claude, Provider::Codex);
    let (claudes, pairs) = match view.instance.has_claude {
        true => (Claude::Trusted, vec![(codex, claude), (claude, codex)]),
        false => (Claude::Missing, vec![(codex, codex)]),
    };
    model::make_up_sign_ins(account, &guest, claudes).await?;
    let crews = pairs.into_iter();
    Ok(crews.map(|(lead, member)| Crew { lead, member }).collect())
}

/// What somebody does step by step who is told what begins with `begins` and has `has` in it.
fn told(begins: &str, has: &str, then: &[Value]) -> Value {
    json!({ "begins": begins, "has": has, "then": then })
}

fn does(tool: &str, with: Value) -> Value {
    json!({ "call": tool, "with": with })
}

fn says(words: &str) -> Value {
    json!({ "say": words })
}

/// What a request comes to, or how it was refused.
async fn ask<M: method::Unary>(window: &Client, params: M::Params) -> Result<M::Output, String> {
    let answer = window.call::<M>(params).await;
    answer.map_err(|error| format!("{}: {} {error}", M::NAME, error.code))
}

impl Crew {
    /// What everybody says and does, whoever it is.
    fn lines(self) -> [Value; 5] {
        let task = json!({ "title": TITLE, "spec": SPEC, "member": MEMBER });
        let hands_out = does("mcp__crew__start", json!({ "tasks": [task] }));
        let question = json!({ "question": QUESTION, "options": [WELCOME, OTHER] });
        let answer = json!({ "task": "{task}", "answer": WELCOME });
        let words = format!("echo '{WELCOME}' >>{GUIDE} && git commit -q -a -m '{TITLE}'");
        let writes = match self.member {
            Provider::Claude => does("Bash", json!({ "command": words })),
            Provider::Codex => does("exec_command", json!({ "cmd": words })),
        };
        let reported = json!({ "standing": "done", "conclusion": DONE });
        let merges = does("mcp__crew__merge", json!({ "tasks": ["{task}"] }));
        let lands = does("mcp__crew__land", json!({}));
        [
            told(GOAL, "", &[hands_out, says(HANDED)]),
            told(TITLE, "", &[does("mcp__task__ask", question), says(ASKED)]),
            // The first that fits counts, and what was asked may be told again beside it.
            told(NEWS, DONE, &[merges, lands, says(LANDED)]),
            told(
                NEWS,
                QUESTION,
                &[does("mcp__crew__answer", answer), says(DECIDED)],
            ),
            told(
                ANSWERED,
                WELCOME,
                &[writes, does("mcp__task__report", reported), says(REPORTED)],
            ),
        ]
    }

    async fn reaches_a_goal(self, account: &Account, folder: &Path) -> Result<(), String> {
        let repository = Repository::create(folder.join(PLACE))?;
        let project = self.project(account, &repository).await?;
        let went = self.works(account, folder, &repository, &project).await;
        let moment = format!("{}-leads", self.lead.as_str());
        meanwhile(&account.report, &moment).await;
        let gone = ask::<method::CrewDeleteProject>(&account.window, project).await;
        account
            .report
            .check("the project goes", gone.is_ok(), format!("{gone:?}"));
        went
    }

    /// A project of that repository, whose pilot hears each piece of news as it comes.
    async fn project(
        self,
        account: &Account,
        repository: &Repository,
    ) -> Result<CrewProjectTarget, String> {
        let window = &account.window;
        let new = NewCrewProject {
            name: Some(PLACE.into()),
            folders: vec![repository.0.to_string_lossy().into_owned()],
            lead: Some(account.id),
            lead_provider: Some(self.lead),
        };
        let project = ask::<method::CrewCreateProject>(window, new).await?.id;
        let at_once = UpdateCrewProject {
            project: project.clone(),
            news_minutes: Some(0),
            ..UpdateCrewProject::default()
        };
        ask::<method::CrewUpdateProject>(window, at_once).await?;
        let worker = match self.member {
            Provider::Claude => json!({ "account": account.id }),
            Provider::Codex => json!({ "codex": account.id }),
        };
        let member = json!({ "name": MEMBER, "worker": worker });
        let member = AddCrewMember {
            project: project.clone(),
            member: serde_json::from_value(member).unwrap(),
        };
        ask::<method::CrewAddMember>(window, member).await?;
        Ok(CrewProjectTarget { project })
    }

    async fn works(
        self,
        account: &Account,
        folder: &Path,
        repository: &Repository,
        project: &CrewProjectTarget,
    ) -> Result<(), String> {
        let (report, window) = (&account.report, &account.window);
        let guest = account.guest(folder.to_owned());
        model::learn(&guest, &self.lines()).await?;
        let before = model::asked(&guest).await?.len();
        let began = Instant::now();
        let goal = StartCrewGoal {
            project: project.project.clone(),
            text: GOAL.into(),
            images: Vec::new(),
            folder: None,
            lead: None,
            base: None,
        };
        let goal = ask::<method::CrewStartGoal>(window, goal).await?.id;
        let landed = until_landed(window, project, &goal).await;
        let took = seconds(began.elapsed());
        let task = task_of(window, &goal).await?;
        let asked = model::asked(&guest).await?.split_off(before);

        for (name, said, is_pilot) in [
            ("the pilot has the tools to lead", GOAL, true),
            ("it has them as news come", NEWS, true),
            ("the member has the tools of its task", TITLE, false),
            ("it has them once it is answered", ANSWERED, false),
        ] {
            let (all, others) = match is_pilot {
                true => (LEADS, "mcp__task__"),
                false => (WORKS, "mcp__crew__"),
            };
            let given = given(&asked, said);
            let is_so = given.as_ref().is_some_and(|tools| {
                all.iter().all(|tool| tools.contains(tool))
                    && !tools.iter().any(|tool| tool.starts_with(others))
            });
            report.check(name, is_so, format!("{given:?}"));
        }
        let steps: Vec<_> = task.iter().flat_map(|task| &task.history).collect();
        let steps: Vec<_> = steps.iter().map(|step| step.what).collect();
        let text = std::fs::read_to_string(repository.0.join(GUIDE)).unwrap_or_default();
        let log = repository.git(&["log", "--format=%an: %s", BRANCH])?;
        report.check(
            "the work is done by them alone, and lands",
            landed.is_ok()
                && task
                    .as_ref()
                    .is_some_and(|task| task.task.outcome == Some(CrewOutcome::Succeeded))
                && text.lines().last() == Some(WELCOME),
            format!(
                "after {took}: {steps:?}; {text:?}; {}",
                log.replace('\n', "; ")
            ),
        );
        let pilot = landed?.session.ok_or("the goal has no conversation")?;
        let member = task.and_then(|task| task.task.session);
        let member = member.ok_or("the task has no conversation")?;
        for (name, session, last) in [
            ("the pilot's conversation shows it", &pilot, LANDED),
            ("the member's conversation shows it", &member, REPORTED),
        ] {
            let seen = until_said(account, session, last).await?;
            report.check(name, seen.has_answer(last), seen.words());
        }
        let index = account.index().await?;
        let mut listed = index.conversations.iter().map(|row| &row.session);
        report.check(
            "neither is in the account's list",
            !listed.any(|session| [&pilot, &member].contains(&session)),
            format!("{} others are", index.conversations.len()),
        );
        Ok(())
    }
}

/// The conversation as the crew's page shows it, once `words` were said there, or as it is then.
async fn until_said(account: &Account, session: &str, words: &str) -> Result<Seen, String> {
    let began = Instant::now();
    loop {
        let seen = look(account, session).await?.whole(&account.window);
        let seen = seen.await?;
        if seen.has_answer(words) || began.elapsed() > LOOK_LIMIT {
            return Ok(seen);
        }
        tokio::time::sleep(SOON).await;
    }
}

/// Until what it was to do is in the work branch.
async fn until_landed(
    window: &Client,
    project: &CrewProjectTarget,
    goal: &str,
) -> Result<CrewGoal, String> {
    let began = Instant::now();
    loop {
        let goals = ask::<method::CrewGoals>(window, project.clone()).await?;
        let goal = goals.into_iter().find(|each| each.id == goal);
        let goal = goal.ok_or("the goal is gone")?;
        let landing = goal.landing.as_ref().map(|landing| landing.state);
        if landing == Some(CrewLandingState::Landed) {
            return Ok(goal);
        }
        if began.elapsed() > GOAL_LIMIT {
            let CrewGoal { state, waiting, .. } = goal;
            return Err(format!(
                "not done within {}: {state:?}, waits for {waiting:?}, {landing:?}",
                seconds(GOAL_LIMIT)
            ));
        }
        tokio::time::sleep(SOON).await;
    }
}

/// The one task that was handed out for it, open or closed.
async fn task_of(window: &Client, goal: &str) -> Result<Option<CrewTaskDetail>, String> {
    for closed in [false, true] {
        let query = CrewTasksQuery {
            goal: Some(goal.to_owned()),
            closed,
            ..CrewTasksQuery::default()
        };
        let found = ask::<method::CrewTasks>(window, query).await?.tasks;
        if let Some(task) = found.into_iter().next() {
            let task = CrewTaskTarget { task: task.id };
            let detail = ask::<method::CrewTaskDetailGet>(window, task).await?;
            return Ok(Some(detail));
        }
    }
    Ok(None)
}

/// What Claude Manager gave the conversation to work with that was told what begins with `said`,
/// as it was told it.
fn given<'a>(asked: &'a [Asked], said: &str) -> Option<Vec<&'a str>> {
    let mut asked = asked.iter();
    let request = asked.find(|asked| asked.step == 0 && asked.said.starts_with(said))?;
    let tools = request.tools.iter().map(String::as_str);
    let is_ours = |tool: &&str| {
        let ours = ["mcp__crew__", "mcp__task__", "mcp__cm__"];
        ours.iter().any(|server| tool.starts_with(server))
    };
    Some(tools.filter(is_ours).collect())
}

/// Its Codex gets none of the crew's tools in it.
async fn own(account: &Account, folder: &Path) -> Result<(), String> {
    let guest = account.guest(folder.to_owned());
    let line = json!({ "begins": OWN, "then": [{ "say": WELCOME }] });
    model::learn(&guest, &[line]).await?;
    let talk = Talk::open(account, "the person's own", Opening::new(folder, OWN)).await?;
    talk.until_answered(OWN, TURN_LIMIT).await?;
    talk.close().await?;
    let asked = model::asked(&guest).await?;
    let given = given(&asked, OWN).unwrap_or_default();
    account.report.check(
        "it has the tools for sub-sessions, and none of the crew's",
        given.contains(&SUB_SESSIONS) && given.iter().all(|tool| tool.starts_with("mcp__cm__")),
        format!("{given:?}"),
    );
    Ok(())
}

/// A repository of this check's own in the person's folder, which goes with it however that ends.
struct Repository(PathBuf);

impl Repository {
    fn create(place: PathBuf) -> Result<Self, String> {
        let begun = std::fs::create_dir(&place);
        begun.map_err(|error| format!("{}: {error}", place.display()))?;
        let own = Self(place);
        let written = std::fs::write(own.0.join(GUIDE), "# 说明\n");
        written.map_err(|error| format!("{GUIDE}: {error}"))?;
        for args in [
            &["init", "-q", "-b", BRANCH][..],
            &["add", GUIDE],
            &["commit", "-q", "-m", "先写一份说明"],
        ] {
            own.git(args)?;
        }
        Ok(own)
    }

    fn git(&self, args: &[&str]) -> Result<String, String> {
        let mut git = Command::new("/usr/bin/git");
        git.args(["-c", "user.name=Test", "-c", "commit.gpgsign=false"])
            .args(["-c", "user.email=test@example.invalid"])
            .args(args)
            .current_dir(&self.0);
        let ran = cm_platform::std_child_output(&mut git);
        let ran = ran.map_err(|error| format!("git {args:?}: {error}"))?;
        let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
        match ran.status.success() {
            true => Ok(said(&ran.stdout)),
            false => Err(format!("git {args:?}: {}", said(&ran.stderr))),
        }
    }
}

impl Drop for Repository {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
