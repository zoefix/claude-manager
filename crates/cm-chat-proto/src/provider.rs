//! Whose agent a conversation is with. The same words as `cm_model::Provider`, kept here so that
//! the phone does not build the daemon's model; `cm_proto::chat` converts between the two.

use serde::{Deserialize, Serialize};

/// Claude Code or OpenAI's Codex: a conversation keeps its own for good. Where it is left out it
/// is Claude, which is never written, so that what is said of Claude's conversations reads as it
/// always did. In TypeScript it is `ChatProvider`, beside the model's `Provider` in the same
/// bindings.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "ChatProvider"))]
#[serde(rename_all = "camelCase")]
pub enum Provider {
    #[default]
    Claude,
    Codex,
    /// One a newer computer added.
    #[serde(other)]
    Unknown,
}

impl Provider {
    pub fn is_claude(&self) -> bool {
        *self == Self::Claude
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_one_it_does_not_know_and_defaults_to_claude() {
        for (provider, word) in [
            (Provider::Claude, "\"claude\""),
            (Provider::Codex, "\"codex\""),
        ] {
            assert_eq!(serde_json::to_string(&provider).unwrap(), word);
            assert_eq!(serde_json::from_str::<Provider>(word).unwrap(), provider);
        }
        assert_eq!(
            serde_json::from_str::<Provider>("\"later\"").unwrap(),
            Provider::Unknown
        );
        assert_eq!(Provider::default(), Provider::Claude);
        assert!(Provider::Claude.is_claude());
        assert!(!Provider::Codex.is_claude() && !Provider::Unknown.is_claude());
    }
}
