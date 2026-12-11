//! One phone's summary (docs/live-activity.md §4.3): what works here as the inputs say, worded
//! for its language, with the detail only a phone that shows detail gets, and a need that says
//! and offers only what its notification to that phone did.

use std::collections::HashMap;

use cm_remote::api::{PhoneCapabilities, PhoneCapability, SeenDigest};
use cm_remote::live::{
    LIVE_ACT_ALLOW, LIVE_ACT_DENY, LIVE_VERSION, LiveAnswer, LiveItem, LiveItemState, LiveNeed,
    LiveNeedKind, LiveStep, LiveSummary, MAX_LIVE_ITEMS, MAX_LIVE_QUESTION_LEN,
};
use cm_remote::{PushMessage, PushMessageDetail, PushMessageKind};

use super::inputs::{LiveInput, LiveInputs, NeedInput};
use crate::remote::list::words::Language;
use crate::remote::push::allow;

/// What one phone is told, and how.
pub(crate) struct PhoneView {
    pub(crate) language: Language,
    pub(crate) is_detailed: bool,
    pub(crate) capabilities: PhoneCapabilities,
    /// The notifications it was sent of what needs the person, by collapse tag.
    pub(crate) cards: HashMap<String, PushMessage>,
}

/// The summary for `view`'s phone, fitted; its time is set as it is sealed.
pub(crate) fn summarize(inputs: &LiveInputs, view: &PhoneView) -> LiveSummary {
    let detailed = view.is_detailed;
    let mut summary = LiveSummary {
        v: LIVE_VERSION,
        t: 0,
        n: inputs.name.clone(),
        p: inputs.phase,
        i: Vec::new(),
        o: inputs.others,
        d: inputs.done,
        f: inputs
            .finished
            .as_ref()
            .filter(|_| detailed)
            .and_then(|title| title.get(view.language))
            .map(str::to_owned),
        y: None,
    };
    for (index, item) in inputs.items.iter().take(MAX_LIVE_ITEMS).enumerate() {
        summary.i.push(LiveItem {
            k: item.kind,
            s: if item.is_you {
                LiveItemState::You
            } else {
                LiveItemState::Work
            },
            h: item
                .title
                .get(view.language)
                .filter(|_| detailed)
                .map(str::to_owned),
            w: item.account.clone().filter(|_| detailed),
            a: item.since,
            g: item.counts,
            x: item.step.as_ref().map(|step| LiveStep {
                k: step.k,
                t: step.t.clone().filter(|_| detailed),
                m: step.m.clone().filter(|_| detailed),
            }),
            r: item.route.clone().filter(|_| index == 0 || item.is_you),
        });
    }
    summary.y = inputs
        .items
        .iter()
        .take(MAX_LIVE_ITEMS)
        .enumerate()
        .find(|(_, item)| item.is_you)
        .and_then(|(index, item)| need(index, item, view));
    summary.fit();
    summary
}

fn need(index: usize, item: &LiveInput, view: &PhoneView) -> Option<LiveNeed> {
    let need = item.need.as_ref()?;
    let mut said = LiveNeed {
        i: u8::try_from(index).ok()?,
        k: need.kind,
        c: need.crew,
        ..LiveNeed::default()
    };
    let Some(message) = notified(need, view) else {
        return Some(said);
    };
    let detailed = view.is_detailed;
    let words = match &message.detail {
        Some(PushMessageDetail::Command { command, .. }) => Some(command),
        Some(PushMessageDetail::Question { first, .. }) => Some(first),
        Some(PushMessageDetail::Line { text }) if need.kind == LiveNeedKind::Crew => Some(text),
        _ => None,
    };
    if let Some(words) = words.filter(|words| detailed && !words.text.is_empty()) {
        said.q = Some(words.text.clone());
        said.qc = words.is_cut || words.text.len() > MAX_LIVE_QUESTION_LEN;
    }
    if let Some(PushMessageDetail::Question { count, .. }) = &message.detail {
        said.qn = Some(*count);
    }
    if let Some(PushMessageDetail::Command { tool, .. }) = &message.detail {
        said.tl = Some(tool.text.clone()).filter(|tool| detailed && !tool.is_empty());
    }
    said.w = message
        .crew
        .as_ref()
        .and_then(|crew| crew.member.as_ref())
        .map(|member| member.text.clone())
        .filter(|member| detailed && !member.is_empty());
    if need.kind == LiveNeedKind::Approval {
        offer(&mut said, need, message, view);
    }
    Some(said)
}

/// The notification `view`'s phone was sent about `need`, while it still is about it.
fn notified<'a>(need: &NeedInput, view: &'a PhoneView) -> Option<&'a PushMessage> {
    let message = view.cards.get(need.tag.as_ref()?)?;
    let is_about_it = match need.kind {
        LiveNeedKind::Approval | LiveNeedKind::Question | LiveNeedKind::Plan => need
            .card
            .as_ref()
            .is_some_and(|card| message.card.as_deref() == Some(card.id.as_str())),
        LiveNeedKind::Terminal => message.kind == PushMessageKind::NeedsYou,
        LiveNeedKind::Crew => message.kind.is_crew(),
    };
    is_about_it.then_some(message)
}

/// The notification's 允許 and 拒絕: 允許 only beside the whole command, on a phone that shows
/// it, and where the conversation's mode lets this phone allow.
fn offer(said: &mut LiveNeed, need: &NeedInput, message: &PushMessage, view: &PhoneView) {
    let (Some(card), Some((account, conversation)), Some(tag)) =
        (&need.card, &need.chat, &need.tag)
    else {
        return;
    };
    if !view.capabilities.contains(PhoneCapability::Answer) {
        return;
    }
    let offered = message.actions_to_offer(view.is_detailed);
    let may_allow = offered.allow
        && !said.qc
        && said.q.is_some()
        && allow::allows_in_mode(&card.id, card.mode, &view.capabilities);
    let bit = |on: bool, bit: u8| if on { bit } else { 0 };
    said.act = bit(may_allow, LIVE_ACT_ALLOW) | bit(offered.deny, LIVE_ACT_DENY);
    if said.act == 0 {
        return;
    }
    said.ans = Some(LiveAnswer {
        a: account.clone(),
        c: conversation.clone(),
        k: card.id.clone(),
        ct: tag.clone(),
        s: may_allow.then(|| SeenDigest::of(message).to_hex()),
    });
}
