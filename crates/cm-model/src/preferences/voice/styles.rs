//! Polishing styles: three built in, which can be edited and restored but not removed, and
//! the person's own. A built-in style's `prompt` stays empty until the person edits it; while
//! it is empty the text shipped in the app's language is used. The shipped texts are in
//! `styles/<id>.<language>.md`, so they are easy to edit.

use serde::{Deserialize, Serialize};

use crate::preferences::Language;
use crate::validation::ValidationError;

/// 「程式提示詞」, the default: speech into a prompt for a coding agent.
pub const VOICE_STYLE_PROMPT: &str = "prompt";
/// 「輕度潤色」: punctuation and readability only.
pub const VOICE_STYLE_LIGHT: &str = "light";
/// 「原文」: the transcript as recognized, without the language model.
pub const VOICE_STYLE_RAW: &str = "raw";

/// The shipped texts by style, in `Language::ALL`'s order: en, zh-TW, zh-CN, ja.
const BUILTIN: [(&str, [&str; 4]); 3] = [
    (
        VOICE_STYLE_PROMPT,
        [
            include_str!("styles/prompt.en.md"),
            include_str!("styles/prompt.zh-TW.md"),
            include_str!("styles/prompt.zh-CN.md"),
            include_str!("styles/prompt.ja.md"),
        ],
    ),
    (
        VOICE_STYLE_LIGHT,
        [
            include_str!("styles/light.en.md"),
            include_str!("styles/light.zh-TW.md"),
            include_str!("styles/light.zh-CN.md"),
            include_str!("styles/light.ja.md"),
        ],
    ),
    (VOICE_STYLE_RAW, ["", "", "", ""]),
];

pub(super) const MAX_STYLES: usize = 30;
const MAX_ID_LEN: usize = 64;
const MAX_NAME_CHARS: usize = 40;
const MAX_PROMPT_CHARS: usize = 8000;

/// One way of polishing. `name` of a built-in style is empty until the person renames it;
/// the app shows its own translated name then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct VoiceStyle {
    /// `prompt`, `light` or `raw` for the built-in ones; 1–64 of `A-Z a-z 0-9 _ -` otherwise.
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// What the language model is told about this style; unused by `raw`. Empty for a
    /// built-in style the person has not edited: the shipped text in the app's language.
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub is_builtin: bool,
}

impl VoiceStyle {
    /// The built-in styles as stored before anyone edits them, in their order.
    pub fn builtin() -> Vec<Self> {
        BUILTIN
            .iter()
            .map(|(id, _)| Self {
                id: (*id).to_owned(),
                name: String::new(),
                prompt: String::new(),
                is_builtin: true,
            })
            .collect()
    }

    /// The shipped text of a built-in style in `language`.
    pub fn builtin_prompt(id: &str, language: Language) -> Option<&'static str> {
        let index = Language::ALL.iter().position(|each| *each == language)?;
        BUILTIN
            .iter()
            .find(|(builtin, _)| *builtin == id)
            .map(|(_, texts)| texts[index].trim())
    }

    pub fn is_builtin_id(id: &str) -> bool {
        BUILTIN.iter().any(|(builtin, _)| *builtin == id)
    }

    /// 「原文」: the transcript is the result.
    pub fn is_raw(&self) -> bool {
        self.id == VOICE_STYLE_RAW
    }

    /// What the language model is told: the person's text, or for a built-in style they have
    /// not edited, the shipped one in `language`.
    pub fn effective_prompt(&self, language: Language) -> &str {
        if self.is_builtin && self.prompt.is_empty() {
            Self::builtin_prompt(&self.id, language).unwrap_or_default()
        } else {
            &self.prompt
        }
    }

    /// Whether `text` is this built-in style's shipped text in any language.
    fn is_shipped(&self, text: &str) -> bool {
        let text = text.trim();
        Language::ALL
            .iter()
            .any(|language| Self::builtin_prompt(&self.id, *language) == Some(text))
    }
}

/// Puts back built-in styles that went missing (first, in their order), marks styles by
/// their id, and trims names. A built-in prompt that is blank or a shipped text, in any
/// language, becomes empty again: the style follows the app's language once more.
pub(super) fn normalize(styles: &mut Vec<VoiceStyle>) {
    let missing: Vec<VoiceStyle> = VoiceStyle::builtin()
        .into_iter()
        .filter(|builtin| !styles.iter().any(|style| style.id == builtin.id))
        .collect();
    styles.splice(0..0, missing);
    for style in styles.iter_mut() {
        style.is_builtin = VoiceStyle::is_builtin_id(&style.id);
        style.name = style.name.trim().to_owned();
        let is_shipped =
            style.is_builtin && (style.prompt.trim().is_empty() || style.is_shipped(&style.prompt));
        if style.is_raw() || is_shipped {
            style.prompt.clear();
        }
    }
}

pub(super) fn validate(styles: &[VoiceStyle], active: &str) -> Result<(), ValidationError> {
    let refused = || Err(ValidationError::Preference("voice.styles"));
    if !(1..=MAX_STYLES).contains(&styles.len()) {
        return refused();
    }
    for (index, style) in styles.iter().enumerate() {
        let is_id_valid = (1..=MAX_ID_LEN).contains(&style.id.len())
            && style
                .id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
        let is_name_valid = style.name.chars().count() <= MAX_NAME_CHARS
            && !style.name.chars().any(char::is_control)
            && (style.is_builtin || !style.name.trim().is_empty());
        let is_prompt_valid = style.prompt.chars().count() <= MAX_PROMPT_CHARS
            && !style
                .prompt
                .chars()
                .any(|character| character.is_control() && !matches!(character, '\n' | '\t'));
        let is_unique = !styles[..index].iter().any(|other| other.id == style.id);
        if !(is_id_valid
            && is_name_valid
            && is_prompt_valid
            && is_unique
            && style.is_builtin == VoiceStyle::is_builtin_id(&style.id))
        {
            return refused();
        }
    }
    if BUILTIN
        .iter()
        .any(|(id, _)| !styles.iter().any(|style| style.id == *id))
    {
        return refused();
    }
    if !styles.iter().any(|style| style.id == active) {
        return Err(ValidationError::Preference("voice.activeStyle"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn custom(id: &str, name: &str) -> VoiceStyle {
        VoiceStyle {
            id: id.to_owned(),
            name: name.to_owned(),
            prompt: "Write it as a haiku.".to_owned(),
            is_builtin: false,
        }
    }

    #[test]
    fn ships_three_builtin_styles_that_follow_the_apps_language() {
        let builtin = VoiceStyle::builtin();
        let ids: Vec<&str> = builtin.iter().map(|style| style.id.as_str()).collect();
        assert_eq!(
            ids,
            [VOICE_STYLE_PROMPT, VOICE_STYLE_LIGHT, VOICE_STYLE_RAW]
        );
        assert!(
            builtin
                .iter()
                .all(|style| style.is_builtin && style.name.is_empty() && style.prompt.is_empty())
        );
        assert!(validate(&builtin, VOICE_STYLE_PROMPT).is_ok());
        let prompt = &builtin[0];
        assert!(
            prompt
                .effective_prompt(Language::En)
                .contains("coding agent")
        );
        assert!(
            prompt
                .effective_prompt(Language::ZhTw)
                .contains("程式設計代理")
        );
        assert!(
            prompt
                .effective_prompt(Language::ZhCn)
                .contains("编程智能体")
        );
        assert!(
            prompt
                .effective_prompt(Language::Ja)
                .contains("コーディングエージェント")
        );
        assert!(builtin[2].effective_prompt(Language::ZhTw).is_empty());
    }

    #[test]
    fn every_language_has_each_shipped_text() {
        for id in [VOICE_STYLE_PROMPT, VOICE_STYLE_LIGHT] {
            let texts: Vec<&str> = Language::ALL
                .iter()
                .map(|language| VoiceStyle::builtin_prompt(id, *language).unwrap())
                .collect();
            assert_eq!(texts.len(), 4);
            for (language, text) in Language::ALL.iter().zip(&texts) {
                assert!(!text.is_empty(), "{id} {language}");
                assert!(text.chars().count() <= MAX_PROMPT_CHARS, "{id} {language}");
                // The same structure everywhere: an opening line, then the same rules.
                let rules = text.lines().filter(|line| line.starts_with("- ")).count();
                let english = texts[0]
                    .lines()
                    .filter(|line| line.starts_with("- "))
                    .count();
                assert_eq!(rules, english, "{id} {language}");
            }
        }
        assert_eq!(VoiceStyle::builtin_prompt("mine", Language::En), None);
    }

    /// The app's development mock keeps a copy, as string literals in a TypeScript file
    /// (single or double quoted; the texts hold no quotation marks of their own).
    #[test]
    fn the_mock_app_carries_the_same_texts() {
        let mock = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../apps/desktop/src/ipc/mock/voiceStyleTexts.ts"
        ))
        .unwrap();
        for id in [VOICE_STYLE_PROMPT, VOICE_STYLE_LIGHT] {
            for language in Language::ALL {
                let text = VoiceStyle::builtin_prompt(id, *language).unwrap();
                assert!(!text.contains(['"', '\\']), "{id} {language}");
                let escaped = text.replace('\n', "\\n").replace('\'', "\\'");
                let is_copied = mock.contains(&format!("'{escaped}'"))
                    || mock.contains(&format!("\"{}\"", text.replace('\n', "\\n")));
                assert!(is_copied, "{id} {language} differs in the mock");
            }
        }
    }

    #[test]
    fn an_edited_builtin_prompt_is_used_as_written() {
        let mut style = VoiceStyle::builtin().remove(0);
        style.prompt = "Only fix typos.".to_owned();
        assert_eq!(style.effective_prompt(Language::ZhTw), "Only fix typos.");
        let mine = custom("mine", "Mine");
        assert_eq!(mine.effective_prompt(Language::Ja), "Write it as a haiku.");
    }

    #[test]
    fn restores_what_a_client_left_out_of_the_builtin_styles() {
        let shipped_in_japanese =
            VoiceStyle::builtin_prompt(VOICE_STYLE_LIGHT, Language::Ja).unwrap();
        let mut styles = vec![
            custom("mine", "  Mine "),
            VoiceStyle {
                id: VOICE_STYLE_PROMPT.to_owned(),
                name: "Coding".to_owned(),
                prompt: "  ".to_owned(),
                is_builtin: false,
            },
            VoiceStyle {
                id: VOICE_STYLE_LIGHT.to_owned(),
                name: String::new(),
                prompt: format!("{shipped_in_japanese}\n"),
                is_builtin: true,
            },
        ];
        normalize(&mut styles);
        let ids: Vec<&str> = styles.iter().map(|style| style.id.as_str()).collect();
        assert_eq!(ids, ["raw", "mine", "prompt", "light"]);
        assert_eq!(styles[1].name, "Mine");
        assert!(!styles[1].is_builtin);
        assert!(styles[2].is_builtin);
        assert_eq!(styles[2].name, "Coding", "a renamed builtin keeps its name");
        assert!(
            styles[2].prompt.is_empty(),
            "blank restores the shipped text"
        );
        assert!(
            styles[3].prompt.is_empty(),
            "a shipped text follows the app again"
        );
        assert!(validate(&styles, "mine").is_ok());
        let mut edited = vec![VoiceStyle {
            prompt: "Only fix typos.".to_owned(),
            ..VoiceStyle::builtin().remove(0)
        }];
        normalize(&mut edited);
        let kept = edited
            .iter()
            .find(|style| style.id == VOICE_STYLE_PROMPT)
            .unwrap();
        assert_eq!(kept.prompt, "Only fix typos.");
    }

    #[test]
    fn refuses_styles_that_break_the_rules() {
        let with = |extra: VoiceStyle| {
            let mut styles = VoiceStyle::builtin();
            styles.push(extra);
            styles
        };
        assert!(validate(&with(custom("mine", "")), "prompt").is_err());
        assert!(validate(&with(custom("bad id", "Mine")), "prompt").is_err());
        assert!(validate(&with(custom("prompt", "Again")), "prompt").is_err());
        let mut fake = custom("mine", "Mine");
        fake.is_builtin = true;
        assert!(validate(&with(fake), "prompt").is_err());
        let mut long = custom("mine", "Mine");
        long.prompt = "x".repeat(MAX_PROMPT_CHARS + 1);
        assert!(validate(&with(long), "prompt").is_err());
        let mut bell = custom("mine", "Mine");
        bell.prompt = "a\u{7}b".to_owned();
        assert!(validate(&with(bell), "prompt").is_err());
        let mut lines = custom("mine", "Mine");
        lines.prompt = "one\n\ttwo".to_owned();
        assert!(validate(&with(lines), "mine").is_ok());
        assert!(validate(&VoiceStyle::builtin(), "gone").is_err());
        assert!(validate(&VoiceStyle::builtin()[..2], "prompt").is_err());
        let many: Vec<VoiceStyle> = (0..MAX_STYLES)
            .map(|index| custom(&format!("s{index}"), "Mine"))
            .collect();
        let mut too_many = VoiceStyle::builtin();
        too_many.extend(many);
        assert!(validate(&too_many, "prompt").is_err());
    }
}
