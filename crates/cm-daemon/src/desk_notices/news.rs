//! What is told once: usage limits, this computer's own troubles, and plugins' notifications.

use std::collections::BTreeMap;

use cm_chat_proto::ChatRef;
use cm_model::{InstanceId, Provider};
use cm_proto::{
    DeskNoticeBody, DeskNoticeGroup, DeskNoticeMember, DeskNoticePlace, DeskNoticePlugin,
    DeskNoticeSource, Notice, NoticeCode, PluginNotice,
};
use jiff::Timestamp;

use super::card::{Card, Lasts, Matter, account};
use super::chats::source_of;
use super::sight::About;
use super::text;
use crate::chat::limit_over::LimitOver;
use crate::remote::accounts::{AlertEvent, QuotaAlert, whose};

fn news(
    id: &str,
    at: Timestamp,
    source: DeskNoticeSource,
    body: DeskNoticeBody,
    opens: DeskNoticePlace,
) -> Card {
    Card::passing(id.to_owned(), DeskNoticeGroup::Computer, at, body, opens)
        .of(source, About::default())
}

fn of_account(instance: InstanceId) -> DeskNoticeSource {
    DeskNoticeSource {
        account: Some(account(instance)),
        ..DeskNoticeSource::default()
    }
}

/// A limit is over that `chat` kept messages for. Only the person can send them, so it stays
/// until they saw that conversation, as the only such card that leads there.
fn unsent(chat: &ChatRef, at: Timestamp, source: DeskNoticeSource, body: DeskNoticeBody) -> Card {
    let opens = DeskNoticePlace::Chat { chat: chat.clone() };
    let mut card = news("quota", at, source, body, opens);
    card.about = About::chat(&chat.session);
    card.lasts = Lasts::UntilSeen;
    card.notice.stays_secs = None;
    card.matters.push(Matter::Kept(chat.session.clone()));
    card
}

/// An account's window was used up, or has room again: then it leads to the first of its
/// conversations with messages `kept` for it, if any. It says whose window it is, but of
/// Claude's ([`naming_claude`]).
pub(super) fn quota(alert: &QuotaAlert, kept: &[(ChatRef, u32)], at: Timestamp) -> Card {
    let (owner, name) = whose(&alert.kind);
    let provider = Some(owner).filter(|owner| !owner.is_claude());
    let window = name.to_owned();
    let account = DeskNoticePlace::Account {
        instance: alert.account,
        provider: owner,
    };
    let (body, first) = match alert.event {
        AlertEvent::Reached { until } => {
            let body = DeskNoticeBody::QuotaReached {
                provider,
                window,
                until,
            };
            (body, None)
        }
        AlertEvent::ReachedUndated => (
            DeskNoticeBody::QuotaReachedUndated { provider, window },
            None,
        ),
        AlertEvent::Restored => {
            let waiting: u32 = kept.iter().map(|(_, count)| count).sum();
            let body = DeskNoticeBody::QuotaRestored {
                provider,
                window,
                waiting: (waiting > 0).then_some(waiting),
                is_desktop: false,
            };
            (body, kept.iter().find(|(_, count)| *count > 0))
        }
    };
    let source = of_account(alert.account);
    let mut card = match first {
        Some((chat, _)) => unsent(chat, at, source, body),
        None => news("quota", at, source, body, account),
    };
    let limit = Matter::Limit(alert.account, owner, name.to_owned());
    card.matters.push(limit);
    card
}

/// The same `card` in an account that has other providers beside Claude: there Claude's limits
/// say whose they are too.
pub(super) fn naming_claude(mut card: Card) -> Card {
    if let DeskNoticeBody::QuotaReached { provider, .. }
    | DeskNoticeBody::QuotaReachedUndated { provider, .. }
    | DeskNoticeBody::QuotaRestored { provider, .. } = &mut card.notice.body
    {
        provider.get_or_insert(Provider::Claude);
    }
    card
}

/// A limit of an account's second sign-in is over, for the conversation called `title`, which
/// kept messages for it.
pub(super) fn limit_over(over: &LimitOver, title: &str, at: Timestamp) -> Card {
    let chat = &over.entry.chat;
    let body = DeskNoticeBody::QuotaRestored {
        provider: None,
        window: over.window.clone(),
        waiting: Some(over.waiting),
        is_desktop: true,
    };
    unsent(chat, at, source_of(chat, title), body)
}

/// The event `notice` as news, when it is any.
pub(super) fn notice(notice: &Notice, at: Timestamp) -> Option<Card> {
    let params = Params(&notice.params);
    match notice.code {
        NoticeCode::OpenFilesLow => Some(news(
            "files",
            at,
            DeskNoticeSource::default(),
            DeskNoticeBody::FilesLow {
                percent: params.number("percent")?,
                open: params.number("open")?,
                limit: params.number("limit")?,
                resume_below: params.number("resumeBelow"),
                programs: params
                    .text("programs")
                    .unwrap_or_default()
                    .lines()
                    .map(text::title)
                    .filter(|name| !name.is_empty())
                    .collect(),
            },
            DeskNoticePlace::App,
        )),
        NoticeCode::CrewQuotaNearlyFull | NoticeCode::CrewLeadNearlyFull => {
            let mut source = notice.instance.map(of_account).unwrap_or_default();
            let is_leads = notice.code == NoticeCode::CrewLeadNearlyFull;
            let name = text::title(params.text("name")?);
            if is_leads {
                source.goal = text::title_of(params.text("title"));
                source.member = Some(DeskNoticeMember {
                    name: name.clone(),
                    is_lead: true,
                    card: None,
                });
            }
            Some(news(
                "nearly_full",
                at,
                source,
                DeskNoticeBody::QuotaNearlyFull {
                    provider: params.text("provider").and_then(|name| name.parse().ok()),
                    name,
                    window: claude_name(params.text("window")?).to_owned(),
                    percent: params.number("percent")?,
                    resets_at: params.text("resetsAt").and_then(|at| at.parse().ok()),
                    holds: params.text("holds") == Some("true"),
                },
                DeskNoticePlace::Lineup,
            ))
        }
        _ => None,
    }
}

/// Claude Code's name for a window of 協作's.
fn claude_name(window: &str) -> &str {
    match window {
        "weekly" => "seven_day",
        window => window,
    }
}

/// A plugin's own words, already plain (`cm_proto::PluginNotice`).
pub(super) fn plugin(said: &PluginNotice) -> Card {
    let source = DeskNoticeSource {
        plugin: Some(DeskNoticePlugin {
            id: said.plugin.clone(),
            slug: said.slug.clone(),
            name: text::title(&said.name),
        }),
        ..DeskNoticeSource::default()
    };
    Card::passing(
        format!("plugin:{}", said.plugin),
        DeskNoticeGroup::Plugin,
        said.at,
        DeskNoticeBody::Plugin {
            title: said.title.clone(),
            text: said.body.clone(),
        },
        DeskNoticePlace::Plugin {
            plugin: said.plugin.clone(),
            page: said.page.clone(),
        },
    )
    .of(source, About::default())
}

struct Params<'a>(&'a BTreeMap<String, String>);

impl<'a> Params<'a> {
    fn text(&self, key: &str) -> Option<&'a str> {
        self.0.get(key).map(String::as_str)
    }

    fn number(&self, key: &str) -> Option<u32> {
        self.text(key)?.parse().ok()
    }
}

#[cfg(test)]
#[path = "news_tests.rs"]
mod tests;
