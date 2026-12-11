//! Making a summary fit [`MAX_LIVE_PLAINTEXT`]: every text cleaned and cut to its limit, 允許
//! taken off where the command is not shown whole, then, while it is still too long, parts left
//! out in a fixed order, measuring again after each.

use super::summary::{LiveItem, LiveNeed, LiveSummary};
use super::{
    LIVE_ACT_ALLOW, LIVE_ACT_DENY, MAX_LIVE_ACCOUNT_LEN, MAX_LIVE_ITEMS, MAX_LIVE_MEMBER_LEN,
    MAX_LIVE_NAME_LEN, MAX_LIVE_PLAINTEXT, MAX_LIVE_QUESTION_LEN, MAX_LIVE_ROUTE_LEN,
    MAX_LIVE_STEP_TEXT_LEN, MAX_LIVE_TITLE_LEN, MAX_LIVE_TOOL_LEN,
};
use crate::text::{cut_text, fit_text};

/// The computer's name when nothing else is left to leave out.
const SHORTEST_NAME_LEN: usize = 16;

type Step = fn(&mut LiveSummary) -> bool;

/// What is left out, in order, while the summary does not fit. The first seven are the format's
/// (push-format.md, 即時動態); the rest only matter for text that JSON has to escape, such as
/// titles full of quotes.
const STEPS: [Step; 13] = [
    |summary| {
        others(summary, |item| {
            item.x.as_mut().and_then(|x| x.t.take()).is_some()
        })
    },
    |summary| {
        others(summary, |item| {
            item.x.as_mut().and_then(|x| x.m.take()).is_some()
        })
    },
    |summary| others(summary, |item| item.w.take().is_some()),
    drop_last_item,
    |summary| summary.f.take().is_some(),
    |summary| summary.y.as_mut().is_some_and(drop_need_words),
    |summary| first(summary, |item| item.h.take().is_some()),
    |summary| {
        first(summary, |item| {
            item.x.as_mut().and_then(|x| x.t.take()).is_some()
        })
    },
    |summary| first(summary, |item| item.w.take().is_some()),
    |summary| {
        first(summary, |item| {
            item.x.as_mut().and_then(|x| x.m.take()).is_some()
        })
    },
    |summary| summary.y.as_mut().and_then(|need| need.w.take()).is_some(),
    |summary| first(summary, |item| item.r.take().is_some()),
    shorten_name,
];

impl LiveSummary {
    /// Makes it fit to be sealed. Leaves out only what it must.
    pub fn fit(&mut self) {
        self.clamp();
        for step in STEPS {
            while !self.fits() {
                if !step(self) {
                    break;
                }
            }
        }
        if !self.fits() {
            // Unreachable with the limits above; a summary that says nothing still says the phase.
            self.i.clear();
            self.y = None;
            self.f = None;
        }
    }

    /// The length of its JSON, before padding.
    pub fn encoded_len(&self) -> usize {
        serde_json::to_vec(self).map_or(usize::MAX, |json| json.len())
    }

    fn fits(&self) -> bool {
        self.encoded_len() <= MAX_LIVE_PLAINTEXT
    }

    fn clamp(&mut self) {
        self.n = fit_text(&self.n, MAX_LIVE_NAME_LEN);
        self.f = shown(self.f.take(), MAX_LIVE_TITLE_LEN);
        if self.i.len() > MAX_LIVE_ITEMS {
            let left_out = self.i.len() - MAX_LIVE_ITEMS;
            self.i.truncate(MAX_LIVE_ITEMS);
            self.o = self
                .o
                .saturating_add(u16::try_from(left_out).unwrap_or(u16::MAX));
        }
        for item in &mut self.i {
            item.h = shown(item.h.take(), MAX_LIVE_TITLE_LEN);
            item.w = shown(item.w.take(), MAX_LIVE_ACCOUNT_LEN);
            if let Some(step) = &mut item.x {
                step.t = shown(step.t.take(), MAX_LIVE_STEP_TEXT_LEN);
                step.m = shown(step.m.take(), MAX_LIVE_MEMBER_LEN);
            }
            item.r = item.r.take().filter(|route| is_route(route));
        }
        if let Some(need) = &mut self.y {
            need.w = shown(need.w.take(), MAX_LIVE_MEMBER_LEN);
            need.tl = shown(need.tl.take(), MAX_LIVE_TOOL_LEN);
            if let Some(question) = need.q.take() {
                let (cut, is_cut) = cut_text(&question, MAX_LIVE_QUESTION_LEN);
                need.qc |= is_cut;
                need.q = Some(cut).filter(|cut| !cut.is_empty());
            }
            settle_acts(need);
        }
    }
}

/// 允許 only beside the whole command; what an answer names only with an answer.
fn settle_acts(need: &mut LiveNeed) {
    if need.q.is_none() || need.qc {
        need.act &= LIVE_ACT_DENY;
    }
    need.act &= LIVE_ACT_ALLOW | LIVE_ACT_DENY;
    if need.act & LIVE_ACT_ALLOW == 0
        && let Some(answer) = &mut need.ans
    {
        answer.s = None;
    }
    if need.act == 0 {
        need.ans = None;
    }
}

fn drop_need_words(need: &mut LiveNeed) -> bool {
    let had = need.q.is_some() || need.tl.is_some();
    need.q = None;
    need.qc = false;
    need.tl = None;
    settle_acts(need);
    had
}

fn shown(text: Option<String>, limit: usize) -> Option<String> {
    text.map(|text| fit_text(&text, limit))
        .filter(|text| !text.is_empty())
}

fn is_route(route: &str) -> bool {
    route.len() <= MAX_LIVE_ROUTE_LEN
        && route
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.'))
}

/// Applies `change` to every item but the first; whether any changed.
fn others(summary: &mut LiveSummary, change: impl Fn(&mut LiveItem) -> bool) -> bool {
    let mut is_changed = false;
    for item in summary.i.iter_mut().skip(1) {
        is_changed |= change(item);
    }
    is_changed
}

fn first(summary: &mut LiveSummary, change: impl Fn(&mut LiveItem) -> bool) -> bool {
    summary.i.first_mut().is_some_and(change)
}

/// Leaves out the last item that is not the one needing the person, counted in `o`; one item
/// always stays.
fn drop_last_item(summary: &mut LiveSummary) -> bool {
    if summary.i.len() <= 1 {
        return false;
    }
    let needed = summary.y.as_ref().map(|need| usize::from(need.i));
    let Some(at) = (0..summary.i.len()).rev().find(|at| Some(*at) != needed) else {
        return false;
    };
    summary.i.remove(at);
    summary.o = summary.o.saturating_add(1);
    if let Some(need) = &mut summary.y
        && usize::from(need.i) > at
    {
        need.i -= 1;
    }
    true
}

fn shorten_name(summary: &mut LiveSummary) -> bool {
    if summary.n.len() <= SHORTEST_NAME_LEN {
        return false;
    }
    summary.n = fit_text(&summary.n, SHORTEST_NAME_LEN);
    true
}
