use serde::{Deserialize, Serialize};

use crate::card::ViewerRef;

/// The chat contract's own version, apart from the IPC handshake's: the phone and the daemon are
/// updated independently. Raised only for a change that is not an addition.
pub const CHAT_PROTOCOL: u32 = 1;
/// The oldest version this side still speaks.
pub const MIN_CHAT_PROTOCOL: u32 = 1;

/// Something a side can do beyond the base contract. Viewers send new fields and actions only
/// when the daemon lists the capability that brings them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Capability {
    Images,
    Queue,
    PlanModes,
    FullAccess,
    ItemText,
    History,
    /// Text that starts with `/` goes to the CLI as a slash command: the local desktop only.
    SlashCommands,
    Tasks,
    SubSessions,
    Terminal,
    /// Usage, context, MCP, Ultracode and the other controls only the desktop shows.
    DesktopControls,
    /// `chat.addImage` takes an image in parts of at most
    /// [`crate::limits::MAX_IMAGE_PART_BYTES`] (`upload`, `offset`, `total`).
    ImageParts,
    /// A question card may be answered with `isSkipped`: the person declines all of it.
    SkipQuestions,
    /// `retry` sends a message that did not go in once more.
    Retry,
    /// What `redact_for` takes out of a viewer without `terminal` reaches it after all: what
    /// Claude thought, a tool call's input, output and typed detail, a slash command's output, a
    /// background task's summary, a sub-session card's prompt. A message's `ref` still does not.
    /// A phone's: the desktop sees all of it through `terminal`.
    FullItems,
    /// `unqueue` without `isBackToBox` takes a waiting message out for good. A phone's: the
    /// desktop drops one with `queue` alone.
    UnqueueDrop,
    /// `setEffort` chooses among the efforts `ChatControls::efforts` lists. A phone's: the
    /// desktop sets the effort without asking.
    Effort,
    /// A new conversation may start in a worktree of its own. A phone's: the desktop starts one
    /// with `worktreeStart`, which needs `terminal`.
    WorktreeStart,
    /// What a call of 駕駛員's tools came to says what the phone's third contract version added
    /// ([`crate::CrewCall`]'s `decisions`, `isPassedOn`, `isAlways`, `goal` and the newer tools).
    /// Never asked for in a hello: the computer gives it to a phone whose remote session was
    /// given the feature `crew3`.
    Crew3,
    /// `chat.start` looks whether a Claude Desktop has the conversation it takes up open, and
    /// takes `resume.takeOver`.
    TakeOver,
    /// A conversation may be with OpenAI's Codex ([`crate::Provider`]): `chat.start` takes one as
    /// `provider`. The desktop is given it beside [`Capability::DESKTOP`], as `imageParts` is. No
    /// phone asks for it in a hello: the computer gives it to one whose remote session was given
    /// the feature `codex`, which reads a card's [`crate::CardWords`] and hides what is secret.
    Codex,
    #[serde(other)]
    Unknown,
}

impl Capability {
    /// What version 1 gives every viewer.
    pub const V1: &[Capability] = &[
        Capability::Images,
        Capability::Queue,
        Capability::PlanModes,
        Capability::FullAccess,
        Capability::ItemText,
        Capability::History,
    ];
    /// What the local desktop gets on top of [`Capability::V1`].
    pub const DESKTOP: &[Capability] = &[
        Capability::SlashCommands,
        Capability::Tasks,
        Capability::SubSessions,
        Capability::Terminal,
        Capability::DesktopControls,
        Capability::SkipQuestions,
        Capability::Retry,
        Capability::TakeOver,
    ];
    /// What a phone may declare in its hello on top of [`Capability::V1`], and be given when
    /// the daemon serves it. Never `terminal`, `tasks` or `desktopControls`: with `terminal` a
    /// viewer receives everything [`crate::sees_desktop_fields`] guards, at once.
    pub const PHONE: &[Capability] = &[
        Capability::FullItems,
        Capability::SlashCommands,
        Capability::SkipQuestions,
        Capability::Retry,
        Capability::SubSessions,
        Capability::UnqueueDrop,
        Capability::Effort,
        Capability::WorktreeStart,
    ];
}

/// `chat.hello` from a viewer. Unlike every other request it takes fields and capabilities it
/// does not know, so that any two versions can at least tell each other apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatHello {
    pub protocol: u32,
    #[serde(default)]
    pub capabilities: Vec<Capability>,
}

/// The daemon's answer to `chat.hello`: the versions it speaks and what it lets this viewer do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatHelloReply {
    pub protocol: u32,
    pub min_protocol: u32,
    #[serde(default)]
    pub capabilities: Vec<Capability>,
    /// The viewer this connection is when it is one throughout, as a phone is: what its own
    /// answers to cards carry. The desktop's viewers are its windows, each named by its
    /// `chat.watch` instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub viewer: Option<ViewerRef>,
}

/// Whether two sides can talk, and if not, which one is to be updated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compatibility {
    /// They speak `protocol`, the newer of the two ranges' common versions.
    Compatible { protocol: u32 },
    /// The viewer is too old for the daemon: update the app.
    UpdateViewer,
    /// The daemon is too old for the viewer: update Claude Manager on the computer.
    UpdateComputer,
}

impl ChatHello {
    /// What a daemon built with this crate makes of a viewer's hello. A newer viewer is answered
    /// all the same: it alone knows how far back it speaks.
    pub fn compatibility(&self) -> Compatibility {
        if self.protocol < MIN_CHAT_PROTOCOL {
            Compatibility::UpdateViewer
        } else {
            Compatibility::Compatible {
                protocol: self.protocol.min(CHAT_PROTOCOL),
            }
        }
    }
}

impl ChatHelloReply {
    /// What a viewer built with this crate makes of the daemon's answer.
    pub fn compatibility(&self) -> Compatibility {
        if self.protocol < MIN_CHAT_PROTOCOL {
            Compatibility::UpdateComputer
        } else if self.min_protocol > CHAT_PROTOCOL {
            Compatibility::UpdateViewer
        } else {
            Compatibility::Compatible {
                protocol: self.protocol.min(CHAT_PROTOCOL),
            }
        }
    }

    pub fn has(&self, capability: Capability) -> bool {
        capability != Capability::Unknown && self.capabilities.contains(&capability)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(protocol: u32, min_protocol: u32) -> ChatHelloReply {
        ChatHelloReply {
            protocol,
            min_protocol,
            capabilities: Vec::new(),
            viewer: None,
        }
    }

    #[test]
    fn tells_which_side_to_update_when_the_ranges_do_not_meet() {
        assert_eq!(reply(0, 0).compatibility(), Compatibility::UpdateComputer);
        assert_eq!(
            reply(CHAT_PROTOCOL + 2, CHAT_PROTOCOL + 1).compatibility(),
            Compatibility::UpdateViewer
        );
        assert_eq!(
            reply(CHAT_PROTOCOL + 2, MIN_CHAT_PROTOCOL).compatibility(),
            Compatibility::Compatible {
                protocol: CHAT_PROTOCOL
            }
        );
    }

    #[test]
    fn answers_a_newer_viewer_and_turns_away_an_older_one() {
        let hello = |protocol| ChatHello {
            protocol,
            capabilities: Vec::new(),
        };
        assert_eq!(hello(0).compatibility(), Compatibility::UpdateViewer);
        assert_eq!(
            hello(CHAT_PROTOCOL + 5).compatibility(),
            Compatibility::Compatible {
                protocol: CHAT_PROTOCOL
            }
        );
    }

    #[test]
    fn a_phone_may_never_be_given_what_opens_the_desktops_own_fields() {
        for withheld in [
            Capability::Terminal,
            Capability::Tasks,
            Capability::DesktopControls,
            Capability::TakeOver,
        ] {
            assert!(!Capability::PHONE.contains(&withheld));
            assert!(!Capability::V1.contains(&withheld));
        }
        assert!(!crate::sees_desktop_fields(Capability::PHONE));
        for new in [
            Capability::FullItems,
            Capability::UnqueueDrop,
            Capability::Effort,
            Capability::WorktreeStart,
        ] {
            assert!(!Capability::DESKTOP.contains(&new));
            assert!(Capability::PHONE.contains(&new));
        }
    }

    #[test]
    fn never_claims_an_unknown_capability() {
        let mut answer = reply(1, 1);
        answer.capabilities = vec![Capability::Unknown, Capability::Images];
        assert!(answer.has(Capability::Images));
        assert!(!answer.has(Capability::Unknown));
    }
}
