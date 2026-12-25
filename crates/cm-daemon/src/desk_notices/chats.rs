//! What a conversation of the person's puts on cards: what waits in it, and how its last turn
//! ended. 協作's own conversations are not among them ([`super::crew`]).

use std::time::Duration;

use cm_chat::conversation::OWN_CARD;
use cm_chat_proto::{
    AttentionReason, CardAsk, ChatNeed, ChatRef, PermissionModeId, Question, QuestionOption,
};
use cm_model::plain_text::hides_characters;
use cm_model::{InstanceId, Provider};
use cm_proto::{
    DeskNoticeAnswer, DeskNoticeBody, DeskNoticeGroup, DeskNoticeOpenFor, DeskNoticeOption,
    DeskNoticePlace, DeskNoticeQuestion, DeskNoticeSource, DeskNoticeWords,
};
use jiff::Timestamp;

use super::card::{Card, Lasts, account};
use super::sight::About;
use super::{allow, text};
use crate::chat::Glance;
use crate::chat::current::WaitingCard;
use crate::remote::api::gate::mode_of;
use crate::team::says_signed_out;

/// The end of a turn shows this much later, unless the person saw it by then.
pub(super) const SEEN_AFTER: Duration = Duration::from_secs(2);
/// Options longer than this do not fit a card's row.
const MAX_LABEL_CHARS: usize = 200;
/// How Claude marks the option it would pick, as its tool tells it to, and as it says that in
/// the app's other languages.
const RECOMMENDED: &[&str] = &[
    "(recommended)",
    "(推荐)",
    "（推荐）",
    "(推薦)",
    "（推薦）",
    "(推奨)",
    "（推奨）",
    "(おすすめ)",
    "（おすすめ）",
];

/// What of a conversation its cards name.
pub(super) fn source_of(chat: &ChatRef, title: &str) -> DeskNoticeSource {
    DeskNoticeSource {
        account: Some(account(InstanceId::from(chat.instance.as_uuid()))),
        chat: text::title_of(Some(title)),
        ..DeskNoticeSource::default()
    }
}

/// What Claude Code waits for in its terminal, since when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct InTerminal {
    reason: AttentionReason,
    menu: Option<String>,
    since: Timestamp,
}

impl InTerminal {
    /// What `need` says of the terminal: `before` goes on for as long as nothing tells it from
    /// what holds it now.
    pub(super) fn now(
        before: Option<Self>,
        need: Option<&ChatNeed>,
        now: Timestamp,
    ) -> Option<Self> {
        let Some(ChatNeed::Terminal { reason, prompt, .. }) = need else {
            return None;
        };
        let menu = prompt
            .as_ref()
            .and_then(|prompt| text::title_of(Some(&prompt.title)));
        match before {
            Some(before)
                if before.reason == *reason
                    && (menu.is_none() || before.menu.is_none() || before.menu == menu) =>
            {
                Some(Self {
                    menu: menu.or(before.menu),
                    ..before
                })
            }
            _ => Some(Self {
                reason: *reason,
                menu,
                since: now,
            }),
        }
    }
}

/// Everything that waits in the conversation, a card each.
pub(super) fn waiting(
    glance: &Glance,
    source: &DeskNoticeSource,
    terminal: Option<&InTerminal>,
) -> Vec<Card> {
    let mode = mode_of(&glance.controls);
    let asked = glance
        .cards
        .iter()
        .filter_map(|card| asked(&glance.chat, card, mode));
    let in_terminal = terminal.map(|held| {
        Card::standing(
            format!(
                "terminal:{}:{}",
                glance.chat.session,
                held.since.as_millisecond()
            ),
            DeskNoticeGroup::NeedsYou,
            held.since,
            DeskNoticeBody::Terminal {
                menu: held.menu.clone(),
            },
            opens(&glance.chat),
        )
        .only_in_app(DeskNoticeOpenFor::AppOnly)
    });
    asked
        .chain(in_terminal)
        .map(|card| card.of(source.clone(), About::chat(&glance.chat.session)))
        .collect()
}

pub(super) fn card_id(chat: &ChatRef, card: &str) -> String {
    format!("card:{}:{card}", chat.session)
}

fn opens(chat: &ChatRef) -> DeskNoticePlace {
    DeskNoticePlace::Chat { chat: chat.clone() }
}

fn asked(chat: &ChatRef, waiting: &WaitingCard, mode: PermissionModeId) -> Option<Card> {
    let answer = DeskNoticeAnswer::ChatCard {
        chat: chat.clone(),
        card: waiting.card.clone(),
    };
    let card = |body| {
        Card::standing(
            card_id(chat, &waiting.card),
            DeskNoticeGroup::NeedsYou,
            waiting.since,
            body,
            opens(chat),
        )
        .answered_by(answer.clone())
    };
    match &waiting.ask {
        CardAsk::Permission {
            tool,
            subject,
            description,
            detail,
            detail_total,
            ..
        } => {
            let is_command = super::words::runs_commands(tool);
            // Only of a command it is a word beside it: any other tool is given it.
            let (why, given) = match description {
                Some(why) if is_command => (Some(why.as_str()), None),
                Some(given) => (None, Some(given.as_str())),
                None => (None, None),
            };
            let whole = detail.as_deref().filter(|detail| !detail.is_empty());
            let all = [whole, given].into_iter().flatten().collect::<Vec<_>>();
            let shown = if all.is_empty() {
                subject.clone()
            } else {
                all.join("\n\n")
            };
            let fitted = text::verbatim(&shown);
            let open_for = allow::of_tool(tool)
                .or_else(|| allow::of_mode(mode))
                .or_else(|| {
                    if whole.is_none() {
                        return Some(DeskNoticeOpenFor::AppOnly);
                    }
                    hides_characters(tool)
                        .then_some(DeskNoticeOpenFor::HiddenCharacters)
                        .or_else(|| allow::of_text(&shown, detail_total.is_none(), &fitted))
                });
            Some(
                card(DeskNoticeBody::Approval {
                    tool: Some(text::title(tool)),
                    is_cut: fitted.is_cut || detail_total.is_some(),
                    text: fitted.text,
                    why: text::prose_of(why),
                    advice: None,
                })
                .allowed_unless(open_for),
            )
        }
        CardAsk::Question { questions, .. } => {
            let against = questions.iter().find_map(speaks_against);
            let shown = card(DeskNoticeBody::Question {
                questions: questions.iter().map(question).collect(),
                words: own_words(waiting),
            });
            Some(match against {
                Some(against) => shown.only_in_app(against),
                None if questions.is_empty() => shown.only_in_app(DeskNoticeOpenFor::AppOnly),
                None => shown,
            })
        }
        CardAsk::PlanReview {
            plan,
            plan_total,
            then,
        } => {
            let fitted = text::verbatim(plan);
            let then = most_careful(then);
            let open_for = allow::of_mode(then)
                .or_else(|| allow::of_text(plan, plan_total.is_none(), &fitted));
            Some(
                card(DeskNoticeBody::Plan {
                    is_cut: fitted.is_cut || plan_total.is_some(),
                    text: fitted.text,
                    then,
                })
                .allowed_unless(open_for),
            )
        }
        CardAsk::SubSession {
            title,
            prompt,
            folder,
            is_worktree,
            session: None,
            refusal: None,
            provider,
            ..
        } => {
            let fitted = text::verbatim(prompt);
            // The folder it names shows only in the app.
            let open_for = folder
                .is_some()
                .then_some(DeskNoticeOpenFor::AppOnly)
                .or_else(|| allow::of_mode(mode))
                .or_else(|| allow::of_text(prompt, true, &fitted));
            Some(
                card(DeskNoticeBody::SubSession {
                    title: text::title(title),
                    is_cut: fitted.is_cut,
                    text: fitted.text,
                    is_worktree: *is_worktree,
                    provider: provider.and_then(cm_proto::provider::known),
                })
                .allowed_unless(open_for),
            )
        }
        CardAsk::SubSession { .. } | CardAsk::Unknown => None,
    }
}

/// Of the modes a plan may go on in, the one that asks the most.
fn most_careful(then: &[PermissionModeId]) -> PermissionModeId {
    [
        PermissionModeId::Default,
        PermissionModeId::AcceptEdits,
        PermissionModeId::Auto,
        PermissionModeId::Bypass,
    ]
    .into_iter()
    .find(|mode| then.contains(mode))
    .unwrap_or(PermissionModeId::Unknown)
}

fn question(asked: &Question) -> DeskNoticeQuestion {
    DeskNoticeQuestion {
        text: text::prose(&asked.text),
        header: text::title_of(asked.header.as_deref()),
        options: asked.options.iter().map(option).collect(),
        is_multi: asked.is_multi,
    }
}

/// What the daemon itself asks, by the codes of its lines; each `text` as [`question`] and
/// [`option`] leave it, by which the window finds the line it stands for.
fn own_words(waiting: &WaitingCard) -> Vec<DeskNoticeWords> {
    if !waiting.card.starts_with(OWN_CARD) {
        return Vec::new();
    }
    let words = waiting.words.iter().filter_map(|line| {
        Some(DeskNoticeWords {
            code: line.code.clone()?,
            params: line.params.clone(),
            text: text::prose(&line.text),
        })
    });
    words.collect()
}

fn option(offered: &QuestionOption) -> DeskNoticeOption {
    DeskNoticeOption {
        is_recommended: is_recommended(&offered.label),
        description: text::prose_of(offered.description.as_deref()),
        label: shown_label(&offered.label),
    }
}

fn is_recommended(label: &str) -> bool {
    let label = label.trim_end().to_lowercase();
    RECOMMENDED.iter().any(|mark| label.ends_with(mark))
}

/// The label itself, which an answer names it by, unless that would not show as it is.
pub(super) fn shown_label(label: &str) -> String {
    if label_speaks_against(label).is_none() {
        return label.to_owned();
    }
    text::title(label)
}

/// Why an option cannot be picked on a card.
pub(super) fn label_speaks_against(label: &str) -> Option<DeskNoticeOpenFor> {
    if !text::is_as_shown(label) {
        return Some(DeskNoticeOpenFor::HiddenCharacters);
    }
    (label.chars().count() > MAX_LABEL_CHARS).then_some(DeskNoticeOpenFor::TooLong)
}

fn speaks_against(asked: &Question) -> Option<DeskNoticeOpenFor> {
    if asked.is_secret {
        // A card here shows what is typed into it.
        return Some(DeskNoticeOpenFor::AppOnly);
    }
    asked
        .options
        .iter()
        .find_map(|option| label_speaks_against(&option.label))
        .or_else(|| is_cut(asked).then_some(DeskNoticeOpenFor::TooLong))
}

/// Whether a card holds only the start of the question, or of what an option says of itself.
fn is_cut(asked: &Question) -> bool {
    let described = asked
        .options
        .iter()
        .filter_map(|option| option.description.as_deref());
    described.chain([asked.text.as_str()]).any(text::is_cut)
}

/// A turn of the conversation ended, at `at`.
pub(super) fn finished(glance: &Glance, source: &DeskNoticeSource, at: Timestamp) -> Card {
    let chat = &glance.chat;
    let card = Card::passing(
        format!("finished:{}:{}", chat.session, at.as_millisecond()),
        DeskNoticeGroup::Finished,
        at,
        DeskNoticeBody::ChatFinished {
            text: text::prose_of(glance.last_lines.as_deref()),
        },
        opens(chat),
    )
    .of(source.clone(), About::chat(&chat.session))
    .after(SEEN_AFTER);
    if glance.status.is_live && glance.status.cannot_send.is_none() {
        return card.answered_by(DeskNoticeAnswer::Chat { chat: chat.clone() });
    }
    card
}

/// A turn failed, or `provider`'s program ended by itself, at `at`. The account's sign-in has a
/// card of its own, whichever of its conversations stopped for it.
pub(super) fn failed(
    chat: &ChatRef,
    provider: Provider,
    failure: Option<&str>,
    source: &DeskNoticeSource,
    at: Timestamp,
) -> Card {
    let about = About::chat(&chat.session);
    let instance = InstanceId::from(chat.instance.as_uuid());
    let has_to_sign_in = match provider {
        Provider::Claude => says_signed_out,
        Provider::Codex => says_codex_ended,
    };
    if failure.is_some_and(has_to_sign_in) {
        return sign_in(instance, provider, at, Some(chat))
            .of(source.clone(), about)
            .after(SEEN_AFTER);
    }
    let mut card = Card::standing(
        format!("failed:{}:{}", chat.session, at.as_millisecond()),
        DeskNoticeGroup::Failed,
        at,
        DeskNoticeBody::ChatFailed {
            text: text::prose_of(failure),
        },
        opens(chat),
    )
    .of(source.clone(), about)
    .after(SEEN_AFTER);
    card.lasts = Lasts::UntilSeen;
    card
}

/// Whether a Codex conversation stopped because the sign-in is over, in OpenAI's own words. One
/// nobody was signed in for says "Not logged in", and asks nobody to do so again.
fn says_codex_ended(said: &str) -> bool {
    said.to_lowercase().contains("sign in again")
}

/// Signing in to one provider ends the card of no other. Claude's stays as it was: the cards
/// that people put away are kept by their ids.
pub(super) fn sign_in_id(instance: InstanceId, provider: Provider) -> String {
    match provider {
        Provider::Claude => format!("sign_in:{instance}"),
        Provider::Codex => format!("sign_in:codex:{instance}"),
    }
}

/// The account has to sign in to `provider` again.
pub(super) fn sign_in(
    instance: InstanceId,
    provider: Provider,
    at: Timestamp,
    chat: Option<&ChatRef>,
) -> Card {
    let source = DeskNoticeSource {
        account: Some(account(instance)),
        ..DeskNoticeSource::default()
    };
    Card::standing(
        sign_in_id(instance, provider),
        DeskNoticeGroup::Failed,
        at,
        DeskNoticeBody::SignInNeeded {
            provider,
            chat: chat.cloned(),
        },
        DeskNoticePlace::Account { instance, provider },
    )
    .of(source, About::default())
    .only_in_app(DeskNoticeOpenFor::AppOnly)
}

#[cfg(test)]
#[path = "chats_tests.rs"]
mod tests;
