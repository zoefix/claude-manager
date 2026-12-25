//! The conversations Claude Code has open inside an account's Linux, those it keeps on its own
//! disk, its conversation view, ending or removing one conversation there, and clearing the
//! temporary files of closed ones; also the output of a program the daemon runs there for
//! itself, and what Claude Code answers it.

use std::time::Duration;

use cm_instance::{InstanceError, RemovedConversationFiles, StoppedConversation};
use cm_proto::ApiError;

use super::{RealAccount, mapping};
use crate::runtime::ClaudeQuestion;

/// How long after `timeout` asked a program to end it is killed.
const KILL_AFTER: &str = "--kill-after=2";

/// Ended inside Linux too: closing a session without a terminal ends no program there.
fn question_argv(env: Vec<(String, String)>, args: Vec<String>, time: Duration) -> Vec<String> {
    let mut argv = vec![
        "timeout".to_owned(),
        KILL_AFTER.to_owned(),
        time.as_secs().to_string(),
        "env".to_owned(),
    ];
    argv.extend(
        env.into_iter()
            .map(|(name, value)| format!("{name}={value}")),
    );
    argv.push("claude".to_owned());
    argv.extend(args);
    argv
}

impl RealAccount {
    /// What `argv` prints on stdout in Linux from the daemon's own session: at most `limit`
    /// bytes, within `time`.
    pub(crate) async fn service_output(
        &self,
        argv: Vec<String>,
        limit: usize,
        time: Duration,
    ) -> Result<Vec<u8>, String> {
        self.service_answer(argv, None, limit, time).await
    }

    /// Like [`Self::service_output`], for a program that reads `input` and then the end of its
    /// standard input; without one it is left open.
    async fn service_answer(
        &self,
        argv: Vec<String>,
        input: Option<String>,
        limit: usize,
        time: Duration,
    ) -> Result<Vec<u8>, String> {
        let run = async {
            let mut session = self
                .runtime
                .open_service(argv)
                .await
                .map_err(|error| error.to_string())?;
            if let Some(input) = input {
                let stdin = session.input();
                stdin
                    .write(input)
                    .await
                    .map_err(|error| error.to_string())?;
                stdin.eof().await.map_err(|error| error.to_string())?;
            }
            let mut output = Vec::new();
            while let Some(event) = session.recv().await {
                match event {
                    cm_instance::SessionEvent::Stdout(bytes) => {
                        let room = limit.saturating_sub(output.len());
                        output.extend_from_slice(&bytes[..bytes.len().min(room)]);
                    }
                    cm_instance::SessionEvent::Exit(_) => break,
                    _ => {}
                }
            }
            Ok(output)
        };
        tokio::time::timeout(time, run)
            .await
            .map_err(|_| "it took too long".to_owned())?
    }

    pub(crate) async fn ask_claude(&self, question: ClaudeQuestion) -> Result<Vec<u8>, String> {
        let ClaudeQuestion {
            args,
            place,
            input,
            limit,
            time,
        } = question;
        let ask = async {
            let ready = self
                .runtime
                .prepare_engine_place(place, None, false)
                .await
                .map_err(|error| error.to_string())?;
            let argv = question_argv(ready.env, args, time);
            self.service_answer(argv, Some(input), limit, time).await
        };
        tokio::time::timeout(time, ask)
            .await
            .map_err(|_| "it took too long".to_owned())?
    }

    /// Empty when Linux does not run or cannot be asked.
    pub(crate) async fn open_conversations(&self) -> Vec<cm_conversations::Registered> {
        self.runtime.open_conversations().await.unwrap_or_default()
    }

    /// Empty when Linux does not run: nothing can hold a conversation there. An error when it
    /// runs and could not say.
    pub(crate) async fn checked_open_conversations(
        &self,
    ) -> Result<Vec<cm_conversations::Registered>, ApiError> {
        match self.runtime.open_conversations().await {
            Ok(open) => Ok(open),
            Err(InstanceError::NotRunning) => Ok(Vec::new()),
            Err(error) => Err(mapping::instance_error(error, &self.command())),
        }
    }

    pub(crate) async fn clear_scratch(
        &self,
        sessions: &[String],
        quiet: Duration,
    ) -> Result<cm_instance::ClearedScratch, String> {
        self.runtime
            .clear_scratch(sessions, quiet)
            .await
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn list_conversations(
        &self,
        known: &[cm_instance::KnownTranscript],
    ) -> Result<cm_instance::TranscriptListing, ApiError> {
        self.runtime
            .list_conversations(known)
            .await
            .map_err(|error| mapping::instance_error(error, &self.command()))
    }

    /// `None` when Linux does not run.
    pub(crate) async fn conversation_status(&self) -> Option<cm_instance::ConversationStatus> {
        self.runtime.conversation_status().await
    }

    /// `None` when Linux does not run; asks it nothing.
    pub(crate) fn conversation_mount(&self) -> Option<cm_instance::ConversationMount> {
        self.runtime.conversation_mount()
    }

    /// `None` when Linux does not run or the view is not mounted; asks Linux nothing.
    pub(crate) fn conversation_move(&self) -> Option<cm_instance::ConversationMove> {
        self.runtime.conversation_move()
    }

    pub(crate) async fn stop_conversation(
        &self,
        session: &str,
    ) -> Result<StoppedConversation, ApiError> {
        self.runtime
            .stop_conversation(session)
            .await
            .map_err(|error| mapping::instance_error(error, &self.command()))
    }

    pub(crate) async fn release_conversation(
        &self,
        session: &str,
    ) -> Result<StoppedConversation, ApiError> {
        self.runtime
            .release_conversation(session)
            .await
            .map_err(|error| mapping::instance_error(error, &self.command()))
    }

    pub(crate) async fn remove_conversation_files(
        &self,
        session: &str,
    ) -> Result<RemovedConversationFiles, ApiError> {
        self.runtime
            .remove_conversation_files(session)
            .await
            .map_err(|error| mapping::instance_error(error, &self.command()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_ends_inside_linux_and_works_at_its_place() {
        let place = vec![(
            "CLAUDE_CONFIG_DIR".to_owned(),
            "/home/me/.claude-desktop".to_owned(),
        )];
        let argv = question_argv(place, vec!["-p".to_owned()], Duration::from_secs(15));
        assert_eq!(
            argv,
            [
                "timeout",
                "--kill-after=2",
                "15",
                "env",
                "CLAUDE_CONFIG_DIR=/home/me/.claude-desktop",
                "claude",
                "-p"
            ]
        );
    }
}
