//! Which engine runs a worker: an account's conversation in the chat engine, this computer's
//! Codex over its app server, or a program. And whether a worker could run now, which brings one
//! back that was unavailable.

use std::sync::Arc;

use cm_model::{InstanceId, Provider};
use cm_proto::{CrewProblem, HostAgentKind, TeamMemberRef};
use futures::future::BoxFuture;
use tokio::sync::mpsc;

use super::account::{self, Accounts, DaemonAccounts};
use super::codex::{self, Fallbacks};
use super::host::Host;
use super::{End, Engine, Input, Output, RunSpec, program};
use crate::crew::workers::SignIn;
use crate::daemon::Daemon;
use crate::store_handle::StoreHandle;
use crate::team::Computer;

/// Of a worker a later version of Claude Manager added.
const UNKNOWN_WORKER: &str = "this version of Claude Manager does not know this kind of worker";

/// Why a worker cannot run now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unfit {
    pub(crate) problem: CrewProblem,
    pub(crate) detail: String,
}

pub(crate) struct Engines {
    accounts: Arc<dyn Accounts>,
    host: Host,
    fallbacks: Fallbacks,
}

impl Engines {
    /// The daemon's engines.
    pub(crate) fn new(daemon: &Arc<Daemon>) -> Self {
        Self::with(
            Arc::new(DaemonAccounts {
                daemon: Arc::downgrade(daemon),
                code_modes: super::account::CodeModes::default(),
            }),
            daemon.store.clone(),
            daemon.team.computer(),
        )
    }

    fn with(accounts: Arc<dyn Accounts>, store: StoreHandle, computer: Arc<Computer>) -> Self {
        Self {
            accounts,
            host: Host::new(store, computer),
            fallbacks: Fallbacks::default(),
        }
    }

    /// Reads the agents on this computer, for [`Engine::is_live`]. Runs read them anew by
    /// themselves.
    async fn read_agents(&self) {
        if let Err(error) = self.host.refresh().await {
            tracing::warn!(error, "could not read the agents on this computer");
        }
    }

    /// Its program runs and is signed in. A version its organization does not allow cannot be
    /// told: it is tried.
    async fn fitness(&self, sign_in: &SignIn) -> Result<(), Unfit> {
        match &sign_in.worker {
            TeamMemberRef::Account(account) => {
                self.has_account(*account)?;
                match self.accounts.trouble(*account, sign_in.engine()) {
                    Some(problem) => Err(Unfit {
                        problem,
                        detail: account::words(Provider::Claude, problem).into(),
                    }),
                    None => Ok(()),
                }
            }
            TeamMemberRef::Codex(account) => {
                self.has_account(*account)?;
                account::codex_fitness(&*self.accounts, *account).await
            }
            TeamMemberRef::Agent(id) => {
                let agent = match self.host.agent(id).await {
                    Ok(agent) => agent,
                    Err(End::Unavailable { problem, detail }) => {
                        return Err(Unfit { problem, detail });
                    }
                    Err(_) => return Ok(()),
                };
                match self.host.computer.check_agent(&agent).await.problem {
                    Some(problem) => Err(Unfit {
                        problem: if problem.is_sign_in() {
                            CrewProblem::SignedOut
                        } else {
                            CrewProblem::ProgramMissing
                        },
                        detail: problem.text(cm_model::Language::En),
                    }),
                    None => Ok(()),
                }
            }
            TeamMemberRef::Unknown => Err(Unfit {
                problem: CrewProblem::ProgramMissing,
                detail: UNKNOWN_WORKER.into(),
            }),
        }
    }

    fn has_account(&self, account: InstanceId) -> Result<(), Unfit> {
        if self.accounts.is_there(account) {
            return Ok(());
        }
        Err(Unfit {
            problem: CrewProblem::ProgramMissing,
            detail: "the account no longer exists".into(),
        })
    }

    async fn run_as_worker(
        &self,
        spec: RunSpec,
        input: mpsc::Receiver<Input>,
        output: mpsc::Sender<Output>,
    ) -> End {
        let id = match &spec.worker {
            // `account::run` takes which of its two programs it is from the worker.
            TeamMemberRef::Account(account) | TeamMemberRef::Codex(account) => {
                let account = *account;
                return account::run(&*self.accounts, account, spec, input, output).await;
            }
            TeamMemberRef::Agent(id) => id.clone(),
            TeamMemberRef::Unknown => {
                return End::Unavailable {
                    problem: CrewProblem::ProgramMissing,
                    detail: UNKNOWN_WORKER.into(),
                };
            }
        };
        let agent = match self.host.agent(&id).await {
            Ok(agent) => agent,
            Err(end) => return end,
        };
        if agent.kind == HostAgentKind::Codex {
            codex::run(&self.host, &self.fallbacks, agent, spec, input, output).await
        } else {
            program::run(&self.host, agent, spec, input, output).await
        }
    }
}

impl Engine for Engines {
    fn refresh(&self) -> BoxFuture<'_, ()> {
        Box::pin(self.read_agents())
    }

    fn check<'a>(&'a self, sign_in: &'a SignIn) -> BoxFuture<'a, Result<(), Unfit>> {
        Box::pin(self.fitness(sign_in))
    }

    fn chat_room(&self) -> usize {
        self.accounts
            .chat()
            .map_or(usize::MAX, |chat| chat.member_chat_room())
    }

    fn is_live(&self, worker: &TeamMemberRef) -> bool {
        match worker {
            TeamMemberRef::Account(_) | TeamMemberRef::Codex(_) => true,
            TeamMemberRef::Unknown => false,
            TeamMemberRef::Agent(id) => match self.host.kind(id) {
                Some(HostAgentKind::ClaudeCode) => true,
                Some(HostAgentKind::Codex) => self.fallbacks.is_live(id),
                Some(
                    HostAgentKind::Gemini
                    | HostAgentKind::Antigravity
                    | HostAgentKind::Custom
                    | HostAgentKind::Cli,
                )
                | None => false,
            },
        }
    }

    fn run<'a>(
        &'a self,
        spec: RunSpec,
        input: mpsc::Receiver<Input>,
        output: mpsc::Sender<Output>,
    ) -> BoxFuture<'a, End> {
        Box::pin(async move {
            let start = spec.start.clone();
            self.run_as_worker(spec, input, output).await.of_run(&start)
        })
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use cm_model::InstanceId;
    use jiff::Timestamp;

    use super::super::testing::{Lab, Running, fresh, message};
    use super::*;
    use crate::chat::ChatService;

    /// No accounts but one, which is signed out.
    struct SignedOut(InstanceId);

    impl Accounts for SignedOut {
        fn chat(&self) -> Option<Arc<ChatService>> {
            None
        }
        fn is_there(&self, account: InstanceId) -> bool {
            account == self.0
        }
        fn is_sign_in_ended(&self, _: InstanceId) -> bool {
            true
        }
        fn is_stopping(&self, _: InstanceId) -> bool {
            false
        }
        fn prepare(&self, _: InstanceId) -> BoxFuture<'static, Result<(), String>> {
            Box::pin(std::future::ready(Ok(())))
        }
        fn has_code_mode(&self, _: InstanceId) -> BoxFuture<'static, bool> {
            Box::pin(async { false })
        }
        fn code_modes(&self) -> &account::CodeModes {
            unreachable!("it does not start")
        }
        fn limited_until(&self, _: InstanceId, _: Timestamp) -> Option<Timestamp> {
            None
        }
    }

    fn engines(lab: &Lab, account: InstanceId) -> Arc<Engines> {
        Arc::new(Engines::with(
            Arc::new(SignedOut(account)),
            lab.store.clone(),
            Arc::clone(&lab.computer),
        ))
    }

    async fn run(engines: &Arc<Engines>, spec: RunSpec) -> Running {
        let engines = Arc::clone(engines);
        Running::start(move |input, output| async move { engines.run(spec, input, output).await })
    }

    #[tokio::test]
    async fn each_kind_of_worker_has_its_engine() {
        let lab = Lab::new();
        let account = InstanceId::generate();
        let engines = engines(&lab, account);
        let codex = lab.shell(
            "codex",
            r#"case "$1" in app-server) exit 2;; login) exit 0;; --version) echo 'codex 1.0'; exit 0;; esac
cat > /dev/null
printf '%s\n' '{"type":"thread.started","thread_id":"01a1d6aa-a4c0-72a2-b06f-ce07465de3e5"}' '{"type":"item.completed","item":{"id":"i","type":"agent_message","text":"by exec"}}' '{"type":"turn.completed"}'"#,
        );
        let gemini = lab.shell(
            "gemini",
            r#"cat > /dev/null
printf '%s\n' '{"type":"init","session_id":"01a1d6aa-a4c0-72a2-b06f-ce07465de3e5"}' '{"type":"message","role":"assistant","content":"Hi."}' '{"type":"result","status":"success"}'"#,
        );
        let codex = TeamMemberRef::Agent(lab.agent(HostAgentKind::Codex, &codex, None).await);
        let gemini = TeamMemberRef::Agent(lab.agent(HostAgentKind::Gemini, &gemini, None).await);
        assert!(!engines.is_live(&codex), "not read yet");
        engines.refresh().await;
        assert!(engines.is_live(&codex) && !engines.is_live(&gemini));
        assert!(engines.is_live(&TeamMemberRef::Account(account)));

        let mut first = run(&engines, lab.spec(codex.clone(), fresh("Do it"))).await;
        assert_eq!(first.turn_ended().await.as_deref(), Some("by exec"));
        first.send(message("m1", "more"), false).await;
        first.delivered("m1").await;
        assert!(!engines.is_live(&codex), "it has no app server");
        let mut second = run(&engines, lab.spec(gemini, fresh("Do it"))).await;
        assert_eq!(second.turn_ended().await.as_deref(), Some("Hi."));
        let third = run(
            &engines,
            lab.spec(TeamMemberRef::Account(account), fresh("Do it")),
        )
        .await;
        assert!(matches!(
            third.ended().await.0,
            End::Unavailable {
                problem: CrewProblem::SignedOut,
                ..
            }
        ));
        let gone = lab.spec(TeamMemberRef::Agent("agone".into()), fresh("Do it"));
        assert!(matches!(
            run(&engines, gone).await.ended().await.0,
            End::Unavailable {
                problem: CrewProblem::ProgramMissing,
                ..
            }
        ));
    }

    #[tokio::test]
    async fn a_check_says_whether_a_worker_could_run() {
        let lab = Lab::new();
        let account = InstanceId::generate();
        let engines = engines(&lab, account);
        let problem = |checked: Result<(), Unfit>| checked.map_err(|unfit| unfit.problem);
        assert_eq!(
            problem(engines.check(&TeamMemberRef::Account(account).into()).await),
            Err(CrewProblem::SignedOut)
        );
        assert_eq!(
            problem(
                engines
                    .check(&TeamMemberRef::Account(InstanceId::generate()).into())
                    .await
            ),
            Err(CrewProblem::ProgramMissing)
        );
        let codex = lab.shell(
            "codex",
            r#"case "$1" in --version) echo 'codex 1.0';; login) test -e "$LAB/signed-in";; esac"#,
        );
        let worker = TeamMemberRef::Agent(lab.agent(HostAgentKind::Codex, &codex, None).await);
        assert_eq!(
            problem(engines.check(&SignIn::from(&worker)).await),
            Err(CrewProblem::SignedOut)
        );
        std::fs::write(lab.dir.path().join("signed-in"), "").unwrap();
        assert_eq!(problem(engines.check(&SignIn::from(&worker)).await), Ok(()));
        std::fs::remove_file(&codex).unwrap();
        assert_eq!(
            problem(engines.check(&SignIn::from(&worker)).await),
            Err(CrewProblem::ProgramMissing)
        );
    }
}
