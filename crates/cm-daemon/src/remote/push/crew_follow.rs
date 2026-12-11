//! The crew's news out of the daemon's events for [`super::crew`], and keeping what phones were
//! told of it.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::Event;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::crew::{News, Told};
use super::crew_alerts::Alert;
use crate::remote::crew::Crews;

/// How often a crew that cannot be read yet is looked at again.
const LOOK_AGAIN: Duration = Duration::from_millis(500);

/// The crew's news, out of all the daemon's events, until it stops.
pub(crate) fn follow(
    crews: &Arc<dyn Crews>,
    shutdown: CancellationToken,
) -> mpsc::UnboundedReceiver<News> {
    let (sender, receiver) = mpsc::unbounded_channel();
    let (mut events, mut answered) = (crews.events(), crews.answered());
    let crews = Arc::clone(crews);
    tokio::spawn(async move {
        let told = tokio::select! {
            () = shutdown.cancelled() => return,
            told = told_before(&crews) => told,
        };
        if sender.send(News::Told(told)).is_err() {
            return;
        }
        if crews.recovered_from_crash() && sender.send(News::Alert(Alert::Crashed)).is_err() {
            return;
        }
        loop {
            let news = tokio::select! {
                () = shutdown.cancelled() => return,
                goal = answered.recv() => match goal {
                    Ok(goal) => News::Answered(goal),
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => return,
                },
                event = events.recv() => match event {
                    Ok(Event::CrewTask(task)) => News::Task(task),
                    Ok(Event::CrewGoal(goal)) => News::Goal(goal),
                    Ok(Event::CrewLineup(lineup)) => News::Lineup(lineup),
                    Ok(Event::CrewInbox(inbox)) => News::Inbox(inbox),
                    Ok(Event::CrewWorkers(workers)) => News::Workers(workers),
                    Ok(Event::CrewProjectRemoved(removed)) => News::ProjectRemoved(removed.id),
                    Ok(other) => match Alert::of(&other) {
                        Some(alert) => News::Alert(alert),
                        None => continue,
                    },
                    Err(RecvError::Lagged(_)) => News::Lagged,
                    Err(RecvError::Closed) => return,
                },
            };
            if sender.send(news).is_err() {
                return;
            }
        }
    });
    receiver
}

/// What an earlier daemon told, once the crew can be read.
async fn told_before(crews: &Arc<dyn Crews>) -> Told {
    let crew = loop {
        match crews.crew() {
            Ok(crew) => break crew,
            Err(_) => tokio::time::sleep(LOOK_AGAIN).await,
        }
    };
    match crew.phones_told().await {
        Ok(told) => told
            .and_then(|told| serde_json::from_str(&told).ok())
            .unwrap_or_default(),
        Err(error) => {
            tracing::warn!(code = %error.code, "could not read what phones were told of the crew");
            Told::default()
        }
    }
}

/// Keeps what was told, the latest, until the daemon stops.
pub(crate) fn keeper(
    crews: &Arc<dyn Crews>,
    shutdown: CancellationToken,
) -> mpsc::UnboundedSender<Told> {
    let (sender, mut receiver) = mpsc::unbounded_channel::<Told>();
    let crews = Arc::clone(crews);
    tokio::spawn(async move {
        loop {
            let mut told = tokio::select! {
                biased;
                told = receiver.recv() => match told {
                    Some(told) => told,
                    None => return,
                },
                () = shutdown.cancelled() => return,
            };
            while let Ok(later) = receiver.try_recv() {
                told = later;
            }
            let (Ok(crew), Ok(told)) = (crews.crew(), serde_json::to_string(&told)) else {
                continue;
            };
            if let Err(error) = crew.keep_phones_told(told).await {
                tracing::warn!(code = %error.code, "could not keep what phones were told of the crew");
            }
        }
    });
    sender
}
