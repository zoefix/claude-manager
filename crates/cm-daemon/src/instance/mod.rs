//! One actor per account. It serializes start, stop, and delete, and owns the account's
//! runtime state: boot progress, the running machine, sessions, and the idle timer.

mod activity;
mod actor;
mod command;
mod providers;
mod registry;
mod running_stop;
mod sessions;
mod up;

pub(crate) use activity::ActivityGuard;
pub(crate) use command::Moving;
#[cfg(all(test, feature = "fake", unix))]
pub(crate) use registry::tests as fixtures;
pub(crate) use registry::{
    ActorContext, InstanceHandle, InstanceRegistry, LastSeen, OpenedSession, SessionOpen,
};
pub(crate) use up::{not_running, up};
