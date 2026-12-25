//! What a phone does beside a conversation (`remote.md`, 第二期契約): the computer's controls
//! beside the model (`chat.setting`), stopping a background task (`chat.stopTask`), the files an
//! `@` offers (`chat.files`) and ending a conversation the computer runs for phones
//! (`chat.end`). Each is checked against the phone's switches again as it runs, and against what
//! the conversation offers now; each action is recorded.

use std::sync::Arc;

use cm_chat_proto::desktop::{ChatDesktop, DesktopAction, DesktopTaskState};
use cm_chat_proto::{ChatRef, STANDARD_TIER};
use cm_proto::ErrorCode;
use cm_remote::api::{
    ApiError, ApiResponse, ChangeChatSetting, ChatFiles, ChatFilesQuery, ChatSettingAction, Done,
    EndChat, Method, Missing, OpenPlace, StopChatTask, limits,
};

use super::chats::Chats;
use super::deferred::{audited, starting};
use super::errors::{to_phone, to_phone_of};
use super::gate::{self, Action};
use super::session::{Session, allowed_now};
use super::work::Job;
use crate::remote::service::Answer;

/// What the daemon said, as a phone reads it: a conversation open somewhere says where.
pub(super) fn open_or_phone(
    error: &cm_proto::ApiError,
    account: cm_chat_proto::InstanceId,
) -> ApiError {
    if error.code == ErrorCode::ConversationInUse {
        return ApiError::ChatOpen {
            place: match error.param("place") {
                Some("thisComputer" | "app") => OpenPlace::ThisComputer,
                Some("account") => OpenPlace::Account,
                Some("linux") => OpenPlace::Linux,
                Some("terminal") => OpenPlace::Terminal,
                _ => OpenPlace::Unknown,
            },
            account: None,
        };
    }
    to_phone_of(error, account)
}

fn unsupported(what: &str) -> ApiError {
    ApiError::Unsupported {
        what: what.to_owned(),
    }
}

/// The panel of `chat` as the computer's app has it now; why not, when nothing runs it here.
async fn desktop_of(chats: &Arc<dyn Chats>, chat: &ChatRef) -> Result<ChatDesktop, ApiError> {
    match chats.desktop(chat).await {
        Some(desktop) => Ok(desktop),
        None => Err(to_phone(&chats.not_live(chat).await)),
    }
}

/// The desktop's command for a setting, when the conversation offers it as asked.
fn setting_action(
    desktop: &ChatDesktop,
    action: ChatSettingAction,
) -> Result<DesktopAction, ApiError> {
    match action {
        ChatSettingAction::Fast { is_on } if desktop.modes.is_fast.is_some() => {
            Ok(DesktopAction::SetFast { is_on })
        }
        ChatSettingAction::Fast { .. } => Err(unsupported("fast")),
        ChatSettingAction::OutputStyle { name }
            if !desktop.modes.is_style_locked && desktop.modes.output_styles.contains(&name) =>
        {
            Ok(DesktopAction::SetOutputStyle { name })
        }
        ChatSettingAction::OutputStyle { .. } => Err(unsupported("outputStyle")),
        ChatSettingAction::Ultracode { is_on } => Ok(DesktopAction::SetUltracode { is_on }),
        ChatSettingAction::Engine { engine } => Ok(DesktopAction::SetEngine { engine }),
        ChatSettingAction::ReconnectMcp { server } => {
            let is_listed = desktop
                .mcp_servers
                .iter()
                .flatten()
                .any(|listed| listed.name == server);
            if server == "all" || is_listed {
                Ok(DesktopAction::ReconnectMcp { server })
            } else {
                Err(unsupported("server"))
            }
        }
        ChatSettingAction::Tier { tier } => {
            let tiers = &desktop.modes.tiers;
            let is_listed = match &tier {
                Some(tier) => tiers.iter().any(|listed| listed.id == *tier),
                None => !tiers.is_empty(),
            };
            if is_listed {
                Ok(DesktopAction::SetTier {
                    tier: tier.unwrap_or_else(|| STANDARD_TIER.to_owned()),
                })
            } else {
                Err(unsupported("tier"))
            }
        }
    }
}

/// What the computer's app shows of a file path to mention, as `isMentionSafe` lets it: no quote,
/// `#`, control or format character.
fn is_mention_safe(path: &str) -> bool {
    !path.is_empty()
        && !path
            .chars()
            .any(|c| c == '"' || c == '#' || c.is_control() || is_format(c))
}

/// Unicode's `Cf`, as the app's `\p{Cf}` reads it.
fn is_format(character: char) -> bool {
    matches!(
        character,
        '\u{00AD}'
            | '\u{0600}'..='\u{0605}'
            | '\u{061C}'
            | '\u{06DD}'
            | '\u{070F}'
            | '\u{0890}'..='\u{0891}'
            | '\u{08E2}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{110BD}'
            | '\u{110CD}'
            | '\u{13430}'..='\u{1343F}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0001}'
            | '\u{E0020}'..='\u{E007F}'
    )
}

impl Session {
    /// `chat.setting`: answers once the conversation took the command; the CLI's word comes as
    /// an outcome of the same key in the panel.
    pub(super) fn serve_setting(
        &mut self,
        change: ChangeChatSetting,
    ) -> Result<ApiResponse, ApiError> {
        let chats = Arc::clone(&self.shared.chats);
        let viewer = self.viewer();
        let allowed = Arc::clone(&self.allowed);
        let (keep, phone) = (self.keep.clone(), self.phone);
        self.later(Job::Ordered(Box::pin(async move {
            let chat = change.chat.clone();
            let done = async {
                gate::still_allowed(&allowed_now(&allowed), Method::ChatSetting)?;
                let desktop = desktop_of(&chats, &chat).await?;
                let action = setting_action(&desktop, change.action)?;
                chats
                    .control(&viewer, &chat, change.key, action)
                    .await
                    .map_err(|error| to_phone_of(&error, chat.instance))
            }
            .await;
            let account = Some(chat.instance);
            audited(
                &keep,
                phone,
                Action::Setting,
                account,
                Some(chat.session),
                done,
            )
            .await?;
            Ok(Answer::ready(ApiResponse::ChatSetting(Done {})))
        })))
    }

    /// `chat.stopTask`: one of the panel's tasks that still runs; the CLI's word comes as an
    /// outcome of the same key, and one it will not stop is stopped in the computer's terminal.
    pub(super) fn serve_stop_task(&mut self, stop: StopChatTask) -> Result<ApiResponse, ApiError> {
        let chats = Arc::clone(&self.shared.chats);
        let viewer = self.viewer();
        let allowed = Arc::clone(&self.allowed);
        let (keep, phone) = (self.keep.clone(), self.phone);
        self.later(Job::Ordered(Box::pin(async move {
            let chat = stop.chat.clone();
            let done = async {
                gate::still_allowed(&allowed_now(&allowed), Method::StopChatTask)?;
                let desktop = desktop_of(&chats, &chat).await?;
                let runs = desktop
                    .tasks
                    .iter()
                    .any(|task| task.id == stop.task && task.state == DesktopTaskState::Running);
                if !runs {
                    return Err(ApiError::NotFound {
                        what: Missing::Task,
                    });
                }
                let action = DesktopAction::StopTask { task: stop.task };
                chats
                    .control(&viewer, &chat, stop.key, action)
                    .await
                    .map_err(|error| to_phone(&error))
            }
            .await;
            let account = Some(chat.instance);
            audited(
                &keep,
                phone,
                Action::StopTask,
                account,
                Some(chat.session),
                done,
            )
            .await?;
            Ok(Answer::ready(ApiResponse::StopChatTask(Done {})))
        })))
    }

    /// `chat.files`: what the conversation's bridge lists of its folder, the paths a mention
    /// can name, at most [`limits::MAX_CHAT_FILES`].
    pub(super) fn serve_files(&mut self, query: ChatFilesQuery) -> Result<ApiResponse, ApiError> {
        let chats = Arc::clone(&self.shared.chats);
        let allowed = Arc::clone(&self.allowed);
        self.later(Job::Free(Box::pin(async move {
            gate::still_allowed(&allowed_now(&allowed), Method::ChatFiles)?;
            let listed = chats
                .files(&query.chat, &query.query)
                .await
                .map_err(|error| to_phone(&error))?;
            let files = listed
                .into_iter()
                .filter(|path| is_mention_safe(path))
                .take(limits::MAX_CHAT_FILES)
                .collect();
            Ok(Answer::ready(ApiResponse::ChatFiles(ChatFiles { files })))
        })))
    }

    /// `chat.end`: a conversation the computer runs for phones ends, its record kept; one open
    /// anywhere else is refused with where.
    pub(super) fn serve_end(&mut self, end: EndChat) -> Result<ApiResponse, ApiError> {
        let chats = Arc::clone(&self.shared.chats);
        let allowed = Arc::clone(&self.allowed);
        let (keep, phone) = (self.keep.clone(), self.phone);
        self.later(Job::Ordered(Box::pin(async move {
            let chat = end.chat.clone();
            let done = async {
                gate::still_allowed(&allowed_now(&allowed), Method::EndChat)?;
                if !chats.are_crews_known() {
                    return Err(starting());
                }
                if chats.is_crews(&chat) {
                    return Err(unsupported("crew"));
                }
                chats
                    .end(&chat)
                    .await
                    .map_err(|error| open_or_phone(&error, chat.instance))
            }
            .await;
            let account = Some(chat.instance);
            audited(
                &keep,
                phone,
                Action::EndChat,
                account,
                Some(chat.session),
                done,
            )
            .await?;
            Ok(Answer::ready(ApiResponse::EndChat(Done {})))
        })))
    }
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::ModelTier;
    use cm_chat_proto::desktop::{DesktopMcpServer, DesktopMcpStatus};

    use super::*;
    use crate::remote::testing::desktop::desktop;

    #[test]
    fn a_setting_goes_only_as_the_conversation_offers_it() {
        let mut shown = desktop();
        assert_eq!(
            setting_action(&shown, ChatSettingAction::Fast { is_on: true }),
            Ok(DesktopAction::SetFast { is_on: true })
        );
        shown.modes.is_fast = None;
        assert_eq!(
            setting_action(&shown, ChatSettingAction::Fast { is_on: true }),
            Err(unsupported("fast"))
        );
        let style = |name: &str| ChatSettingAction::OutputStyle {
            name: name.to_owned(),
        };
        assert!(setting_action(&shown, style("Explanatory")).is_ok());
        assert_eq!(
            setting_action(&shown, style("Pirate")),
            Err(unsupported("outputStyle"))
        );
        shown.modes.is_style_locked = true;
        assert!(setting_action(&shown, style("Explanatory")).is_err());
        let reconnect = |server: &str| ChatSettingAction::ReconnectMcp {
            server: server.to_owned(),
        };
        shown.mcp_servers = Some(vec![DesktopMcpServer {
            name: "github".to_owned(),
            status: DesktopMcpStatus::Failed,
            source: None,
            tools: None,
            error: String::new(),
        }]);
        assert!(setting_action(&shown, reconnect("github")).is_ok());
        assert!(setting_action(&shown, reconnect("all")).is_ok());
        assert_eq!(
            setting_action(&shown, reconnect("other")),
            Err(unsupported("server"))
        );
    }

    #[test]
    fn a_speed_goes_only_where_the_model_lists_any() {
        let pick = |shown: &ChatDesktop, tier: Option<&str>| {
            let tier = tier.map(str::to_owned);
            setting_action(shown, ChatSettingAction::Tier { tier })
        };
        let goes_at = |tier: &str| {
            Ok(DesktopAction::SetTier {
                tier: tier.to_owned(),
            })
        };
        let mut shown = desktop();
        for tier in [None, Some("priority")] {
            assert_eq!(pick(&shown, tier), Err(unsupported("tier")), "Claude's");
        }
        shown.modes.tiers = vec![ModelTier {
            id: "priority".to_owned(),
            label: "Fast".to_owned(),
            description: None,
        }];
        assert_eq!(pick(&shown, Some("priority")), goes_at("priority"));
        assert_eq!(pick(&shown, None), goes_at("default"), "the standard one");
        assert_eq!(pick(&shown, Some("flex")), Err(unsupported("tier")));
    }

    #[test]
    fn a_path_a_mention_cannot_hold_is_not_offered() {
        assert!(is_mention_safe("src/main.rs"));
        assert!(is_mention_safe("docs/設計 notes.md"));
        for path in ["", "a\"b", "#x", "a\u{7}b", "a\u{202e}b", "\u{feff}x"] {
            assert!(!is_mention_safe(path), "{path:?}");
        }
    }

    #[test]
    fn an_open_conversation_says_where_as_a_delete_does() {
        let open = crate::chat::open_at("linux");
        let account = cm_chat_proto::InstanceId::from(uuid::Uuid::nil());
        assert_eq!(
            open_or_phone(&open, account),
            ApiError::ChatOpen {
                place: OpenPlace::Linux,
                account: None
            }
        );
        let app = crate::chat::claims::runs_on_app();
        assert_eq!(
            open_or_phone(&app, account),
            ApiError::ChatOpen {
                place: OpenPlace::ThisComputer,
                account: None
            }
        );
    }
}
