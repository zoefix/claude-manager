//! A viewer's connection: one task writes what its queue holds, after the replay, and another
//! reads the client's input. Leaving, by `detach` or by closing the connection, leaves the
//! program running; only `close` ends it.

use std::sync::Arc;

use cm_platform::ipc::Stream as IpcStream;
use cm_proto::{ChatHostRole, Frame, FrameCodec};
use futures::stream::{SplitSink, SplitStream};
use tokio::sync::mpsc;
use tokio_util::codec::Framed;
use tokio_util::sync::CancellationToken;

use super::host::Host;
use super::outbox::{Item, Outbox};
use super::reader::{Leaving, Reading, read_client};
use super::roles::BridgeFile;
use super::terminal_log::Replay;
use super::writer::write;
use crate::runtime::SessionInput;
use crate::streams::attach::clipboard::LastInput;

pub(crate) type Sink = SplitSink<Framed<IpcStream, FrameCodec>, Frame>;
pub(crate) type Frames = SplitStream<Framed<IpcStream, FrameCodec>>;

/// What a viewer is shown before live output: nothing for the window that started the
/// session, otherwise what the role kept.
pub(crate) enum Replaying {
    Terminal(Replay),
    Bridge {
        file: BridgeFile,
        after: Option<u64>,
        first: u64,
        /// The first line the queue holds.
        until: u64,
    },
}

/// A registered viewer, for its connection.
pub(crate) struct Watching {
    pub(crate) role: ChatHostRole,
    pub(crate) viewer_id: u64,
    pub(crate) items: mpsc::UnboundedReceiver<Item>,
    /// For the replies to the client's image pastes.
    pub(crate) outbox: Outbox,
    pub(crate) input: mpsc::Sender<SessionInput>,
    /// When the client last typed, for copies from Linux.
    pub(crate) typed: LastInput,
    /// Ends the program, for `close`.
    pub(crate) stop: CancellationToken,
    pub(crate) is_tty: bool,
    pub(crate) accepts_images: bool,
    pub(crate) replay: Option<Replaying>,
}

pub(crate) async fn run(host: Arc<Host>, watching: Watching, mut sink: Sink, frames: Frames) {
    let Watching {
        role,
        viewer_id,
        items,
        outbox,
        input,
        typed,
        stop,
        is_tty,
        accepts_images,
        replay,
    } = watching;
    let queued = outbox.queued();
    let sized = (role == ChatHostRole::Terminal).then(|| Arc::clone(&host));
    let reading = Reading {
        input,
        typed,
        replies: outbox,
        is_tty,
        accepts_images,
        sized,
    };
    let mut reader = tokio::spawn(read_client(frames, reading));
    let writing = write(&mut sink, replay, items, queued);
    tokio::pin!(writing);
    tokio::select! {
        () = &mut writing => {}
        leaving = &mut reader => {
            if let Ok(Leaving::Closed) = leaving {
                if role == ChatHostRole::Terminal {
                    host.close_claude();
                }
                stop.cancel();
            }
        }
    }
    reader.abort();
    host.viewer_left(role, viewer_id);
}
