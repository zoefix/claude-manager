//! The one line a notification shows on a phone that cannot word its kind itself, in the
//! phone's language (Traditional or Simplified Chinese, Japanese, otherwise English): what is
//! asked, and by whom, with its detail when the phone wants detail, then the conversation, the
//! account and the computer.

use cm_chat_proto::Provider;
use cm_remote::{PushMessage, PushMessageDetail, PushMessageKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Language {
    TraditionalChinese,
    SimplifiedChinese,
    Japanese,
    English,
}

impl Language {
    pub(crate) fn of(tag: &str) -> Self {
        let tag = tag.to_ascii_lowercase();
        let mut parts = tag.split(['-', '_']);
        match parts.next() {
            Some("zh") => {
                let rest: Vec<&str> = parts.collect();
                let is_traditional = rest
                    .iter()
                    .any(|part| matches!(*part, "hant" | "tw" | "hk" | "mo"));
                if is_traditional {
                    Self::TraditionalChinese
                } else {
                    Self::SimplifiedChinese
                }
            }
            Some("ja") => Self::Japanese,
            _ => Self::English,
        }
    }

    /// What the notification from `name` is about.
    fn phrase(self, kind: PushMessageKind, name: &str) -> String {
        use Language::{English, Japanese, SimplifiedChinese, TraditionalChinese};
        use PushMessageKind::{Approval, Failed, Finished, PlanReview, Question};
        match (self, kind) {
            (TraditionalChinese, Approval) => "等你核准".to_owned(),
            (TraditionalChinese, Question) => format!("{name} 有問題問你"),
            (TraditionalChinese, PlanReview) => "計畫等你審閱".to_owned(),
            (TraditionalChinese, Finished) => "完成了".to_owned(),
            (TraditionalChinese, Failed) => "出錯了".to_owned(),
            (TraditionalChinese, _) => format!("{name} 需要你"),
            (SimplifiedChinese, Approval) => "等你批准".to_owned(),
            (SimplifiedChinese, Question) => format!("{name} 有问题问你"),
            (SimplifiedChinese, PlanReview) => "计划等你审阅".to_owned(),
            (SimplifiedChinese, Finished) => "完成了".to_owned(),
            (SimplifiedChinese, Failed) => "出错了".to_owned(),
            (SimplifiedChinese, _) => format!("{name} 需要你"),
            (Japanese, Approval) => "承認待ち".to_owned(),
            (Japanese, Question) => format!("{name} から質問があります"),
            (Japanese, PlanReview) => "プランの確認待ち".to_owned(),
            (Japanese, Finished) => "完了しました".to_owned(),
            (Japanese, Failed) => "エラーが発生しました".to_owned(),
            (Japanese, _) => format!("{name} が待っています"),
            (English, Approval) => "Approve".to_owned(),
            (English, Question) => format!("{name} has a question"),
            (English, PlanReview) => "Review the plan".to_owned(),
            (English, Finished) => "Done".to_owned(),
            (English, Failed) => "Failed".to_owned(),
            (English, _) => format!("{name} needs you"),
        }
    }

    /// Between what it is about and its detail.
    fn colon(self) -> &'static str {
        match self {
            Self::English => ": ",
            Self::TraditionalChinese | Self::SimplifiedChinese | Self::Japanese => "：",
        }
    }

    /// What a card that waited too long and moved to the computer's terminal comes to: where it
    /// went, and where to answer it. The chat view and the list say the same.
    fn moved(self) -> &'static str {
        match self {
            Language::TraditionalChinese => "已轉到電腦的終端機，請到電腦上回答",
            Language::SimplifiedChinese => "已转到电脑的终端，请到电脑上回答",
            Language::Japanese => {
                "コンピュータのターミナルに移りました。コンピュータで回答してください"
            }
            Language::English => "Moved to the computer’s terminal: answer it at the computer",
        }
    }
}

/// The line for `message` in `language`, of a conversation with `provider`, which an older app's
/// message does not say; `account` and `computer` are names to show. `is_moved`: a card nobody
/// answered in time moved to the computer's terminal, which waits for it now.
pub(crate) fn fallback(
    message: &PushMessage,
    provider: Provider,
    language: &str,
    account: &str,
    computer: &str,
    is_moved: bool,
) -> String {
    let language = Language::of(language);
    let (phrase, separator) = if is_moved && message.kind == PushMessageKind::NeedsYou {
        (language.moved().to_owned(), "")
    } else {
        let name = cm_proto::provider::known(provider).map_or("Claude", cm_model::Provider::name);
        (language.phrase(message.kind, name), language.colon())
    };
    let detail = message.detail.as_ref().and_then(|detail| match detail {
        PushMessageDetail::Command { command, .. } => Some(command.text.as_str()),
        PushMessageDetail::Question { first, .. } => Some(first.text.as_str()),
        PushMessageDetail::Error { reason } => Some(reason.text.as_str()),
        PushMessageDetail::Line { text } => Some(text.text.as_str()),
        _ => None,
    });
    let head = match detail.filter(|detail| !detail.is_empty()) {
        Some(detail) => format!("{phrase}{separator}{detail}"),
        None => phrase,
    };
    [
        head.as_str(),
        message.title.text.as_str(),
        account,
        computer,
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_phones_language() {
        assert_eq!(Language::of("zh-Hant-TW"), Language::TraditionalChinese);
        assert_eq!(Language::of("zh-TW"), Language::TraditionalChinese);
        assert_eq!(Language::of("zh-HK"), Language::TraditionalChinese);
        assert_eq!(Language::of("zh-Hans-CN"), Language::SimplifiedChinese);
        assert_eq!(Language::of("zh"), Language::SimplifiedChinese);
        assert_eq!(Language::of("ja-JP"), Language::Japanese);
        assert_eq!(Language::of("en-GB"), Language::English);
        assert_eq!(Language::of("fr"), Language::English);
        for language in [
            Language::TraditionalChinese,
            Language::SimplifiedChinese,
            Language::Japanese,
            Language::English,
        ] {
            let needs_you = language.phrase(PushMessageKind::NeedsYou, "Claude");
            assert!(!needs_you.is_empty());
            assert!(!language.moved().is_empty());
        }
    }

    /// The line of a card that moved to the terminal says so, in each language, and goes on
    /// with the conversation, the account and the computer as any other.
    #[test]
    fn a_card_that_moved_to_the_terminal_says_where_to_answer() {
        use cm_remote::api::{NotificationPrefs, PhoneCapabilities};
        use cm_remote::{ComputerId, PushTarget, PushTrigger};

        let capabilities = PhoneCapabilities::all();
        let target = PushTarget {
            computer: ComputerId::from_bytes([1; 16]),
            account: [2; 16],
            conversation: Some([3; 16]),
            provider: Provider::Claude,
            title: "Fix auth",
            collapse_tag: "Qm9vazEyMzQ1Njc4OTAx",
            created_at_millis: 1_795_000_000_000,
            capabilities: &capabilities,
        };
        let line = |language: &str, is_moved: bool| {
            let prefs = NotificationPrefs::new(language);
            PushMessage::build(
                PushTrigger::NeedsYou,
                &target,
                &prefs,
                |message, language| {
                    let provider = Provider::Claude;
                    fallback(message, provider, language, "Work", "MacBook Pro", is_moved)
                },
            )
            .unwrap()
            .unwrap()
            .fallback
        };
        assert_eq!(
            line("zh-Hant-TW", true),
            "已轉到電腦的終端機，請到電腦上回答 · Fix auth · Work · MacBook Pro"
        );
        assert_eq!(
            line("zh-Hans", true),
            "已转到电脑的终端，请到电脑上回答 · Fix auth · Work · MacBook Pro"
        );
        assert_eq!(
            line("ja", true),
            "コンピュータのターミナルに移りました。コンピュータで回答してください · Fix auth · Work · MacBook Pro"
        );
        assert_eq!(
            line("en", true),
            "Moved to the computer’s terminal: answer it at the computer · Fix auth · Work · MacBook Pro"
        );
        assert_eq!(
            line("en", false),
            "Claude needs you · Fix auth · Work · MacBook Pro"
        );
    }

    /// Whom a conversation is with is named in each language, also to a phone whose own message
    /// says nothing of it; what never named anybody still does not.
    #[test]
    fn says_who_needs_the_person() {
        use PushMessageKind::{Approval, NeedsYou, Question};
        for (tag, needs, asks) in [
            ("zh-Hant-TW", "Codex 需要你", "Codex 有問題問你"),
            ("zh-Hans", "Codex 需要你", "Codex 有问题问你"),
            ("ja", "Codex が待っています", "Codex から質問があります"),
            ("en", "Codex needs you", "Codex has a question"),
        ] {
            let language = Language::of(tag);
            assert_eq!(language.phrase(NeedsYou, "Codex"), needs);
            assert_eq!(language.phrase(Question, "Codex"), asks);
            assert_eq!(
                language.phrase(Approval, "Codex"),
                language.phrase(Approval, "Claude")
            );
        }
    }
}
