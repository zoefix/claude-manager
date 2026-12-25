//! One phone's summary: what works here as the inputs say, worded
//! for its language, with the detail only a phone that shows detail gets, and a need that says
//! and offers only what its notification to that phone did.

use std::collections::HashMap;

use cm_chat_proto::Provider;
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
    /// Its app can do `codex`: it hears of every account.
    pub(crate) knows_codex: bool,
    pub(crate) capabilities: PhoneCapabilities,
    /// The notifications it was sent of what needs the person, by collapse tag.
    pub(crate) cards: HashMap<String, PushMessage>,
}

impl PhoneView {
    /// Whose the phone is told something of `provider`'s is.
    fn told(&self, provider: Provider) -> Provider {
        if self.knows_codex {
            provider
        } else {
            Provider::default()
        }
    }
}

/// The summary for `view`'s phone, fitted; its time is set as it is sealed.
pub(crate) fn summarize(inputs: &LiveInputs, view: &PhoneView) -> LiveSummary {
    let inputs = match &inputs.told_to_all {
        Some(told_to_all) if !view.knows_codex => told_to_all,
        _ => inputs,
    };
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
            pv: view.told(item.provider),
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
        pv: view.told(item.provider),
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

/// The notification's 允許 and 拒絕: 允許 only beside the whole command, where nothing else is
/// asked with it, on a phone that shows it, and where the conversation's mode lets this phone
/// allow.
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
        && card.is_plain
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

#[cfg(test)]
mod tests {
    use cm_remote::live::{LiveItemKind, LivePhase, LiveStepKind};

    use super::*;
    use crate::remote::live::stretch::Titled;

    fn goal(is_you: bool) -> LiveInput {
        LiveInput {
            kind: LiveItemKind::Goal,
            provider: Provider::default(),
            is_you,
            since: 1_765_399_000,
            title: Titled::Plain("整理推播設定".to_owned()),
            account: None,
            counts: Some([0, 2, 1, 0, 3]),
            step: Some(LiveStep {
                k: LiveStepKind::Command,
                t: Some("cargo test".to_owned()),
                m: Some("後端".to_owned()),
            }),
            route: Some("g/p1/g1".to_owned()),
            need: is_you.then(|| NeedInput {
                kind: LiveNeedKind::Crew,
                crew: Some(1),
                tag: Some("tag".to_owned()),
                chat: None,
                card: None,
            }),
        }
    }

    fn view(is_detailed: bool) -> PhoneView {
        PhoneView {
            language: Language::Traditional,
            is_detailed,
            knows_codex: false,
            capabilities: PhoneCapabilities::default(),
            cards: HashMap::new(),
        }
    }

    fn inputs() -> LiveInputs {
        LiveInputs {
            phase: LivePhase::Run,
            name: "MacBook Pro".to_owned(),
            items: vec![goal(true), goal(false), goal(false), goal(false)],
            others: 2,
            done: 4,
            finished: Some(Titled::ByLanguage(vec![
                (Language::English, "Fix login".to_owned()),
                (Language::Traditional, "修好登入".to_owned()),
            ])),
            told_to_all: None,
        }
    }

    #[test]
    fn a_phone_that_does_not_hear_of_every_account_is_told_what_is_left() {
        let mut inputs = inputs();
        inputs.told_to_all = Some(Box::new(LiveInputs {
            phase: LivePhase::Done,
            name: inputs.name.clone(),
            ..LiveInputs::default()
        }));
        let older = summarize(&inputs, &view(true));
        assert_eq!((older.p, older.i.len()), (LivePhase::Done, 0));
        assert_eq!((older.o, older.d, older.f), (0, 0, None));
        let knows_codex = PhoneView {
            knows_codex: true,
            ..view(true)
        };
        let newer = summarize(&inputs, &knows_codex);
        assert_eq!((newer.p, newer.i.len()), (LivePhase::Run, 3));
    }

    #[test]
    fn a_phone_that_shows_detail_reads_the_words_in_its_language() {
        let summary = summarize(&inputs(), &view(true));
        assert_eq!(summary.i.len(), 3, "three at most");
        assert_eq!((summary.o, summary.d), (2, 4));
        assert_eq!(summary.f.as_deref(), Some("修好登入"));
        let first = &summary.i[0];
        assert_eq!(first.h.as_deref(), Some("整理推播設定"));
        assert_eq!(first.g, Some([0, 2, 1, 0, 3]));
        let step = first.x.as_ref().unwrap();
        assert_eq!(
            (step.t.as_deref(), step.m.as_deref()),
            (Some("cargo test"), Some("後端"))
        );
        let need = summary.y.unwrap();
        assert_eq!((need.i, need.k, need.c), (0, LiveNeedKind::Crew, Some(1)));
        assert_eq!(
            (need.w, need.q, need.act),
            (None, None, 0),
            "no notification went"
        );
    }

    #[test]
    fn what_is_codexs_is_said_to_be_to_a_phone_that_knows_codex() {
        let mut inputs = inputs();
        inputs.items[0].provider = Provider::Codex;
        for (knows_codex, provider) in [(true, Provider::Codex), (false, Provider::Claude)] {
            for is_detailed in [true, false] {
                let view = PhoneView {
                    knows_codex,
                    ..view(is_detailed)
                };
                let summary = summarize(&inputs, &view);
                assert_eq!(summary.y.unwrap().pv, provider);
                let items: Vec<_> = summary.i.iter().map(|item| item.pv).collect();
                assert_eq!(items, [provider, Provider::Claude, Provider::Claude]);
            }
        }
    }

    #[test]
    fn a_phone_without_detail_reads_no_words() {
        let summary = summarize(&inputs(), &view(false));
        assert_eq!(summary.f, None);
        for item in &summary.i {
            assert_eq!(item.h, None);
            let step = item.x.as_ref().unwrap();
            assert_eq!(
                (step.k, step.t.as_ref(), step.m.as_ref()),
                (LiveStepKind::Command, None, None)
            );
            assert_eq!(item.g, Some([0, 2, 1, 0, 3]));
        }
    }

    #[test]
    fn only_the_first_item_and_what_needs_the_person_say_where_they_lead() {
        let mut inputs = inputs();
        inputs.items = vec![goal(false), goal(false), goal(true)];
        let summary = summarize(&inputs, &view(true));
        let routes: Vec<bool> = summary.i.iter().map(|item| item.r.is_some()).collect();
        assert_eq!(routes, [true, false, true]);
        assert_eq!(summary.y.unwrap().i, 2);
    }
}
