//! The global hotkey: a keyboard hook on a thread of its own (macOS: an active `CGEventTap`
//! with its own run loop; Windows: `WH_KEYBOARD_LL` with its own message loop), installed
//! only while voice input is on. The hook's callback runs [`Interpreter`] inline, since only
//! the callback can swallow a key, and hands its decisions to the session through a channel.

mod interpreter;
pub(crate) mod keys;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod windows;

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Instant;

pub(crate) use self::interpreter::{Action, Interpreter, SessionView};
pub(crate) use self::keys::Trigger;
use super::settings::Settings;
use super::state::HotkeyStatus;

/// Marks keys the app posts itself (Cmd+V, Ctrl+V, Windows' menu mask), so its own hook lets
/// them pass: macOS `kCGEventSourceUserData`, Windows `dwExtraInfo`.
pub(crate) const POSTED_MARK: i64 = 0x434D_5643;

/// The interpreter the hook thread and the session share.
pub(crate) type Shared = Arc<Mutex<Interpreter>>;

/// Where the hook's decisions go; called on the hook thread, so it must not block.
pub(crate) type Sink = Arc<dyn Fn(Action) + Send + Sync>;

/// Milliseconds on a monotonic clock, for the interpreter and the session alike.
pub(crate) fn now_ms() -> u64 {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    let origin = *ORIGIN.get_or_init(Instant::now);
    u64::try_from(origin.elapsed().as_millis()).unwrap_or(u64::MAX)
}

pub(crate) fn lock(shared: &Shared) -> MutexGuard<'_, Interpreter> {
    // The interpreter's every change leaves it whole, so a panic elsewhere cannot spoil it.
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug)]
pub(crate) enum InstallError {
    /// macOS: an active event tap needs Accessibility.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    NeedsAccessibility,
    Failed(String),
}

/// The hook as the settings want it.
pub(crate) struct Hotkey {
    interpreter: Shared,
    sink: Sink,
    installed: Mutex<Option<Installed>>,
    status: Mutex<HotkeyStatus>,
}

#[cfg(target_os = "macos")]
use self::mac::Installed;
#[cfg(windows)]
use self::windows::Installed;

impl Hotkey {
    pub(crate) fn new(sink: Sink) -> Self {
        Self {
            interpreter: Arc::new(Mutex::new(Interpreter::default())),
            sink,
            installed: Mutex::new(None),
            status: Mutex::new(HotkeyStatus::Off),
        }
    }

    pub(crate) fn interpreter(&self) -> &Shared {
        &self.interpreter
    }

    pub(crate) fn status(&self) -> HotkeyStatus {
        *self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Installs or removes the hook to match the settings; the status afterwards. The
    /// settings are read under the install lock, so a late caller (a permission granted just
    /// as voice input went off) cannot install a hook the newer settings removed. The hook
    /// reads the shared interpreter, so a new key or mode needs no reinstall.
    pub(crate) fn apply(&self, settings: &Mutex<Settings>) -> HotkeyStatus {
        self.reconcile(settings, false)
    }

    /// Like [`Hotkey::apply`], and also replaces a hook the system took away or disabled.
    pub(crate) fn check(&self, settings: &Mutex<Settings>) -> HotkeyStatus {
        self.reconcile(settings, true)
    }

    fn reconcile(&self, settings: &Mutex<Settings>, is_checking: bool) -> HotkeyStatus {
        let mut installed = self
            .installed
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let settings = settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if is_checking && installed.as_ref().is_some_and(|hook| !hook.is_healthy()) {
            tracing::warn!("the voice hotkey stopped hearing the keyboard; installing it again");
            *installed = None;
        }
        let status = if settings.is_enabled {
            lock(&self.interpreter).configure(Some(settings.trigger), settings.mode);
            if installed.is_some() {
                HotkeyStatus::Active
            } else {
                match install(Arc::clone(&self.interpreter), Arc::clone(&self.sink)) {
                    Ok(hook) => {
                        *installed = Some(hook);
                        tracing::info!("the voice hotkey is on");
                        HotkeyStatus::Active
                    }
                    Err(InstallError::NeedsAccessibility) => HotkeyStatus::NeedsAccessibility,
                    Err(InstallError::Failed(detail)) => {
                        tracing::warn!(%detail, "could not install the voice hotkey");
                        HotkeyStatus::Failed
                    }
                }
            }
        } else {
            lock(&self.interpreter).configure(None, settings.mode);
            if installed.take().is_some() {
                tracing::info!("the voice hotkey is off");
            }
            HotkeyStatus::Off
        };
        *self.status.lock().unwrap_or_else(PoisonError::into_inner) = status;
        status
    }
}

#[cfg(target_os = "macos")]
fn install(interpreter: Shared, sink: Sink) -> Result<Installed, InstallError> {
    mac::install(interpreter, sink)
}

#[cfg(windows)]
fn install(interpreter: Shared, sink: Sink) -> Result<Installed, InstallError> {
    windows::install(interpreter, sink)
}
