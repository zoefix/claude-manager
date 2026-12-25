//! The crew's tools in a conversation with Codex. Its one server keeps the program of an MCP
//! server for as long as it has the conversation open, over several runs of it: so which run the
//! conversation is in is looked up at every call, and between two its tools are closed.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::{
    CLOSED, LEAD_SETTINGS, LeadTools, TASK_SETTINGS, TaskTools, lead_schema, member_schema,
};
use crate::chat::runners::OwnServer;
use crate::crew::Crew;
use crate::mcp::builtin_rpc::{self, Progress, Tools};
use crate::mcp::codex::OwnRun;
use crate::mcp::{GuestPipe, JobOwner};

pub(crate) struct OwnTools {
    crew: Arc<Crew>,
    run: OwnRun,
    is_lead: bool,
}

/// The tools of one run.
enum Now {
    Lead(LeadTools),
    Member(TaskTools),
}

impl OwnTools {
    /// `run`'s `crew` server, or its `task` server.
    pub(crate) fn new(crew: Arc<Crew>, run: OwnRun, is_lead: bool) -> Self {
        Self { crew, run, is_lead }
    }

    /// Whose the conversation's commands on this computer are.
    pub(crate) fn owner(&self) -> Option<JobOwner> {
        Some(match self.now()? {
            Now::Lead(tools) => JobOwner::Lead { goal: tools.goal },
            Now::Member(tools) => JobOwner::Member { task: tools.task },
        })
    }

    /// Serves one connection until it ends or `cancel` fires, whatever becomes of a run.
    pub(crate) async fn serve(self, pipe: GuestPipe, cancel: CancellationToken) {
        let settings = if self.is_lead {
            &LEAD_SETTINGS
        } else {
            &TASK_SETTINGS
        };
        builtin_rpc::serve(settings, Arc::new(self), pipe, cancel).await;
    }

    fn now(&self) -> Option<Now> {
        let (crew, account) = (Arc::clone(&self.crew), self.run.account());
        match self.run.now()? {
            OwnServer::Lead(server) if self.is_lead => {
                let admission = crew.admits_lead_server(account, &server).ok()?;
                Some(Now::Lead(LeadTools {
                    crew,
                    goal: admission.goal,
                    token: admission.token,
                }))
            }
            OwnServer::Member(server) if !self.is_lead => {
                let (task, token) = crew.admits_task_server(account, &server).ok()?;
                Some(Now::Member(TaskTools {
                    crew,
                    task,
                    token,
                    account: Some(account),
                }))
            }
            _ => None,
        }
    }
}

#[async_trait]
impl Tools for OwnTools {
    fn definitions(&self) -> Value {
        match self.now() {
            Some(Now::Lead(tools)) => tools.definitions(),
            Some(Now::Member(tools)) => tools.definitions(),
            None if self.is_lead => lead_schema::definitions_for(true),
            None => member_schema::definitions_for(false, true),
        }
    }

    async fn call(&self, name: String, arguments: Value, progress: Progress) -> Value {
        match self.now() {
            Some(Now::Lead(tools)) => tools.call(name, arguments, progress).await,
            Some(Now::Member(tools)) => tools.call(name, arguments, progress).await,
            None => builtin_rpc::answer(Err(CLOSED.to_owned())),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use cm_model::InstanceId;
    use cm_proto::TeamMemberRef;
    use serde_json::json;

    use super::*;
    use crate::crew::TASK_SERVER_PREFIX;
    use crate::crew::tests::fixture;
    use crate::mcp::codex::{ConversationToken, Conversations};

    const SESSION: &str = "0f4e2c1a-7b3d-7e5f-8a9b-1c2d3e4f5a6b";

    struct Conversation {
        known: Arc<Conversations>,
        account: InstanceId,
        token: ConversationToken,
    }

    impl Conversation {
        fn of(account: InstanceId) -> Self {
            let known = Arc::<Conversations>::default();
            let token = known.token(account, SESSION, None);
            Self {
                known,
                account,
                token,
            }
        }

        fn is_in(&self, run: Option<OwnServer>) {
            self.known.runs_for(&self.token, run.as_ref());
        }

        fn tools(&self, crew: &Arc<Crew>, is_lead: bool) -> OwnTools {
            let (known, token) = (Arc::clone(&self.known), self.token.clone());
            let run = OwnRun::new(known, self.account, token);
            OwnTools::new(Arc::clone(crew), run, is_lead)
        }
    }

    /// Whether the tools take a call, one that only reads.
    async fn are_open(tools: &OwnTools) -> bool {
        let (name, arguments) = if tools.is_lead {
            ("members", json!({}))
        } else {
            ("board", json!({ "op": "peers" }))
        };
        let answer = tools.call(name.to_owned(), arguments, Progress::none());
        let answer = answer.await;
        if answer["isError"] == false {
            return true;
        }
        assert!(answer.to_string().contains(CLOSED), "{answer}");
        false
    }

    #[tokio::test(start_paused = true)]
    async fn a_members_tools_are_those_of_the_run_it_is_in() {
        let fixture = fixture().await;
        let (task, _run) = fixture.playing("Front").await;
        let worker = TeamMemberRef::Account(fixture.other);
        let conversation = Conversation::of(fixture.other);
        let tools = conversation.tools(&fixture.crew, false);
        assert!(!are_open(&tools).await);
        assert_eq!(tools.owner(), None);
        // The program lists them once, whenever it starts.
        let listed = tools.definitions();
        let mut runs = Vec::new();
        for _ in 0..2 {
            let token = fixture.crew.grants.grant_task(&task, &worker).unwrap();
            runs.push(OwnServer::Member(format!(
                "{TASK_SERVER_PREFIX}{task}/{token}"
            )));
            conversation.is_in(runs.last().cloned());
            assert!(are_open(&tools).await);
            assert_eq!(tools.definitions(), listed);
            let owner = JobOwner::Member { task: task.clone() };
            assert_eq!(tools.owner(), Some(owner));
        }
        assert!(!are_open(&conversation.tools(&fixture.crew, true)).await);
        // The first run is over.
        conversation.is_in(runs.first().cloned());
        assert!(!are_open(&tools).await);
        // A person has the conversation now.
        conversation.is_in(None);
        assert!(!are_open(&tools).await);
    }

    #[tokio::test(start_paused = true)]
    async fn a_leads_tools_close_with_its_hold_and_open_with_the_next() {
        let fixture = fixture().await;
        let conversation = Conversation::of(fixture.account);
        let tools = conversation.tools(&fixture.crew, true);
        assert!(!are_open(&tools).await);
        for _ in 0..2 {
            let grants = &fixture.crew.grants;
            let grant = grants.grant_lead(&fixture.goal, fixture.account, SESSION);
            conversation.is_in(Some(OwnServer::Lead(grant.server.clone())));
            assert!(are_open(&tools).await);
            let owner = JobOwner::Lead {
                goal: fixture.goal.clone(),
            };
            assert_eq!(tools.owner(), Some(owner));
            drop(grant);
            assert!(!are_open(&tools).await);
        }
        assert!(!are_open(&conversation.tools(&fixture.crew, false)).await);
    }

    /// Nobody gets at a run's tools from another account, whatever its conversation is said to
    /// be in.
    #[tokio::test(start_paused = true)]
    async fn a_run_of_another_accounts_stays_closed() {
        let fixture = fixture().await;
        let (task, _run) = fixture.playing("Front").await;
        let worker = TeamMemberRef::Account(fixture.other);
        let token = fixture.crew.grants.grant_task(&task, &worker).unwrap();
        let conversation = Conversation::of(fixture.account);
        conversation.is_in(Some(OwnServer::Member(format!(
            "{TASK_SERVER_PREFIX}{task}/{token}"
        ))));
        assert!(!are_open(&conversation.tools(&fixture.crew, false)).await);
    }
}
