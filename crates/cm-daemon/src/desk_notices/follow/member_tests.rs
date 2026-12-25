use std::time::Duration;

use cm_model::Provider;
use cm_proto::{DeskNoticeBody, DeskNoticeGroup, DeskNoticePlace, PluginNotice};

use super::super::testing::{Watched, ids, last_left};
use super::*;
use crate::desk_notices::card::Card;
use crate::desk_notices::news;
use crate::desk_notices::samples::at;

const SIX: Duration = Duration::from_secs(6);

fn someone(id: &str) -> Option<Option<String>> {
    Some(Some(id.to_owned()))
}

/// Something needs the person, with the card `a`.
fn waits(watched: &Watched) {
    let card = Card::standing(
        "a".to_owned(),
        DeskNoticeGroup::NeedsYou,
        at(),
        DeskNoticeBody::SignInNeeded {
            provider: Provider::Claude,
            chat: None,
        },
        DeskNoticePlace::App,
    );
    let owner = Owner::Chat("s".to_owned());
    watched
        .window
        .set(&owner, vec![card], |_| DeskNoticeEnd::Over);
}

fn plugin_says(watched: &Watched) {
    watched.window.tell(news::plugin(&PluginNotice {
        plugin: "quota".to_owned(),
        slug: "quota".to_owned(),
        name: "Quota alert".to_owned(),
        title: "Half used".to_owned(),
        body: String::new(),
        page: None,
        at: at(),
    }));
}

#[tokio::test(start_paused = true)]
async fn nothing_shows_until_someone_is_signed_in() {
    let mut watched = Watched::new();
    let mut follower = Follower::new(Arc::clone(&watched.window), None);
    waits(&watched);
    plugin_says(&watched);
    watched.after(SIX).await;
    let told = watched.told();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].is_signed_out && told[0].notices.is_empty());
    // The server may not have said yet who it is.
    follower.hear(Some(None));
    let list = watched.now().await;
    assert_eq!(ids(&list), ["a"]);
    assert!(!list.is_signed_out);
}

#[tokio::test(start_paused = true)]
async fn signing_out_takes_every_card_and_signing_in_brings_back_what_waits() {
    let watched = Watched::new();
    let mut follower = Follower::new(Arc::clone(&watched.window), someone("u1"));
    waits(&watched);
    assert_eq!(ids(&watched.after(SIX).await), ["a"]);
    follower.hear(None);
    let list = watched.now().await;
    assert!(list.notices.is_empty() && list.is_signed_out);
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::PutAway));
    assert!(watched.after(SIX).await.notices.is_empty());
    follower.hear(someone("u1"));
    assert_eq!(ids(&watched.now().await), ["a"]);
}

#[tokio::test(start_paused = true)]
async fn what_plugins_said_goes_with_the_person_they_ran_for() {
    let watched = Watched::new();
    let mut follower = Follower::new(Arc::clone(&watched.window), Some(None));
    waits(&watched);
    watched.after(SIX).await;
    plugin_says(&watched);
    // The server says who it is: it is nobody else.
    follower.hear(someone("u1"));
    assert_eq!(ids(&watched.now().await), ["a", "plugin:quota:1"]);
    follower.hear(someone("u2"));
    let list = watched.now().await;
    assert_eq!(ids(&list), ["a"]);
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Over));

    plugin_says(&watched);
    follower.hear(None);
    follower.hear(someone("u2"));
    assert_eq!(ids(&watched.now().await), ["a"]);
}
