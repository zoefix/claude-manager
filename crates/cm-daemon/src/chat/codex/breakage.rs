//! The relay ended though nothing asked it to, or could not be opened again. As with Claude's
//! runner (`crate::chat::runner`), the engine is not told, since it would end the conversation:
//! the runner stops, holding its host, and its supervisor starts the next, which takes the
//! conversation up where the server has it. An end that was asked for, one before the relay was
//! ever ready, and one past the limit end the conversation, and the host says why.

use cm_chat::codex::{CodexFact, CodexInput, CodexRefusal};
use cm_proto::{ApiError, ErrorCode};
use tokio::time::Instant;

use super::runner::CodexRunner;
use crate::chat::recovery::{self, Breakage};
use crate::chat::runner::RunnerExit;
use crate::chat_host::HostHold;

impl CodexRunner {
    /// Whether an end nobody asked for is for the supervisor to rebuild.
    fn may_rebuild(&self) -> bool {
        (self.has_been_ready || self.config.rebuild.is_some())
            && !self.conversation.is_ended()
            && self.closing_until.is_none()
            && !self.is_account_told
            && !self.tap.borrow().is_account_stopping
            && self.host.is_steady()
    }

    /// `cause` ended under the conversation: true once the runner stops to be rebuilt; else the
    /// caller tells the engine.
    pub(super) fn break_off(&mut self, cause: Breakage) -> bool {
        if self.is_done || self.recovery.is_off() || !self.may_rebuild() {
            return false;
        }
        if !self.recovery.has_room(Instant::now()) {
            let count = self.recovery.count(Instant::now());
            tracing::warn!(host = %self.host.id, cause = cause.word(), rebuilds = count, "a conversation with Codex broke too often; it stays ended until it is continued");
            self.host
                .set_recovery(Some(recovery::stopped(cause, count)));
            return false;
        }
        let Some(hold) = self.hold.take().or_else(|| self.host.hold()) else {
            return false;
        };
        tracing::warn!(host = %self.host.id, cause = cause.word(), "the relay of a conversation with Codex ended under it; rebuilding it");
        self.broken(cause, hold);
        true
    }

    /// The task ends though nobody let it go: the host is kept for the supervisor to rebuild the
    /// conversation in it.
    pub(super) fn stopped_by_itself(&mut self) {
        if self.exit.is_some() || self.recovery.is_off() || self.conversation.is_ended() {
            return;
        }
        if let Some(hold) = self.hold.take().or_else(|| self.host.hold()) {
            tracing::warn!(host = %self.host.id, "the runner of a conversation with Codex stopped by itself; rebuilding it");
            self.broken(Breakage::RunnerStopped, hold);
        }
    }

    fn broken(&mut self, cause: Breakage, hold: HostHold) {
        self.exit = Some(RunnerExit::Broken {
            cause,
            hold,
            texts: Vec::new(),
        });
        self.is_done = true;
    }

    /// A rebuild given up before it began: the conversation ends at once with what it kept (its
    /// queue, whether its end was seen), and nothing is opened.
    pub(super) async fn park(&mut self, cause: Breakage) {
        let count = self.recovery.count(Instant::now());
        self.host
            .set_recovery(Some(recovery::stopped(cause, count)));
        self.feed(CodexInput::Fact(CodexFact::RelayExited)).await;
    }

    /// The server has the conversation open again: it goes on.
    pub(super) fn rebuilt(&mut self) {
        if self.config.rebuild.is_some() {
            tracing::info!(host = %self.host.id, "a rebuilt conversation with Codex goes on");
            self.host.set_recovery(None);
        }
    }

    /// The account's Codex refused the conversation for `why`, which may be news of the account.
    pub(super) fn doubt(&self, why: ErrorCode) {
        let account = self.host.instance;
        match why {
            ErrorCode::CodexSignedOut => self.accounts.doubt_sign_in(account),
            ErrorCode::CodexConversationArchived | ErrorCode::CodexConversationMissing => {
                let named = self.config.named.as_deref();
                let thread = named.unwrap_or(self.config.start.session());
                self.accounts.doubt_thread(account, thread);
            }
            _ => {}
        }
    }

    /// With the version of a server that the app did not put there: that is what there is to
    /// mend.
    pub(super) fn naming_server(&self, error: ApiError) -> ApiError {
        match &self.strange_version {
            Some(version) if error.code == ErrorCode::CodexServerFailed => {
                error.with_param("version", version)
            }
            _ => error,
        }
    }

    /// The conversation could not begin, or cannot go on, for `error`: its host says so, and
    /// whatever relay there was is given up.
    pub(super) fn refuse(&mut self, error: ApiError) {
        self.refused = Some(error.code);
        self.relay.give_up();
        self.host.refuse_bridge(error);
    }
}

/// What the server said as it did not open the conversation, for whoever goes by the words; none
/// of the person's own settings among them.
pub(super) fn words_of(why: CodexRefusal) -> Option<String> {
    match why {
        CodexRefusal::ServerFailed(words) => Some(words).filter(|words| !words.is_empty()),
        CodexRefusal::SettingsBroken(_)
        | CodexRefusal::SignedOut
        | CodexRefusal::Archived
        | CodexRefusal::Missing
        | CodexRefusal::BusyElsewhere(_)
        | CodexRefusal::Worktree { .. } => None,
    }
}

/// Linux has no name for `folder` of this computer, such as one on the network.
pub(super) fn unseen_folder(folder: &str) -> ApiError {
    ApiError::new(ErrorCode::FolderForbidden, "Linux cannot see this folder")
        .with_param("path", folder)
}

/// Why the conversation did not open, as people read it. What the official server or git said is
/// given only where it names what to mend.
pub(in crate::chat) fn refusal(why: CodexRefusal) -> ApiError {
    match why {
        CodexRefusal::SettingsBroken(why) => {
            let error = ApiError::new(
                ErrorCode::CodexSettingsBroken,
                "Codex could not read its settings",
            );
            let error = match server_in_two_ways(&why) {
                Some(server) => error.with_param("server", server),
                None => error,
            };
            error.with_param("reason", why)
        }
        CodexRefusal::SignedOut => {
            ApiError::new(ErrorCode::CodexSignedOut, "nobody is signed in to Codex")
        }
        CodexRefusal::Archived => ApiError::new(
            ErrorCode::CodexConversationArchived,
            "Codex has the conversation in its archive",
        ),
        CodexRefusal::Missing => ApiError::new(
            ErrorCode::CodexConversationMissing,
            "Codex does not have the conversation any more",
        ),
        CodexRefusal::BusyElsewhere(_) => crate::codex::busy_elsewhere(),
        CodexRefusal::Worktree { why, said } => {
            let error = ApiError::new(
                ErrorCode::WorktreeFailed,
                "the worktree to begin in could not be opened",
            )
            .with_param("reason", why);
            match said {
                Some(said) => error.with_param("detail", said),
                None => error,
            }
        }
        CodexRefusal::ServerFailed(_) => ApiError::new(
            ErrorCode::CodexServerFailed,
            "Codex did not open the conversation",
        ),
    }
}

/// The MCP server that the settings of the conversation's folder and those of the account reach
/// in different ways. Codex names it, and no file: each is right by itself. Of a file that is
/// wrong it says which one, and where in it.
fn server_in_two_ways(said: &str) -> Option<&str> {
    let (_, server) = said.split_once("\nin `mcp_servers.")?;
    server.strip_suffix('`')
}
