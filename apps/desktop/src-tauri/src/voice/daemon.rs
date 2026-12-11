//! Everything voice input asks of the daemon, and what it hears from it: the `voice.*` calls
//! of one recording, the preferences, and the transcript and polish events.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_model::Preferences;
use cm_proto::method::{VoiceAudioChunk, VoiceCancel, VoiceFinish, VoiceStartSession};
use cm_proto::{ApiError, Event, FinishVoice, StartVoice, VoiceAudio, VoiceResult, VoiceTarget};

use crate::link::{DaemonLink, LinkEvent};

/// Opens recognition for `session`; the daemon connects to the speech service.
pub(crate) async fn start(link: &DaemonLink, session: &str) -> Result<(), ApiError> {
    link.call_typed::<VoiceStartSession>(StartVoice {
        session: session.to_owned(),
    })
    .await
}

/// One chunk of PCM16 LE, 16 kHz, mono.
pub(crate) async fn audio(
    link: &DaemonLink,
    session: &str,
    seq: u32,
    pcm: &[u8],
) -> Result<(), ApiError> {
    link.call_typed::<VoiceAudioChunk>(VoiceAudio {
        session: session.to_owned(),
        seq,
        pcm: STANDARD.encode(pcm),
    })
    .await
}

/// Ends the recording and waits for the final transcript, polished in the active style.
pub(crate) async fn finish(link: &DaemonLink, session: &str) -> Result<VoiceResult, ApiError> {
    link.call_typed::<VoiceFinish>(FinishVoice {
        session: session.to_owned(),
        style: None,
    })
    .await
}

/// Drops the recording; nothing to wait for.
pub(crate) fn cancel(link: &DaemonLink, session: &str) {
    let link = link.clone();
    let target = VoiceTarget {
        session: session.to_owned(),
    };
    tauri::async_runtime::spawn(async move {
        if let Err(error) = link.call_typed::<VoiceCancel>(target).await {
            tracing::debug!(code = %error.code, "could not cancel a voice session");
        }
    });
}

/// What a link event says about voice input.
#[derive(Debug, PartialEq)]
pub(crate) enum Heard<'a> {
    Preferences(&'a Preferences),
    /// The transcript so far of `session`.
    Partial {
        session: &'a str,
        text: &'a str,
    },
    /// The polished text so far.
    Polishing {
        session: &'a str,
        text: &'a str,
    },
}

pub(crate) fn heard(event: LinkEvent<'_>) -> Option<Heard<'_>> {
    let LinkEvent::Daemon(event) = event else {
        return None;
    };
    Some(match event {
        Event::Snapshot(snapshot) => Heard::Preferences(&snapshot.preferences),
        Event::PrefsChanged(preferences) => Heard::Preferences(preferences),
        Event::VoicePartial(partial) => Heard::Partial {
            session: &partial.session,
            text: &partial.text,
        },
        Event::VoicePolishing(polishing) => Heard::Polishing {
            session: &polishing.session,
            text: &polishing.text,
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use cm_model::Preferences;
    use cm_proto::{VoicePartial, VoicePolishing};

    use super::*;

    #[test]
    fn hears_preferences_and_the_session_events() {
        let mut preferences = Preferences::default();
        preferences.voice.enabled = true;
        let changed = Event::PrefsChanged(Box::new(preferences.clone()));
        let Some(Heard::Preferences(heard_preferences)) = heard(LinkEvent::Daemon(&changed)) else {
            panic!("no preferences");
        };
        assert!(heard_preferences.voice.enabled);
        let partial = Event::VoicePartial(VoicePartial {
            session: "s1".into(),
            text: "幫我".into(),
            is_final: false,
        });
        assert_eq!(
            heard(LinkEvent::Daemon(&partial)),
            Some(Heard::Partial {
                session: "s1",
                text: "幫我"
            })
        );
        let polishing = Event::VoicePolishing(VoicePolishing {
            session: "s1".into(),
            text: "幫我。".into(),
        });
        assert_eq!(
            heard(LinkEvent::Daemon(&polishing)),
            Some(Heard::Polishing {
                session: "s1",
                text: "幫我。"
            })
        );
        assert_eq!(heard(LinkEvent::Disconnected), None);
    }
}
