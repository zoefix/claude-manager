//! The one recording under way: its audio in `seq` order, its recognizer task, and how it
//! ends (finished, cancelled, idle, failed). Dropping a `voice.finish` that is waiting
//! (its client went away) ends the recording too, so nothing is left half done.

use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_proto::{ApiError, ErrorCode};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::asr::Command;
use super::error::VoiceError;

/// Ten minutes of 16 kHz 16-bit mono.
pub(crate) const MAX_AUDIO_BYTES: u64 = 16_000 * 2 * 600;
/// Chunks waiting for the connection: several seconds' worth while it opens.
const QUEUE: usize = 64;
/// How long a recording whose recognizer stopped early stays to report why.
const ENDED_KEPT: std::time::Duration = super::asr::IDLE_TIMEOUT;

#[derive(Default)]
pub(crate) struct Sessions {
    active: Arc<Mutex<Option<Active>>>,
}

struct Active {
    id: String,
    next_seq: u32,
    audio_bytes: u64,
    /// Gone once finishing started.
    commands: Option<mpsc::Sender<Command>>,
    task: Option<JoinHandle<Result<String, VoiceError>>>,
    /// Why the recognizer stopped, for the next `voice.audio`.
    failure: Arc<Mutex<Option<ApiError>>>,
    cancel: CancellationToken,
}

/// A recording whose last audio was sent: wait for `task`. Dropping it ends the recording.
pub(crate) struct Finishing {
    pub(crate) task: JoinHandle<Result<String, VoiceError>>,
    pub(crate) cancel: CancellationToken,
    _guard: Guard,
}

struct Guard {
    active: Arc<Mutex<Option<Active>>>,
    id: String,
    cancel: CancellationToken,
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.cancel.cancel();
        let mut active = lock(&self.active);
        if active.as_ref().is_some_and(|entry| entry.id == self.id) {
            *active = None;
        }
    }
}

/// Removes `id` while its audio was still coming (not finishing).
fn remove_recording(active: &Mutex<Option<Active>>, id: &str) {
    let mut active = lock(active);
    if active
        .as_ref()
        .is_some_and(|entry| entry.id == id && entry.commands.is_some())
    {
        *active = None;
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn busy() -> ApiError {
    ApiError::new(ErrorCode::Busy, "another recording is under way")
        .with_param("what", "voice session")
}

fn unknown(id: &str) -> ApiError {
    ApiError::not_found("voice session", id)
}

impl Sessions {
    pub(crate) fn is_busy(&self) -> bool {
        lock(&self.active).is_some()
    }

    /// Starts recognizing `id` with `run`, which gets the audio as it comes and a token that
    /// ends it. `busy` while another recording is under way.
    pub(crate) fn begin<F>(
        &self,
        id: &str,
        run: impl FnOnce(mpsc::Receiver<Command>, CancellationToken) -> F,
    ) -> Result<(), ApiError>
    where
        F: Future<Output = Result<String, VoiceError>> + Send + 'static,
    {
        let mut active = lock(&self.active);
        if active.is_some() {
            return Err(busy());
        }
        let (commands, receiver) = mpsc::channel(QUEUE);
        let cancel = CancellationToken::new();
        let failure = Arc::new(Mutex::new(None));
        let recognizing = run(receiver, cancel.clone());
        let registry = Arc::clone(&self.active);
        let recorded = Arc::clone(&failure);
        let owner = id.to_owned();
        let task = tokio::spawn(async move {
            let result = recognizing.await;
            if let Err(error) = &result {
                *lock(&recorded) = Some(error.to_api());
            }
            let is_recording = lock(&registry)
                .as_ref()
                .is_some_and(|entry| entry.id == owner && entry.commands.is_some());
            if is_recording {
                if matches!(result, Err(VoiceError::Idle)) {
                    tracing::info!("voice recording ended after a silence without audio");
                    remove_recording(&registry, &owner);
                } else {
                    // Ended before `voice.finish`: kept a while for the app to hear why, then
                    // let go so that an app that never asks can't hold the slot.
                    let (registry, owner) = (Arc::clone(&registry), owner.clone());
                    tokio::spawn(async move {
                        tokio::time::sleep(ENDED_KEPT).await;
                        remove_recording(&registry, &owner);
                    });
                }
            }
            result
        });
        *active = Some(Active {
            id: id.to_owned(),
            next_seq: 0,
            audio_bytes: 0,
            commands: Some(commands),
            task: Some(task),
            failure,
            cancel,
        });
        Ok(())
    }

    /// Hands chunk `seq` to the recognizer.
    pub(crate) fn push(&self, id: &str, seq: u32, pcm: Vec<u8>) -> Result<(), ApiError> {
        let mut active = lock(&self.active);
        let entry = active
            .as_mut()
            .filter(|entry| entry.id == id)
            .ok_or_else(|| unknown(id))?;
        if let Some(failure) = lock(&entry.failure).clone() {
            return Err(failure);
        }
        let Some(commands) = &entry.commands else {
            return Err(ApiError::invalid_request("the recording has ended")
                .with_param("reason", "finishing"));
        };
        if seq != entry.next_seq {
            return Err(
                ApiError::invalid_request(format!("expected chunk {}", entry.next_seq))
                    .with_param("expected", entry.next_seq),
            );
        }
        let total = entry.audio_bytes + pcm.len() as u64;
        if total > MAX_AUDIO_BYTES {
            return Err(VoiceError::TooLong.to_api());
        }
        match commands.try_send(Command::Audio(pcm)) {
            Ok(()) => {
                entry.next_seq += 1;
                entry.audio_bytes = total;
                Ok(())
            }
            Err(mpsc::error::TrySendError::Full(_)) => {
                // A chunk lost would leave a hole in the transcript: the recording fails.
                let error = VoiceError::Timeout {
                    part: cm_model::VoicePart::Asr,
                }
                .to_api();
                *lock(&entry.failure) = Some(error.clone());
                entry.cancel.cancel();
                Err(error)
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                Err(lock(&entry.failure).clone().unwrap_or_else(|| {
                    ApiError::invalid_request("the recognition already ended")
                        .with_param("reason", "ended")
                }))
            }
        }
    }

    /// Ends the audio of `id`: the last packet goes out and the final result is awaited.
    pub(crate) async fn finish(&self, id: &str) -> Result<Finishing, ApiError> {
        let (commands, finishing) = {
            let mut active = lock(&self.active);
            let entry = active
                .as_mut()
                .filter(|entry| entry.id == id)
                .ok_or_else(|| unknown(id))?;
            let (Some(commands), Some(task)) = (entry.commands.take(), entry.task.take()) else {
                return Err(
                    ApiError::invalid_request("the recording is already finishing")
                        .with_param("reason", "finishing"),
                );
            };
            let finishing = Finishing {
                task,
                cancel: entry.cancel.clone(),
                _guard: Guard {
                    active: Arc::clone(&self.active),
                    id: id.to_owned(),
                    cancel: entry.cancel.clone(),
                },
            };
            (commands, finishing)
        };
        // A recognizer that already stopped answers through its task.
        let _ = commands.send(Command::Finish).await;
        Ok(finishing)
    }

    /// Drops `id`, whatever it is doing; nothing happens for another id.
    pub(crate) fn cancel(&self, id: &str) {
        let mut active = lock(&self.active);
        if let Some(entry) = active.take_if(|entry| entry.id == id) {
            entry.cancel.cancel();
            tracing::info!("voice recording cancelled");
        }
    }

    /// Drops whatever is under way (removing all data).
    pub(crate) fn cancel_all(&self) {
        if let Some(entry) = lock(&self.active).take() {
            entry.cancel.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// A recognizer that collects audio and answers how many bytes came, on `Finish`.
    async fn counting(
        mut commands: mpsc::Receiver<Command>,
        cancel: CancellationToken,
    ) -> Result<String, VoiceError> {
        let mut bytes = 0;
        loop {
            tokio::select! {
                () = cancel.cancelled() => return Err(VoiceError::Cancelled),
                command = commands.recv() => match command {
                    Some(Command::Audio(pcm)) => bytes += pcm.len(),
                    Some(Command::Finish) => return Ok(bytes.to_string()),
                    None => return Err(VoiceError::Cancelled),
                },
            }
        }
    }

    #[tokio::test]
    async fn takes_chunks_in_order_and_finishes_once() {
        let sessions = Sessions::default();
        sessions.begin("a", counting).unwrap();
        assert!(sessions.is_busy());
        assert_eq!(
            sessions.begin("b", counting).unwrap_err().code,
            ErrorCode::Busy
        );
        sessions.push("a", 0, vec![0; 4]).unwrap();
        let gap = sessions.push("a", 2, vec![0; 4]).unwrap_err();
        assert_eq!(gap.code, ErrorCode::InvalidRequest);
        assert_eq!(gap.param("expected"), Some("1"));
        assert_eq!(
            sessions.push("a", 0, vec![0; 4]).unwrap_err().code,
            ErrorCode::InvalidRequest
        );
        sessions.push("a", 1, vec![0; 6]).unwrap();
        assert_eq!(
            sessions.push("b", 2, vec![0; 2]).unwrap_err().code,
            ErrorCode::NotFound
        );
        let finishing = sessions.finish("a").await.unwrap();
        assert_eq!(
            sessions.finish("a").await.err().unwrap().code,
            ErrorCode::InvalidRequest
        );
        assert_eq!(
            sessions.push("a", 2, vec![0; 2]).unwrap_err().code,
            ErrorCode::InvalidRequest
        );
        assert_eq!(finishing.task.await.unwrap().unwrap(), "10");
        drop(finishing._guard);
        assert!(!sessions.is_busy(), "a finished recording makes room");
        sessions.begin("b", counting).unwrap();
    }

    #[tokio::test]
    async fn refuses_audio_past_ten_minutes() {
        let sessions = Sessions::default();
        sessions.begin("a", counting).unwrap();
        lock(&sessions.active).as_mut().unwrap().audio_bytes = MAX_AUDIO_BYTES - 2;
        assert_eq!(
            sessions.push("a", 0, vec![0; 4]).unwrap_err().code,
            ErrorCode::VoiceTooLong
        );
        sessions.push("a", 0, vec![0; 2]).unwrap();
    }

    #[tokio::test]
    async fn cancelling_ends_a_waiting_finish_and_frees_the_slot() {
        let sessions = Sessions::default();
        sessions
            .begin("a", |_commands, cancel| async move {
                cancel.cancelled().await;
                Err(VoiceError::Cancelled)
            })
            .unwrap();
        let finishing = sessions.finish("a").await.unwrap();
        sessions.cancel("other");
        assert!(sessions.is_busy());
        sessions.cancel("a");
        assert!(!sessions.is_busy());
        assert!(matches!(
            finishing.task.await.unwrap(),
            Err(VoiceError::Cancelled)
        ));
    }

    #[tokio::test]
    async fn a_failed_recognizer_answers_the_next_chunk() {
        let sessions = Sessions::default();
        sessions
            .begin("a", |_commands, _cancel| async {
                Err(VoiceError::Auth {
                    part: cm_model::VoicePart::Asr,
                })
            })
            .unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        let error = sessions.push("a", 0, vec![0; 2]).unwrap_err();
        assert_eq!(error.code, ErrorCode::VoiceAuthFailed);
        assert!(sessions.is_busy(), "kept until finished or cancelled");
        let finishing = sessions.finish("a").await.unwrap();
        assert!(matches!(
            finishing.task.await.unwrap(),
            Err(VoiceError::Auth { .. })
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_recording_nobody_finishes_lets_go_of_the_slot() {
        let sessions = Sessions::default();
        sessions
            .begin("a", |_commands, _cancel| async {
                Err(VoiceError::Timeout {
                    part: cm_model::VoicePart::Asr,
                })
            })
            .unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(sessions.is_busy(), "kept to report why");
        tokio::time::sleep(ENDED_KEPT).await;
        assert!(!sessions.is_busy());
    }

    #[tokio::test]
    async fn an_idle_recording_frees_the_slot() {
        let sessions = Sessions::default();
        sessions
            .begin("a", |_commands, _cancel| async { Err(VoiceError::Idle) })
            .unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!sessions.is_busy());
        assert_eq!(
            sessions.push("a", 0, vec![0; 2]).unwrap_err().code,
            ErrorCode::NotFound
        );
    }

    #[tokio::test]
    async fn dropping_a_waiting_finish_ends_the_recording() {
        let sessions = Sessions::default();
        let (seen, mut cancelled) = tokio::sync::oneshot::channel::<()>();
        let seen = Mutex::new(Some(seen));
        sessions
            .begin("a", move |_commands, cancel| async move {
                cancel.cancelled().await;
                if let Some(seen) = lock(&seen).take() {
                    let _ = seen.send(());
                }
                Err(VoiceError::Cancelled)
            })
            .unwrap();
        let finishing = sessions.finish("a").await.unwrap();
        drop(finishing);
        assert!(!sessions.is_busy());
        tokio::time::timeout(Duration::from_secs(1), &mut cancelled)
            .await
            .unwrap()
            .unwrap();
    }
}
