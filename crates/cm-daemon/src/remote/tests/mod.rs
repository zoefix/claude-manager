//! Phone remote control against a relay, a server and phones in memory, on a paused clock.

mod accounts;
pub(in crate::remote) mod api;
mod checks;
mod crew;
mod crew2;
mod doing;
mod doing_more;
mod link;
mod list;
mod list_changes;
mod list_fresh;
mod list_guard;
mod list_pinned;
mod logs;
mod notices;
mod notifications;
mod older_bytes;
mod pairing;
mod power;
mod presence;
mod removals;
mod see;
mod see_panel;
mod sessions;
mod shown;
mod switches;
