//! A Linux for git's tests: every program runs on this computer, so git works on real
//! repositories in temporary folders. Each argv is recorded.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use cm_model::InstanceId;
use cm_proto::{ExitStatus, InstanceState, Program};
use futures::future::BoxFuture;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::runtime::SessionOutput;
use crate::team::linux::{FolderShare, Linux, LinuxCapacity, Process};

#[derive(Default)]
pub(crate) struct LocalLinux {
    argvs: Mutex<Vec<Vec<String>>>,
    /// The accounts' engines, where a test says how they stand.
    pub(crate) engines: Mutex<
        std::collections::HashMap<
            InstanceId,
            (cm_model::ClaudeEngineSetting, cm_proto::ClaudeEngines),
        >,
    >,
    /// The accounts whose seats a test says an organisation monitors.
    pub(crate) monitored: Mutex<Vec<InstanceId>>,
}

impl LocalLinux {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub(crate) fn argvs(&self) -> Vec<Vec<String>> {
        self.argvs.lock().unwrap().clone()
    }
}

impl Linux for LocalLinux {
    fn prepare(&self, _account: InstanceId) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn open(
        &self,
        _account: InstanceId,
        program: Program,
        cwd: PathBuf,
        env: Vec<(String, String)>,
        _origin: String,
        _tools: Option<String>,
    ) -> BoxFuture<'static, Result<Process, String>> {
        let Program::Shell { argv: Some(argv) } = program else {
            return Box::pin(async { Err("only programs with arguments run here".to_owned()) });
        };
        self.argvs.lock().unwrap().push(argv.clone());
        Box::pin(async move {
            let mut command = tokio::process::Command::new(&argv[0]);
            command
                .args(&argv[1..])
                .current_dir(&cwd)
                // No identity of the user's: the queue says who commits.
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .envs(env)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            let child =
                cm_platform::spawn_child(&mut command).map_err(|error| error.to_string())?;
            let (input, keep) = mpsc::channel(4);
            let (sender, output) = mpsc::channel(4);
            tokio::spawn(async move {
                let Ok(done) = child.wait_with_output().await else {
                    return;
                };
                let _ = sender
                    .send(SessionOutput::Stdout(Bytes::from(done.stdout)))
                    .await;
                let _ = sender
                    .send(SessionOutput::Stderr(Bytes::from(done.stderr)))
                    .await;
                let code = done.status.code().unwrap_or(-1);
                let _ = sender
                    .send(SessionOutput::Exit(ExitStatus::Code(code)))
                    .await;
            });
            Ok(Process {
                input,
                output,
                terminate: CancellationToken::new(),
                _keep: Box::new(keep),
            })
        })
    }

    fn state(&self, _account: InstanceId) -> InstanceState {
        InstanceState::Running
    }

    fn is_sign_in_ended(&self, _account: InstanceId) -> bool {
        false
    }

    fn is_monitored(&self, account: InstanceId) -> bool {
        self.monitored.lock().unwrap().contains(&account)
    }

    fn engine(
        &self,
        account: InstanceId,
        choice: Option<cm_proto::ClaudeEngine>,
    ) -> Option<crate::engines::standing::Standing> {
        let engines = self.engines.lock().unwrap();
        let (setting, engines) = engines.get(&account)?;
        let mut status = cm_proto::InstanceStatus::stopped(jiff::Timestamp::UNIX_EPOCH);
        status.engines = Some(Box::new(engines.clone()));
        Some(crate::engines::standing::standing(
            &status, *setting, choice,
        ))
    }

    fn mcp_connections(&self, _account: InstanceId) -> usize {
        0
    }

    fn recheck_sign_in(&self, _account: InstanceId) {}

    fn running_since(&self, _account: InstanceId) -> Option<jiff::Timestamp> {
        Some(jiff::Timestamp::UNIX_EPOCH)
    }

    fn read_usage(&self, _account: InstanceId) -> BoxFuture<'static, Result<Vec<u8>, String>> {
        Box::pin(async { Err("no usage here".to_owned()) })
    }

    fn share_folder(&self, _share: FolderShare) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn read_capacity(&self, _account: InstanceId) -> BoxFuture<'static, Option<LinuxCapacity>> {
        Box::pin(async { None })
    }
}
