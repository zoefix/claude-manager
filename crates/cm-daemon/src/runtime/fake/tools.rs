//! How far a simulated account's sessions get with their tools, as a test says; ready otherwise.

use std::collections::HashMap;
use std::future::Future;

use cm_model::InstanceId;
use cm_proto::{ApiError, ErrorCode};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::mcp::session::tools_late;
use crate::runtime::SessionRequest;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ToolsStanding {
    #[default]
    Ready,
    /// They still get ready.
    Awaited,
    /// They did not get ready in time.
    Late,
}

#[derive(Debug, Default)]
pub(super) struct Tools(watch::Sender<HashMap<InstanceId, ToolsStanding>>);

fn of(all: &HashMap<InstanceId, ToolsStanding>, account: InstanceId) -> ToolsStanding {
    all.get(&account).copied().unwrap_or_default()
}

impl Tools {
    pub(super) fn stand(&self, account: InstanceId, standing: ToolsStanding) {
        self.0.send_modify(|all| {
            all.insert(account, standing);
        });
    }

    pub(super) fn are_ready(&self, account: InstanceId) -> bool {
        of(&self.0.borrow(), account) == ToolsStanding::Ready
    }

    /// As in a real account: one of the crew's does not open without them, a person's says so.
    pub(super) fn get(
        &self,
        account: InstanceId,
        request: &SessionRequest,
        ended: CancellationToken,
    ) -> impl Future<Output = Result<(), ApiError>> + Send + use<> {
        let mut standing = self.0.subscribe();
        let is_crews = request.task_tools.is_some() || request.lead_tools.is_some();
        let engine = request.engine.clone();
        async move {
            let is_over = |all: &HashMap<_, _>| of(all, account) != ToolsStanding::Awaited;
            let found = tokio::select! {
                found = standing.wait_for(is_over) => found.map(|all| of(&all, account)),
                () = ended.cancelled() => {
                    return Err(ApiError::new(ErrorCode::Cancelled, "the session ended before it opened"));
                }
            };
            match found {
                Ok(ToolsStanding::Late) if is_crews => Err(tools_late()),
                Ok(ToolsStanding::Late) => {
                    engine.lacks_tools();
                    Ok(())
                }
                _ => Ok(()),
            }
        }
    }
}
