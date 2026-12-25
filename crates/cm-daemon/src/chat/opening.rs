//! A viewer opening a live conversation, or one `/clear` ended: what it is given at once, and
//! the feed that follows.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::ApiError;
use cm_proto::chat::{ChatRef, OpenChat};

use super::codex;
use super::feed::Feed;
use super::queue::{self, ChatPush};
use super::runners::{EndedChat, Opened, RunnerGone};
use super::service::{ChatService, Found, Live, Watch, gone};
use super::viewers::{Viewer, Watching};

/// `live` as a viewer is shown it: one with Codex that is taken up, with its past where that comes
/// within `patience`.
pub(super) async fn opened(
    live: &Live,
    request: &OpenChat,
    patience: Duration,
) -> Result<Opened, RunnerGone> {
    if live.host.provider.is_claude() {
        return live.runner.open(request.clone()).await;
    }
    codex::opened(&*live.runner, request, patience).await
}

pub(super) async fn open_live(
    service: &Arc<ChatService>,
    viewer: Viewer,
    live: Arc<Live>,
    request: OpenChat,
) -> Result<Watch, ApiError> {
    let opened = opened(&live, &request, codex::FIRST_LOOK).await;
    let mut opened = opened.map_err(gone)?;
    service.lead_into_record(&live, &mut opened.opened).await;
    let (outbox, pushes) = queue::outbox();
    let watch = Watch::new(&viewer, opened.opened.clone(), pushes, None);
    let feed = Feed::new(service, viewer, live, opened, &request, outbox);
    tokio::spawn(feed.run());
    Ok(watch)
}

/// A conversation `/clear` ended: its own log, then the one that went on, when it still runs.
pub(super) fn open_ended(
    service: &Arc<ChatService>,
    viewer: Viewer,
    ended: Arc<EndedChat>,
    next: ChatRef,
    request: &OpenChat,
) -> Watch {
    let opened = ended.open(request);
    let (outbox, pushes) = queue::outbox();
    let watch = Watch::new(&viewer, opened, pushes, None);
    let watching = Watching::new(&service.watchers, ended.chat().clone(), None, viewer.kind());
    let service = Arc::clone(service);
    tokio::spawn(async move {
        let Found::Live(live) = service.find(&next) else {
            outbox.closed().await;
            return;
        };
        let request = OpenChat {
            chat: next.clone(),
            epoch: None,
            after: None,
        };
        let Ok(opened) = live.runner.open(request.clone()).await else {
            return;
        };
        if !outbox.send(ChatPush::Followed { chat: next }) {
            return;
        }
        if !outbox.send(ChatPush::Opened(opened.opened.clone())) {
            return;
        }
        drop(watching);
        Feed::new(&service, viewer, live, opened, &request, outbox)
            .run()
            .await;
    });
    watch
}

impl ChatService {
    /// `chat.open`: registers `viewer` on the conversation and gives what it lacks. A viewer
    /// other than the app's that names a session under an account that does not hold it here
    /// opens the conversation that does, whose snapshot names its account.
    pub(crate) async fn open(
        self: &Arc<Self>,
        viewer: super::Viewer,
        mut request: OpenChat,
    ) -> Result<Watch, ApiError> {
        super::handlers::check(cm_proto::chat::ViewerRequest::validate(&request))?;
        if !viewer.is_desktop() {
            request.chat = self.resolve(&request.chat);
        }
        match self.find(&request.chat) {
            Found::Live(live) => open_live(self, viewer, live, request).await,
            Found::Ended { ended, next } => Ok(open_ended(self, viewer, ended, next, &request)),
            Found::Closed => super::history::open(self, viewer, &request).await,
        }
    }

    /// `chat.close`: the viewer leaves the conversation it watched.
    #[allow(dead_code, reason = "the phones' remote API (stage 3) calls it")]
    pub(crate) fn close(&self, watch: Watch) {
        drop(watch);
    }
}
