//! Recording from the default microphone. The stream lives on a thread of its own that
//! creates, plays and drops it (WASAPI's objects may not move between threads); the audio
//! callback only copies samples out, and the thread turns them into chunks for the daemon
//! (`convert`).
//!
//! Touches hardware, so there is no automatic test here: the pure parts (`convert`,
//! `resample`) have theirs. To try a real microphone, see `docs/voice-input.md` 〈驗證〉.

mod convert;
mod resample;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Data, ErrorKind, FromSample, SampleFormat, SizedSample};
use tokio::sync::mpsc::UnboundedSender;

use self::convert::{Output, Pipeline};

/// How long the system may take to open the device.
const OPEN_TIMEOUT: Duration = Duration::from_secs(5);
/// Callbacks waiting for the thread; a stalled thread drops audio rather than block the
/// system's audio thread.
const QUEUE: usize = 512;
const POLL: Duration = Duration::from_millis(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Failure {
    /// No input device.
    Missing,
    /// The system refused the microphone.
    Denied,
    /// Anything else; the text is for the log.
    Other(String),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Event {
    Level(f32),
    /// The first samples came, silent or not.
    Heard,
    Failed(Failure),
    /// The stream is closed and every chunk sent.
    Ended,
}

/// A recording under way; dropping it stops it.
pub(crate) struct Capture {
    stop: Arc<AtomicBool>,
}

impl Capture {
    /// Starts recording. `chunks` gets PCM16 LE at 16 kHz, mono, and closes after the last;
    /// `events` hears the rest.
    pub(crate) fn start(
        chunks: UnboundedSender<Vec<u8>>,
        events: impl Fn(Event) + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let spawned = thread::Builder::new()
            .name("voice-capture".into())
            .spawn(move || {
                if let Err(failure) = record(&stopping, &chunks, &events) {
                    events(Event::Failed(failure));
                }
                drop(chunks);
                events(Event::Ended);
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start the recording thread");
        }
        Self { stop }
    }

    /// Ends the recording; the thread sends what it still has, then [`Event::Ended`].
    pub(crate) fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop();
    }
}

enum Message {
    Samples(Vec<f32>),
    Error(cpal::Error),
}

fn record(
    stop: &AtomicBool,
    chunks: &UnboundedSender<Vec<u8>>,
    events: &impl Fn(Event),
) -> Result<(), Failure> {
    let host = cpal::default_host();
    let device = host.default_input_device().ok_or(Failure::Missing)?;
    let supported = device.default_input_config().map_err(failure)?;
    let format = supported.sample_format();
    let config = supported.config();
    let channels = usize::from(config.channels.max(1));
    let mut pipeline = Pipeline::new(config.sample_rate)
        .ok_or_else(|| Failure::Other("the microphone reports a rate of 0".into()))?;
    tracing::info!(
        rate = config.sample_rate,
        channels,
        format = %format,
        "recording from the microphone"
    );
    let (sender, receiver) = mpsc::sync_channel::<Message>(QUEUE);
    let errors = sender.clone();
    let stream = device
        .build_input_stream_raw(
            config,
            format,
            move |data: &Data, _: &cpal::InputCallbackInfo| send_mono(&sender, data, channels),
            move |error| {
                let _ = errors.try_send(Message::Error(error));
            },
            Some(OPEN_TIMEOUT),
        )
        .map_err(failure)?;
    stream.play().map_err(failure)?;
    let mut emit = |output: Output| match output {
        Output::Chunk(chunk) => {
            let _ = chunks.send(chunk);
        }
        Output::Level(level) => events(Event::Level(level)),
        Output::Heard => events(Event::Heard),
    };
    let mut outcome = Ok(());
    while !stop.load(Ordering::SeqCst) {
        match receiver.recv_timeout(POLL) {
            Ok(Message::Samples(samples)) => pipeline.push(&samples, &mut emit),
            Ok(Message::Error(error)) if is_fatal(error.kind()) => {
                outcome = Err(failure(error));
                break;
            }
            Ok(Message::Error(error)) => tracing::debug!(%error, "the microphone hiccuped"),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    drop(stream);
    while let Ok(message) = receiver.try_recv() {
        if let Message::Samples(samples) = message {
            pipeline.push(&samples, &mut emit);
        }
    }
    pipeline.finish(&mut emit);
    outcome
}

/// On the system's audio thread: copy the samples out as mono and return.
fn send_mono(sender: &SyncSender<Message>, data: &Data, channels: usize) {
    let mut mono = Vec::with_capacity(data.len() / channels + 1);
    let converted = match data.sample_format() {
        SampleFormat::F32 => mix::<f32>(data, channels, &mut mono),
        SampleFormat::I16 => mix::<i16>(data, channels, &mut mono),
        SampleFormat::I32 => mix::<i32>(data, channels, &mut mono),
        SampleFormat::I24 => mix::<cpal::I24>(data, channels, &mut mono),
        SampleFormat::U16 => mix::<u16>(data, channels, &mut mono),
        SampleFormat::U8 => mix::<u8>(data, channels, &mut mono),
        SampleFormat::I8 => mix::<i8>(data, channels, &mut mono),
        SampleFormat::F64 => mix::<f64>(data, channels, &mut mono),
        _ => false,
    };
    if converted && sender.try_send(Message::Samples(mono)).is_err() {
        // The thread is behind or gone; losing a callback's audio beats blocking here.
    }
}

fn mix<T>(data: &Data, channels: usize, mono: &mut Vec<f32>) -> bool
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let Some(samples) = data.as_slice::<T>() else {
        return false;
    };
    let floats: Vec<f32> = samples
        .iter()
        .map(|&sample| sample.to_sample::<f32>())
        .collect();
    convert::loudest_channel(&floats, channels, mono);
    true
}

fn is_fatal(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::DeviceNotAvailable
            | ErrorKind::StreamInvalidated
            | ErrorKind::HostUnavailable
            | ErrorKind::PermissionDenied
    )
}

fn failure(error: cpal::Error) -> Failure {
    match error.kind() {
        ErrorKind::PermissionDenied => Failure::Denied,
        ErrorKind::DeviceNotAvailable => Failure::Missing,
        _ => Failure::Other(error.to_string()),
    }
}
