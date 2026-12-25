use std::path::PathBuf;

use async_trait::async_trait;
use cm_proto::{GiveCrewFolder, HostUsage, TeamMemberRef};
use cm_remote::api::CrewChoices;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use tokio::sync::broadcast;

use super::*;
use crate::crew::Crew;
use crate::crew::tests::{Fixture, fixture};
use crate::remote::api::crew::act;
use crate::remote::crew::SharedFolder;
use crate::remote::testing::crew as sample;

struct Read(Arc<Crew>);

#[async_trait]
impl Crews for Read {
    fn crew(&self) -> Result<Arc<Crew>, cm_proto::ApiError> {
        Ok(Arc::clone(&self.0))
    }

    fn home(&self) -> PathBuf {
        PathBuf::from(sample::HOME)
    }

    async fn shared_folders(&self) -> Result<Vec<SharedFolder>, cm_proto::ApiError> {
        Ok(Vec::new())
    }

    async fn give_folder(&self, _give: GiveCrewFolder) -> Result<(), cm_proto::ApiError> {
        Ok(())
    }

    async fn host_usage(&self) -> Result<HostUsage, cm_proto::ApiError> {
        Err(cm_proto::ApiError::internal("no computer"))
    }

    async fn choices(&self, _worker: &TeamMemberRef) -> Result<CrewChoices, cm_proto::ApiError> {
        Ok(CrewChoices::default())
    }

    fn events(&self) -> broadcast::Receiver<cm_proto::Event> {
        broadcast::channel(1).1
    }

    fn answered(&self) -> broadcast::Receiver<String> {
        broadcast::channel(1).1
    }
}

const PHONE: PhoneId = PhoneId::from_bytes([7; 16]);

async fn crews() -> (Fixture, Arc<dyn Crews>) {
    let fixture = fixture().await;
    let crews: Arc<dyn Crews> = Arc::new(Read(Arc::clone(&fixture.crew)));
    (fixture, crews)
}

fn request(method: Method, body: &Value) -> ApiRequest {
    ApiRequest::decode(method, body.to_string().as_bytes()).expect("a sound request")
}

/// Carries it out and keeps what it came to, as the first time.
async fn carried_out(crews: &Arc<dyn Crews>, request: ApiRequest) -> ApiResponse {
    let keyed = keyed(&request).expect("a key");
    let method = request.method();
    assert!(
        keyed
            .recall(crews, PHONE, method, Sight::default())
            .await
            .is_none()
    );
    let response = act::carry_out(crews, request, Sight::default())
        .await
        .expect("done");
    keyed.keep(crews, PHONE, method, &response).await;
    response
}

async fn recalled(crews: &Arc<dyn Crews>, request: &ApiRequest) -> Result<ApiResponse, ApiError> {
    let keyed = keyed(request).expect("a key");
    let again = keyed
        .recall(crews, PHONE, request.method(), Sight::default())
        .await;
    again.expect("it was kept")
}

#[tokio::test]
async fn a_goal_is_started_once_though_the_daemon_that_started_it_is_gone() {
    let (fixture, crews) = crews().await;
    let body = json!({ "key": "k1", "project": fixture.project, "text": "Fix it" });
    let start = request(Method::StartCrewGoal, &body);
    let ApiResponse::StartCrewGoal(goal) = carried_out(&crews, start.clone()).await else {
        panic!("a goal");
    };
    let Ok(ApiResponse::StartCrewGoal(again)) = recalled(&crews, &start).await else {
        panic!("the goal again");
    };
    assert_eq!(again.id, goal.id);

    // Its pictures went up anew; its words are others'.
    let mut pictured = body.clone();
    pictured["images"] = json!(["i1"]);
    let pictured = request(Method::StartCrewGoal, &pictured);
    assert!(recalled(&crews, &pictured).await.is_ok());
    let mut other = body.clone();
    other["text"] = json!("Break it");
    let other = request(Method::StartCrewGoal, &other);
    assert_eq!(recalled(&crews, &other).await, Err(another_request()));
    let keyed = keyed(&start).expect("a key");
    for (phone, method) in [
        (PhoneId::from_bytes([8; 16]), Method::StartCrewGoal),
        (PHONE, Method::SendCrewGoal),
    ] {
        assert!(
            keyed
                .recall(&crews, phone, method, Sight::default())
                .await
                .is_none()
        );
    }
}

#[tokio::test]
async fn a_message_or_a_card_is_there_once_too() {
    let (fixture, crews) = crews().await;
    let task = fixture.start("Front").await;
    let send = json!({ "key": "k1", "task": task, "text": "Faster", "interrupt": false });
    let send = request(Method::SendCrewTask, &send);
    let ApiResponse::SendCrewTask(sent) = carried_out(&crews, send.clone()).await else {
        panic!("a receipt");
    };
    let Ok(ApiResponse::SendCrewTask(again)) = recalled(&crews, &send).await else {
        panic!("the receipt again");
    };
    assert_eq!(
        (again.id, again.when, again.state),
        (sent.id, sent.when, sent.state)
    );

    let worker = serde_json::to_value(crate::remote::crew::view::account(fixture.account()));
    let add = json!({
        "key": "k2", "project": fixture.project,
        "member": { "name": "審查", "worker": { "account": worker.expect("an id") } },
    });
    let add = request(Method::AddCrewMember, &add);
    let ApiResponse::AddCrewMember(project) = carried_out(&crews, add.clone()).await else {
        panic!("a project");
    };
    let Ok(ApiResponse::AddCrewMember(again)) = recalled(&crews, &add).await else {
        panic!("the project again");
    };
    assert_eq!(again.members.len(), project.members.len());
}

#[tokio::test]
async fn words_to_a_goal_with_pictures_are_the_same_words_sent_again() {
    let (fixture, crews) = crews().await;
    let say = |images: Value| {
        let body = json!({
            "goal": fixture.goal, "key": "k1", "text": "Look", "images": images,
        });
        request(Method::SendCrewGoal, &body)
    };
    let said = carried_out(&crews, say(json!([]))).await;
    assert!(matches!(said, ApiResponse::SendCrewGoal(_)));
    let again = recalled(&crews, &say(json!(["i1"]))).await;
    assert!(matches!(again, Ok(ApiResponse::SendCrewGoal(_))));
}

#[tokio::test]
async fn a_board_post_sent_again_is_made_once() {
    let (fixture, crews) = crews().await;
    let sight = Sight {
        crew2: true,
        crew3: true,
        crew4: true,
        codex: false,
    };
    let post = ApiRequest::PostCrewBoard(cm_remote::api::PostCrewBoard {
        key: "k1".into(),
        goal: fixture.goal.clone(),
        thread: None,
        kind: cm_remote::api::CrewPostKind::Question,
        to: Vec::new(),
        is_to_lead: true,
        is_to_all: false,
        paths: Vec::new(),
        text: "Which port?".into(),
    });
    let keyed = keyed(&post).expect("a key");
    let method = post.method();
    assert!(keyed.recall(&crews, PHONE, method, sight).await.is_none());
    let response = act::carry_out(&crews, post.clone(), sight)
        .await
        .expect("posted");
    keyed.keep(&crews, PHONE, method, &response).await;
    let ApiResponse::PostCrewBoard(posted) = response else {
        panic!("a thread");
    };
    let again = keyed.recall(&crews, PHONE, method, sight).await;
    let Some(Ok(ApiResponse::PostCrewBoard(again))) = again else {
        panic!("the thread again");
    };
    assert_eq!((again.id, again.posts.len()), (posted.id, 1));
    let page = fixture
        .crew
        .board_page(&fixture.goal, cm_proto::CrewBoardFilter::default(), None)
        .await
        .expect("a page");
    assert_eq!(page.threads.len(), 1);
}
