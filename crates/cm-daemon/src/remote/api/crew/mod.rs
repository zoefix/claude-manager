//! The remote methods of 協作 (remote.md, 協作): reads, what a phone has it do, pictures, and the
//! two streams. The dispatcher checked the phone's switches against the request; each is checked
//! again as they are when its work runs, and every action is recorded. Work that changes
//! something goes on in a task of its own, so that a session that ends leaves nothing half done.

mod act;
mod again;
mod diff;
mod diff_page;
mod errors;
mod feed;
mod fit;
mod fourth;
mod images;
mod kind;
mod look;
mod read;
mod said;
mod steer;
mod third;

use std::sync::{Arc, Mutex, PoisonError};

use cm_remote::Message;
use cm_remote::api::{
    ApiError, ApiRequest, ApiResponse, BeginCrewImage, CrewImageAdded, CrewOverview, CrewProject,
    FollowCrewTask, ForOlderPhone, GetCrewOverview, PhoneFeature, SetCrewMemberImage, Streams,
    UploadedCrewImage,
};
use tokio::sync::Semaphore;

use self::feed::{Feed, Sayings};
use super::deferred::audited;
use super::session::{Given, Session, allowed_now, given_now};
use super::work::Job;
use crate::remote::crew::view::Sight;
use crate::remote::service::{Answer, Finished};

/// Work in git one phone has under way at once; the rest of its waits.
const GIT_AT_ONCE: usize = 2;
/// Reads that run a program of their own (git, an agent asked what it offers) it has at once.
const PROGRAMS_AT_ONCE: usize = 2;

/// What a session holds of 協作.
pub(crate) struct CrewSession {
    git: Arc<Semaphore>,
    programs: Arc<Semaphore>,
    /// The pages of the last overview that were not read yet, the next first.
    pages: Arc<Mutex<Pages>>,
    feed: Option<Feed>,
}

#[derive(Default)]
struct Pages {
    /// Which overview they are of: a page's `next` names it.
    number: u64,
    left: Vec<CrewOverview>,
}

impl Default for CrewSession {
    fn default() -> Self {
        Self {
            git: Arc::new(Semaphore::new(GIT_AT_ONCE)),
            programs: Arc::new(Semaphore::new(PROGRAMS_AT_ONCE)),
            pages: Arc::default(),
            feed: None,
        }
    }
}

fn invalid(field: &str) -> ApiError {
    ApiError::Invalid {
        field: field.to_owned(),
    }
}

impl Pages {
    /// The first page of a new overview, and where the next one is.
    fn begin(&mut self, whole: CrewOverview) -> CrewOverview {
        self.number = self.number.wrapping_add(1);
        self.left = fit::pages(whole);
        self.left.reverse();
        self.take()
    }

    fn take(&mut self) -> CrewOverview {
        let mut page = self.left.pop().unwrap_or_default();
        if !self.left.is_empty() {
            page.next = Some(format!("o{}-{}", self.number, self.left.len()));
        }
        page
    }

    fn after(&mut self, cursor: &str) -> Result<CrewOverview, ApiError> {
        if self.left.is_empty() || cursor != format!("o{}-{}", self.number, self.left.len()) {
            return Err(invalid("after"));
        }
        Ok(self.take())
    }
}

/// What of 協作 the phone asked for: as the second phone version shows it, the third and the
/// fourth, and an account's Codex as a worker.
pub(super) fn sight_of(given: &Given) -> Sight {
    let given = given_now(given);
    Sight {
        crew2: given.has_feature(PhoneFeature::Crew2),
        crew3: given.has_feature(PhoneFeature::Crew3),
        crew4: given.has_feature(PhoneFeature::Crew4),
        codex: given.has_feature(PhoneFeature::Codex),
    }
}

/// A refusal as a phone without `crew2` reads it.
fn refused_as(sight: Sight, mut error: ApiError) -> ApiError {
    if !sight.crew2 {
        error.for_older_phone();
    }
    error
}

impl Session {
    pub(super) fn serve_crew(&mut self, request: ApiRequest) -> Result<ApiResponse, ApiError> {
        match request {
            request if !super::served::serves(request.method()) => Err(super::served::not_yet()),
            ApiRequest::CrewOverview(get) => self.serve_crew_overview(get),
            request if kind::logged(&request).is_some() => self.serve_crew_act(request),
            request => {
                let crews = Arc::clone(&self.shared.crews);
                let allowed = Arc::clone(&self.allowed);
                let sight = sight_of(&self.given);
                let programs =
                    kind::runs_a_program(&request).then(|| Arc::clone(&self.crew.programs));
                self.later(Job::Free(Box::pin(async move {
                    let _under_way = match &programs {
                        Some(programs) => programs.acquire().await.ok(),
                        None => None,
                    };
                    let needed = request.capabilities();
                    allowed_now(&allowed).require(&needed)?;
                    let answer = read::answer(&crews, request, sight).await;
                    // It may have been read while the switch was turned off.
                    allowed_now(&allowed).require(&needed)?;
                    answer
                        .unwrap_or(Err(ApiError::Internal))
                        .map(Answer::ready)
                        .map_err(|error| refused_as(sight, error))
                })))
            }
        }
    }

    fn serve_crew_overview(&mut self, get: GetCrewOverview) -> Result<ApiResponse, ApiError> {
        let pages = Arc::clone(&self.crew.pages);
        let allowed = Arc::clone(&self.allowed);
        if let Some(cursor) = get.after {
            let page = pages
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .after(&cursor)?;
            self.overview_answered(&page);
            return Ok(ApiResponse::CrewOverview(page));
        }
        // What changes from now on, and is said before the last page, is said again after it.
        if let Some(feed) = &mut self.crew.feed {
            feed.begin_overview();
        }
        let crews = Arc::clone(&self.shared.crews);
        let sight = sight_of(&self.given);
        self.later(Job::Free(Box::pin(async move {
            let needed = cm_remote::api::Method::CrewOverview.capabilities();
            allowed_now(&allowed).require(needed)?;
            let whole = read::overview(&crews, sight)
                .await
                .map_err(|error| refused_as(sight, error))?;
            allowed_now(&allowed).require(needed)?;
            let page = pages
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .begin(whole);
            Ok(Answer::ready(ApiResponse::CrewOverview(page)))
        })))
    }

    fn overview_answered(&mut self, page: &CrewOverview) {
        if page.next.is_none()
            && let Some(feed) = &mut self.crew.feed
        {
            feed.end_overview();
        }
    }

    /// The last page of an overview is about to go out: what was said meanwhile follows it.
    pub(super) fn look_for_overviews(&mut self, finished: &[Finished]) {
        for one in finished {
            if let Ok(Answer::Ready(response)) = &one.result
                && let ApiResponse::CrewOverview(page) = response.as_ref()
            {
                self.overview_answered(page);
            }
        }
    }

    fn serve_crew_act(&mut self, request: ApiRequest) -> Result<ApiResponse, ApiError> {
        let crews = Arc::clone(&self.shared.crews);
        let allowed = Arc::clone(&self.allowed);
        let (keep, phone) = (self.keep.clone(), self.phone);
        let sight = sight_of(&self.given);
        let Some((action, subject)) = kind::logged(&request) else {
            return Err(ApiError::Internal);
        };
        let method = request.method();
        let keyed = again::keyed(&request);
        let key = keyed
            .as_ref()
            .map(|keyed| ((phone, method, keyed.key.clone()), keyed.of));
        let is_speech = kind::is_speech(&request);
        let git = kind::is_git(&request).then(|| Arc::clone(&self.crew.git));
        // Boxed as it is made: the actions' future is large, and the job and the kept answer
        // below would each hold another copy of it on this thread's stack.
        let work = Box::pin(async move {
            let _under_way = match &git {
                Some(git) => git.acquire().await.ok(),
                None => None,
            };
            let done = match allowed_now(&allowed).require(&request.capabilities()) {
                Ok(()) => {
                    if let Some(keyed) = &keyed
                        && let Some(again) = keyed.recall(&crews, phone, method, sight).await
                    {
                        return again.map_err(|error| refused_as(sight, error));
                    }
                    act::carry_out(&crews, request, sight).await
                }
                Err(refusal) => Err(refusal),
            };
            if let (Some(keyed), Ok(response)) = (&keyed, &done) {
                keyed.keep(&crews, phone, method, response).await;
            }
            audited(&keep, phone, action, None, subject, done)
                .await
                .map_err(|error| refused_as(sight, error))
        });
        let shared = Arc::clone(&self.shared);
        let job = Box::pin(async move {
            let done = match key {
                // Sent again with its key, the first answer: nothing is done or recorded twice.
                Some((key, of)) => shared.answers.crew.answer_of(key, of, work).await,
                None => tokio::spawn(work).await.unwrap_or(Err(ApiError::Internal)),
            };
            done.map(Answer::ready)
        });
        self.later(if is_speech {
            Job::Speech(job)
        } else {
            Job::Free(job)
        })
    }

    pub(super) fn serve_begin_crew_image(&self, request: &BeginCrewImage) -> Result<(), ApiError> {
        allowed_now(&self.allowed)
            .require(cm_remote::api::Method::BeginCrewImage.capabilities())?;
        let crew = self
            .shared
            .crews
            .crew()
            .map_err(|error| errors::to_phone(&error))?;
        let found = match &request.owner {
            cm_remote::api::CrewImageFor::Goal { goal } => crew.goal_view(goal).map(drop),
            // Tasks that are closed are looked for when it is finished.
            _ => Ok(()),
        };
        found.map_err(|error| errors::to_phone(&error))
    }

    pub(super) fn serve_add_crew_image(
        &mut self,
        image: UploadedCrewImage,
    ) -> Result<CrewImageAdded, ApiError> {
        let crews = Arc::clone(&self.shared.crews);
        let allowed = Arc::clone(&self.allowed);
        self.later(Job::Free(Box::pin(async move {
            allowed_now(&allowed)
                .require(cm_remote::api::Method::FinishCrewImage.capabilities())?;
            let added = images::add(&crews, image).await?;
            Ok(Answer::ready(ApiResponse::FinishCrewImage(added)))
        })))
    }

    pub(super) fn serve_set_member_image(
        &mut self,
        request: SetCrewMemberImage,
        picture: Option<UploadedCrewImage>,
    ) -> Result<CrewProject, ApiError> {
        let crews = Arc::clone(&self.shared.crews);
        let allowed = Arc::clone(&self.allowed);
        let (keep, phone) = (self.keep.clone(), self.phone);
        let sight = sight_of(&self.given);
        let subject = Some(request.member.clone());
        let work = async move {
            let needed = cm_remote::api::Method::SetCrewMemberImage.capabilities();
            let set = match allowed_now(&allowed).require(needed) {
                Ok(()) => images::set_member(&crews, request, picture, sight).await,
                Err(refusal) => Err(refusal),
            };
            let action = super::gate::Action::CrewMember;
            audited(&keep, phone, action, None, subject, set).await
        };
        self.later(Job::Free(Box::pin(async move {
            let set = tokio::spawn(work)
                .await
                .unwrap_or(Err(ApiError::Internal))?;
            Ok(Answer::ready(ApiResponse::SetCrewMemberImage(set)))
        })))
    }

    /// While the crew cannot be read, the phone hears nothing; then that it reads all of it.
    pub(super) fn serve_watch_crew(&mut self) -> Result<(), ApiError> {
        allowed_now(&self.allowed).require(cm_remote::api::Method::WatchCrew.capabilities())?;
        self.crew_feed().watch();
        Ok(())
    }

    pub(super) fn serve_unwatch_crew(&mut self) {
        if let Some(feed) = &mut self.crew.feed {
            feed.unwatch();
        }
        self.drop_idle_feed();
    }

    pub(super) fn serve_follow_task(&mut self, request: &FollowCrewTask) -> Result<(), ApiError> {
        allowed_now(&self.allowed)
            .require(cm_remote::api::Method::FollowCrewTask.capabilities())?;
        self.shared
            .crews
            .view()
            .map_err(|error| errors::to_phone(&error))?;
        self.crew_feed().follow(&request.task);
        Ok(())
    }

    pub(super) fn serve_unfollow_task(&mut self, task: &str) {
        if let Some(feed) = &mut self.crew.feed {
            feed.unfollow(task);
        }
        self.drop_idle_feed();
    }

    fn crew_feed(&mut self) -> &mut Feed {
        let (crews, wake, given) = (&self.shared.crews, &self.wake, &self.given);
        let work = &mut self.work;
        self.crew
            .feed
            .get_or_insert_with(|| Feed::start(crews, work, wake.clone(), Arc::clone(given)))
    }

    fn drop_idle_feed(&mut self) {
        if self.crew.feed.as_ref().is_some_and(Feed::is_idle)
            && let Some(feed) = self.crew.feed.take()
        {
            feed.stop();
        }
    }

    /// What 協作's streams say now, unless the phone lags: then it stays for later.
    pub(super) fn take_crew_events(
        &mut self,
        streams: &mut Streams,
        queued_bytes: usize,
    ) -> Vec<Message> {
        let Some(feed) = &mut self.crew.feed else {
            return Vec::new();
        };
        // The dispatcher closed them, as without the switch to view.
        if !streams.is_watching_crew() {
            feed.unwatch();
        }
        feed.keep_following(|task| streams.is_following_task(task));
        let sight = sight_of(&self.given);
        let mut messages = Vec::new();
        let mut queued = queued_bytes;
        for saying in feed.take(queued) {
            let said = match &saying {
                // A phone without `crew2` is not told of what it cannot read.
                Sayings::Change(change) if !sight.crew2 && change.is_crew2_only() => continue,
                Sayings::Change(change) => streams.crew_event(change),
                Sayings::Task(batch) => streams.task_events(batch, queued),
            };
            match said {
                Ok(Some(message)) => {
                    queued = queued.saturating_add(super::events::message_len(&message));
                    messages.push(message);
                }
                Ok(None) => {}
                Err(error) => tracing::warn!(%error, "a change of the crew did not fit"),
            }
        }
        self.drop_idle_feed();
        messages
    }
}

/// What a refused request was to do, for the log.
pub(super) fn logged(request: &ApiRequest) -> Option<(super::gate::Action, Option<String>)> {
    kind::logged(request)
}
