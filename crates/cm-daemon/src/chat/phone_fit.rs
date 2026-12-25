//! A snapshot cut to what a phone takes in one answer (`remote.md`, 遠端方法: 快照塞不進 256 KiB
//! 時少給項目，其餘用 `earlier`): the oldest items go first, a card still waiting never does,
//! and `earlier` then leads to what went, in memory (`o…`) or in the record (`hb.…`).

use cm_proto::chat::limits::encoded_len;
use cm_proto::chat::{CardState, ChatItem, ChatSnapshot, ItemBody};

use super::history::RECORD_EPOCH;
use super::paging::BEFORE;

fn is_waiting_card(item: &ChatItem) -> bool {
    matches!(&item.body, ItemBody::Card(card) if card.state == CardState::Pending)
}

/// Cuts `snapshot` to `budget` bytes of JSON, as far as dropping items can.
pub(crate) fn fit_snapshot(snapshot: &mut ChatSnapshot, budget: usize) {
    let Ok(mut bytes) = encoded_len(snapshot) else {
        return;
    };
    if bytes <= budget {
        return;
    }
    let is_record = snapshot.epoch == RECORD_EPOCH;
    // Each item with the comma before it, counted once.
    let sizes: Vec<usize> = snapshot
        .items
        .iter()
        .map(|item| encoded_len(item).map_or(usize::MAX, |len| len + 1))
        .collect();
    let others = snapshot
        .items
        .iter()
        .filter(|item| !is_waiting_card(item))
        .count();
    // Leave one in a record, so that it still has an item to page back from.
    let mut droppable = if is_record {
        others.saturating_sub(1)
    } else {
        others
    };
    let mut dropped = vec![false; sizes.len()];
    let mut dropped_order = None;
    for (at, item) in snapshot.items.iter().enumerate() {
        if bytes <= budget || droppable == 0 {
            break;
        }
        if is_waiting_card(item) {
            continue;
        }
        dropped[at] = true;
        bytes = bytes.saturating_sub(sizes[at]);
        droppable -= 1;
        dropped_order = Some(item.order);
    }
    let mut at = 0;
    snapshot.items.retain(|_| {
        let is_kept = !dropped[at];
        at += 1;
        is_kept
    });
    let Some(dropped_order) = dropped_order else {
        return;
    };
    snapshot.earlier = if is_record {
        snapshot
            .items
            .iter()
            .find(|item| !is_waiting_card(item))
            .map(|oldest| format!("{BEFORE}{}", oldest.id))
            .or(snapshot.earlier.take())
    } else {
        Some(format!("o{}", dropped_order.saturating_add(1)))
    };
}

#[cfg(test)]
mod tests {
    use cm_proto::chat::{
        Card, CardAsk, ChatControls, ChatRef, ChatStatus, ConversationState, Timestamp,
    };

    use super::*;

    fn said(order: u64, words: usize) -> ChatItem {
        ChatItem {
            id: format!("a-{order}"),
            order,
            at: Timestamp::UNIX_EPOCH,
            fallback: None,
            body: ItemBody::Assistant {
                text: "x".repeat(words),
                text_total: None,
                is_streaming: false,
            },
        }
    }

    fn waiting(order: u64) -> ChatItem {
        ChatItem {
            id: format!("c-{order}"),
            order,
            at: Timestamp::UNIX_EPOCH,
            fallback: None,
            body: ItemBody::Card(Box::new(Card {
                ask: CardAsk::Question {
                    questions: Vec::new(),
                    is_in_passing: false,
                },
                state: CardState::Pending,
                words: Vec::new(),
            })),
        }
    }

    fn snapshot(epoch: &str, items: Vec<ChatItem>) -> ChatSnapshot {
        ChatSnapshot {
            chat: ChatRef {
                instance: "0194e3a0-0000-7000-8000-000000000001".parse().unwrap(),
                session: "33333333-2222-4333-8444-555555555555".into(),
            },
            provider: cm_proto::chat::Provider::Claude,
            epoch: epoch.into(),
            next: 9,
            title: "t".into(),
            cwd: "/p".into(),
            status: ChatStatus {
                state: ConversationState::Idle,
                need: None,
                is_live: true,
                turn_started_at: None,
                turn_tokens: 0,
                cannot_send: None,
                cannot_resume: None,
                is_unseen: false,
                engine_block: None,
                cannot_start: None,
                codex_block: None,
            },
            controls: ChatControls::default(),
            queue: Vec::new(),
            items,
            earlier: Some("hn".into()),
            kept: None,
        }
    }

    #[test]
    fn a_snapshot_that_fits_stays_as_it_is() {
        let mut small = snapshot("e1", vec![said(1, 10), said(2, 10)]);
        let before = small.clone();
        fit_snapshot(&mut small, 256 * 1024);
        assert_eq!(small, before);
    }

    #[test]
    fn the_oldest_go_first_and_memory_leads_back_to_them() {
        let items = vec![
            waiting(1),
            said(2, 60_000),
            said(3, 60_000),
            said(4, 60_000),
        ];
        let mut big = snapshot("e1", items);
        fit_snapshot(&mut big, 100 * 1024);
        assert!(encoded_len(&big).unwrap() <= 100 * 1024);
        let ids: Vec<&str> = big.items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, ["c-1", "a-4"], "the waiting card stays");
        assert_eq!(big.earlier.as_deref(), Some("o4"), "before the oldest kept");
    }

    #[test]
    fn a_record_leads_back_from_its_oldest_item_kept() {
        let items = vec![said(1, 60_000), said(2, 60_000), said(3, 60_000)];
        let mut big = snapshot(RECORD_EPOCH, items);
        fit_snapshot(&mut big, 100 * 1024);
        let ids: Vec<&str> = big.items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, ["a-3"]);
        assert_eq!(big.earlier.as_deref(), Some("hb.a-3"));
    }
}
