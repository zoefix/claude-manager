//! The menu bar at the top of the screen, on macOS. Items for the interface's own actions go
//! to the window as `cm://menu`, where they run the same code as the keyboard shortcuts, under
//! the same rules (nothing happens behind an open dialog). The page sees a shortcut's keystroke
//! first; the menu only acts on keys the page leaves alone (see `keys`).
//!
//! Windows has no menu bar: the windows draw their own title bar, as on the Mac, and the page
//! answers every shortcut there. `handle` still runs the items of the menu bar extra.

mod actions;
#[cfg(any(not(windows), test))]
mod keys;
mod labels;

use cm_model::{Language, Provider};
use cm_proto::method::{DeskNoticeSetQuiet, InstanceStopAll};
use cm_proto::{DeskQuiet, SetDeskQuiet, StopAll};
#[cfg(not(windows))]
use tauri::menu::{
    AboutMetadataBuilder, Menu, MenuBuilder, MenuItem, MenuItemBuilder, Submenu, SubmenuBuilder,
};
use tauri::{AppHandle, Emitter, Manager, Runtime, Wry};

#[cfg(not(windows))]
use self::actions::WindowAction;
pub(crate) use self::actions::{MenuCommand, MenuRequest};
#[cfg(not(windows))]
use self::keys::{Keys, page_keys};
pub(crate) use self::labels::Label;
use crate::link::DaemonLink;
#[cfg(not(windows))]
use crate::native::NativeState;
use crate::{lifecycle, operated, window};

pub(crate) const MENU_EVENT: &str = "cm://menu";

/// Puts the menu bar in place, in `language`; again whenever the language changes.
pub(crate) fn install<R: Runtime>(app: &AppHandle<R>, language: Language) -> tauri::Result<()> {
    #[cfg(not(windows))]
    app.set_menu(build(app, language, false)?)?;
    #[cfg(windows)]
    let _ = (app, language);
    Ok(())
}

/// [`install`] for a linked window, without what is this computer's alone: sharing a folder of
/// it, and stopping every account.
pub(crate) fn install_for_linked_window<R: Runtime>(
    app: &AppHandle<R>,
    language: Language,
) -> tauri::Result<()> {
    #[cfg(not(windows))]
    app.set_menu(build(app, language, true)?)?;
    #[cfg(windows)]
    let _ = (app, language);
    Ok(())
}

/// Whether there is a closed conversation to open again; its item is gray otherwise.
pub(crate) fn set_can_reopen<R: Runtime>(app: &AppHandle<R>, can_reopen: bool) {
    #[cfg(not(windows))]
    if let Some(item) = page_item(app, WindowAction::ReopenTab)
        && let Err(error) = item.set_enabled(can_reopen)
    {
        tracing::warn!(%error, "could not update a menu item");
    }
    #[cfg(windows)]
    let _ = (app, can_reopen);
}

/// Whom ⌘T opens a conversation with, which its item says.
pub(crate) fn set_new_tab<R: Runtime>(app: &AppHandle<R>, provider: Provider) {
    #[cfg(not(windows))]
    if let Some(item) = page_item(app, WindowAction::ClaudeTab) {
        let language = app.state::<NativeState>().language();
        if let Err(error) = item.set_text(new_tab(provider).text(language)) {
            tracing::warn!(%error, "could not update a menu item");
        }
    }
    #[cfg(windows)]
    let _ = (app, provider);
}

/// What the item that opens a conversation with `provider` says.
#[cfg(any(not(windows), test))]
fn new_tab(provider: Provider) -> Label {
    match provider {
        Provider::Claude => Label::NewClaudeTab,
        Provider::Codex => Label::NewCodexTab,
    }
}

/// Whom an item that says `text`, in whatever language, opens a conversation with.
#[cfg(any(not(windows), test))]
fn opened_with(text: &str) -> Provider {
    let says = |provider: &Provider| {
        let label = new_tab(*provider);
        Language::ALL
            .iter()
            .any(|&language| label.text(language) == text)
    };
    Provider::ALL.into_iter().find(says).unwrap_or_default()
}

/// The menu bar's item for `action`, once there is a menu bar.
#[cfg(not(windows))]
fn page_item<R: Runtime>(app: &AppHandle<R>, action: WindowAction) -> Option<MenuItem<R>> {
    let menus = app.menu()?.items().ok()?;
    menus.iter().find_map(|menu| {
        let item = menu.as_submenu()?.get(action.name())?;
        item.as_menuitem().cloned()
    })
}

#[cfg(not(windows))]
fn build<R: Runtime>(
    app: &AppHandle<R>,
    language: Language,
    is_linked_window: bool,
) -> tauri::Result<Menu<R>> {
    let text = |label: Label| label.text(language);
    let item = |command: MenuCommand, label: Label, keys: Keys| {
        MenuItemBuilder::with_id(command.id(), text(label))
            .accelerator(keys.accelerator())
            .build(app)
    };
    let action = |action: WindowAction, label: Label| {
        item(MenuCommand::Window(action), label, page_keys(action))
    };
    let reopen = action(WindowAction::ReopenTab, Label::ReopenTab)?;
    // Gray until the page has something for it, and as it was in a menu bar this one replaces.
    let could_reopen = page_item(app, WindowAction::ReopenTab)
        .is_some_and(|item| item.is_enabled().unwrap_or(false));
    reopen.set_enabled(could_reopen)?;
    // Whom the page last named: the menu bar this one replaces says it, in its own language.
    let provider = page_item(app, WindowAction::ClaudeTab)
        .and_then(|item| item.text().ok())
        .map_or_else(Provider::default, |text| opened_with(&text));

    let about = AboutMetadataBuilder::new()
        .name(Some(app.package_info().name.clone()))
        .version(Some(app.package_info().version.to_string()))
        .icon(app.default_window_icon().cloned())
        .build();
    let mut app_menu = SubmenuBuilder::new(app, &app.package_info().name)
        .about_with_text(text(Label::About), Some(about))
        .separator()
        .item(&action(WindowAction::Settings, Label::Settings)?)
        .separator()
        .services_with_text(text(Label::Services))
        .separator()
        .hide_with_text(text(Label::Hide))
        .hide_others_with_text(text(Label::HideOthers))
        .show_all_with_text(text(Label::ShowAll))
        .separator()
        .item(&item(MenuCommand::Quit, Label::Quit, keys::QUIT)?);
    if !is_linked_window {
        app_menu = app_menu.item(&item(
            MenuCommand::QuitAndStopAll,
            Label::QuitAndStopAll,
            keys::QUIT_AND_STOP_ALL,
        )?);
    }
    let app_menu = app_menu.build()?;

    let mut file = SubmenuBuilder::new(app, text(Label::File))
        .item(&action(WindowAction::NewAccount, Label::NewAccount)?)
        .item(&action(WindowAction::ClaudeTab, new_tab(provider))?)
        .item(&action(WindowAction::ShellTab, Label::NewShellTab)?)
        .item(&reopen)
        .separator();
    if !is_linked_window {
        file = file
            .item(&action(WindowAction::ShareFolder, Label::ShareFolder)?)
            .separator();
    }
    let file = file
        .item(&action(WindowAction::CloseTab, Label::CloseTab)?)
        .item(&item(
            MenuCommand::CloseWindow,
            Label::CloseWindow,
            keys::CLOSE_WINDOW,
        )?)
        .build()?;

    let edit = SubmenuBuilder::new(app, text(Label::Edit))
        .undo_with_text(text(Label::Undo))
        .redo_with_text(text(Label::Redo))
        .separator()
        .cut_with_text(text(Label::Cut))
        .copy_with_text(text(Label::Copy))
        .paste_with_text(text(Label::Paste))
        .select_all_with_text(text(Label::SelectAll))
        .separator()
        .item(&action(WindowAction::Find, Label::Find)?)
        .item(&action(WindowAction::FindNext, Label::FindNext)?)
        .item(&action(WindowAction::FindPrevious, Label::FindPrevious)?)
        .separator()
        .item(&action(WindowAction::Clear, Label::ClearTerminal)?)
        .build()?;

    let view = SubmenuBuilder::new(app, text(Label::View))
        .item(&action(WindowAction::Overview, Label::Overview)?)
        .item(&action(WindowAction::Sidebar, Label::ToggleSidebar)?)
        .separator()
        .item(&action(WindowAction::FontBigger, Label::BiggerText)?)
        .item(&action(WindowAction::FontSmaller, Label::SmallerText)?)
        .item(&action(WindowAction::FontReset, Label::ActualSize)?)
        .separator()
        .fullscreen_with_text(text(Label::FullScreen))
        .build()?;

    let account = SubmenuBuilder::new(app, text(Label::Account))
        .item(&action(WindowAction::Start, Label::StartAccount)?)
        .item(&action(WindowAction::Stop, Label::StopAccount)?)
        .separator()
        .item(&action(WindowAction::PreviousTab, Label::PreviousTab)?)
        .item(&action(WindowAction::NextTab, Label::NextTab)?)
        .build()?;

    MenuBuilder::new(app)
        .items(&[&app_menu, &file, &edit, &view, &account])
        .item(&window_menu(app, language)?)
        .build()
}

#[cfg(not(windows))]
fn window_menu<R: Runtime>(app: &AppHandle<R>, language: Language) -> tauri::Result<Submenu<R>> {
    let text = |label: Label| label.text(language);
    SubmenuBuilder::new(app, text(Label::Window))
        .minimize_with_text(text(Label::Minimize))
        .maximize_with_text(text(Label::Zoom))
        .separator()
        .bring_all_to_front_with_text(text(Label::BringAllToFront))
        .build()
}

/// Runs a clicked item of the menu bar or of the menu bar extra.
pub(crate) fn handle(app: &AppHandle<Wry>, id: &str) {
    let Some(command) = MenuCommand::parse(id) else {
        tracing::debug!(id, "ignoring an unknown menu item");
        return;
    };
    match command {
        MenuCommand::Window(action) => forward(app, action.name(), None),
        MenuCommand::OpenAccount(slot) => forward(app, "openAccount", Some(slot)),
        MenuCommand::OpenPhoneSettings
        | MenuCommand::OpenPhoneNotice
        | MenuCommand::OpenPhoneTerminals => {
            forward(app, actions::OPEN_PHONE_SETTINGS, None);
        }
        MenuCommand::OpenTeam => forward(app, actions::OPEN_TEAM, None),
        MenuCommand::EndSession => operated::end_current(app),
        MenuCommand::Quiet(until) => set_quiet(app, until),
        MenuCommand::OpenApp => window::reveal(app),
        MenuCommand::StopAll => stop_all(app),
        MenuCommand::CloseWindow => window::hide(app),
        MenuCommand::Quit => lifecycle::request_quit(app, false),
        MenuCommand::QuitAndStopAll => lifecycle::request_quit(app, true),
    }
}

/// The window acts on menu items even when hidden, so it is brought up first.
pub(crate) fn forward<R: Runtime>(app: &AppHandle<R>, action: &'static str, slot: Option<u32>) {
    window::reveal(app);
    if let Err(error) = app.emit_to(window::MAIN, MENU_EVENT, MenuRequest { action, slot }) {
        tracing::warn!(%error, action, "could not pass a menu item to the window");
    }
}

fn stop_all<R: Runtime>(app: &AppHandle<R>) {
    let link = app.state::<DaemonLink>().inner().clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = link
            .call_typed::<InstanceStopAll>(StopAll { force: false })
            .await
        {
            tracing::warn!(code = %error.code, error = %error.message, "could not stop every account");
        }
    });
}

/// The extra's row follows the preferences, so it says what came of this.
fn set_quiet<R: Runtime>(app: &AppHandle<R>, until: Option<DeskQuiet>) {
    let link = app.state::<DaemonLink>().inner().clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = link
            .call_typed::<DeskNoticeSetQuiet>(SetDeskQuiet { until })
            .await
        {
            tracing::warn!(code = %error.code, error = %error.message, "could not change whether notices are quiet");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A menu bar in another language reads off the one it replaces whom ⌘T opens.
    #[test]
    fn the_item_for_a_new_conversation_says_whom_it_is_with() {
        for provider in Provider::ALL {
            for &language in Language::ALL {
                let text = new_tab(provider).text(language);
                assert!(text.contains(provider.name()), "{text}");
                assert_eq!(opened_with(text), provider, "{text}");
            }
        }
        assert_eq!(opened_with(""), Provider::Claude);
    }
}
