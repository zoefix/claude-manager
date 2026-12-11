use cm_model::{Preferences, ShortcutPreferences};
use cm_proto::{ApiError, Event, PreferencesPatch, ResourcesPatch};

use crate::daemon::Daemon;
use crate::errors::api;
use crate::sharing;

pub(crate) fn get(daemon: &Daemon) -> Preferences {
    daemon.preferences.borrow().clone()
}

pub(crate) async fn update(
    daemon: &Daemon,
    patch: PreferencesPatch,
) -> Result<Preferences, ApiError> {
    let is_sharing_changed = patch.share_with_mac.is_some() || patch.conversation_sync.is_some();
    // Read, change, and save in one store call so concurrent updates cannot lose each other.
    let updated = daemon
        .store
        .call(move |store| {
            let mut preferences = store.load_preferences()?;
            apply(&mut preferences, patch);
            if let Err(error) = preferences.validate() {
                return Ok(Err(api(error)));
            }
            store.save_preferences(&preferences)?;
            Ok(Ok(preferences))
        })
        .await??;
    publish(daemon, &updated);
    if is_sharing_changed {
        sharing::sync(daemon).await;
    }
    Ok(updated)
}

/// Records where the terminal commands are installed, or that they are not.
pub(crate) async fn replace_shortcuts(
    daemon: &Daemon,
    shortcuts: Option<ShortcutPreferences>,
) -> Result<Preferences, ApiError> {
    let dir_of = |shortcuts: Option<&ShortcutPreferences>| shortcuts.map(|s| s.dir.clone());
    let previous = dir_of(daemon.preferences.borrow().shortcuts.as_ref());
    let updated = daemon
        .store
        .call(move |store| {
            let mut preferences = store.load_preferences()?;
            preferences.shortcuts = shortcuts;
            if let Err(error) = preferences.validate() {
                return Ok(Err(api(error)));
            }
            store.save_preferences(&preferences)?;
            Ok(Ok(preferences))
        })
        .await??;
    publish(daemon, &updated);
    // The folder holding the commands may never be shared: a shared folder that now holds
    // it, or lies inside it, is taken away from Linux.
    if dir_of(updated.shortcuts.as_ref()) != previous {
        sharing::sync(daemon).await;
    }
    Ok(updated)
}

/// Records the wallpaper's version, which only `wallpaper.*` and `system.reset` change.
/// Windows hear of it through [`announce`], once the picture is in place.
pub(crate) async fn record_wallpaper(
    daemon: &Daemon,
    version: Option<String>,
) -> Result<(), ApiError> {
    daemon
        .store
        .call(move |store| {
            let mut preferences = store.load_preferences()?;
            preferences.wallpaper.version = version;
            if let Err(error) = preferences.validate() {
                return Ok(Err(api(error)));
            }
            store.save_preferences(&preferences)?;
            Ok(Ok(()))
        })
        .await?
}

/// Tells every window the stored preferences.
pub(crate) async fn announce(daemon: &Daemon) -> Result<Preferences, ApiError> {
    let preferences = daemon.store.call(|store| store.load_preferences()).await?;
    publish(daemon, &preferences);
    Ok(preferences)
}

fn publish(daemon: &Daemon, preferences: &Preferences) {
    daemon.preferences.send_replace(preferences.clone());
    daemon
        .events
        .publish(Event::PrefsChanged(Box::new(preferences.clone())));
}

fn apply(preferences: &mut Preferences, patch: PreferencesPatch) {
    let PreferencesPatch {
        language,
        appearance,
        idle_stop_minutes,
        quit_behavior,
        menu_bar,
        hide_icon_in_background,
        desktop_icon_avatar,
        desktop_icon_avatar_hidden,
        terminal,
        default_resources,
        share_with_mac,
        conversation_sync,
        conversation_sync_introduced,
        copy_from_linux,
        onboarding_done,
        wallpaper,
        voice,
    } = patch;
    set(&mut preferences.language, language);
    set(&mut preferences.appearance, appearance);
    set(&mut preferences.idle_stop_minutes, idle_stop_minutes);
    set(&mut preferences.quit_behavior, quit_behavior);
    set(&mut preferences.menu_bar, menu_bar);
    set(
        &mut preferences.hide_icon_in_background,
        hide_icon_in_background,
    );
    // The menu bar extra is the way back while the Dock icon is hidden, so neither goes
    // without the other; turning the extra off wins over a patch that asks for both.
    if menu_bar == Some(false) {
        preferences.hide_icon_in_background = false;
    } else if hide_icon_in_background == Some(true) {
        preferences.menu_bar = true;
    }
    set(&mut preferences.desktop_icon_avatar, desktop_icon_avatar);
    set(
        &mut preferences.desktop_icon_avatar_hidden,
        desktop_icon_avatar_hidden,
    );
    set(&mut preferences.terminal.font_size, terminal.font_size);
    set(&mut preferences.terminal.theme, terminal.theme);
    set(
        &mut preferences.terminal.screen_reader,
        terminal.screen_reader,
    );
    apply_resources(&mut preferences.default_resources, default_resources);
    set(&mut preferences.share_with_mac, share_with_mac);
    set(&mut preferences.conversation_sync, conversation_sync);
    set(
        &mut preferences.conversation_sync_introduced,
        conversation_sync_introduced,
    );
    set(&mut preferences.copy_from_linux, copy_from_linux);
    set(&mut preferences.onboarding_done, onboarding_done);
    set(&mut preferences.wallpaper.dim, wallpaper.dim);
    set(&mut preferences.wallpaper.blur, wallpaper.blur);
    set(&mut preferences.wallpaper.fit, wallpaper.fit);
    set(
        &mut preferences.voice,
        voice.map(cm_model::VoicePreferences::normalized),
    );
}

pub(crate) fn apply_resources(resources: &mut cm_model::Resources, patch: ResourcesPatch) {
    set(&mut resources.cpus, patch.cpus);
    set(&mut resources.memory_mib, patch.memory_mib);
    set(&mut resources.disk_gib, patch.disk_gib);
}

fn set<T>(target: &mut T, value: Option<T>) {
    if let Some(value) = value {
        *target = value;
    }
}

#[cfg(test)]
mod tests {
    use cm_model::{InstanceId, WallpaperFit};
    use serde_json::json;

    use super::*;

    #[test]
    fn a_patch_changes_how_the_wallpaper_shows_but_never_which_it_is() {
        let mut preferences = Preferences::default();
        preferences.wallpaper.version = Some("0123456789abcdef".into());
        let patch: PreferencesPatch = serde_json::from_value(json!({
            "wallpaper": {"version": "fedcba9876543210", "dim": 55, "fit": "fit"}
        }))
        .unwrap();
        apply(&mut preferences, patch);
        assert_eq!(
            preferences.wallpaper.version.as_deref(),
            Some("0123456789abcdef")
        );
        assert_eq!(preferences.wallpaper.dim, 55);
        assert_eq!(preferences.wallpaper.blur, 20, "left alone");
        assert_eq!(preferences.wallpaper.fit, WallpaperFit::Fit);
    }

    fn patched(preferences: &mut Preferences, patch: serde_json::Value) {
        apply(preferences, serde_json::from_value(patch).unwrap());
    }

    #[test]
    fn hiding_the_app_icon_brings_the_menu_bar_extra_along() {
        let mut preferences = Preferences {
            menu_bar: false,
            ..Preferences::default()
        };
        patched(&mut preferences, json!({"hideIconInBackground": true}));
        assert!(preferences.hide_icon_in_background);
        assert!(preferences.menu_bar, "the way back to a closed window");
        patched(&mut preferences, json!({}));
        assert!(preferences.hide_icon_in_background, "left alone");
        patched(&mut preferences, json!({"hideIconInBackground": false}));
        assert!(!preferences.hide_icon_in_background);
        assert!(preferences.menu_bar, "stays on");
    }

    #[test]
    fn turning_the_menu_bar_extra_off_brings_the_app_icon_back() {
        let mut preferences = Preferences::default();
        patched(&mut preferences, json!({"hideIconInBackground": true}));
        patched(&mut preferences, json!({"menuBar": false}));
        assert!(!preferences.menu_bar);
        assert!(!preferences.hide_icon_in_background);

        patched(
            &mut preferences,
            json!({"hideIconInBackground": true, "menuBar": false}),
        );
        assert!(!preferences.menu_bar, "turning it off wins");
        assert!(!preferences.hide_icon_in_background);
    }

    #[test]
    fn a_patch_takes_the_avatar_off_claude_desktops_icons_and_puts_it_back() {
        let mut preferences = Preferences::default();
        patched(&mut preferences, json!({"desktopIconAvatar": false}));
        assert!(!preferences.desktop_icon_avatar);
        patched(&mut preferences, json!({"menuBar": true}));
        assert!(!preferences.desktop_icon_avatar, "left alone");
        patched(&mut preferences, json!({"desktopIconAvatar": true}));
        assert!(preferences.desktop_icon_avatar);
    }

    #[test]
    fn a_patch_replaces_the_whole_set_of_accounts_without_an_avatar() {
        let (first, second) = (InstanceId::generate(), InstanceId::generate());
        let mut preferences = Preferences::default();
        patched(
            &mut preferences,
            json!({"desktopIconAvatarHidden": [first, second]}),
        );
        assert_eq!(preferences.desktop_icon_avatar_hidden.len(), 2);
        patched(&mut preferences, json!({"desktopIconAvatar": false}));
        assert_eq!(
            preferences.desktop_icon_avatar_hidden.len(),
            2,
            "left alone"
        );
        patched(
            &mut preferences,
            json!({"desktopIconAvatarHidden": [second]}),
        );
        assert_eq!(preferences.desktop_icon_avatar_hidden, [second].into());
        patched(&mut preferences, json!({"desktopIconAvatarHidden": []}));
        assert!(preferences.desktop_icon_avatar_hidden.is_empty());
    }
}
