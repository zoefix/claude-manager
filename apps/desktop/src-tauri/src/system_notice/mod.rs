//! System notifications for what the person should hear of even while the window is closed:
//! this Mac running short of files it can have open at once, a crew worker's quota nearly full,
//! a crew lead's question near or past its due time and a crew task long held in Claude Code's
//! terminal (daemon notices), and what needs them in 協作 while the app has no Dock icon to bounce
//! (`docs/desktop.md`〈系統通知〉).
//! The text follows the interface language. Only the installed app on macOS shows them; the
//! daemon never sends such a notice on Windows.

mod due;
#[cfg(target_os = "macos")]
mod macos;
mod terminal;
mod text;

use cm_model::Language;
use cm_proto::{Event, NoticeCode};

/// One notification. A later one with the same id takes the place of an earlier one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SystemNote {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) body: String,
}

/// Something of 協作 needs the person: `headline` is the window's reminder that names it.
#[cfg(target_os = "macos")]
pub(crate) fn needs_you(about: &str, headline: &str, language: Language) -> SystemNote {
    text::needs_you(about, headline, language)
}

/// What `event` asks to tell the person, if anything.
pub(crate) fn note_for(event: &Event, language: Language) -> Option<SystemNote> {
    let Event::Notice(notice) = event else {
        return None;
    };
    match notice.code {
        NoticeCode::OpenFilesLow => Some(text::open_files_low(&notice.params, language)),
        NoticeCode::CrewQuotaNearlyFull => Some(text::quota_nearly_full(&notice.params, language)),
        NoticeCode::CrewAskDue => Some(due::ask_due(&notice.params, language)),
        NoticeCode::CrewTerminalWaits => Some(terminal::terminal_waits(&notice.params, language)),
        _ => None,
    }
}

/// Whether this program may show system notifications: the installed app, not a self-test.
pub(crate) fn is_available(is_self_test: bool) -> bool {
    !is_self_test && cfg!(target_os = "macos") && cm_platform::is_installed_app()
}

pub(crate) fn show(note: SystemNote) {
    #[cfg(target_os = "macos")]
    macos::post(note);
    #[cfg(not(target_os = "macos"))]
    drop(note);
}

/// Clicking a notification brings the main window up, on 「協作」 for what needs the person there.
/// Before the page first paints it does nothing: the first paint shows the window anyway, and the page
/// would not hear where to go yet.
#[cfg(target_os = "macos")]
pub(crate) fn reveal_on_click<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let app = app.clone();
    macos::open_on_click(Box::new(move |id: &str| {
        if !crate::lifecycle::has_painted(&app) {
            return;
        }
        if id.starts_with(text::NEEDS_YOU_PREFIX) {
            crate::menu::open_team(&app);
        } else {
            crate::window::reveal(&app);
        }
    }));
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use cm_proto::Notice;

    use super::*;

    #[test]
    fn only_open_files_and_quota_notices_become_notifications() {
        let mut notice = Notice::new(NoticeCode::OpenFilesLow, None);
        notice.params = BTreeMap::from([
            ("percent".to_owned(), "87".to_owned()),
            ("open".to_owned(), "106903".to_owned()),
            ("limit".to_owned(), "122880".to_owned()),
            ("resumeBelow".to_owned(), "80".to_owned()),
            ("programs".to_owned(), "codex".to_owned()),
        ]);
        let note = note_for(&Event::Notice(notice), Language::En).unwrap();
        assert_eq!(note.id, text::OPEN_FILES_ID);
        assert!(note.body.contains("codex"), "{note:?}");
        let quota = Notice::new(NoticeCode::CrewQuotaNearlyFull, None);
        assert!(note_for(&Event::Notice(quota), Language::En).is_some());
        let other = Notice::new(NoticeCode::IdleStopped, None);
        assert_eq!(note_for(&Event::Notice(other), Language::En), None);
        assert_eq!(note_for(&Event::DaemonStopping, Language::En), None);
    }

    #[test]
    fn a_self_test_or_a_build_outside_the_app_shows_none() {
        assert!(!is_available(true));
        // Test programs run from the build folder, not an app bundle.
        assert!(!is_available(false));
    }
}
