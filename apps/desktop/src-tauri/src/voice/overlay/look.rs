//! The capsule page's language and appearance, given in its address: `lang` always, `theme`
//! only when the person chose light or dark (otherwise the page follows the system's).

use cm_model::{Appearance, Language, LanguagePreference, Preferences};
use tauri::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Look {
    language: Language,
    appearance: Appearance,
}

impl Look {
    pub(crate) fn of(preferences: &Preferences) -> Self {
        Self {
            language: crate::native::system_language(preferences.language),
            appearance: preferences.appearance,
        }
    }

    pub(crate) fn query(self) -> String {
        let theme = match self.appearance {
            Appearance::Light => "&theme=light",
            Appearance::Dark => "&theme=dark",
            Appearance::System => "",
        };
        format!("lang={}{theme}", self.language.as_str())
    }

    /// `url` with this look's query in place of its own.
    pub(crate) fn applied_to(self, url: &Url) -> Url {
        let mut url = url.clone();
        url.set_query(Some(&self.query()));
        url
    }
}

impl Default for Look {
    fn default() -> Self {
        Self {
            language: crate::native::system_language(LanguagePreference::System),
            appearance: Appearance::System,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(language: LanguagePreference, appearance: Appearance) -> Look {
        Look::of(&Preferences {
            language,
            appearance,
            ..Preferences::default()
        })
    }

    #[test]
    fn names_the_language_and_a_chosen_appearance() {
        assert_eq!(
            look(LanguagePreference::ZhTw, Appearance::Dark).query(),
            "lang=zh-TW&theme=dark"
        );
        assert_eq!(
            look(LanguagePreference::Ja, Appearance::Light).query(),
            "lang=ja&theme=light"
        );
        // The system's appearance is the page's own to follow.
        assert_eq!(
            look(LanguagePreference::ZhCn, Appearance::System).query(),
            "lang=zh-CN"
        );
    }

    #[test]
    fn replaces_the_query_of_the_page_it_reloads() {
        let page = Url::parse("tauri://localhost/capsule.html?lang=en&theme=light").unwrap();
        let reloaded = look(LanguagePreference::ZhTw, Appearance::System).applied_to(&page);
        assert_eq!(
            reloaded.as_str(),
            "tauri://localhost/capsule.html?lang=zh-TW"
        );
    }
}
