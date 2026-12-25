//! Assembles the app: plugins, state, commands, the menu bar, and the run loop.

use std::process::ExitCode;

use cm_client::{ConnectOptions, Replace};
use cm_model::Profile;
use cm_proto::ClientKind;
use tauri::webview::PageLoadEvent;
use tauri::{App, AppHandle, Emitter, EventTarget, Manager, WindowEvent, Wry};
#[cfg(target_os = "macos")]
use tauri_plugin_autostart::MacosLauncher;
use tauri_plugin_window_state::StateFlags;

use crate::commands::dropped::{self, DroppedPaths};
use crate::commands::{
    app, attention, daemon, host, hypervisor, licenses, menu_bar, recovery, streams,
};
use crate::desktop::{self, DesktopSessions};
use crate::link::DaemonLink;
use crate::linked_window::{self, Asked};
use crate::native::NativeState;
use crate::paths::ShellPaths;
use crate::streams::chat::ChatWatches;
use crate::streams::logs::LogTails;
use crate::streams::terminal::Terminals;
#[cfg(windows)]
use crate::system_menu;
#[cfg(target_os = "macos")]
use crate::system_notice;
use crate::{
    browser_chrome, dock, editor, lifecycle, logging, menu, native, navigation, notice_window,
    operated, plugin_ui, selftest, update, voice, window,
};

const CONNECTION_EVENT: &str = "cm://connection";

pub(crate) fn run() -> ExitCode {
    // Before anything reaches for a background service, which a linked window never starts.
    let asked = linked_window::asked(std::env::args_os());
    if asked != Asked::Nothing {
        cm_platform::enter_linked_window();
    }
    // Before WebView2 and the log create the data folder: started elevated, it would belong to
    // the Administrators group, and the daemon accepts only the person's own.
    #[cfg(windows)]
    let owner = cm_platform::own_new_files();
    let context = tauri::generate_context!();
    // The same program is each account's desktop helper app on macOS (`desktop::helper`).
    #[cfg(target_os = "macos")]
    match desktop::helper::start() {
        desktop::helper::Start::Host(launch) => return desktop::helper::run(context, launch),
        desktop::helper::Start::OpenMain => return desktop::helper::open_main(),
        desktop::helper::Start::Main => {}
    }
    match asked {
        Asked::Nothing => {}
        Asked::Window(id) => return linked_window::run(context, &id),
        Asked::Malformed => {
            eprintln!("Claude Manager opens linked windows by itself, each by its id");
            return ExitCode::from(2);
        }
    }
    // The login item is a LaunchAgent named after the identifier, so the development and
    // release builds never share one.
    let login_item_name = context.config().identifier.clone();
    let paths = ShellPaths::from_env();
    // The data folder's socket leads to a daemon on another computer, only ever connected to.
    let is_remote = cm_client::is_remote_daemon();
    let self_test = selftest::requested();
    // The login item starts the app out of the Dock until the first show settles whether it
    // stays in the background (`lifecycle`, `dock`).
    let is_login_launch = self_test.is_none() && lifecycle::is_login_launch(std::env::args_os());
    // The background service opened the app for a small window alone.
    let is_background_launch =
        self_test.is_none() && lifecycle::is_background_launch(std::env::args_os());
    // Desktop windows take their size from Linux, and their labels come back each run; the
    // voice capsule is placed under the pointer each time, and a floating window or the notice
    // window in its corner.
    let mut window_state = tauri_plugin_window_state::Builder::new()
        .with_state_flags(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED)
        .with_filter(|label| {
            !desktop::is_desktop_window(label)
                && !voice::is_capsule(label)
                && !plugin_ui::is_floating(label)
                && !notice_window::is_notice(label)
        });
    if let Some(file) = &paths.window_state {
        window_state = window_state.with_filename(file.to_string_lossy());
    }
    // One app per data folder: a self-test, a run with a data folder of its own (never the
    // installed app), or one for another computer's daemon, runs beside the installed app
    // instead of handing over to it, and leaves the installed app's old site data alone.
    let is_standalone = self_test.is_some() || paths.is_separate() || is_remote;
    let gate = update::LaunchGate::decide(is_standalone);
    let mut builder = tauri::Builder::default();
    if !is_standalone {
        // First, so a second launch hands over to this one before anything else starts.
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            #[cfg(windows)]
            if desktop::open_relaunched(app, &args) {
                return;
            }
            // What a small window needs is here already.
            if lifecycle::is_background_launch(&args) {
                return;
            }
            // The login item finding the app running leaves it where it is in the background.
            if lifecycle::is_login_launch(&args) && dock::starts_in_background(app, true) {
                return;
            }
            // A refused launch makes way for a copy that may start.
            if !update::gate::hand_over_to_launch(app, &args, &cwd) {
                window::reveal(app);
            }
        }));
    }
    match &self_test {
        // Hidden, and leaving the window position alone.
        Some(test) => builder = builder.plugin(selftest::announce(test)),
        None => builder = builder.plugin(window_state.build()),
    }
    // Never take focus at launch: LaunchServices brings the app forward when the person opens
    // it, and a login item or `open -g` launch should stay in the background.
    #[cfg(target_os = "macos")]
    let builder = builder
        .activate_ignoring_other_apps(false)
        .manage(dock::DockIcon::new(self_test.is_none(), is_login_launch));
    #[cfg(target_os = "macos")]
    let builder = if is_background_launch {
        builder.plugin(crate::on_top::quiet::out_of_the_way())
    } else {
        builder
    };
    let autostart = tauri_plugin_autostart::Builder::new().app_name(login_item_name);
    #[cfg(target_os = "macos")]
    let autostart = autostart
        .macos_launcher(MacosLauncher::LaunchAgent)
        .arg(lifecycle::LOGIN_ITEM_FLAG);
    // Large frames reach a Windows page in WebView2 shared memory (`desktop::shared_frames`).
    #[cfg(windows)]
    let builder = builder
        .manage(desktop::shared_frames::SharedFrames::from_env())
        .channel_interceptor(desktop::shared_frames::intercept);
    // Logs WebView2's failed processes, and tells its pages when their window leaves the screen:
    // wry and Tauri leave both unheard.
    #[cfg(windows)]
    let builder = builder
        .plugin(crate::webview_failure::plugin())
        .plugin(crate::page_sight::plugin());
    let built = builder
        .plugin(logging::plugin(paths.log_dir.clone(), logging::MAIN_FILE))
        .plugin(navigation::guard())
        .plugin(plugin_ui::plugin())
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(autostart.build())
        .manage(gate)
        .manage(
            lifecycle::Lifecycle::new(self_test.is_some(), is_login_launch)
                .opened_in_background(is_background_launch),
        )
        .manage(NativeState::new(self_test.is_some()))
        .manage(operated::Operated::default())
        .manage(Terminals::new())
        .manage(LogTails::new())
        .manage(ChatWatches::new())
        .manage(DroppedPaths::default())
        .manage(DesktopSessions::new())
        .manage(desktop::PendingPages::default())
        .manage(desktop::DesktopIcons::default())
        .manage(linked_window::parent::LinkedWindows::default())
        .manage(notice_window::NoticeWindow::default())
        .manage(notice_window::Opening::default())
        .invoke_handler(tauri::generate_handler![
            daemon::rpc,
            daemon::events_subscribe,
            daemon::connection_state,
            recovery::daemon_restart,
            recovery::logs_reveal,
            recovery::diagnostics_collect,
            licenses::licenses_open,
            streams::terminal_open,
            streams::terminal_write,
            streams::terminal_image,
            streams::terminal_clipboard_image,
            streams::terminal_resize,
            streams::terminal_take_size,
            streams::terminal_ack,
            streams::terminal_close,
            streams::ssh_terminal_open,
            streams::logs_open,
            streams::logs_close,
            streams::chat_watch_open,
            streams::chat_watch_ack,
            streams::chat_watch_close,
            app::app_ready,
            app::app_quit,
            app::app_quit_heard,
            app::window_show,
            attention::attention_badge,
            attention::attention_request,
            menu_bar::menu_can_reopen,
            menu_bar::menu_new_tab,
            host::folder_pick,
            host::ssh_key_pick,
            host::avatar_pick,
            host::backup_pick,
            host::backup_destination,
            host::image_save,
            host::image_copy,
            dropped::dropped_image_read,
            dropped::dropped_file_read,
            host::account_archive_pick,
            host::account_archive_destination,
            host::reveal_path,
            host::open_external,
            editor::open_in_editor,
            editor::picture::shared_image_read,
            host::open_system_settings,
            host::clipboard_write,
            host::autostart_get,
            host::autostart_set,
            host::voice_over_running,
            hypervisor::enable_hypervisor_platform,
            hypervisor::restart_windows,
            update::update_install,
            update::update_outcome,
            update::app_move_to_applications,
            update::app_location,
            update::gate::app_launch_blocked,
            update::gate::app_launch_blocked_service,
            desktop::commands::desktop_open,
            desktop::elsewhere::commands::desktop_take_over,
            desktop::elsewhere::commands::desktop_dismiss,
            desktop::commands::desktop_close,
            desktop::commands::desktop_statuses,
            desktop::commands::desktop_window_attach,
            desktop::commands::desktop_frame_done,
            desktop::shared_frames::command::desktop_frame_fallback,
            desktop::commands::desktop_input,
            desktop::commands::desktop_paste,
            desktop::commands::desktop_window_command,
            desktop::sound::commands::desktop_sound_attach,
            desktop::sound::commands::desktop_sound_report,
            desktop::sound::commands::desktop_sound_mute,
            desktop::picker::commands::desktop_picker_places,
            desktop::picker::commands::desktop_picker_list,
            desktop::picker::commands::desktop_picker_linux_list,
            desktop::picker::commands::desktop_picker_make_folder,
            desktop::picker::commands::desktop_picker_browse,
            desktop::picker::commands::desktop_picker_answer,
            desktop::commands::desktop_end_grant,
            linked_window::commands::linked_window_info,
            linked_window::commands::linked_window_end,
            plugin_ui::commands::plugin_frame_url,
            plugin_ui::commands::plugin_window_open,
            plugin_ui::commands::plugin_window_feed,
            plugin_ui::commands::plugin_window_call,
            plugin_ui::commands::plugin_window_ready,
            plugin_ui::commands::plugin_window_drag,
            plugin_ui::commands::plugin_window_close,
            plugin_ui::commands::plugin_window_end_grant,
            notice_window::commands::notice_window_feed,
            notice_window::commands::notice_window_layout,
            notice_window::commands::notice_window_keyboard,
            notice_window::commands::notice_window_open,
            notice_window::commands::notice_window_call,
            notice_window::commands::notice_open_take,
            voice::commands::voice_toggle,
            voice::commands::voice_cancel,
            voice::commands::voice_state,
            voice::commands::voice_permissions,
            voice::commands::voice_request_permission,
            voice::commands::voice_suspend_hotkey,
        ])
        .on_menu_event(|app, event| menu::handle(app, event.id().as_ref()))
        // A desktop window without a helper app counts as the app on screen too.
        .on_window_event(|window, event| {
            if matches!(event, WindowEvent::Destroyed | WindowEvent::Focused(true)) {
                dock::refresh(window.app_handle());
            }
            if matches!(event, WindowEvent::Destroyed) {
                desktop::window_closed(window.app_handle(), window.label());
            }
        })
        .on_window_event(dropped::on_window_event)
        .on_page_load(|webview, payload| {
            // A page that loads again has lost the views its streams fed; other windows keep
            // theirs.
            if payload.event() == PageLoadEvent::Started {
                crate::streams::close_window_streams(webview.app_handle(), webview.label());
                desktop::page_started(webview.app_handle(), webview.label());
            }
        })
        .setup(move |app| setup(app, is_remote))
        .build(context);
    match built {
        #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
        Ok(mut app) => {
            #[cfg(windows)]
            if let Err(error) = owner {
                tracing::warn!(%error, "could not own new files");
            }
            // No Dock icon and no menu bar of its own while a self-test runs, nor while a login
            // launch has not shown its window (`dock::before_show` brings them).
            #[cfg(target_os = "macos")]
            if self_test.is_some() || is_login_launch {
                app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            }
            app.run(|app, event| {
                // Opened again after Finder moved this refused app into Applications.
                #[cfg(target_os = "macos")]
                if matches!(event, tauri::RunEvent::Reopen { .. }) && update::gate::reopened(app) {
                    return;
                }
                if matches!(event, tauri::RunEvent::Exit) {
                    notice_window::farewell(app);
                    plugin_ui::floating::farewell(app);
                    linked_window::parent::end_all(app);
                    voice::shut_down();
                    desktop::shut_down(app);
                }
                lifecycle::on_run_event(app, &event);
            });
            ExitCode::SUCCESS
        }
        Err(error) => {
            tracing::error!(%error, "Claude Manager could not start");
            eprintln!("Claude Manager could not start: {error}");
            ExitCode::FAILURE
        }
    }
}

fn setup(app: &mut App<Wry>, is_remote: bool) -> Result<(), Box<dyn std::error::Error>> {
    cm_client::warn_about_ignored_overrides();
    let handle = app.handle().clone();
    let is_blocked = handle.state::<update::LaunchGate>().is_blocked();
    let is_development_on_installed_service =
        cfg!(debug_assertions) && matches!(cm_platform::profile_from_env(), Ok(Profile::Prod));
    let defaults = ConnectOptions::from_env(ClientKind::Gui)
        .map_err(|error| format!("cannot locate the background service: {}", error.message))?;
    let options = link_options(
        defaults,
        is_blocked || is_remote,
        is_development_on_installed_service,
    );
    // Keychain prompts are macOS's; elsewhere nothing writes the note.
    let link = DaemonLink::new(options, cm_client::Paths::from_env().ok(), is_remote);
    let listener = handle.clone();
    link.add_listener(move |event| native::on_link_event(&listener, event));
    desktop::icon_store::follow(&handle, &link);
    desktop::sound::follow(&link);
    plugin_ui::follow(&handle, &link);
    // Who else operates this computer, for what the app shows outside the main window.
    operated::follow(&handle, &link);
    native::follow_operator(&handle);
    plugin_ui::follow_operator(&handle);
    // Not in a self-test, whose window nobody is to see.
    if selftest::requested().is_none() {
        notice_window::follow(&handle, &link);
    }
    // An account's Google Chrome, when the daemon wants it seen; another computer's daemon wants
    // it seen there, by that computer's app.
    if !is_remote {
        desktop::wanted::follow(&handle, &link);
    }
    app.manage(link.clone());

    let language = handle.state::<NativeState>().language();
    menu::install(&handle, language)?;
    window::disable_automatic_tabbing();
    // Nothing below can fail. An update's helper waits for this version to report that it
    // runs, refused or not: a refused launch did start, and without the report an older helper
    // would put the previous version back under its window.
    update::report_launched();
    if is_blocked {
        // Outside the Applications folder nothing starts: no background service, no login item;
        // the window only offers to move the app, and closing it quits.
        if let Some(main) = window::main_window(&handle) {
            window::quit_on_close(&main);
        }
        lifecycle::reveal_without_first_paint(&handle);
        tracing::info!(version = %handle.package_info().version, "Claude Manager started outside the Applications folder");
        return Ok(());
    }
    lifecycle::keep_daemon_on_quit();
    #[cfg(target_os = "macos")]
    {
        if handle.state::<NativeState>().answers_old_notices() {
            system_notice::open_on_click(&handle);
        }
        host::renew_login_item(&handle);
    }
    if let Some(main) = window::main_window(&handle) {
        window::hide_on_close(&main);
        browser_chrome::tame(&main);
        #[cfg(windows)]
        system_menu::keep_keys_out(&main);
    }

    // Before the link: its first snapshot may already want an app shown.
    #[cfg(target_os = "macos")]
    {
        let run_dir = cm_client::Paths::from_env()
            .ok()
            .map(|paths| paths.run_dir());
        app.manage(desktop::helper::DesktopHelpers::new(run_dir));
    }
    // Not in a self-test, which runs beside the app the person uses: one keyboard hook.
    if selftest::requested().is_none() {
        voice::start(&handle, &link);
    }
    link.start();
    forward_connection_state(&handle, &link);
    #[cfg(target_os = "macos")]
    desktop::helper::DesktopHelpers::discover(&handle);
    desktop::open_development_session(&handle);
    #[cfg(windows)]
    desktop::open_relaunched(&handle, &std::env::args().collect::<Vec<_>>());
    lifecycle::reveal_without_first_paint(&handle);
    tracing::info!(version = %handle.package_info().version, "Claude Manager started");
    Ok(())
}

/// How the app reaches its daemon. Opening the app after an update switches to the new
/// background service, even when that stops running accounts: an outdated one can no longer
/// read the Keychain. A development build pointed at the installed app's service must never stop
/// it, and an app that `only_connects` (a refused launch, or one whose daemon runs on another
/// computer) never starts or replaces one at all.
pub(crate) fn link_options(
    defaults: ConnectOptions,
    only_connects: bool,
    is_development_on_installed_service: bool,
) -> ConnectOptions {
    if only_connects {
        return ConnectOptions {
            daemon_program: None,
            replace: Replace::Never,
            ..defaults
        };
    }
    ConnectOptions {
        replace: if is_development_on_installed_service {
            Replace::Never
        } else {
            Replace::Always
        },
        ..defaults
    }
}

/// Tells the app's windows whenever the connection to the daemon changes.
pub(crate) fn forward_connection_state(app: &AppHandle, link: &DaemonLink) {
    let mut states = link.watch_state();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        while states.changed().await.is_ok() {
            let state = states.borrow_and_update().clone();
            let sent = app.emit_filter(CONNECTION_EVENT, &state, |target| match target {
                EventTarget::Window { label }
                | EventTarget::Webview { label }
                | EventTarget::WebviewWindow { label } => navigation::is_app_window(label),
                _ => false,
            });
            if let Err(error) = sent {
                tracing::debug!(%error, "could not tell the windows about the connection");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    const SHELL: &str = include_str!("shell.rs");

    /// The body of `fn setup`.
    fn setup() -> &'static str {
        let start = SHELL.find("fn setup(").unwrap();
        let end = start + SHELL[start..].find("\n}\n").unwrap();
        &SHELL[start..end]
    }

    /// Read from the source, since the mock runtime delivers no window events: no test can drop
    /// a file on one of its windows. Heard any other way, no drop is kept and the page can read
    /// nothing that was dropped.
    #[test]
    fn drops_on_the_main_window_are_heard_as_window_events() {
        let app = &SHELL[..SHELL.find("#[cfg(test)]").unwrap()];
        assert!(
            app.contains(".on_window_event(dropped::on_window_event)"),
            "Tauri reports a drop on the main window to window handlers only"
        );
    }

    #[test]
    fn a_refused_launch_still_reports_that_it_runs() {
        let setup = setup();
        let reported = setup.find("update::report_launched();").unwrap();
        let refused = setup.find("\n    if is_blocked {").unwrap();
        assert!(
            reported < refused,
            "an update's helper would put the previous version back under a refused launch"
        );
        assert_eq!(setup.matches("update::report_launched();").count(), 1);
        // Only once setting up can no longer fail, or a broken version would count as running.
        assert!(!setup[reported..].contains(")?;"), "{}", &setup[reported..]);
    }

    fn defaults() -> ConnectOptions {
        ConnectOptions {
            daemon_program: Some(PathBuf::from("/opt/cm/cm-daemon")),
            ..ConnectOptions::existing(ClientKind::Gui, PathBuf::from("/tmp/cm/run/cm.sock"))
        }
    }

    #[test]
    fn a_refused_launch_or_another_computers_service_is_never_started_nor_replaced() {
        let setup = setup();
        assert!(setup.contains("is_blocked || is_remote,"), "{setup}");
        for is_development_on_installed_service in [false, true] {
            let options = link_options(defaults(), true, is_development_on_installed_service);
            assert_eq!(options.daemon_program, None);
            assert_eq!(options.replace, Replace::Never);
        }
    }

    #[test]
    fn otherwise_the_app_switches_to_its_own_service_unless_it_is_the_installed_ones() {
        let options = link_options(defaults(), false, false);
        assert!(options.daemon_program.is_some());
        assert_eq!(options.replace, Replace::Always);
        let options = link_options(defaults(), false, true);
        assert!(options.daemon_program.is_some());
        assert_eq!(options.replace, Replace::Never);
    }

    #[test]
    fn another_computers_daemon_shows_its_chrome_there() {
        let setup = setup();
        let follow = setup.find("desktop::wanted::follow(").unwrap();
        assert!(
            setup[..follow].ends_with("if !is_remote {\n        "),
            "{}",
            &setup[..follow]
        );
    }
}
