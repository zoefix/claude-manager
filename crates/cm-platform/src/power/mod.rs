//! Keeping the computer from idle-sleeping, and hearing when it sleeps and wakes.
//!
//! [`KeepAwake`] hands out [`AwakeGuard`]s; while any of them lives the system does not go
//! to sleep because nobody touched it, though the display still dims and turns off.
//! [`PowerEvents`] reports [`PowerEvent::WillSleep`] early enough to send a short last
//! message and [`PowerEvent::Woke`] afterwards.
//!
//! What neither platform lets a program prevent:
//!
//! - **macOS** (`IOPMAssertionCreateWithName` with `PreventUserIdleSystemSleep`): closing
//!   the lid without an external display, choosing Sleep from the Apple menu, the power
//!   button, a critically low battery, and thermal emergencies all still sleep. The
//!   assertion shows in `pmset -g assertions` under [`AWAKE_REASON`].
//! - **Windows** (`PowerCreateRequest` and `PowerSetRequest(PowerRequestSystemRequired)`):
//!   the system ends every power request when the user starts sleep (lid, power button,
//!   Start's Sleep). On Modern Standby computers the screen still turns off on its timeout;
//!   on mains power the request then keeps the computer out of standby, but on battery
//!   Windows ends it 5 minutes after the sleep timeout and enters standby anyway. Group
//!   policies that force sleep or hibernation on low battery also win. The request shows in
//!   `powercfg /requests` (an administrator command) under [`AWAKE_REASON`].

use std::io;
use std::time::Duration;

use thiserror::Error;

mod awake;
mod events;
#[cfg(target_os = "linux")]
#[path = "../linux/power.rs"]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

pub use awake::{AwakeGuard, KeepAwake};
pub use events::{PowerEvent, PowerEvents, SleepNotice};

/// Shown by the platforms' diagnostic tools (`pmset -g assertions`, `powercfg /requests`),
/// which display it as given; neither shows it in a localised place, so it is English.
pub const AWAKE_REASON: &str = "Claude Manager phone remote: Claude is working";

/// How long the system waits for a [`SleepNotice`] before going to sleep regardless. Windows
/// allows about two seconds for the whole suspend notification.
pub const SLEEP_GRACE: Duration = Duration::from_secs(1);

#[derive(Debug, Error)]
pub enum PowerError {
    #[error("the system refused to keep the computer awake")]
    StayAwake(#[source] io::Error),
    #[error("the system refused to report sleep and wake")]
    Watch(#[source] io::Error),
}
