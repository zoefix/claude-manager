//! What works on this computer now, read from what the
//! subsystem's task already holds: the open conversations' list entries, 協作 as it stands and
//! whether the person at the computer looks at a conversation. Only the few items a summary
//! lists are read further: their conversations' state once, and their goals' working tasks.

use std::collections::HashMap;
use std::sync::Arc;

use cm_chat_proto::{
    ChatListEntry, ChatNeed, ChatRef, ConversationState, PermissionModeId, Provider,
};
use cm_proto::{CrewActivityKind, CrewGoal, CrewGoalState, CrewTask};
use cm_remote::live::{LiveItemKind, LiveNeedKind, LivePhase, LiveStep, LiveStepKind};
use tokio::time::Instant;

use super::pace::Said;
use super::stretch::{ItemKey, Ranked, Stretch, Titled};
use crate::remote::api::whose::is_told_to_all;
use crate::remote::api::{ChatState, Machine, gate};
use crate::remote::crew::view::{View, need_of};
use crate::remote::list::names::ChatTitles;
use crate::remote::list::words::Language;
use crate::remote::push::crew::Subject;
use crate::remote::push::crew_said::{goal_need, task_need};
use crate::remote::push::{Desk, allow, policy};

/// How much of a title or a step is kept before the summary cuts it to its own limit.
const TEXT_BYTES: usize = 256;

/// What the summaries are built from: the same for every phone but the words in its language.
#[derive(Clone, Default)]
pub(crate) struct LiveInputs {
    pub(crate) phase: LivePhase,
    pub(crate) name: String,
    pub(crate) items: Vec<LiveInput>,
    /// Items at work left out of `items`.
    pub(crate) others: u16,
    pub(crate) done: u16,
    pub(crate) finished: Option<Titled>,
    /// What a phone is told that does not hear of every account, where that is less.
    pub(crate) told_to_all: Option<Box<LiveInputs>>,
}

impl LiveInputs {
    /// `phase` with nothing at work.
    pub(crate) fn quiet(phase: LivePhase, name: &str, stretch: &Stretch) -> Self {
        Self {
            phase,
            name: name.to_owned(),
            done: stretch.done(),
            finished: stretch.finished().cloned(),
            ..Self::default()
        }
    }

    /// What the server is told of the phones that are told this.
    pub(crate) fn said(&self) -> Said {
        Said {
            active: self.phase == LivePhase::Run,
            urgent: self.items.iter().any(|item| item.is_you),
        }
    }
}

#[derive(Clone)]
pub(crate) struct LiveInput {
    pub(crate) kind: LiveItemKind,
    /// Whose conversation it is; 協作 is said to be nobody's.
    pub(crate) provider: Provider,
    pub(crate) is_you: bool,
    /// When it began working, in Unix seconds.
    pub(crate) since: u64,
    pub(crate) title: Titled,
    pub(crate) account: Option<String>,
    pub(crate) counts: Option<[u32; 5]>,
    pub(crate) step: Option<LiveStep>,
    pub(crate) route: Option<String>,
    /// With `is_you`.
    pub(crate) need: Option<NeedInput>,
}

#[derive(Clone)]
pub(crate) struct NeedInput {
    pub(crate) kind: LiveNeedKind,
    pub(crate) crew: Option<u8>,
    /// The collapse tag of the notifications about it.
    pub(crate) tag: Option<String>,
    /// A conversation's account and its own UUID, lower case with hyphens.
    pub(crate) chat: Option<(String, String)>,
    /// A conversation's card as it waits now: what an answer names.
    pub(crate) card: Option<CardInput>,
}

#[derive(Clone)]
pub(crate) struct CardInput {
    pub(crate) id: String,
    pub(crate) mode: PermissionModeId,
    /// Its tool and its command are all there is to know before allowing it.
    pub(crate) is_plain: bool,
}

/// What the subsystem's task holds that tells what works.
#[derive(Clone, Copy)]
pub(crate) struct Sources<'a> {
    pub(crate) entries: &'a HashMap<ChatRef, ChatListEntry>,
    pub(crate) desk: &'a dyn Desk,
    pub(crate) crew: Option<&'a View>,
    pub(crate) titles: &'a Arc<ChatTitles>,
    pub(crate) machine: &'a dyn Machine,
    /// The phones' languages, for the conversations' titles.
    pub(crate) languages: &'a [Language],
    pub(crate) chat_tag: &'a dyn Fn(&ChatRef) -> Option<String>,
    pub(crate) crew_tag: &'a dyn Fn(&Subject) -> Option<String>,
    /// Without the accounts only some phones hear of, as if they were not there.
    pub(crate) is_told_to_all: bool,
}

/// One item at work.
pub(crate) struct Found {
    pub(crate) key: ItemKey,
    pub(crate) needs: bool,
    pub(crate) title: Titled,
    source: Source,
}

impl Found {
    fn is_goal(&self) -> bool {
        matches!(self.source, Source::Goal(..))
    }
}

enum Source {
    Chat(Box<ChatListEntry>),
    Goal(Box<CrewGoal>, Option<Box<CrewTask>>),
}

/// Everything at work now, in the order a summary lists it: what needs the person first, then
/// goals, then the newest; the stretch of work brought up to date.
pub(crate) fn gather(
    sources: &Sources<'_>,
    stretch: &mut Stretch,
    now: Instant,
    wall: u64,
) -> Vec<Ranked> {
    let mut found = Vec::new();
    let mut hidden = Vec::new();
    for entry in sources.entries.values() {
        if entry.is_headless || entry.parent.is_some() {
            continue;
        }
        if sources.is_told_to_all && !is_told_to_all(sources.machine, entry.chat.instance) {
            continue;
        }
        let needs = policy::needs(entry.state, entry.need.as_ref());
        if !needs && entry.state != ConversationState::Replying {
            continue;
        }
        let key = ItemKey::Chat(entry.chat.clone());
        // Someone at the computer looks at it: the phone needs to hear only of what needs them.
        if !needs && sources.desk.is_watching(&entry.chat) {
            hidden.push(key);
            continue;
        }
        let titles = sources
            .languages
            .iter()
            .map(|language| (*language, sources.titles.title(entry, *language)))
            .collect();
        found.push(Found {
            key,
            needs,
            title: Titled::ByLanguage(titles),
            source: Source::Chat(Box::new(entry.clone())),
        });
    }
    if let Some(view) = sources.crew {
        found.extend(goals(view));
    }
    let mut ranked = stretch.update(found, &hidden, now, wall);
    ranked.sort_by_key(|item| std::cmp::Reverse((item.is_you, item.found.is_goal(), item.since)));
    ranked
}

fn goals(view: &View) -> Vec<Found> {
    let needing = view.crew.needing_person();
    let mut found = Vec::new();
    for project in view.crew.projects() {
        for goal in view.crew.goals(&project.id).unwrap_or_default() {
            if goal.is_archived {
                continue;
            }
            let needs =
                goal.counts.needs_you > 0 || need_of(&goal).is_some() || goal.menu_since.is_some();
            let works = is_led(view, &goal) || goal.counts.working > 0;
            if !needs && !works {
                continue;
            }
            let title = view
                .places_of_goal(&goal.project, &goal.folder)
                .line(&goal.title, TEXT_BYTES);
            let task = needing
                .iter()
                .find(|task| task.goal == goal.id)
                .cloned()
                .map(Box::new);
            found.push(Found {
                key: ItemKey::Goal(goal.id.clone()),
                needs,
                title: Titled::Plain(title),
                source: Source::Goal(Box::new(goal), task),
            });
        }
    }
    found
}

/// The summary's inputs from the first items, and the conversations among them to read.
pub(crate) fn prepare(
    ranked: Vec<Ranked>,
    sources: &Sources<'_>,
    stretch: &Stretch,
    name: &str,
) -> (LiveInputs, Vec<Option<ChatRef>>) {
    let others = ranked.len().saturating_sub(cm_remote::live::MAX_LIVE_ITEMS);
    let mut items = Vec::new();
    let mut reads = Vec::new();
    for Ranked {
        found,
        is_you,
        since,
    } in ranked.into_iter().take(cm_remote::live::MAX_LIVE_ITEMS)
    {
        let (item, read) = match found.source {
            Source::Chat(entry) => chat_item(&entry, found.title, is_you, since, sources),
            Source::Goal(goal, task) => (
                goal_item(&goal, task.as_deref(), found.title, is_you, since, sources),
                None,
            ),
        };
        items.push(item);
        reads.push(read);
    }
    let phase = if items.is_empty() {
        LivePhase::Done
    } else {
        LivePhase::Run
    };
    let inputs = LiveInputs {
        items,
        others: u16::try_from(others).unwrap_or(u16::MAX),
        ..LiveInputs::quiet(phase, name, stretch)
    };
    (inputs, reads)
}

fn chat_item(
    entry: &ChatListEntry,
    title: Titled,
    is_you: bool,
    since: u64,
    sources: &Sources<'_>,
) -> (LiveInput, Option<ChatRef>) {
    let chat = &entry.chat;
    let account = chat.instance.as_uuid().hyphenated().to_string();
    let conversation = uuid::Uuid::parse_str(&chat.session)
        .ok()
        .map(|id| id.hyphenated().to_string());
    let need = is_you.then(|| NeedInput {
        kind: need_kind(entry),
        crew: None,
        tag: (sources.chat_tag)(chat),
        chat: conversation
            .clone()
            .map(|conversation| (account.clone(), conversation)),
        card: None,
    });
    let item = LiveInput {
        kind: LiveItemKind::Chat,
        provider: entry.provider,
        is_you,
        since,
        title,
        account: sources.machine.account_name(chat.instance),
        counts: None,
        step: (entry.state == ConversationState::Replying).then(|| LiveStep {
            k: LiveStepKind::Reply,
            ..LiveStep::default()
        }),
        route: conversation.map(|conversation| format!("c/{account}/{conversation}")),
        need,
    };
    (item, Some(chat.clone()))
}

fn need_kind(entry: &ChatListEntry) -> LiveNeedKind {
    if matches!(entry.need, Some(ChatNeed::Terminal { .. })) {
        return LiveNeedKind::Terminal;
    }
    match entry.state {
        ConversationState::NeedsAnswer => LiveNeedKind::Question,
        ConversationState::NeedsPlanReview => LiveNeedKind::Plan,
        _ => LiveNeedKind::Approval,
    }
}

fn goal_item(
    goal: &CrewGoal,
    needing: Option<&CrewTask>,
    title: Titled,
    is_you: bool,
    since: u64,
    sources: &Sources<'_>,
) -> LiveInput {
    let counts = &goal.counts;
    let step = sources.crew.and_then(|view| {
        let working = view.crew.working_of(&goal.id);
        if let Some(task) = working.first()
            && let Some(activity) = &task.activity
        {
            let places = view.places_of(task);
            return Some(LiveStep {
                k: step_kind(activity.kind),
                t: activity
                    .text
                    .as_deref()
                    .map(|text| places.line(text, TEXT_BYTES)),
                m: Some(task.member_name.clone()),
            });
        }
        is_led(view, goal).then(|| LiveStep {
            k: LiveStepKind::Lead,
            ..LiveStep::default()
        })
    });
    let need = is_you.then(|| {
        let (subject, need) = match needing {
            Some(task) => (Subject::Task(task.id.clone()), task_need(task)),
            None => (Subject::Goal(goal.id.clone()), need_of(goal).map(goal_need)),
        };
        NeedInput {
            kind: LiveNeedKind::Crew,
            crew: need.map(cm_remote::PushCrewNeed::code),
            tag: (sources.crew_tag)(&subject),
            chat: None,
            card: None,
        }
    });
    LiveInput {
        kind: LiveItemKind::Goal,
        provider: Provider::default(),
        is_you,
        since,
        title,
        account: None,
        counts: Some([
            counts.needs_you,
            counts.working,
            counts.waiting,
            counts.for_lead,
            counts.closed,
        ]),
        step,
        route: Some(format!("g/{}/{}", goal.project, goal.id)),
        need,
    }
}

/// 駕駛員 starts, or is in a turn. A goal whose 駕駛員 merely keeps its conversation open is
/// `Running` for up to half an hour after its last turn: that is no work.
fn is_led(view: &View, goal: &CrewGoal) -> bool {
    match goal.state {
        CrewGoalState::Starting => true,
        CrewGoalState::Running => view.crew.is_leading(&goal.id),
        CrewGoalState::Idle | CrewGoalState::Waiting => false,
    }
}

fn step_kind(kind: CrewActivityKind) -> LiveStepKind {
    match kind {
        CrewActivityKind::Starting => LiveStepKind::Starting,
        CrewActivityKind::Thinking => LiveStepKind::Thinking,
        CrewActivityKind::Command => LiveStepKind::Command,
        CrewActivityKind::Tool => LiveStepKind::Tool,
        CrewActivityKind::Retrying => LiveStepKind::Retrying,
    }
}

/// What the read conversations say: when their turn began, their last line, and the card an
/// answer would name.
pub(crate) fn complete(inputs: &mut LiveInputs, states: &[Option<ChatState>]) {
    for (item, state) in inputs.items.iter_mut().zip(states) {
        let Some(state) = state else {
            continue;
        };
        if let Some(started) = state.status.turn_started_at
            && let Ok(started) = u64::try_from(started.as_second())
        {
            item.since = started;
        }
        if let Some(step) = &mut item.step {
            step.t = state.last_line.clone();
        }
        let Some(need) = &mut item.need else {
            continue;
        };
        if !matches!(
            need.kind,
            LiveNeedKind::Approval | LiveNeedKind::Question | LiveNeedKind::Plan
        ) {
            continue;
        }
        need.card = state.first_card().map(|waiting| CardInput {
            id: waiting.id.clone(),
            mode: gate::mode_now(Some(state)),
            is_plain: allow::is_plain(&waiting.card, state.provider, &state.folder),
        });
    }
}
