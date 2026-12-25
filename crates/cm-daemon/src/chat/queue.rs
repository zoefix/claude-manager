//! Each viewer's queue (stage2.md, 檢視者與卡片): events wait about 100 ms and go out in
//! batches of at most a desktop's 256 KiB (a phone's 32 KiB), in `seq` order without a gap. The
//! engine already joins a run of streamed text before it numbers it; a numbered event is never
//! joined here, since that would leave a gap in the numbers. A viewer whose pushes, not yet
//! written, pass 4 MiB is told only `lagged {next}` and watches again with `after`.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use cm_proto::chat::limits::{MAX_EVENT_BYTES, encoded_len};
use cm_proto::chat::{ChatAppRequest, ChatDesktop, ChatEvent, ChatEventBatch, ChatOpened, ChatRef};
use tokio::sync::mpsc;

/// How long events wait for the rest of their batch.
pub(crate) const BATCH_EVERY: Duration = Duration::from_millis(100);
/// Pushes not yet written past which the viewer is let go.
pub(crate) const MAX_BEHIND_BYTES: usize = 4 * 1024 * 1024;

/// What a viewer is pushed after it opened a conversation.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ChatPush {
    /// Again after `Followed`, or the rest of a page that had `hasLater`.
    Opened(ChatOpened),
    Events(ChatEventBatch),
    /// What only the desktop shows, whole.
    Desktop(Box<ChatDesktop>),
    AppRequest(ChatAppRequest),
    /// `/clear`: the conversation went on as `chat`; its snapshot follows.
    Followed {
        chat: ChatRef,
    },
    /// The viewer fell behind and is let go: open again after `next - 1`.
    Lagged {
        next: u64,
    },
}

/// The events of one log a viewer has not been given, in order from `next`.
#[derive(Debug)]
pub(crate) struct Batcher {
    chat: ChatRef,
    epoch: String,
    next: u64,
    limit: usize,
    pending: VecDeque<(ChatEvent, usize)>,
}

/// An event came after one that never did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Gap {
    pub(crate) next: u64,
}

impl Batcher {
    pub(crate) fn new(chat: ChatRef, epoch: String, next: u64, limit: usize) -> Self {
        Self {
            chat,
            epoch,
            next,
            limit,
            pending: VecDeque::new(),
        }
    }

    pub(crate) fn epoch(&self) -> &str {
        &self.epoch
    }

    /// The same log goes on under `chat`.
    pub(crate) fn rename(&mut self, chat: ChatRef) {
        self.chat = chat;
    }

    /// The `seq` of the first event the viewer does not have.
    pub(crate) fn next(&self) -> u64 {
        self.pending
            .front()
            .map_or(self.next, |(event, _)| event.seq)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Keeps the events the viewer lacks; ones it has are dropped, a gap refused.
    pub(crate) fn push(&mut self, events: &[ChatEvent]) -> Result<(), Gap> {
        for event in events {
            if event.seq < self.next {
                continue;
            }
            if event.seq > self.next {
                return Err(Gap { next: self.next() });
            }
            let bytes = encoded_len(event).unwrap_or(MAX_EVENT_BYTES);
            self.pending.push_back((event.clone(), bytes));
            self.next += 1;
        }
        Ok(())
    }

    fn empty(&self, next: u64) -> ChatEventBatch {
        ChatEventBatch {
            chat: self.chat.clone(),
            epoch: self.epoch.clone(),
            events: Vec::new(),
            next,
        }
    }

    /// Everything kept, as batches within the limit. An event too large for any batch goes as
    /// an empty batch whose `next` is past it: the viewer fetches it with `after`.
    pub(crate) fn take(&mut self) -> Vec<ChatEventBatch> {
        let room = self
            .limit
            .saturating_sub(encoded_len(&self.empty(u64::MAX)).unwrap_or(0) + 1);
        let mut batches = Vec::new();
        let mut current = self.empty(0);
        let mut bytes = 0;
        while let Some((event, size)) = self.pending.pop_front() {
            if size > room {
                if !current.events.is_empty() {
                    batches.push(std::mem::replace(&mut current, self.empty(0)));
                    bytes = 0;
                }
                batches.push(self.empty(event.seq + 1));
                continue;
            }
            if bytes + size + 1 > room && !current.events.is_empty() {
                batches.push(std::mem::replace(&mut current, self.empty(0)));
                bytes = 0;
            }
            bytes += size + 1;
            current.next = event.seq + 1;
            current.events.push(event);
        }
        if !current.events.is_empty() {
            batches.push(current);
        }
        batches
    }
}

/// The sending end of a viewer's pushes, which counts what was not yet taken.
#[derive(Clone)]
pub(crate) struct Outbox {
    sender: mpsc::UnboundedSender<(ChatPush, usize)>,
    behind: Arc<AtomicUsize>,
}

/// The receiving end: whoever writes the pushes out takes them here.
pub(crate) struct Pushes {
    receiver: mpsc::UnboundedReceiver<(ChatPush, usize)>,
    behind: Arc<AtomicUsize>,
}

pub(crate) fn outbox() -> (Outbox, Pushes) {
    let (sender, receiver) = mpsc::unbounded_channel();
    let behind = Arc::new(AtomicUsize::new(0));
    (
        Outbox {
            sender,
            behind: Arc::clone(&behind),
        },
        Pushes { receiver, behind },
    )
}

impl Outbox {
    /// Queues `push`; false once the viewer is gone.
    pub(crate) fn send(&self, push: ChatPush) -> bool {
        let bytes = push_bytes(&push);
        self.behind.fetch_add(bytes, Ordering::AcqRel);
        self.sender.send((push, bytes)).is_ok()
    }

    /// Whether the viewer is so far behind that it is to be let go.
    pub(crate) fn is_behind(&self) -> bool {
        self.behind.load(Ordering::Acquire) > MAX_BEHIND_BYTES
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.sender.is_closed()
    }

    pub(crate) async fn closed(&self) {
        self.sender.closed().await;
    }
}

impl Pushes {
    /// The next push; `None` once the conversation's feed ended.
    pub(crate) async fn next(&mut self) -> Option<ChatPush> {
        let (push, bytes) = self.receiver.recv().await?;
        self.behind.fetch_sub(bytes, Ordering::AcqRel);
        Some(push)
    }
}

fn push_bytes(push: &ChatPush) -> usize {
    match push {
        ChatPush::Events(batch) => encoded_len(batch),
        ChatPush::Opened(opened) => encoded_len(opened),
        ChatPush::Desktop(desktop) => encoded_len(desktop),
        ChatPush::AppRequest(request) => encoded_len(request),
        ChatPush::Followed { chat } => encoded_len(chat),
        ChatPush::Lagged { .. } => Ok(16),
    }
    .unwrap_or(MAX_EVENT_BYTES)
}

#[cfg(test)]
mod tests {
    use cm_proto::chat::{ChatEventBody, Timestamp};

    use super::*;

    fn chat() -> ChatRef {
        ChatRef {
            instance: "0194e3a0-0000-7000-8000-000000000001".parse().unwrap(),
            session: "33333333-2222-4333-8444-555555555555".into(),
        }
    }

    fn appended(seq: u64, text: &str) -> ChatEvent {
        ChatEvent {
            seq,
            at: Timestamp::UNIX_EPOCH,
            body: ChatEventBody::TextAppended {
                id: "a-1".into(),
                text: text.into(),
            },
        }
    }

    #[test]
    fn hands_on_events_in_order_and_never_twice() {
        let mut batcher = Batcher::new(chat(), "e".into(), 3, 256 * 1024);
        let events: Vec<_> = (1..=5).map(|seq| appended(seq, "x")).collect();
        batcher.push(&events).unwrap();
        batcher.push(&events[3..]).unwrap();
        let batches = batcher.take();
        assert_eq!(batches.len(), 1);
        let seqs: Vec<u64> = batches[0].events.iter().map(|event| event.seq).collect();
        assert_eq!(seqs, [3, 4, 5], "each a seq of its own, none joined");
        assert_eq!(batches[0].next, 6);
        assert_eq!(batcher.push(&[appended(8, "x")]), Err(Gap { next: 6 }));
    }

    #[test]
    fn splits_what_one_batch_cannot_hold() {
        let limit = 4 * 1024;
        let mut batcher = Batcher::new(chat(), "e".into(), 1, limit);
        let events: Vec<_> = (1..=10)
            .map(|seq| appended(seq, &"y".repeat(1000)))
            .collect();
        batcher.push(&events).unwrap();
        batcher.push(&[appended(11, &"z".repeat(8000))]).unwrap();
        let batches = batcher.take();
        let mut seen = Vec::new();
        for batch in &batches {
            assert!(encoded_len(batch).unwrap() <= limit);
            seen.extend(batch.events.iter().map(|event| event.seq));
        }
        assert_eq!(seen, (1..=10).collect::<Vec<_>>());
        let last = batches.last().unwrap();
        assert!(
            last.events.is_empty() && last.next == 12,
            "too large: next only"
        );
    }

    #[test]
    fn counts_what_was_not_taken() {
        let (outbox, mut pushes) = outbox();
        let big = ChatPush::Opened(ChatOpened::Events {
            events: vec![appended(1, &"q".repeat(MAX_BEHIND_BYTES))],
            next: 2,
            has_later: false,
        });
        assert!(!outbox.is_behind());
        assert!(outbox.send(big));
        assert!(outbox.is_behind());
        tokio_test_block_on(async { pushes.next().await.unwrap() });
        assert!(!outbox.is_behind());
    }

    fn tokio_test_block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(future)
    }
}
