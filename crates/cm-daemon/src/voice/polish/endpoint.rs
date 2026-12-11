//! Where a polish request goes, from the base address a person pasted: with or without a
//! trailing slash, or the whole endpoint. OpenAI-compatible services keep the `/v1` (or
//! `/api/v3`) they were given; nothing is added in front of `/chat/completions`.

use cm_model::VoiceLlmProtocol;

const CHAT_COMPLETIONS: &str = "/chat/completions";
const MESSAGES: &str = "/v1/messages";

pub(crate) fn endpoint(protocol: VoiceLlmProtocol, base: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    match protocol {
        VoiceLlmProtocol::Openai => {
            if base.ends_with(CHAT_COMPLETIONS) {
                base.to_owned()
            } else {
                format!("{base}{CHAT_COMPLETIONS}")
            }
        }
        VoiceLlmProtocol::Anthropic => {
            if base.ends_with(MESSAGES) {
                base.to_owned()
            } else if let Some(root) = base.strip_suffix("/v1") {
                format!("{root}{MESSAGES}")
            } else {
                format!("{base}{MESSAGES}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openai_endpoints_keep_the_version_they_were_given() {
        let openai = |base| endpoint(VoiceLlmProtocol::Openai, base);
        assert_eq!(
            openai("https://api.openai.com/v1"),
            "https://api.openai.com/v1/chat/completions"
        );
        assert_eq!(
            openai("https://api.openai.com/v1/"),
            "https://api.openai.com/v1/chat/completions"
        );
        assert_eq!(
            openai("https://ark.cn-beijing.volces.com/api/v3"),
            "https://ark.cn-beijing.volces.com/api/v3/chat/completions"
        );
        assert_eq!(
            openai("https://api.deepseek.com/v1/chat/completions/"),
            "https://api.deepseek.com/v1/chat/completions"
        );
        assert_eq!(
            openai("http://localhost:11434/v1"),
            "http://localhost:11434/v1/chat/completions"
        );
    }

    #[test]
    fn anthropic_endpoints_end_in_one_v1_messages() {
        let anthropic = |base| endpoint(VoiceLlmProtocol::Anthropic, base);
        for base in [
            "https://api.anthropic.com",
            "https://api.anthropic.com/",
            "https://api.anthropic.com/v1",
            "https://api.anthropic.com/v1/",
            "https://api.anthropic.com/v1/messages",
            "https://api.anthropic.com/v1/messages/",
        ] {
            assert_eq!(
                anthropic(base),
                "https://api.anthropic.com/v1/messages",
                "{base}"
            );
        }
        assert_eq!(
            anthropic("https://api.moonshot.cn/anthropic"),
            "https://api.moonshot.cn/anthropic/v1/messages"
        );
    }
}
