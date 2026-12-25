//! `cm-hostctl guard`: the status icon and stop shortcut while accounts control this computer.
//!
//! The daemon writes one JSON line per change to stdin (`{"accounts":["Test1"]}`); a stop
//! request (menu item or shortcut) is written to stdout as `stop`. The guard ends when stdin
//! closes.

use std::io::{BufRead, Write};
use std::sync::mpsc;

use cm_model::Language;
use serde::Deserialize;

use crate::platform::{GuardView, PlatformError, run_guard};

#[derive(Deserialize)]
struct Update {
    accounts: Vec<String>,
}

pub(crate) fn run() -> Result<(), PlatformError> {
    let language =
        cm_platform::system_locale().map_or(Language::En, |locale| Language::from_locale(&locale));
    let (views, updates) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            let Ok(update) = serde_json::from_str::<Update>(&line) else {
                tracing::warn!("ignoring an unreadable guard update");
                continue;
            };
            if views.send(view(language, &update.accounts)).is_err() {
                break;
            }
        }
    });
    run_guard(
        updates,
        Box::new(|| {
            let mut stdout = std::io::stdout().lock();
            let _ = stdout.write_all(b"stop\n");
            let _ = stdout.flush();
        }),
    )
}

fn view(language: Language, accounts: &[String]) -> GuardView {
    let shortcut = if cfg!(windows) {
        "Ctrl+Alt+Shift+."
    } else {
        "⌃⌥⌘."
    };
    match language {
        Language::ZhTw => GuardView {
            status: format!("程式助手正在操作這台電腦（{}）", accounts.join("、")),
            stop_label: format!("全部停止（{shortcut}）"),
        },
        Language::ZhCn => GuardView {
            status: format!("编程助手正在操作这台电脑（{}）", accounts.join("、")),
            stop_label: format!("全部停止（{shortcut}）"),
        },
        Language::Ja => GuardView {
            status: format!(
                "コーディングアシスタントがこのコンピュータを操作中（{}）",
                accounts.join("、")
            ),
            stop_label: format!("すべて停止（{shortcut}）"),
        },
        Language::En => GuardView {
            status: format!(
                "A coding agent is controlling this computer ({})",
                accounts.join(", ")
            ),
            stop_label: format!("Stop all ({shortcut})"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_accounts_in_the_users_language() {
        let accounts = ["Test1".to_owned(), "Test2".to_owned()];
        let chinese = view(Language::ZhTw, &accounts);
        assert_eq!(chinese.status, "程式助手正在操作這台電腦（Test1、Test2）");
        assert!(chinese.stop_label.starts_with("全部停止"));
        let simplified = view(Language::ZhCn, &accounts);
        assert_eq!(
            simplified.status,
            "编程助手正在操作这台电脑（Test1、Test2）"
        );
        let japanese = view(Language::Ja, &accounts);
        assert!(japanese.stop_label.starts_with("すべて停止"));
        let english = view(Language::En, &accounts[..1]);
        assert_eq!(
            english.status,
            "A coding agent is controlling this computer (Test1)"
        );
    }
}
