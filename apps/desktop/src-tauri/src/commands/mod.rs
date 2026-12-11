//! Everything the window can ask of the shell. Only the main window may call these (see
//! `capabilities/main.json`); desktop windows call only the desktop app's own commands
//! (`crate::desktop::commands`, `capabilities/desktop.json`). Every failure is an `ApiError`,
//! like the daemon's.

pub(crate) mod app;
pub(crate) mod attention;
pub(crate) mod daemon;
pub(crate) mod dropped;
pub(crate) mod host;
pub(crate) mod hypervisor;
pub(crate) mod licenses;
pub(crate) mod recovery;
pub(crate) mod streams;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde_json::Value;

    const MAIN: &str = include_str!("../../capabilities/main.json");
    const DESKTOP: &str = include_str!("../../capabilities/desktop.json");
    /// What a desktop window's page may call: its own toplevel's frames and input.
    const DESKTOP_COMMANDS: [&str; 12] = [
        "desktop_window_attach",
        "desktop_frame_done",
        "desktop_frame_fallback",
        "desktop_input",
        "desktop_paste",
        "desktop_window_command",
        "desktop_picker_places",
        "desktop_picker_list",
        "desktop_picker_linux_list",
        "desktop_picker_make_folder",
        "desktop_picker_browse",
        "desktop_picker_answer",
    ];
    const MANIFEST: &str = include_str!("../../build.rs");
    const SHELL: &str = include_str!("../shell.rs");
    /// The Mac helper app that shows one account's desktop windows on its own.
    const HELPER: &str = include_str!("../desktop/helper/host.rs");

    fn strings(value: &Value, key: &str) -> Vec<String> {
        value[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.as_str().unwrap().to_owned())
            .collect()
    }

    /// The commands `build.rs` gives an `allow-*` permission.
    fn manifest_commands() -> BTreeSet<String> {
        let start = MANIFEST.find("const COMMANDS").unwrap();
        let end = start + MANIFEST[start..].find("];").unwrap();
        MANIFEST[start..end]
            .split('"')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect()
    }

    /// The commands `source` registers with `generate_handler!`.
    fn handler_commands(source: &str) -> BTreeSet<String> {
        let start = source.find("generate_handler![").unwrap() + "generate_handler![".len();
        let end = start + source[start..].find(']').unwrap();
        source[start..end]
            .split(',')
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .map(|path| path.rsplit("::").next().unwrap().to_owned())
            .collect()
    }

    /// The app defines its own command list, so Tauri refuses any command missing from it.
    #[test]
    fn every_registered_command_has_a_permission() {
        let registered = handler_commands(SHELL);
        assert!(registered.contains("app_launch_blocked"), "{registered:?}");
        assert_eq!(
            registered,
            manifest_commands(),
            "a command shell.rs registers is missing from build.rs (or the other way round)"
        );
    }

    /// On a Mac the desktop windows live in the helper app, so it answers every command their
    /// page may call; one it lacks fails there alone, as the folder picker once did.
    #[test]
    fn the_helper_registers_every_desktop_command() {
        assert_eq!(
            handler_commands(HELPER),
            DESKTOP_COMMANDS.map(str::to_owned).into(),
            "the helper's generate_handler! differs from what a desktop window may call"
        );
        assert!(
            HELPER.contains("tauri_plugin_dialog::init()"),
            "the picker's system folder dialog needs the dialog plugin in the helper"
        );
    }

    #[tauri::command]
    fn not_permitted() {}

    fn invoke(
        webview: &tauri::WebviewWindow<tauri::test::MockRuntime>,
        command: &str,
    ) -> Result<tauri::ipc::InvokeResponseBody, serde_json::Value> {
        invoke_with(webview, command, tauri::ipc::InvokeBody::default())
    }

    fn invoke_with(
        webview: &tauri::WebviewWindow<tauri::test::MockRuntime>,
        command: &str,
        body: tauri::ipc::InvokeBody,
    ) -> Result<tauri::ipc::InvokeResponseBody, serde_json::Value> {
        tauri::test::get_ipc_response(
            webview,
            tauri::webview::InvokeRequest {
                cmd: command.into(),
                callback: tauri::ipc::CallbackFn(0),
                error: tauri::ipc::CallbackFn(1),
                url: webview.url().unwrap(),
                body,
                headers: Default::default(),
                invoke_key: tauri::test::INVOKE_KEY.to_owned(),
            },
        )
    }

    /// From a drop on the main window to the page's request, through the app's permissions: the
    /// dropped file's bytes come back as bytes; a path not dropped on the main window, a folder
    /// and any other window are refused. The drop is handed to the handler here; that the app
    /// registers it where Tauri reports drops is `shell`'s own test.
    #[test]
    fn the_window_reads_a_file_dropped_on_it() {
        use crate::commands::dropped;

        let folder = tempfile::tempdir().unwrap();
        let report = folder.path().join("report.pdf");
        std::fs::write(&report, b"%PDF-1.7").unwrap();
        let app = tauri::test::mock_builder()
            .manage(dropped::DroppedPaths::default())
            .invoke_handler(tauri::generate_handler![dropped::dropped_file_read])
            .build(tauri::generate_context!(test = true))
            .unwrap();
        let window = |label: &str| {
            tauri::WebviewWindowBuilder::new(&app, label, Default::default())
                .build()
                .unwrap()
        };
        let (main, desktop) = (window("main"), window("desktop-7"));
        let read = |webview: &tauri::WebviewWindow<tauri::test::MockRuntime>,
                    path: &std::path::Path| {
            let body = tauri::ipc::InvokeBody::Json(serde_json::json!({ "path": path }));
            invoke_with(webview, "dropped_file_read", body)
        };

        let drop_on = |target: &tauri::WebviewWindow<tauri::test::MockRuntime>| {
            let webview: &tauri::Webview<tauri::test::MockRuntime> = target.as_ref();
            dropped::on_window_event(
                &webview.window(),
                &tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop {
                    paths: vec![report.clone(), folder.path().to_owned()],
                    position: tauri::PhysicalPosition::new(0.0, 0.0),
                }),
            );
        };

        assert_eq!(read(&main, &report).unwrap_err()["code"], "invalid_request");
        drop_on(&desktop);
        assert_eq!(read(&main, &report).unwrap_err()["code"], "invalid_request");
        drop_on(&main);
        match read(&main, &report).unwrap() {
            tauri::ipc::InvokeResponseBody::Raw(bytes) => assert_eq!(bytes, b"%PDF-1.7"),
            other => panic!("not bytes: {other:?}"),
        }
        let refused = read(&main, folder.path()).unwrap_err();
        assert_eq!(refused["code"], "invalid_request");
        assert_eq!(refused["params"]["reason"], "folder");
        assert!(read(&desktop, &report).is_err());
    }

    /// Through the app's own generated permissions, as the window calls it at startup: a
    /// refused command here is a launch screen that never shows.
    #[test]
    fn the_window_may_ask_whether_its_launch_was_refused() {
        let app = tauri::test::mock_builder()
            .manage(crate::update::LaunchGate::decide(true))
            .invoke_handler(tauri::generate_handler![
                crate::update::gate::app_launch_blocked,
                not_permitted
            ])
            .build(tauri::generate_context!(test = true))
            .unwrap();
        let main = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        let blocked = invoke(&main, "app_launch_blocked").unwrap();
        assert_eq!(
            blocked.deserialize::<Option<serde_json::Value>>().unwrap(),
            None
        );
        let refused = invoke(&main, "not_permitted").unwrap_err();
        assert!(refused.to_string().contains("not_permitted"), "{refused}");
    }

    /// The window permissions a desktop page has besides its commands: reading its title, and
    /// what `data-tauri-drag-region` calls for the top strip (dragging, and zooming on a
    /// double click).
    const DESKTOP_WINDOW_PERMISSIONS: [&str; 3] = [
        "core:window:allow-title",
        "core:window:allow-start-dragging",
        "core:window:allow-internal-toggle-maximize",
    ];

    /// The commands a capability grants, and its other permissions.
    fn granted(capability: &Value) -> (BTreeSet<String>, BTreeSet<String>) {
        let (mut commands, mut others) = (BTreeSet::new(), BTreeSet::new());
        for permission in strings(capability, "permissions") {
            match permission.strip_prefix("allow-") {
                Some(command) => commands.insert(command.replace('-', "_")),
                None => others.insert(permission),
            };
        }
        (commands, others)
    }

    #[test]
    fn only_the_main_and_the_desktop_windows_hold_a_capability() {
        let main: Value = serde_json::from_str(MAIN).unwrap();
        assert_eq!(strings(&main, "windows"), ["main"]);
        let desktop: Value = serde_json::from_str(DESKTOP).unwrap();
        assert_eq!(strings(&desktop, "windows"), ["desktop-*"]);
        assert_eq!(desktop["local"], true);
        assert!(desktop.get("webviews").is_none() && desktop.get("remote").is_none());
        let config: Value = serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        assert_eq!(
            config["app"]["security"]["capabilities"],
            serde_json::json!(["main", "desktop"])
        );
        assert!(crate::desktop::is_desktop_window("desktop-1"));
        assert!(!crate::desktop::is_desktop_window(crate::window::MAIN));
    }

    #[test]
    fn every_app_permission_names_a_command_of_the_manifest() {
        let commands = manifest_commands();
        let main: Value = serde_json::from_str(MAIN).unwrap();
        let mut main_granted = BTreeSet::new();
        for permission in strings(&main, "permissions") {
            let Some(command) = permission.strip_prefix("allow-") else {
                assert!(permission.contains(':'), "{permission}");
                continue;
            };
            let command = command.replace('-', "_");
            assert!(commands.contains(&command), "build.rs lacks {command}");
            main_granted.insert(command);
        }
        let (desktop_granted, desktop_others) = granted(&serde_json::from_str(DESKTOP).unwrap());
        assert_eq!(
            desktop_others,
            DESKTOP_WINDOW_PERMISSIONS.map(str::to_owned).into(),
            "a desktop window gets no event, plugin or other window permission"
        );
        assert_eq!(
            desktop_granted,
            DESKTOP_COMMANDS.map(str::to_owned).into(),
            "a desktop window holds exactly its own commands"
        );
        assert!(
            main_granted.is_disjoint(&desktop_granted),
            "the main window holds none of a desktop window's commands"
        );
        let all: BTreeSet<String> = main_granted.union(&desktop_granted).cloned().collect();
        assert_eq!(all, commands, "every command belongs to one of the two");
    }

    #[tauri::command]
    fn rpc() {}
    #[tauri::command]
    fn desktop_open() {}
    #[tauri::command]
    fn desktop_close() {}
    #[tauri::command]
    fn desktop_input() {}

    #[tauri::command]
    fn voice_toggle() {}
    #[tauri::command]
    fn voice_cancel() {}
    #[tauri::command]
    fn voice_state() {}
    #[tauri::command]
    fn voice_permissions() {}
    #[tauri::command]
    fn voice_request_permission() {}
    #[tauri::command]
    fn voice_suspend_hotkey() {}

    /// The voice capsule holds no capability: its page reaches no voice command and cannot
    /// listen to events; the shell pushes its state in and reads its buttons from navigation.
    #[test]
    fn the_voice_capsule_reaches_no_command_and_no_event() {
        const CAPSULE: &str = "voice-capsule";
        assert!(crate::voice::is_capsule(CAPSULE));
        let app = tauri::test::mock_builder()
            .invoke_handler(tauri::generate_handler![
                voice_toggle,
                voice_cancel,
                voice_state,
                voice_permissions,
                voice_request_permission,
                voice_suspend_hotkey
            ])
            .build(tauri::generate_context!(test = true))
            .unwrap();
        let window = |label: &str| {
            tauri::WebviewWindowBuilder::new(&app, label, Default::default())
                .build()
                .unwrap()
        };
        let (main, capsule) = (window("main"), window(CAPSULE));
        let voice_commands = [
            "voice_toggle",
            "voice_cancel",
            "voice_state",
            "voice_permissions",
            "voice_request_permission",
            "voice_suspend_hotkey",
        ];
        let manifest = manifest_commands();
        for command in voice_commands {
            assert!(manifest.contains(command), "{command}");
            assert!(invoke(&main, command).is_ok(), "{command}");
            let refused = invoke(&capsule, command).unwrap_err();
            assert!(
                refused.to_string().contains("not allowed"),
                "{command}: {refused}"
            );
        }
        let listen = || {
            tauri::ipc::InvokeBody::Json(serde_json::json!({
                "event": "voice://state",
                "target": { "kind": "Any" },
                "handler": 0
            }))
        };
        let refused = invoke_with(&capsule, "plugin:event|listen", listen()).unwrap_err();
        assert!(refused.to_string().contains("not allowed"), "{refused}");
        if let Err(error) = invoke_with(&main, "plugin:event|listen", listen()) {
            assert!(!error.to_string().contains("not allowed"), "{error}");
        }
    }

    /// Through the app's generated permissions: each window reaches its own commands only, and
    /// a window of any other name reaches none.
    #[test]
    fn each_window_reaches_only_its_own_commands() {
        let app = tauri::test::mock_builder()
            .invoke_handler(tauri::generate_handler![
                rpc,
                desktop_open,
                desktop_close,
                desktop_input
            ])
            .build(tauri::generate_context!(test = true))
            .unwrap();
        let window = |label: &str| {
            tauri::WebviewWindowBuilder::new(&app, label, Default::default())
                .build()
                .unwrap()
        };
        let (main, desktop, other) = (window("main"), window("desktop-7"), window("settings"));
        // Closing an account's desktop app is the main window's alone: no desktop page, not even
        // the account's own, can end a session other than through its window commands.
        for command in ["rpc", "desktop_open", "desktop_close"] {
            assert!(invoke(&main, command).is_ok(), "{command}");
            assert!(invoke(&desktop, command).is_err(), "{command}");
            assert!(invoke(&other, command).is_err(), "{command}");
        }
        assert!(invoke(&desktop, "desktop_input").is_ok());
        assert!(invoke(&main, "desktop_input").is_err());
        assert!(invoke(&other, "desktop_input").is_err());
    }
}
