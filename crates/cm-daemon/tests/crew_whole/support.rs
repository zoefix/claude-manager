//! A daemon on scripted Claude Code with the accounts Boss (the lead) and Lucky, Codex on this
//! computer, and a git repository on `main` that is shared with Boss.

use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_client::Client;
use cm_daemon::testing::{
    LeadConnection, ScriptedConversation, ScriptedRunners, open_crew_tools, script_next_chats,
};
use cm_daemon::{Endpoints, Options, RuntimeChoice};
use cm_model::InstanceId;
use cm_proto::chat::ChatRef;
use cm_proto::{
    CrewGoal, CrewLineup, CrewLineupQuery, CrewProject, CrewProjectTarget, CrewTask,
    CrewTaskDetail, CrewTaskState, CrewTaskTarget, CrewTasksQuery, NewCrewProject, OpenCrewGoal,
    StartCrewGoal, UpdateCrewProject, method,
};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::codex::Codex;
use crate::common::{
    TestDaemon, canonical, fast_timing, project_dir, ready_instance, share, test_shortcuts,
};
use crate::crew_chat::{entered, filled, hello, took, turn_end};

/// Longer than anything here takes, also on a busy computer.
pub const PATIENCE: Duration = Duration::from_secs(45);

pub struct Whole {
    pub daemon: TestDaemon,
    pub cli: Client,
    pub runners: ScriptedRunners,
    pub boss: InstanceId,
    pub lucky: InstanceId,
    pub agent: String,
    pub codex: Codex,
    pub repo: PathBuf,
    folder: TempDir,
}

/// The conversations of the daemon that starts next on `dir` run on these.
pub fn scripted(dir: &TempDir) -> ScriptedRunners {
    cm_daemon::testing::forget_memory();
    let (kept, tick) = (Duration::from_millis(400), Duration::from_millis(100));
    script_next_chats(&dir.path().join("data"), kept, tick)
}

/// A daemon on `dir`, its conversations on scripted runners from its start.
async fn launch(dir: TempDir) -> (TestDaemon, ScriptedRunners) {
    let runners = scripted(&dir);
    let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
    let home = shortcuts.home.clone();
    let daemon = TestDaemon::launch_with(dir, move |paths, secrets, open_app| Options {
        paths: paths.clone(),
        runtime: RuntimeChoice::Fake,
        secrets,
        home,
        timing: fast_timing(),
        shortcuts,
        endpoints: Endpoints::unchecked(),
        open_app,
        guest_browser: cm_daemon::GuestBrowserChoice::Always,
    })
    .await;
    (daemon, runners)
}

pub fn git(dir: &Path, args: &[&str]) -> String {
    let (worked, text) = try_git(dir, args);
    assert!(worked, "git {args:?} failed: {text}");
    text
}

pub fn try_git(dir: &Path, args: &[&str]) -> (bool, String) {
    let mut command = std::process::Command::new("/usr/bin/git");
    command
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir);
    let output = cm_platform::std_child_output(&mut command).unwrap();
    let said = if output.status.success() {
        output.stdout
    } else {
        output.stderr
    };
    let text = String::from_utf8_lossy(&said).trim().to_owned();
    (output.status.success(), text)
}

/// A member writes `text` to `file` in its worktree and commits it.
pub fn commit(worktree: &Path, file: &str, text: &str) {
    std::fs::write(worktree.join(file), text).unwrap();
    git(worktree, &["add", file]);
    git(worktree, &["commit", "-q", "-m", &format!("Write {file}")]);
}

impl Whole {
    pub async fn start() -> Self {
        let (daemon, runners) = launch(TempDir::new().unwrap()).await;
        Self::on(daemon, runners).await
    }

    /// The accounts, Codex and the repository on `daemon`.
    pub async fn on(daemon: TestDaemon, runners: ScriptedRunners) -> Self {
        let cli = daemon.client().await;
        let boss = ready_instance(&cli, "Boss").await.instance.id;
        let lucky = ready_instance(&cli, "Lucky").await.instance.id;
        let folder = project_dir();
        git(folder.path(), &["init", "-q", "-b", "main"]);
        commit(folder.path(), "app.txt", "hello\n");
        share(&cli, folder.path(), boss).await;
        let repo = canonical(folder.path());
        let codex = Codex::install(&daemon.dir.path().canonicalize().unwrap().join("codex"));
        let agent = cli
            .call::<method::TeamAddAgent>(
                serde_json::from_value(json!({
                    "name": "Codex", "kind": "codex", "args": [], "concurrency": 1,
                    "program": codex.program().to_str().unwrap(),
                }))
                .unwrap(),
            )
            .await
            .unwrap()
            .id;
        Self {
            daemon,
            cli,
            runners,
            boss,
            lucky,
            agent,
            codex,
            repo,
            folder,
        }
    }

    pub fn data(&self) -> &Path {
        self.daemon.paths.data_dir()
    }

    /// The daemon stops, `between` changes what it keeps, and it starts again on it.
    pub async fn restarted(self, between: impl FnOnce(&Path)) -> Self {
        drop(self.cli);
        let state = self.daemon.paths.state_db();
        let dir = self.daemon.stop().await;
        between(&state);
        let (daemon, runners) = launch(dir).await;
        let cli = daemon.client().await;
        Self {
            daemon,
            cli,
            runners,
            ..self
        }
    }

    /// Stops the daemon; what it leaves is the test's to look at.
    pub async fn stop(self) -> TempDir {
        drop(self.cli);
        let dir = self.daemon.stop().await;
        drop(self.folder);
        dir
    }

    /// Its pilots hear each piece of news as it comes, which these tests follow, not at a pace.
    pub async fn project(&self) -> CrewProject {
        let project = self
            .cli
            .call::<method::CrewCreateProject>(NewCrewProject {
                name: Some("Editor".into()),
                folders: vec![self.repo.to_str().unwrap().into()],
                lead: Some(self.boss),
            })
            .await
            .unwrap();
        let at_once = UpdateCrewProject {
            project: project.id,
            news_minutes: Some(0),
            ..UpdateCrewProject::default()
        };
        self.cli
            .call::<method::CrewUpdateProject>(at_once)
            .await
            .unwrap()
    }

    pub async fn project_now(&self, id: &str) -> CrewProject {
        let projects = self.cli.call::<method::CrewProjects>(()).await.unwrap();
        projects
            .into_iter()
            .find(|project| project.id == id)
            .unwrap()
    }

    pub async fn goal_now(&self, project: &str, id: &str) -> CrewGoal {
        let target = CrewProjectTarget {
            project: project.into(),
        };
        let goals = self.cli.call::<method::CrewGoals>(target).await.unwrap();
        goals.into_iter().find(|goal| goal.id == id).unwrap()
    }

    pub async fn until_goal(
        &self,
        project: &str,
        id: &str,
        what: &str,
        wanted: impl Fn(&CrewGoal) -> bool,
    ) -> CrewGoal {
        let mut last = None;
        let found = tokio::time::timeout(PATIENCE, async {
            loop {
                let goal = self.goal_now(project, id).await;
                if wanted(&goal) {
                    return goal;
                }
                last = Some(goal);
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        })
        .await;
        found.unwrap_or_else(|_| panic!("the goal comes to be {what}: {last:?}"))
    }

    pub async fn detail(&self, task: &str) -> CrewTaskDetail {
        self.cli
            .call::<method::CrewTaskDetailGet>(CrewTaskTarget { task: task.into() })
            .await
            .unwrap()
    }

    pub async fn task(&self, task: &str) -> CrewTask {
        self.detail(task).await.task
    }

    pub async fn until(
        &self,
        task: &str,
        what: &str,
        wanted: impl Fn(&CrewTask) -> bool,
    ) -> CrewTask {
        let mut last = None;
        let found = tokio::time::timeout(PATIENCE, async {
            loop {
                let found = self.task(task).await;
                if wanted(&found) {
                    return found;
                }
                last = Some(found);
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        })
        .await;
        found.unwrap_or_else(|_| panic!("the task comes to be {what}: {last:?}"))
    }

    pub async fn until_state(&self, task: &str, state: CrewTaskState) -> CrewTask {
        self.until(task, &format!("{state:?}"), |task| task.state == state)
            .await
    }

    pub async fn tasks(&self, goal: &str, closed: bool) -> Vec<CrewTask> {
        let query = CrewTasksQuery {
            goal: Some(goal.into()),
            closed,
            ..CrewTasksQuery::default()
        };
        self.cli
            .call::<method::CrewTasks>(query)
            .await
            .unwrap()
            .tasks
    }

    pub async fn conversation(&self, chat: &ChatRef) -> ScriptedConversation {
        tokio::time::timeout(PATIENCE, async {
            loop {
                let found = self.runners.find(chat);
                if let Some(found) = found.filter(|found| !found.is_closed()) {
                    return found;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the conversation starts")
    }

    /// A task's conversation that a message containing `text` started, got going with it.
    pub async fn member(&self, task: &str, text: &str) -> ScriptedConversation {
        let task = self
            .until(task, "in a conversation", |task| task.chat.is_some())
            .await;
        let chat = self.conversation(task.chat.as_ref().unwrap()).await;
        chat.lines(hello());
        entered(&chat, text).await;
        chat
    }

    /// A goal whose lead got going, took its first message in and works on it.
    pub async fn goal(&self, project: &str, text: &str) -> Lead {
        let goal = self
            .cli
            .call::<method::CrewStartGoal>(StartCrewGoal {
                project: project.into(),
                text: text.into(),
                images: Vec::new(),
                folder: None,
                lead: None,
                base: None,
            })
            .await
            .unwrap();
        self.lead(project, &goal.id, text).await
    }

    /// The goal's conversation, which the person opened and then said `text` to, once it took
    /// that in; opening it alone starts no turn.
    pub async fn opened(&self, project: &str, goal: &str, text: &str) -> Lead {
        self.cli
            .call::<method::CrewOpenGoal>(OpenCrewGoal {
                goal: goal.into(),
                anew: false,
            })
            .await
            .unwrap();
        let chat = self
            .until_goal(project, goal, "led", |goal| goal.chat.is_some())
            .await
            .chat
            .unwrap();
        let opened = self.conversation(&chat).await;
        crate::crew_chat::settle().await;
        assert!(filled(&opened).is_empty(), "{:?}", filled(&opened));
        let words = cm_proto::SendCrewGoal {
            goal: goal.into(),
            key: "said".into(),
            text: text.into(),
            images: Vec::new(),
        };
        self.cli.call::<method::CrewSendGoal>(words).await.unwrap();
        self.lead(project, goal, text).await
    }

    /// The goal's lead as it was started, once it took `text` in and works on it.
    pub async fn lead(&self, project: &str, goal: &str, text: &str) -> Lead {
        let goal = self
            .until_goal(project, goal, "led", |goal| goal.chat.is_some())
            .await;
        let chat = self.conversation(goal.chat.as_ref().unwrap()).await;
        chat.lines(hello());
        let first = entered(&chat, text).await;
        chat.lines(crate::crew_chat::took("lead", &first));
        let server = chat.own_server().unwrap();
        let tools = open_crew_tools(self.data(), Some(self.boss), &server)
            .await
            .unwrap()
            .unwrap();
        Lead {
            goal,
            chat,
            first,
            tools,
            heard: 0,
        }
    }

    /// The tools of `task`'s run in an account's conversation.
    pub async fn member_tools(
        &self,
        account: InstanceId,
        chat: &ScriptedConversation,
    ) -> LeadConnection {
        let server = chat.own_server().unwrap();
        open_crew_tools(self.data(), Some(account), &server)
            .await
            .unwrap()
            .unwrap()
    }

    /// The tools of a run on this computer.
    pub async fn agent_tools(&self, server: &str) -> LeadConnection {
        open_crew_tools(self.data(), None, server)
            .await
            .unwrap()
            .unwrap()
    }

    pub async fn lineups(&self, project: &str) -> Vec<CrewLineup> {
        let query = CrewLineupQuery {
            project: project.into(),
        };
        self.cli.call::<method::CrewLineups>(query).await.unwrap()
    }

    /// Adds Lucky as 後端 and Codex as 前端, as the app does.
    pub async fn add_members(&self, project: &str) {
        for (name, worker) in [
            ("後端", json!({"account": self.lucky})),
            ("前端", json!({"agent": self.agent})),
        ] {
            let member = json!({
                "project": project,
                "member": {"name": name, "worker": worker, "isLead": false, "seats": 2},
            });
            self.cli
                .call::<method::CrewAddMember>(serde_json::from_value(member).unwrap())
                .await
                .unwrap();
        }
    }

    pub fn worktrees(&self) -> Vec<String> {
        git(&self.repo, &["worktree", "list", "--porcelain"])
            .lines()
            .filter_map(|line| line.strip_prefix("worktree "))
            .map(str::to_owned)
            .collect()
    }

    pub fn branches(&self) -> Vec<String> {
        git(
            &self.repo,
            &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
        )
        .lines()
        .map(str::to_owned)
        .collect()
    }
}

/// A goal's lead: its conversation, and its tools as its Claude Code has them.
pub struct Lead {
    pub goal: CrewGoal,
    pub chat: ScriptedConversation,
    /// What its first turn was given.
    pub first: String,
    tools: LeadConnection,
    heard: usize,
}

impl Lead {
    /// Calls tool `name`; its answer.
    pub async fn call(&mut self, name: &str, arguments: Value) -> Value {
        answer(self.tools.call(name, arguments).await.unwrap()).unwrap()
    }

    /// Waits until news with `words` in it reached the lead, and has it read it.
    pub async fn hears(&mut self, words: &str) -> String {
        let text = entered(&self.chat, words).await;
        assert!(text.starts_with("[Crew update]"), "{text}");
        self.chat.line(crate::crew_chat::read(&text));
        self.heard += 1;
        text
    }

    /// Ends turn `turn`, then takes the news that waited for that, with `words` in it, as turn
    /// `next`.
    pub async fn hears_after(&mut self, turn: &str, next: &str, words: &str) -> String {
        // What just happened is news by then.
        crate::crew_chat::settle().await;
        self.chat.line(turn_end(turn));
        let text = entered(&self.chat, words).await;
        assert!(text.starts_with("[Crew update]"), "{text}");
        self.chat.lines(took(next, &text));
        self.heard += 1;
        text
    }

    /// How many messages with `words` it was given so far.
    pub fn told(&self, words: &str) -> usize {
        filled(&self.chat)
            .iter()
            .filter(|text| text.contains(words))
            .count()
    }

    /// Starts `tasks`; their ids.
    pub async fn start(&mut self, tasks: Value) -> Vec<String> {
        let answer = self.call("start", json!({ "tasks": tasks })).await;
        answer["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|task| {
                assert!(task.get("error").is_none(), "{task}");
                task["id"].as_str().unwrap().to_owned()
            })
            .collect()
    }
}

/// What a `tools/call` answered.
pub fn answer(result: Value) -> Result<Value, String> {
    let text = result["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    if result["isError"] == true {
        return Err(text);
    }
    Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

/// Reports a task done over its own tools.
pub async fn report(tools: &mut LeadConnection, summary: &str) {
    report_with(tools, summary, &[]).await;
}

/// The same, naming `files`.
pub async fn report_with(tools: &mut LeadConnection, summary: &str, files: &[&str]) {
    let arguments = json!({"outcome": "succeeded", "summary": summary, "files": files});
    answer(tools.call("report", arguments).await.unwrap()).unwrap();
}
