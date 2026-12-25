//! Desktop apps in a simulated account: the first opening "installs" one in timed steps, and
//! its session is an in-process stand-in. It takes the keyring password from the first line,
//! as either launcher in Linux does, and answers with that line's sha256 so tests can tell
//! which password arrived, then echoes every byte. Sent [`STOP_READING`], it reads no more
//! input until it is ended, like a display program that hangs. Each opening decides
//! Claude Manager's features as a real one does and keeps what Linux would have been given
//! and the launcher's command line, for tests (`testing::desktop_launch`); the simulated
//! Linux has no build guard. A test may make Google Chrome fail to install.

use std::time::Duration;

use bytes::{Bytes, BytesMut};
use cm_proto::{ApiError, DesktopApp, DesktopInstallProgress, ErrorCode, ExitStatus};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::{FakeAccount, QUEUE_DEPTH, lock};
use crate::runtime::{SessionInput, SessionIo, SessionOutput};

/// What the simulated download comes to.
const DOWNLOAD: u64 = 184_000_000;
const STEPS: u64 = 4;
/// The password line: 64 hex digits and a newline.
const PASSWORD_LINE: usize = 65;
/// Exit code of a stand-in that got no valid password first.
const NO_PASSWORD: i32 = 2;
/// Input that makes the stand-in stop reading.
const STOP_READING: &[u8] = b"stand-in: stop reading\n";
/// The home folder the simulated Linux would have.
pub(super) const FAKE_HOME: &str = "/home/claude";

impl FakeAccount {
    pub(crate) fn desktop_installed(&self, app: DesktopApp) -> bool {
        lock(&self.runtime.desktops).contains(&(self.id, app))
    }

    pub(crate) async fn prepare_desktop(
        &self,
        app: DesktopApp,
        progress: &mut (dyn FnMut(DesktopInstallProgress) + Send),
    ) -> Result<(), ApiError> {
        if app == DesktopApp::Chrome && lock(&self.runtime.no_chrome).contains(&self.id) {
            return Err(ApiError::new(
                ErrorCode::DesktopInstallFailed,
                "downloading Google Chrome failed",
            )
            .with_param("app", app.as_str())
            .with_param("reason", "download"));
        }
        if self.desktop_installed(app) {
            return Ok(());
        }
        for step in 1..=STEPS {
            progress(DesktopInstallProgress {
                received: DOWNLOAD * step / STEPS,
                total: Some(DOWNLOAD),
            });
            tokio::time::sleep(self.runtime.step).await;
        }
        lock(&self.runtime.desktops).insert((self.id, app));
        Ok(())
    }

    pub(crate) async fn open_desktop(
        &self,
        app: DesktopApp,
        buttons: cm_instance::DesktopButtons,
    ) -> SessionIo {
        match app {
            DesktopApp::Claude => self.record_desktop_launch(buttons).await,
            DesktopApp::Chrome => {
                let session = cm_instance::DesktopSession::new(app, buttons);
                lock(&self.runtime.chrome_launches).insert(self.id, session.argv());
            }
        }
        let (input, input_queue) = mpsc::channel(QUEUE_DEPTH);
        let (output_queue, output) = mpsc::channel(QUEUE_DEPTH);
        let terminate = CancellationToken::new();
        let open = OpenStandIn::new(&self.runtime, self.id);
        if app == DesktopApp::Claude {
            let mut open = lock(&self.runtime.claude_desktops);
            open.entry(self.id).or_default().push(terminate.clone());
        }
        let ending = terminate.clone();
        tokio::spawn(async move {
            stand_in(input_queue, output_queue, ending).await;
            drop(open);
        });
        SessionIo {
            input,
            output,
            terminate,
            ready: None,
        }
    }
}

impl FakeAccount {
    async fn record_desktop_launch(&self, buttons: cm_instance::DesktopButtons) {
        let offer = match &self.runtime.mcp {
            Some(mcp) => mcp.desktop_offer(self.id).await.ok(),
            None => None,
        };
        let features = crate::runtime::real::desktop_features::compose(offer.as_ref(), false);
        let plugin = features.preparation.plugin.as_ref();
        let session = cm_instance::DesktopSession {
            app: DesktopApp::Claude,
            buttons,
            plugin_dir: plugin
                .map(|plugin| format!("{FAKE_HOME}/.cache/cm-desktop/{}", plugin.folder_name())),
            has_shell_prefix: features.has_shell_prefix,
        };
        let launch = serde_json::json!({
            "argv": session.argv(),
            "plugin": plugin.map(cm_instance::DesktopPlugin::files),
            "chat": features.preparation.chat_servers,
        });
        lock(&self.runtime.desktop_launches).insert(self.id, launch);
    }

    /// The command line of the last Google Chrome session.
    pub(crate) fn chrome_launch(&self) -> Option<Vec<String>> {
        lock(&self.runtime.chrome_launches).get(&self.id).cloned()
    }

    /// What the last opening put in Linux and started: `{argv, plugin, chat}`.
    pub(crate) fn desktop_launch(&self) -> Option<serde_json::Value> {
        lock(&self.runtime.desktop_launches).get(&self.id).cloned()
    }
}

/// Counts a running stand-in for its account until dropped.
struct OpenStandIn {
    runtime: std::sync::Arc<super::FakeRuntime>,
    id: cm_model::InstanceId,
}

impl OpenStandIn {
    fn new(runtime: &std::sync::Arc<super::FakeRuntime>, id: cm_model::InstanceId) -> Self {
        *lock(&runtime.open_desktops).entry(id).or_default() += 1;
        Self {
            runtime: std::sync::Arc::clone(runtime),
            id,
        }
    }
}

impl Drop for OpenStandIn {
    fn drop(&mut self) {
        if let Some(open) = lock(&self.runtime.open_desktops).get_mut(&self.id) {
            *open = open.saturating_sub(1);
        }
    }
}

async fn stand_in(
    mut input: mpsc::Receiver<SessionInput>,
    output: mpsc::Sender<SessionOutput>,
    terminate: CancellationToken,
) {
    let mut line = BytesMut::new();
    let mut has_password = false;
    let exit = loop {
        let message = tokio::select! {
            () = terminate.cancelled() => break ExitStatus::Code(0),
            message = input.recv() => message,
        };
        let bytes = match message {
            Some(SessionInput::Data(bytes)) => bytes,
            Some(SessionInput::Eof) | None => break ExitStatus::Code(0),
            Some(_) => continue,
        };
        if has_password {
            if bytes == STOP_READING {
                terminate.cancelled().await;
                break ExitStatus::Code(0);
            }
            if output.send(SessionOutput::Stdout(bytes)).await.is_err() {
                return;
            }
            continue;
        }
        line.extend_from_slice(&bytes);
        let Some(end) = line.iter().position(|byte| *byte == b'\n') else {
            if line.len() >= PASSWORD_LINE {
                break ExitStatus::Code(NO_PASSWORD);
            }
            continue;
        };
        let password = line.split_to(end + 1);
        let is_valid = end == PASSWORD_LINE - 1
            && password[..end]
                .iter()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte));
        if !is_valid {
            break ExitStatus::Code(NO_PASSWORD);
        }
        has_password = true;
        let greeting: String = Sha256::digest(&password[..end])
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let _ = output
            .send(SessionOutput::Stderr(Bytes::from_static(
                b"stand-in: ready\n",
            )))
            .await;
        let mut first = BytesMut::from(format!("keyring {greeting}\n").as_bytes());
        first.extend_from_slice(&line);
        line.clear();
        if output
            .send(SessionOutput::Stdout(first.freeze()))
            .await
            .is_err()
        {
            return;
        }
    };
    // As the display program does, it takes a moment to stop Claude Desktop.
    tokio::time::sleep(Duration::from_millis(10)).await;
    let _ = output.send(SessionOutput::Exit(exit)).await;
}
