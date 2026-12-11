//! 駕駛員's `board` (`docs/crew-board.md`〈駕駛員〉): reads what was passed up to it, posts
//! questions, answers, warnings and decisions (to everyone too), and settles threads.

use cm_proto::{ApiError, CrewBoardMode, CrewPostKind, CrewSettleTo};
use serde_json::{Value, json};

use super::board_words::{self, BoardArgs};
use super::lead::Lead;
use crate::crew::directory::validate::invalid;
use crate::crew::threads::{ReadQuery, Settler};

const AFTER_READ: &str = "Answer only what needs you; a decision that aligns everyone goes in with post kind decision, a project-wide one in notes too. Members talk to each other without you.";
const AFTER_POST: &str = "Go on; members read it as the answer says. Nothing to wait for here.";
const AFTER_SETTLE: &str = "Settled. Go on; nothing to wait for here.";

impl Lead<'_> {
    pub(super) async fn board(&self, args: BoardArgs) -> Result<Value, ApiError> {
        if self.crew.goal_board(self.goal) == CrewBoardMode::Off {
            return Err(invalid(
                "board",
                "off",
                "the project's board is off: members cannot read it; send them messages instead",
            ));
        }
        match args.op.as_str() {
            "read" => {
                let query = match board_words::query_of(&args)? {
                    ReadQuery::Unread => ReadQuery::Passed,
                    query => query,
                };
                let page = self.crew.lead_board_read(self.goal, query).await?;
                Ok(board_words::read_page(&page, AFTER_READ))
            }
            "post" => self.board_post(args).await,
            "settle" => self.board_settle(args).await,
            _ => Err(invalid("op", "op", "op is read, post or settle")),
        }
    }

    async fn board_post(&self, args: BoardArgs) -> Result<Value, ApiError> {
        if args.state.is_some() {
            return Err(invalid(
                "state",
                "settle",
                "state goes with op settle; post takes kind",
            ));
        }
        let kind = args.kind.ok_or_else(|| {
            invalid(
                "kind",
                "missing",
                "give kind: question, answer, warning or decision",
            )
        })?;
        if matches!(kind, CrewPostKind::Claim | CrewPostKind::System) {
            return Err(invalid(
                "kind",
                "not_yours",
                "the pilot posts a question, answer, warning or decision",
            ));
        }
        let text = board_words::checked_text(args.text.as_deref())?;
        let post = board_words::post_of(args, text, kind)?;
        if post.is_to_all && !matches!(kind, CrewPostKind::Warning | CrewPostKind::Decision) {
            return Err(invalid(
                "to",
                "all",
                "only a warning or a decision goes to everyone",
            ));
        }
        let is_unaddressed = post.to.is_empty() && post.paths.is_empty();
        if kind == CrewPostKind::Question && (post.to.len() > 1 || is_unaddressed) {
            return Err(invalid(
                "to",
                "one",
                "a question goes to one task: name it in to, or give paths to find their owner",
            ));
        }
        let posted = self.crew.lead_board_post(self.goal, post).await?;
        Ok(board_words::posted(&posted, AFTER_POST))
    }

    async fn board_settle(&self, args: BoardArgs) -> Result<Value, ApiError> {
        let thread = args
            .thread
            .filter(|thread| !thread.trim().is_empty())
            .ok_or_else(|| invalid("thread", "missing", "give the thread to settle"))?;
        let to = match args.state.as_deref() {
            Some("decided") => CrewSettleTo::Decided,
            Some("closed") => CrewSettleTo::Closed,
            Some("open") => CrewSettleTo::Open,
            _ => {
                return Err(invalid(
                    "state",
                    "state",
                    "state is decided (with text, the decision), closed or open",
                ));
            }
        };
        let text = match args.text.as_deref() {
            Some(text) if !text.trim().is_empty() => Some(board_words::checked_text(Some(text))?),
            _ if to == CrewSettleTo::Decided => {
                return Err(invalid(
                    "text",
                    "empty",
                    "a decision says what is decided in text",
                ));
            }
            _ => None,
        };
        let settled = self
            .crew
            .board_settle(Some(self.goal), thread.trim(), to, text, Settler::Lead)
            .await?;
        Ok(json!({
            "thread": settled.id,
            "state": settled.state,
            "next": AFTER_SETTLE,
        }))
    }
}
