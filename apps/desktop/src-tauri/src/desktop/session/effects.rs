//! Carrying out what the engine decided: messages to Linux, the native windows, the pages,
//! the clipboard, the account's browser, and files opened on this computer.

use cm_desktop_wire::{WindowAction, WindowId, encode};
use cm_proto::OpenBrowser;
use cm_proto::method::BrowserOpen;
use tauri::Theme;
use tauri_plugin_opener::OpenerExt as _;
use tokio::time::Instant;

use super::copies::Copied;
use super::ending::stalled;
use super::{End, Session, Shown};
use crate::desktop::engine::{Effect, Native, PageMessage};
use crate::desktop::files::Shares;
use crate::desktop::native::{self, Made};
use crate::desktop::open_path::{self, Opening};
use crate::desktop::status::{DesktopStatus, Phase};
use crate::streams::{send_bytes, send_json};

impl Session {
    /// Carries out the effects, those that follow from them included, and hands Linux what
    /// they said in one write; ends the session once Linux stopped reading.
    pub(super) fn flush(&mut self) -> Option<End> {
        let mut outgoing = Vec::new();
        loop {
            let effects = self.engine.take_effects();
            if effects.is_empty() {
                break;
            }
            for effect in effects {
                self.apply(effect, &mut outgoing);
            }
        }
        if outgoing.is_empty() {
            return None;
        }
        let outbox = self.outbox.as_ref()?;
        match outbox.send(outgoing) {
            Ok(()) => None,
            Err(_) => {
                tracing::warn!(instance = %self.instance, app = %self.kind, "the desktop display stopped reading");
                Some(stalled())
            }
        }
    }

    fn apply(&mut self, effect: Effect, outgoing: &mut Vec<u8>) {
        match effect {
            Effect::Guest(message) => {
                let encoded = message.validate().and_then(|()| encode(&message, &[]));
                match encoded {
                    Ok(bytes) => outgoing.extend_from_slice(&bytes),
                    Err(error) => tracing::warn!(%error, "left out a message to Linux"),
                }
            }
            Effect::Encoded(bytes) => outgoing.extend_from_slice(&bytes),
            Effect::Native(toplevel, native) => self.native(toplevel, native),
            Effect::Page(toplevel, message) => {
                if matches!(message, PageMessage::PickerClosed { .. }) {
                    self.picker_closed();
                }
                if let Some(channel) = self.channels.get(&toplevel) {
                    send_json(channel, &message);
                    self.caret.sent(toplevel, &message, Instant::now());
                }
            }
            Effect::Frame(toplevel, id, bytes) => {
                if let Some(channel) = self.channels.get(&toplevel) {
                    send_bytes(channel, bytes);
                    self.engine.frame_handed(id, Instant::now());
                }
            }
            Effect::Clipboard(text) => self.copies.copy(Copied::Text(text)),
            Effect::ClipboardImage(png) => self.copies.copy(Copied::Png(png)),
            Effect::AppIcon(png) => self.app_icon(png),
            Effect::OpenUrl(url) => self.open_link(url),
            Effect::OpenPath { path, reveal } => self.open_path(path, reveal),
            Effect::Running => self.report(DesktopStatus::new(self.key(), Phase::Running)),
            Effect::Raise => self.raise_main(),
            Effect::Pick(toplevel, chooser) => self.show_picker(toplevel, chooser),
            Effect::Folders(listing, folders) => self.folders_listed(listing, folders),
        }
    }

    fn native(&mut self, toplevel: WindowId, native: Native) {
        if let Native::Create {
            width,
            height,
            focus,
            awaited,
        } = native
        {
            self.create_window(toplevel, (width, height), focus, awaited);
            return;
        }
        let Some(window) = self.window(toplevel).cloned() else {
            return;
        };
        match native {
            Native::Create { .. } => {}
            Native::Attention => native::ask_for_attention(&window),
            // Maximized, full screen or minimized, the window keeps the size it has.
            Native::Resize { width, height } => {
                if native::is_normal(&window) {
                    native::resize(&window, width, height);
                }
                self.read_state(toplevel);
            }
            Native::Title(title) => native::set_title(&window, &title),
            Native::Limits { min, max } => {
                if native::is_normal(&window) {
                    native::set_limits(&window, min, max);
                } else if let Some(shown) = self.windows.get_mut(&toplevel) {
                    shown.held_limits = Some((min, max));
                }
            }
            // A drag runs the main thread's own loop until it ends; its events tell the rest.
            Native::Act(action @ (WindowAction::Move | WindowAction::Resize { .. })) => {
                native::act(&window, action);
            }
            Native::Act(action) => {
                if action == WindowAction::Activate {
                    self.want_focus();
                }
                native::act(&window, action);
                self.read_state(toplevel);
            }
            Native::Destroy => {
                if let Some(shown) = self.windows.remove(&toplevel) {
                    self.channels.remove(&toplevel);
                    self.sessions().remove_route(shown.window.label());
                    native::destroy(&shown.window);
                }
                self.cancel_uploads(Some(toplevel));
            }
        }
    }

    fn create_window(&mut self, toplevel: WindowId, size: (u32, u32), focus: bool, awaited: bool) {
        let Some(label) = self.sessions().add_route(self.key(), self.number, toplevel) else {
            return;
        };
        let generation = self.next_generation;
        self.next_generation += 1;
        // A first install takes minutes: if the person is still in this app, the window they
        // asked for comes forward; from another app it only asks for attention. A window only
        // Linux asked for never comes forward this way.
        let focus = focus || (awaited && self.app_is_in_front());
        if focus {
            self.want_focus();
        }
        let near = self
            .engine
            .focused()
            .or(self.last_focused)
            .and_then(|id| self.window(id));
        let created = native::create(
            &self.app,
            self.kind,
            &label,
            (toplevel, generation),
            size,
            near,
            focus,
            self.events.clone(),
            self.before_showing(),
        );
        match created {
            Ok(Made { window, is_focused }) => {
                // A switch while no window was open reached nobody; the new window knows.
                let theme = window.theme().unwrap_or_else(|_| native::system_theme());
                self.engine.appearance(theme == Theme::Dark);
                self.windows.insert(
                    toplevel,
                    Shown {
                        window,
                        generation,
                        held_limits: None,
                    },
                );
                // A focus it took as it was made, which no event told: Linux hears it before
                // the window's first configure.
                if is_focused {
                    self.engine.focus(toplevel, true);
                    self.last_focused = Some(toplevel);
                }
                self.read_state(toplevel);
                self.schedule_output_check();
            }
            Err(error) => {
                tracing::warn!(%error, "could not open a desktop window");
                self.sessions().remove_route(&label);
                // Linux keeps a window nobody can see; nothing of it reaches this computer.
                self.engine.abandon(toplevel);
            }
        }
    }

    /// A file Claude Desktop opened or showed, on this computer if it is in a shared folder.
    fn open_path(&self, path: String, reveal: bool) {
        let app = self.app.clone();
        let link = self.link.clone();
        let instance = self.instance;
        tokio::spawn(async move {
            let shares = Shares::of(&link, instance).await;
            let decided =
                tokio::task::spawn_blocking(move || open_path::decide(&path, reveal, &shares))
                    .await;
            let opening = match decided {
                Ok(Ok(opening)) => opening,
                Ok(Err(reason)) => {
                    tracing::info!(reveal, reason, "did not open a file from Claude Desktop");
                    return;
                }
                Err(_) => return,
            };
            let kind = opening.kind();
            let done = match opening {
                Opening::Open(path) => app.opener().open_path(path.to_string_lossy(), None::<&str>),
                Opening::Reveal(path) => app.opener().reveal_item_in_dir(path),
            };
            match done {
                Ok(()) => tracing::info!(
                    kind,
                    asked_to_reveal = reveal,
                    "opened a file from Claude Desktop"
                ),
                // The error can quote the command and its path.
                Err(_) => tracing::info!(kind, "could not open a file from Claude Desktop"),
            }
        });
    }

    /// A link Claude Desktop opened, in the account's own browser: never this computer's.
    fn open_link(&self, url: String) {
        // The person clicked in this app: let their account's Chrome come forward for it.
        #[cfg(target_os = "macos")]
        {
            let _ = self
                .app
                .run_on_main_thread(crate::desktop::helper::yield_to_chrome);
        }
        let link = self.link.clone();
        let params = OpenBrowser {
            instance: self.instance,
            url: Some(url),
        };
        tauri::async_runtime::spawn(async move {
            if let Err(error) = link.call_typed::<BrowserOpen>(params).await {
                tracing::info!(code = %error.code, "could not open Claude Desktop's link");
            }
        });
    }
}
