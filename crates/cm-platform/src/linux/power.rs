//! Claude Manager neither keeps a Linux computer awake nor hears when it sleeps.

use std::convert::Infallible;
use std::sync::Arc;

use super::PowerError;
use super::awake::{Assertion, Backend};
use super::events::Dispatcher;
use crate::linux::unsupported;

pub(super) struct Unsupported;

impl Backend for Unsupported {
    fn acquire(&self, _reason: &str) -> Result<Assertion, PowerError> {
        Err(PowerError::StayAwake(unsupported("staying awake")))
    }
}

pub(super) struct Watch(#[allow(dead_code)] Infallible);

impl Watch {
    pub(super) fn start(_dispatcher: Arc<Dispatcher>) -> Result<Self, PowerError> {
        Err(PowerError::Watch(unsupported("sleep notifications")))
    }
}
