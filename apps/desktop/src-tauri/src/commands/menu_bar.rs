//! What the window tells the menu bar.

use cm_model::Provider;
use tauri::AppHandle;

use crate::menu;

/// Whether the account on screen has a closed conversation to open again.
#[tauri::command]
pub(crate) fn menu_can_reopen(app: AppHandle, can_reopen: bool) {
    menu::set_can_reopen(&app, can_reopen);
}

/// Whom a new conversation of the account on screen is with.
#[tauri::command]
pub(crate) fn menu_new_tab(app: AppHandle, provider: Provider) {
    menu::set_new_tab(&app, provider);
}
